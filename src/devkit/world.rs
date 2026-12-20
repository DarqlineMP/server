//! A headless server: the session and the resource host of the server loop, run step by step on a virtual clock. The
//! virtual clients stand in for the sockets: what a client sends goes through the decoder, the session and the
//! resources as a datagram does, and every `Send` reaches the clients it names. Storage and password jobs run on their
//! real workers; each step waits for their answers, so a test sees them in the step that asked.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::{Duration, Instant};

use mlua::{Lua, MultiValue};
use tokio::sync::mpsc::UnboundedReceiver;

use super::client::Client;
use crate::event_dispatch;
use crate::protocol::{BINDING_LEN, Inbound};
use crate::resource::{ResourceError, ResourceHost};
use crate::sdk::{Issuer, PlayerId, PlayerView};
use crate::session::{Hello, Send, Session};

/// How often the clients send their frames and acks, and the server loop runs its reliable tick.
pub(super) const SLICE: Duration = Duration::from_millis(100);
/// Slices per server loop tick (one second).
const SLICES_PER_TICK: u128 = 10;
/// How long a step waits for the storage and password workers.
const ANSWER_WAIT: Duration = Duration::from_secs(30);
/// The binding of every virtual connection; it only matters to password proofs, which a test does not send.
const BINDING: [u8; BINDING_LEN] = [0x5B; BINDING_LEN];
/// The port of every virtual client; each has an address of its own.
const CLIENT_PORT: u16 = 7000;

pub(super) struct World {
    session: Session,
    host: ResourceHost,
    storage_answers: UnboundedReceiver<crate::storage::Completion>,
    secret_answers: UnboundedReceiver<crate::secrets::Done>,
    clients: Vec<Client>,
    /// The step time the world started at: the slices and ticks are counted from it.
    started: Instant,
}

impl World {
    /// A world without resources whose storage keeps its files in `data`.
    pub(super) fn new(data: &Path) -> Result<World, String> {
        let (storage, storage_answers) = crate::storage::Storage::new(data.to_path_buf());
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).map_err(|e| format!("no OS randomness for the secrets key: {e}"))?;
        let (secrets, secret_answers) = crate::secrets::Secrets::new(key);
        let started = Instant::now();
        let mut session = Session::new(started);
        session.set_wall_clock(started, crate::server_loop::wall_unix_now());
        let mut host = ResourceHost::new();
        host.set_storage(storage);
        host.set_secrets(secrets);
        Ok(World {
            session,
            host,
            storage_answers,
            secret_answers,
            clients: Vec::new(),
            started,
        })
    }

    /// Starts the resource `name` installed under `root`, after the resources it depends on, as the server starts its
    /// startup list.
    pub(super) fn start(&mut self, root: &Path, name: &str) -> Result<(), String> {
        let mut names = vec![name.to_string()];
        let order = loop {
            let batch: Vec<&str> = names.iter().map(String::as_str).collect();
            match self.host.plan_startup(root, &batch) {
                Ok(order) => break order,
                Err(ResourceError::MissingDependency { dependency, .. }) if !names.contains(&dependency) => {
                    names.push(dependency);
                }
                Err(e) => return Err(format!("resource '{name}' cannot start: {e}")),
            }
        };
        for dir in order {
            let started = self.step(|session, host| {
                let mut api = session.api();
                host.with_api(&mut api, |host| host.start_resource_from_dir(&dir))
            })?;
            if let Err(e) = started {
                let failed = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                return Err(format!("resource '{failed}' failed to start: {e}"));
            }
        }
        Ok(())
    }

    /// Stops every resource, as the server's shutdown does.
    pub(super) fn shut_down(&mut self) -> Result<(), String> {
        self.step(|session, host| ((), event_dispatch::shutdown(session, host)))
    }

    /// Runs `f` as one step of the server loop: what it sent reaches the clients, then the step waits for the answers
    /// of the storage and password jobs it started.
    fn step<R>(&mut self, f: impl FnOnce(&mut Session, &mut ResourceHost) -> (R, Vec<Send>)) -> Result<R, String> {
        let (result, mut sends) = f(&mut self.session, &mut self.host);
        sends.extend(self.refuse_player_console());
        self.deliver(&sends);
        self.settle()?;
        Ok(result)
    }

    // The server console runs in the server loop, which the world has not: a player's `/rcon` gets an answer that says so.
    fn refuse_player_console(&mut self) -> Vec<Send> {
        let lines = self.session.take_player_console();
        let mut api = self.session.api();
        lines
            .iter()
            .filter_map(|line| match line.issuer {
                Issuer::Player { id, .. } => api
                    .send_message(id, "rcon: the developer kit runs no server console")
                    .ok(),
                Issuer::Console | Issuer::Operator { .. } => None,
            })
            .collect()
    }

    // Hands `sends` to the clients. Every hand-off ends the open reliable bundles first, as the server loop's does.
    fn deliver(&mut self, sends: &[Send]) {
        self.session.seal_reliable();
        for client in &mut self.clients {
            client.begin_delivery();
        }
        let now = self.session.now();
        for send in sends {
            for to in &send.to {
                if let Some(client) = self.clients.iter_mut().find(|c| c.addr == *to && c.closed.is_none()) {
                    client.receive(&send.packet, now);
                }
            }
        }
        for (to, _code) in self.session.take_closing() {
            if let Some(client) = self.clients.iter_mut().find(|c| c.addr == to) {
                client.close("the server closed the connection".to_string());
            }
        }
    }

    // Delivers the answers of the storage and password workers until no request of a resource waits.
    fn settle(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + ANSWER_WAIT;
        loop {
            let stored: Vec<_> = std::iter::from_fn(|| self.storage_answers.try_recv().ok()).collect();
            let hashed: Vec<_> = std::iter::from_fn(|| self.secret_answers.try_recv().ok()).collect();
            let answered = !stored.is_empty() || !hashed.is_empty();
            if !stored.is_empty() {
                let sends = event_dispatch::after_storage(&mut self.session, &mut self.host, stored);
                self.deliver(&sends);
            }
            if !hashed.is_empty() {
                let sends = event_dispatch::after_secrets(&mut self.session, &mut self.host, hashed);
                self.deliver(&sends);
            }
            if self.host.storage_pending() == 0 && self.host.secrets_pending() == 0 {
                return Ok(());
            }
            if !answered {
                if Instant::now() > deadline {
                    return Err(format!(
                        "storage or password jobs did not answer within {} s",
                        ANSWER_WAIT.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// A client named `name` connects as a guest and asks for its spawn. Fails with the server's reason when the
    /// connection is refused.
    pub(super) fn join(&mut self, name: &str) -> Result<usize, String> {
        let n = self.clients.len() as u32;
        let ip = Ipv4Addr::new(127, 1, (n >> 8) as u8, n as u8);
        let client = Client::new(SocketAddr::from((ip, CLIENT_PORT)), name);
        let hello = client
            .hello()
            .and_then(|packet| Hello::new(&packet, BINDING))
            .ok_or_else(|| format!("the name '{name}' is too long"))?;
        // A connection the server did not admit keeps no slot, so the client is kept only once admitted.
        let addr = client.addr;
        let (sends, admitted) = event_dispatch::admit(&mut self.session, &mut self.host, &hello, addr);
        self.clients.push(client);
        let index = self.clients.len() - 1;
        self.deliver(&sends);
        if admitted {
            self.step(|session, host| {
                let mut sends = session.client_hello(&hello, addr);
                sends.extend(event_dispatch::after_packet(session, host));
                ((), sends)
            })?;
        } else {
            self.settle()?;
        }
        let client = &mut self.clients[index];
        if client.id.is_none() {
            client.close("the server did not admit the connection".to_string());
        }
        if let Some(reason) = &client.closed {
            return Err(reason.clone());
        }
        // The game asks for its spawn as soon as it is in.
        self.send(index, Inbound::RequestSpawn)?;
        if self.clients[index].spawned {
            let sync = self.clients[index].sync();
            self.send(index, sync)?;
        }
        Ok(index)
    }

    /// Client `index` sends `packet`: it goes through the decoder and the session as the datagram would, and the
    /// resources hear its events before the next packet.
    pub(super) fn send(&mut self, index: usize, packet: Inbound) -> Result<(), String> {
        let client = &self.clients[index];
        if !client.is_open() {
            return Err(format!("{} is not connected", client.name));
        }
        let addr = client.addr;
        let packet = Inbound::decode(&packet.encode()).ok_or("the packet does not decode")?;
        self.step(|session, host| {
            let mut sends = event_dispatch::before_packet(session, host);
            sends.extend(session.handle(packet, addr));
            sends.extend(event_dispatch::after_packet(session, host));
            ((), sends)
        })
    }

    /// Client `index` closes its connection, as a game that quits.
    pub(super) fn leave(&mut self, index: usize) -> Result<(), String> {
        let client = &mut self.clients[index];
        if !client.is_open() {
            return Ok(());
        }
        client.close("left".to_string());
        let addr = client.addr;
        self.step(|session, host| {
            let mut sends = session.closed(addr);
            sends.extend(event_dispatch::after_packet(session, host));
            ((), sends)
        })
    }

    /// Moves the clock on by `by`. The resource timers fire at their times; every slice the clients send what their
    /// games send on their own and the server runs its reliable tick, every second its tick.
    pub(super) fn advance(&mut self, by: Duration) -> Result<(), String> {
        let end = self.session.now() + by;
        loop {
            let now = self.session.now();
            if self.host.next_timer_deadline().is_some_and(|due| due <= now) {
                self.step(|session, host| ((), event_dispatch::after_timers(session, host)))?;
                continue;
            }
            if now >= end {
                return Ok(());
            }
            let (slice, boundary) = self.next_slice(now);
            let mut next = boundary.min(end);
            if let Some(due) = self.host.next_timer_deadline() {
                next = next.min(due);
            }
            self.session.set_now(next);
            if next == boundary {
                self.slice(slice)?;
            }
        }
    }

    /// Moves the clock on to the end of the slice under way.
    pub(super) fn finish_slice(&mut self) -> Result<(), String> {
        let now = self.session.now();
        let (_, boundary) = self.next_slice(now);
        self.advance(boundary - now)
    }

    // The number and the end of the slice after `now`.
    fn next_slice(&self, now: Instant) -> (u128, Instant) {
        let elapsed = now.saturating_duration_since(self.started).as_nanos();
        let slice = elapsed / SLICE.as_nanos() + 1;
        let at = self.started + Duration::from_nanos(u64::try_from(slice * SLICE.as_nanos()).unwrap_or(u64::MAX));
        (slice, at)
    }

    fn slice(&mut self, slice: u128) -> Result<(), String> {
        for index in 0..self.clients.len() {
            for packet in self.clients[index].periodic() {
                self.send(index, packet)?;
            }
        }
        self.step(|session, host| {
            let mut sends = session.reliable_tick();
            sends.extend(event_dispatch::offer_deadlines(session, host));
            sends.extend(event_dispatch::death_deadlines(session, host));
            ((), sends)
        })?;
        if slice.is_multiple_of(SLICES_PER_TICK) {
            self.step(|session, host| {
                let mut sends = session.tick();
                sends.extend(session.keepalive());
                sends.extend(event_dispatch::lifecycle(session, host));
                ((), sends)
            })?;
        }
        Ok(())
    }

    /// Calls the export `func` of the running `resource` from the test's Lua state; what the call does reaches the
    /// clients as a step's.
    pub(super) fn call(
        &mut self,
        caller: &Lua,
        resource: &str,
        func: &str,
        args: MultiValue,
    ) -> mlua::Result<MultiValue> {
        self.step(|session, host| {
            let (result, mut sends) = {
                let mut api = session.api();
                host.with_api(&mut api, |host| host.call_export(caller, resource, func, args))
            };
            sends.extend(event_dispatch::after_packet(session, host));
            (result, sends)
        })
        .map_err(mlua::Error::runtime)?
    }

    pub(super) fn client_count(&self) -> usize {
        self.clients.len()
    }

    /// The world's clock.
    pub(super) fn now(&self) -> Instant {
        self.session.now()
    }

    /// Makes the calendar read `unix` seconds now, as a change of the OS clock would; it runs on from there.
    pub(super) fn set_unix_time(&mut self, unix: u64) {
        let now = self.session.now();
        self.session.set_wall_clock(now, unix);
    }

    pub(super) fn client(&self, index: usize) -> &Client {
        &self.clients[index]
    }

    pub(super) fn client_mut(&mut self, index: usize) -> &mut Client {
        &mut self.clients[index]
    }

    /// The server's view of the player of client `index`; None once it is gone.
    pub(super) fn player(&mut self, index: usize) -> Option<PlayerView> {
        let client = &self.clients[index];
        if !client.is_open() {
            return None;
        }
        let id: PlayerId = client.id?;
        self.session.api().player(id)
    }
}

impl Drop for World {
    // The resources go before the storage they write to, which waits for their last writes.
    fn drop(&mut self) {
        let _ = self.shut_down();
    }
}
