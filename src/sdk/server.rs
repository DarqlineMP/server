//! Server-wide actions: the clock, the password, the player list, kicks, bans, moves to another server and the pre-auth
//! stage.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tracing::{info, warn};

use crate::bans::Ban;
use crate::clock::{MAX_UTC_OFFSET_MIN, MIN_UTC_OFFSET_MIN};
use crate::ids::{PlayerId, RedirectId};
use crate::players::PlayerListScope;
use crate::protocol::{
    KICK_REASON_LEN, MAX_MINUTE_MS, MAX_PASSWORD_BYTES, MAX_TIME_HOURS, MAX_TIME_MINUTES, MIN_MINUTE_MS, Outbound,
    REDIRECT_HOST_LEN, redirect_host_ok,
};
use crate::roster::RedirectError;
use crate::send::Send;
use crate::text::reject_text;

use super::ServerApi;
use super::error::ApiError;

/// A move to another server (ADR 0125). An empty `host` is the address the player joined this server by; an empty
/// `password` is none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RedirectParams {
    pub host: String,
    pub port: u16,
    pub password: String,
}

/// What the auth resource sees of a connection waiting for its decision (ADR 0052).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPlayerView {
    /// The nickname it connected with.
    pub name: String,
    pub ip: IpAddr,
    /// The server-scoped credential its Hello proved, as an opaque id: the same for the same player's computer here,
    /// different at every other server. None when the Hello carried none.
    pub credential: Option<String>,
}

// The opaque id of a credential key: lowercase hex SHA-256 of the key, so its form does not follow the key's algorithm.
fn credential_id(key: &[u8; crate::protocol::CREDENTIAL_KEY_LEN]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(key).iter().map(|b| format!("{b:02x}")).collect()
}

// The kick notice of a player whose address got banned.
fn ban_notice(reason: &str, seconds: Option<u64>) -> String {
    let term = match seconds {
        None => "Banned permanently".to_string(),
        Some(s) if s >= 86_400 => format!("Banned for {}d {}h", s / 86_400, s % 86_400 / 3600),
        Some(s) if s >= 3600 => format!("Banned for {}h {}m", s / 3600, s % 3600 / 60),
        Some(s) if s >= 60 => format!("Banned for {}m", s / 60),
        Some(s) => format!("Banned for {s}s"),
    };
    if reason.is_empty() {
        term
    } else {
        format!("{term}: {reason}")
    }
}

impl ServerApi<'_> {
    /// Switches the GLOBAL clock to running from HH:MM at `minute_ms` per game-minute and tells every client on it
    /// (`RunClock`); the session resyncs periodically. Validated. Returns one `Send` per client without its own time (empty
    /// with nobody connected; the policy still applies to later joiners).
    pub fn run_clock(&mut self, hours: u8, minutes: u8, minute_ms: u32) -> Result<Vec<Send>, ApiError> {
        if hours > MAX_TIME_HOURS || minutes > MAX_TIME_MINUTES {
            return Err(ApiError::InvalidTime(hours, minutes));
        }
        if !(MIN_MINUTE_MS..=MAX_MINUTE_MS).contains(&minute_ms) {
            return Err(ApiError::InvalidMinuteMs(minute_ms));
        }
        self.clock.set_running(self.roster.now(), hours, minutes, minute_ms);
        Ok(self
            .roster
            .run_clock_all(hours, minutes, minute_ms, /* critical */ true)
            .into_iter()
            .collect())
    }

    /// Freezes the GLOBAL clock at HH:MM and tells every client without its own time (`SetTime`). Validated.
    pub fn freeze_clock(&mut self, hours: u8, minutes: u8) -> Result<Vec<Send>, ApiError> {
        if hours > MAX_TIME_HOURS || minutes > MAX_TIME_MINUTES {
            return Err(ApiError::InvalidTime(hours, minutes));
        }
        self.clock.set_frozen(hours, minutes);
        Ok(self.roster.set_time_all(hours, minutes).into_iter().collect())
    }

    /// Switches the GLOBAL clock to realtime: the step calendar at a fixed UTC offset in minutes (0 = UTC, 180 = UTC+3,
    /// 330 = UTC+5:30, -300 = UTC-5), at real pace, with no anchor or drift. Broadcasts `RunClock` (critical). Validated.
    pub fn realtime_clock(&mut self, utc_offset_min: i32) -> Result<Vec<Send>, ApiError> {
        if !(MIN_UTC_OFFSET_MIN..=MAX_UTC_OFFSET_MIN).contains(&utc_offset_min) {
            return Err(ApiError::InvalidUtcOffset(utc_offset_min));
        }
        self.clock.set_realtime(utc_offset_min);
        let (h, m) = self.clock.current(self.roster.now(), self.roster.unix_now());
        Ok(self
            .roster
            .run_clock_all(h, m, self.clock.minute_ms(), /* critical */ true)
            .into_iter()
            .collect())
    }

    /// The GLOBAL clock's time of day now (hours, minutes), running or frozen.
    pub fn clock_time(&self) -> (u8, u8) {
        self.clock.current(self.roster.now(), self.roster.unix_now())
    }

    /// Sets whom every client's player list names (everyone by default). Server-wide like `set_vehicle_jacking`.
    pub fn set_player_list_scope(&mut self, scope: PlayerListScope) -> Vec<Send> {
        self.roster.set_player_list_scope(scope)
    }

    pub fn player_list_scope(&self) -> PlayerListScope {
        self.roster.player_list_scope()
    }

    /// Sets the server password new connections must prove they know (`text::password_ok`); None or `""` lets everyone
    /// in. Players already in stay.
    pub fn set_server_password(&mut self, password: Option<&str>) -> Result<(), ApiError> {
        match password.filter(|p| !p.is_empty()) {
            None => self.roster.set_password(None),
            Some(p) if crate::text::password_ok(p) => self.roster.set_password(Some(p.to_string())),
            Some(_) => return Err(ApiError::InvalidPassword),
        }
        Ok(())
    }

    /// Whether joining needs the server password.
    pub fn server_password_required(&self) -> bool {
        self.roster.password().is_some()
    }

    /// Kicks a player: removes it (freeing the id) and returns a one-shot unreliable `KickNotify` plus `PlayerLeave` to the
    /// rest. A reason over KICK_REASON_LEN is rejected, not truncated.
    pub fn kick(&mut self, id: PlayerId, reason: &str) -> Result<Vec<Send>, ApiError> {
        if reason.len() > KICK_REASON_LEN {
            return Err(ApiError::InvalidReason);
        }
        let Some((addr, token)) = self.roster.remove_by_id(id.0) else {
            return Err(ApiError::PlayerNotFound(id));
        };
        let mut buf = [0u8; KICK_REASON_LEN];
        buf[..reason.len()].copy_from_slice(reason.as_bytes());
        let mut sends = vec![Send::one(addr, Outbound::KickNotify { reason: buf })];
        // Announce the departure to everyone still connected, with the kicked player's generation so a reused
        // id is not confused with the previous owner (same contract as Bye/timeout leaves).
        let rest = self.roster.all();
        if !rest.is_empty() {
            sends.push(Send {
                to: rest,
                packet: Outbound::PlayerLeave {
                    id: id.0,
                    player_token: token,
                },
            });
        }
        Ok(sends)
    }

    /// Offers the player a move to another server; the player's client asks the player. One at a time: the open one is
    /// replaced and gets no answer. See docs/protocol/connection.md §RedirectOffer.
    pub fn redirect_player(&mut self, id: PlayerId, params: &RedirectParams) -> Result<(RedirectId, Send), ApiError> {
        let host = params.host.to_ascii_lowercase();
        if !redirect_host_ok(&host) {
            return Err(ApiError::InvalidRedirect(
                "the host must be a DNS name or an IPv4 address",
            ));
        }
        if params.port == 0 {
            return Err(ApiError::InvalidRedirect("the port must be 1..65535"));
        }
        if !params.password.is_empty() && !crate::text::password_ok(&params.password) {
            return Err(ApiError::InvalidPassword);
        }
        let mut host_field = Box::new([0u8; REDIRECT_HOST_LEN]);
        host_field[..host.len()].copy_from_slice(host.as_bytes());
        let mut password = [0u8; MAX_PASSWORD_BYTES];
        password[..params.password.len()].copy_from_slice(params.password.as_bytes());
        match self.roster.redirect(id.0, host_field, params.port, password) {
            Ok((redirect, send)) => Ok((RedirectId(redirect), send)),
            Err(RedirectError::NoPlayer) => Err(ApiError::PlayerNotFound(id)),
            Err(RedirectError::QueueFull) => Err(ApiError::ReliableQueueFull),
        }
    }

    /// Whether `redirect` is open or answered with its resource yet to hear of it.
    pub fn redirect_is_pending(&self, id: PlayerId, redirect: RedirectId) -> bool {
        self.roster.redirect_is_pending(id.0, redirect.0)
    }

    /// Bans `ip` for `duration` (None: for good), replacing a ban it had, writes the ban file and kicks every player
    /// connected from it. A new connection from it is refused before it gets a slot with `reason` (printable, at most
    /// `CONNECT_REJECT_TEXT_LEN` bytes, may be empty) and the time left; whole seconds, 1..=`u32::MAX`.
    pub fn ban_ip(&mut self, ip: IpAddr, reason: &str, duration: Option<Duration>) -> Result<Vec<Send>, ApiError> {
        if reject_text(reason).is_none() {
            return Err(ApiError::InvalidBanReason);
        }
        let seconds = duration.map(|d| d.as_secs());
        if let Some(s) = seconds
            && !(1..=u64::from(u32::MAX)).contains(&s)
        {
            return Err(ApiError::InvalidBanDuration(s));
        }
        if let Err(e) = self.bans.ban(ip, reason, seconds, self.roster.unix_now()) {
            warn!("ban of {ip} not saved: {e}");
            return Err(ApiError::BanListUnsaved);
        }
        info!(%ip, reason, ?seconds, "[BAN] banned");
        let notice = ban_notice(reason, seconds);
        let ip = ip.to_canonical();
        let banned: Vec<PlayerId> = self
            .players()
            .into_iter()
            .map(|p| p.id)
            .filter(|id| self.roster.addr_of(id.0).is_some_and(|a| a.ip().to_canonical() == ip))
            .collect();
        let mut sends = Vec::new();
        for id in banned {
            sends.extend(self.kick(id, &notice)?);
        }
        let waiting: Vec<SocketAddr> = self
            .roster
            .pending_addrs()
            .into_iter()
            .filter(|a| a.ip().to_canonical() == ip)
            .collect();
        for addr in waiting {
            self.roster.end_pending(addr, crate::event::PendingEnd::Kicked);
            sends.push(Send::kick(addr, &notice));
        }
        Ok(sends)
    }

    // --- PreAuth (ADR 0052): the connections waiting for the auth resource's decision. Only the auth resource reaches
    // them, through the pending handle it was given; the player API never does.

    /// A connection waiting for the auth resource under `id` and generation `token`, or None once it is decided or gone.
    pub fn pending_player(&self, id: PlayerId, token: u32) -> Option<PendingPlayerView> {
        let p = self.roster.pending(id.0, token)?;
        let end = p.name.iter().position(|&b| b == 0).unwrap_or(p.name.len());
        Some(PendingPlayerView {
            name: String::from_utf8_lossy(&p.name[..end]).into_owned(),
            ip: p.addr.ip(),
            credential: p.credential.as_ref().map(credential_id),
        })
    }

    /// Every connection waiting for the auth resource, by id: the operator's view of the held slots, never Lua's.
    pub fn pending_players(&self) -> Vec<(PlayerId, PendingPlayerView)> {
        self.roster
            .pending_list()
            .into_iter()
            .filter_map(|p| Some((PlayerId(p.id), self.pending_player(PlayerId(p.id), p.token)?)))
            .collect()
    }

    /// A fresh web auth ticket of `provider` for the waiting connection, replacing its last one (ADR 0055): the next
    /// assertion it sends spends it. Returns (ticket, the provider's origin).
    pub fn issue_web_ticket(&mut self, id: PlayerId, token: u32, provider: &str) -> Result<(String, String), ApiError> {
        let origin = self
            .roster
            .auth_provider_origin(provider)
            .ok_or(ApiError::UnknownAuthProvider)?;
        let ticket = self
            .roster
            .issue_ticket(id.0, token, provider)
            .ok_or(ApiError::PendingNotFound(id))?;
        Ok((ticket, origin))
    }

    /// Whether the connection `id` with generation `token` waits for the auth resource (true) or is a player (false);
    /// None once it is gone.
    pub fn connection_stage(&self, id: PlayerId, token: u32) -> Option<bool> {
        self.roster
            .control_binding(id.0)
            .filter(|b| b.token == token)
            .map(|b| b.pending)
    }

    /// Answers the auth request `request_id` of the connection `id` with generation `token` over the control channel:
    /// whether the resource took it and up to 8 text fields of at most 512 bytes for its page.
    pub fn reply_auth_request(
        &mut self,
        id: PlayerId,
        token: u32,
        request_id: u32,
        ok: bool,
        fields: Vec<String>,
    ) -> Result<(), ApiError> {
        use dlmp_control::wire::{AuthReply, MAX_AUTH_REPLY_FIELD_LEN, MAX_AUTH_REPLY_FIELDS};
        if fields.len() > MAX_AUTH_REPLY_FIELDS {
            return Err(ApiError::InvalidAuthReply("at most 8 fields"));
        }
        if fields.iter().any(|f| f.len() > MAX_AUTH_REPLY_FIELD_LEN) {
            return Err(ApiError::InvalidAuthReply("a field is at most 512 bytes"));
        }
        // The channel session of a connection that left lives until the next control tick: without this check a reply
        // made in between would still count as delivered, and the resource would go on for a connection that is gone.
        if self.connection_stage(id, token).is_none() {
            return Err(ApiError::AuthRequestGone);
        }
        let key = crate::control::SessionKey::Player { id: id.0, token };
        let (done, out) = self
            .control
            .plane
            .complete(key, request_id, AuthReply { ok, fields }.encode());
        self.control.out.extend(out);
        if done { Ok(()) } else { Err(ApiError::AuthRequestGone) }
    }

    /// Lets the waiting connection in as a player of `account` (ADR 0132; None: a guest): it becomes a player on the same
    /// id and session, its client hears `AuthAccepted` first and then the world's time and weather now, and its join runs
    /// as a guest's does on Hello (`player_connect` for every resource, then everything its client needs).
    pub fn accept_pending(&mut self, id: PlayerId, token: u32, account: Option<&str>) -> Result<Vec<Send>, ApiError> {
        if account.is_some_and(|key| !crate::roles::account_key_ok(key)) {
            return Err(ApiError::InvalidAccount);
        }
        let (addr, name) = self
            .roster
            .admit_pending(id.0, token, account.map(str::to_string))
            .ok_or(ApiError::PendingNotFound(id))?;
        let skin = self.roster.player_summary(id.0).map_or(0, |p| p.skin);
        info!(%addr, id = id.0, "PreAuth accepted by the auth resource");
        let mut sends: Vec<Send> = self.roster.send_auth_accepted(id.0).into_iter().collect();
        sends.extend(self.roster.send_world_baseline(id.0, self.clock));
        sends.extend(self.roster.join(self.spawn, self.clock, id.0, addr, name, skin));
        Ok(sends)
    }

    /// Turns the waiting connection away with `reason` (at most `KICK_REASON_LEN` bytes, may be empty) in a `KickNotify`;
    /// no resource hears of a player.
    pub fn reject_pending(&mut self, id: PlayerId, token: u32, reason: &str) -> Result<Vec<Send>, ApiError> {
        self.turn_pending_away(id, token, reason, None)
    }

    /// `reject_pending` by the core after the auth resource's `player_auth` handler failed: the resource decided nothing,
    /// so it hears `player_auth_disconnect` with `error`.
    pub(crate) fn fail_pending(&mut self, id: PlayerId, token: u32, reason: &str) -> Result<Vec<Send>, ApiError> {
        self.turn_pending_away(id, token, reason, Some(crate::event::PendingEnd::Error))
    }

    // Removes the waiting connection with a `KickNotify`; `end` tells the auth resource why when it did not decide.
    fn turn_pending_away(
        &mut self,
        id: PlayerId,
        token: u32,
        reason: &str,
        end: Option<crate::event::PendingEnd>,
    ) -> Result<Vec<Send>, ApiError> {
        if reason.len() > KICK_REASON_LEN {
            return Err(ApiError::InvalidReason);
        }
        let addr = self
            .roster
            .pending(id.0, token)
            .ok_or(ApiError::PendingNotFound(id))?
            .addr;
        match end {
            Some(end) => {
                self.roster.end_pending(addr, end);
                info!(%addr, id = id.0, reason, "PreAuth refused - the auth resource's handler failed");
            }
            None => {
                self.roster.remove_pending(addr);
                info!(%addr, id = id.0, reason, "PreAuth rejected by the auth resource");
            }
        }
        Ok(vec![Send::kick(addr, reason)])
    }

    /// Fails closed when the auth resource stops: every waiting connection and every player goes with `reason` (at most
    /// `KICK_REASON_LEN` bytes), since nothing vouches for them any more.
    pub fn end_auth(&mut self, reason: &str) -> Vec<Send> {
        debug_assert!(reason.len() <= KICK_REASON_LEN, "kick reason over the field");
        let mut sends = Vec::new();
        for addr in self.roster.pending_addrs() {
            self.roster.remove_pending(addr);
            sends.push(Send::kick(addr, reason));
        }
        let ids: Vec<PlayerId> = self.players().into_iter().map(|p| p.id).collect();
        for id in ids {
            if let Ok(kicked) = self.kick(id, reason) {
                sends.extend(kicked);
            }
        }
        sends
    }

    /// `ban_ip` of the address a connected player came from.
    pub fn ban_player(
        &mut self,
        id: PlayerId,
        reason: &str,
        duration: Option<Duration>,
    ) -> Result<Vec<Send>, ApiError> {
        let addr = self.roster.addr_of(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        self.ban_ip(addr.ip(), reason, duration)
    }

    /// Lifts the active ban of `ip` and writes the ban file.
    pub fn unban_ip(&mut self, ip: IpAddr) -> Result<(), ApiError> {
        match self.bans.unban(ip, self.roster.unix_now()) {
            Ok(true) => {
                info!(%ip, "[BAN] lifted");
                Ok(())
            }
            Ok(false) => Err(ApiError::NotBanned(ip)),
            Err(e) => {
                warn!("lifting the ban of {ip} not saved: {e}");
                Err(ApiError::BanListUnsaved)
            }
        }
    }

    /// Every active ban, by address.
    pub fn bans(&self) -> Vec<Ban> {
        self.bans.list(self.roster.unix_now())
    }
}
