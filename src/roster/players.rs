//! Player verbs of the gamemode: presentation, appearance, teams and placement.

use super::*;
use crate::clock::ClockPolicy;
use crate::entrances::Passage;
use crate::spawn::SpawnPolicy;

/// Why `spawn_player` could not arm a connect spawn. `AlreadySpawned` enforces the one-shot contract: the
/// connect spawn-action is valid only while the player is in PreSpawn (not yet granted its connect `SpawnPlayer`); a
/// call on an already-spawned player is a gamemode/Lua misuse (respawn owns re-spawning), surfaced as a typed error.
pub(crate) enum ArmSpawnError {
    NotFound,
    AlreadySpawned,
}

/// Why `set_respawn` failed. `NotDead`: a respawn decision is a reaction to a death, so a call on a live or respawning
/// player is a misuse surfaced as an error, not stored.
pub(crate) enum RespawnSetError {
    NotFound,
    NotDead,
}

/// Why a reliable-lane action could not be delivered. Roster-level, facade-independent: the
/// facade maps these to its public `ApiError`. Keeps roster from depending on the sdk layer above it.
pub(crate) enum ReliableSendError {
    PlayerNotFound,
    QueueFull,
}

/// A death the server committed itself: its victim missed the deadline, the `SetHealth(0)` that tells it so, and the
/// pose its observers play.
pub(crate) struct ServerDeath {
    pub(crate) addr: SocketAddr,
    pub(crate) player_id: u32,
    pub(crate) player_token: u32,
    pub(crate) pose: (u8, u16, u16),
    pub(crate) set_health: Option<Send>,
}

// Counts a frame of `c` that waited out its report, then commits its counted death if the deadline has passed.
fn commit_due_death(addr: SocketAddr, c: &mut Client, now: Instant) -> Option<ServerDeath> {
    c.note_game_speed(now);
    let wait = c.death_wait();
    c.player.settle_vitals(wait, now);
    let doom = c.player.doom.filter(|d| now >= d.deadline)?;
    let set_health = send_set_vital(c, Vital::Health, 0.0, true, now);
    let Some(Outbound::SetHealth { event_id, .. }) = set_health else {
        // The lane overflowed: the link is torn down, and the departure commits the death.
        warn!(from = %addr, "reliable lane overflowed - SetHealth(0) of a server-committed death not queued");
        return None;
    };
    if !c.player.commit_death(now) {
        return None;
    }
    c.player.death_fence = Some(event_id);
    Some(ServerDeath {
        addr,
        player_id: c.player.id,
        player_token: c.conn.token,
        pose: doom.pose,
        set_health: set_health.map(|packet| Send::one(addr, packet)),
    })
}

/// Internal grant delivery primitive (ADR 0013/0014/0019), not a public type: `give_weapon` / `add_health` / `add_armor`
/// build it for `grant_to`. Vitals are ADDED and clamped to `max` client-side (no server live HP). Validated by the
/// facade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Grant {
    /// Adds a weapon (`weapon_type` game id) with `ammo` to the player's inventory; `set_as_current`
    /// additionally equips it (the parachute is never auto-equipped).
    Weapon {
        weapon_type: u32,
        ammo: u32,
        set_as_current: bool,
    },
    /// Adds `amount` health, clamped on the client to `max`.
    Health { amount: f32, max: f32 },
    /// Adds `amount` armor, clamped on the client to `max`.
    Armor { amount: f32, max: f32 },
}

/// Inventory mutation kind for `weapon_action`. Not a `Grant`: these remove/retune/switch, with their own packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeaponAction {
    Take {
        weapon_type: u32,
    },
    /// `clip` = the optional ammo-in-clip; `None` -> the wire sentinel (the client keeps
    /// its own clip<=total clamp).
    SetAmmo {
        weapon_type: u32,
        ammo: u32,
        clip: Option<u16>,
    },
    Clear,
    SetArmed {
        weapon_type: u32,
    },
}

impl Roster {
    /// The join of a new player: its connect events, then everything its client needs before the gamemode spawns it. Once per
    /// connection, on its first Hello as a guest or when the auth resource accepts it.
    pub(crate) fn join(
        &mut self,
        spawn: &SpawnPolicy,
        clock: &ClockPolicy,
        id: u32,
        from: SocketAddr,
        name: [u8; NAME_LEN],
        skin: u32,
    ) -> Vec<Send> {
        let mut sends = Vec::new();
        // The observe-only lifecycle event, then the act-on-it hook (ADR 0023) the gamemode starts its pre-spawn flow from.
        self.push_event(GameEvent::Lifecycle(ServerEvent::PlayerConnected {
            id: PlayerId(id),
            name,
            skin,
        }));
        self.push_event(GameEvent::Connect(PlayerId(id)));
        // No spawn here: Hello is the join edge, not the in-world spawn (see `spawns`). The newcomer learns its own
        // skills here; the players in its scope get them with its stream-in below, and it gets theirs.
        sends.extend(self.broadcast_skills(id));
        // The weapon properties the gamemode set, before the newcomer can fire.
        sends.extend(self.send_weapon_properties(id));
        sends.extend(self.send_connect_damage_multipliers(id));
        sends.extend(self.send_connect_glitches(id));
        sends.extend(self.send_ui_theme(id));
        // Before any view the gamemode opens on connect: a view needs its run's manifest first.
        sends.extend(self.send_client_resources(id));
        // After the models they name, before any object of them is shown.
        sends.extend(self.send_model_draw_distances(id));
        sends.extend(self.send_model_hours(id));
        sends.extend(self.send_model_physics(id));
        sends.extend(self.send_surface_properties(id));
        sends.extend(self.send_hud_snapshot(id));
        sends.extend(self.send_input_actions(id));
        // Stream what is visible from the spawn the newcomer materializes at (seeded as its position), so a pickup
        // at spawn is present immediately, and the players of its scope both ways.
        let stream_sends = self.stream_on_join(from, spawn.select().pos);
        sends.extend(stream_sends);
        // If the global clock is running, switch the newcomer to running mode (ServerHello already carried the current time).
        if clock.is_advancing() {
            let (h, m) = clock.current(self.now(), self.unix_now());
            sends.extend(self.run_clock(id, h, m, clock.minute_ms()));
        }
        sends
    }

    /// `PlayerSpawned` to every connection the player is shown to, symmetric to `broadcast_wasted`: recreates the puppet
    /// at the same spawn the player revives at (ADR 0017). Once per real grant, not per idempotent re-send.
    pub(crate) fn broadcast_spawned(
        &mut self,
        subject_id: u32,
        subject_token: u32,
        except: SocketAddr,
        spawn: [f32; 3],
        heading: f32,
    ) -> Vec<Send> {
        let now = self.now;
        let sync_seq = self
            .clients
            .by_id(subject_id)
            .and_then(|c| c.player.last_sync_seq)
            .unwrap_or(0);
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if addr == except || !c.player.streamed_players.contains(subject_id) {
                continue;
            }
            // Critical: a lost PlayerSpawned would leave a corpse shown after the respawn.
            if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::PlayerSpawned {
                id: subject_id,
                player_token: subject_token,
                event_id,
                spawn,
                heading,
                sync_seq,
            }) {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// A player's skill snapshot to the subject (it learns its own skills) and every connection it is shown to.
    pub(crate) fn broadcast_skills(&mut self, subject_id: u32) -> Vec<Send> {
        let Some((player_token, skills)) = self.clients.by_id(subject_id).map(|c| (c.conn.token, c.player.skills))
        else {
            return vec![];
        };
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if !shows(c, subject_id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::PlayerSkills {
                id: subject_id,
                player_token,
                event_id,
                skills,
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - PlayerSkills dropped for this recipient"),
            }
        }
        out
    }

    /// Animation broadcast to the subject and every connection it is shown to, and STORED as its current animation (speed 1,
    /// progress 0, started now). A full queue skips that recipient; the stored state still allows a later replay. Validated by
    /// the facade.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn broadcast_apply_animation(
        &mut self,
        subject_id: u32,
        lib: [u8; ANIM_NAME_LEN],
        name: [u8; ANIM_NAME_LEN],
        delta: f32,
        flags: u8,
        time: u32,
    ) -> Vec<Send> {
        let now = self.now;
        let Some(subject) = self.clients.by_id_mut(subject_id) else {
            return vec![];
        };
        let player_token = subject.conn.token;
        let started_at = subject.player.clock.least(now);
        subject.player.anim = Some(AnimState {
            lib,
            name,
            delta,
            flags,
            time_ms: time,
            speed: 1.0,
            progress: 0.0,
            started_at,
        });
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if !shows(c, subject_id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::ApplyAnimation {
                id: subject_id,
                player_token,
                event_id,
                lib,
                name,
                delta,
                flags,
                time,
                speed: 1.0,
                elapsed_ms: 0,
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - ApplyAnimation dropped for this recipient"),
            }
        }
        out
    }

    /// Broadcasts a named-animation clear on player `subject_id` — the clearing sibling of
    /// `broadcast_apply_animation`, same addressing and drop policy — and drops the stored state.
    pub(crate) fn broadcast_clear_animations(&mut self, subject_id: u32) -> Vec<Send> {
        let Some(subject) = self.clients.by_id_mut(subject_id) else {
            return vec![];
        };
        let player_token = subject.conn.token;
        subject.player.anim = None;
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if !shows(c, subject_id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::ClearAnimations {
                id: subject_id,
                player_token,
                event_id,
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - ClearAnimations dropped for this recipient"),
            }
        }
        out
    }

    /// Broadcasts a progress seek of player `subject_id`'s CURRENT animation (same addressing as
    /// `broadcast_apply_animation`) and mirrors it into the stored state's `progress` (facade read surface).
    /// The facade gates on "something is playing" before calling this.
    pub(crate) fn broadcast_set_animation_progress(&mut self, subject_id: u32, progress: f32) -> Vec<Send> {
        let Some(subject) = self.clients.by_id_mut(subject_id) else {
            return vec![];
        };
        let player_token = subject.conn.token;
        let Some(anim) = subject.player.anim.as_mut() else {
            return vec![];
        };
        anim.progress = progress;
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if !shows(c, subject_id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::SetAnimationProgress {
                id: subject_id,
                player_token,
                event_id,
                progress,
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - SetAnimationProgress dropped for this recipient"),
            }
        }
        out
    }

    /// Broadcasts a speed change of player `subject_id`'s CURRENT animation and stores it (the
    /// stored `speed` also rides the stream-in snapshot). Sibling of `broadcast_set_animation_progress`.
    pub(crate) fn broadcast_set_animation_speed(&mut self, subject_id: u32, speed: f32) -> Vec<Send> {
        let Some(subject) = self.clients.by_id_mut(subject_id) else {
            return vec![];
        };
        let player_token = subject.conn.token;
        let Some(anim) = subject.player.anim.as_mut() else {
            return vec![];
        };
        anim.speed = speed;
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if !shows(c, subject_id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::SetAnimationSpeed {
                id: subject_id,
                player_token,
                event_id,
                speed,
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - SetAnimationSpeed dropped for this recipient"),
            }
        }
        out
    }

    /// `SetWanted` onto the player's own stream, storing the level once queued; the range is validated by the facade.
    pub(crate) fn set_wanted(&mut self, id: u32, level: u8) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        match c
            .reliable
            .enqueue(now, |event_id| Outbound::SetWanted { event_id, level })
        {
            Some(pkt) => {
                c.player.wanted = level;
                Ok(Send::one(addr, pkt))
            }
            None => Err(ReliableSendError::QueueFull),
        }
    }

    /// Stores money and sends `SetMoney`. Unlike wanted the value is kept, committed only after the packet is queued
    /// (store-after-enqueue).
    pub(crate) fn set_money(&mut self, id: u32, amount: i32) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetMoney { event_id, amount })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.money = amount; // commit only once queued (mirror set_skin: a full queue leaves the old balance)
        Ok(Send::one(addr, pkt))
    }

    /// Relative money change — the server-side wrapper over `set_money`. Reads the player's current stored
    /// balance, applies `delta` and clamps the result into `MIN_MONEY..=MAX_MONEY` (saturating, so a huge delta can't
    /// wrap), then delivers it like `set_money`. Returns the (addr, packet), or a `ReliableSendError`.
    pub(crate) fn give_money(&mut self, id: u32, delta: i32) -> Result<Send, ReliableSendError> {
        let current = self
            .clients
            .by_id(id)
            .map(|c| c.player.money)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let next = current.saturating_add(delta).clamp(MIN_MONEY, MAX_MONEY);
        self.set_money(id, next)
    }

    /// The player's own time of day: `SetTime` onto its own stream, kept until `reset_time`. Changes and resyncs of the
    /// world clock skip the player until then.
    pub(crate) fn set_time(&mut self, id: u32, hours: u8, minutes: u8) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetTime {
                event_id,
                hours,
                minutes,
            })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.own_time = Some((hours, minutes));
        Ok(Send::one(addr, pkt))
    }

    /// Returns the player to the world clock: `RunClock` while it advances, else `SetTime`. No packet without an own
    /// time.
    pub(crate) fn reset_time(&mut self, id: u32, clock: &ClockPolicy) -> Result<Option<Send>, ReliableSendError> {
        let (now, unix_now) = (self.now, self.unix_now());
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.own_time.is_none() {
            return Ok(None);
        }
        let (hours, minutes) = clock.current(now, unix_now);
        let minute_ms = clock.minute_ms();
        let pkt = if clock.is_advancing() {
            c.reliable.enqueue(now, |event_id| Outbound::RunClock {
                event_id,
                hours,
                minutes,
                minute_ms,
            })
        } else {
            c.reliable.enqueue(now, |event_id| Outbound::SetTime {
                event_id,
                hours,
                minutes,
            })
        }
        .ok_or(ReliableSendError::QueueFull)?;
        c.player.own_time = None;
        Ok(Some(Send::one(addr, pkt)))
    }

    /// The time of day the player sees: its own, else the world clock's. None for no such player.
    pub(crate) fn player_time(&self, id: u32, clock: &ClockPolicy) -> Option<(u8, u8)> {
        let c = self.clients.by_id(id)?;
        Some(
            c.player
                .own_time
                .unwrap_or_else(|| clock.current(self.now, self.unix_now())),
        )
    }

    /// The player's own weather: `SetWeather` onto its own stream, kept until `reset_weather`. The weather id is
    /// validated one layer up.
    pub(crate) fn set_weather(&mut self, id: u32, weather: u8) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetWeather { event_id, weather })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.own_weather = Some(weather);
        Ok(Send::one(addr, pkt))
    }

    /// Returns the player to the world weather. No packet without an own weather.
    pub(crate) fn reset_weather(&mut self, id: u32) -> Result<Option<Send>, ReliableSendError> {
        let (now, weather) = (self.now, self.world_weather);
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.own_weather.is_none() {
            return Ok(None);
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetWeather { event_id, weather })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.own_weather = None;
        Ok(Some(Send::one(addr, pkt)))
    }

    /// The weather the player sees: its own, else the world's. None for no such player.
    pub(crate) fn player_weather(&self, id: u32) -> Option<u8> {
        let c = self.clients.by_id(id)?;
        Some(c.player.own_weather.unwrap_or(self.world_weather))
    }

    /// The weather of every player without its own; a joining player gets it in `ServerHello`.
    pub(crate) fn world_weather(&self) -> u8 {
        self.world_weather
    }

    /// Sets the world weather (validated by the caller) and sends it to every player without its own; nothing goes out
    /// when it is already so. Critical: the weather has no resync to heal a loss.
    pub(crate) fn set_world_weather(&mut self, weather: u8) -> Vec<Send> {
        if weather == self.world_weather {
            return Vec::new();
        }
        self.world_weather = weather;
        let now = self.now;
        self.clients
            .iter_mut()
            .filter(|(_, c)| c.player.own_weather.is_none())
            .filter_map(|(&addr, c)| {
                // `None` = the recipient's critical queue overflowed (hard cap): a dead link the session prunes; skip.
                let pkt = c
                    .reliable
                    .enqueue_critical(now, |event_id| Outbound::SetWeather { event_id, weather })?;
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// The world's time and weather now, to a player just admitted from PreAuth: its `ServerHello` carried them as they
    /// were at its Hello. A running clock follows in `join`. Critical: nothing resyncs a frozen clock or the weather.
    pub(crate) fn send_world_baseline(&mut self, id: u32, clock: &ClockPolicy) -> Vec<Send> {
        let (now, weather) = (self.now, self.world_weather);
        let (hours, minutes) = clock.current(now, self.unix_now());
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !clock.is_advancing() {
            let time = c.reliable.enqueue_critical(now, |event_id| Outbound::SetTime {
                event_id,
                hours,
                minutes,
            });
            out.extend(time.map(|pkt| Send::one(addr, pkt)));
        }
        let weather = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::SetWeather { event_id, weather });
        out.extend(weather.map(|pkt| Send::one(addr, pkt)));
        out
    }

    /// `RunClock` for one player (connect into a running clock). Critical: a lost establish leaves the newcomer frozen
    /// until the next resync.
    pub(crate) fn run_clock(&mut self, id: u32, hours: u8, minutes: u8, minute_ms: u32) -> Option<Send> {
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        // `None` = the recipient's critical queue overflowed (hard cap) — a dead link the session prunes; no send.
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::RunClock {
            event_id,
            hours,
            minutes,
            minute_ms,
        })?;
        Some(Send::one(addr, pkt))
    }

    /// `RunClock` to every player on the world clock: a mode switch is critical; the periodic resync is droppable
    /// (self-heals next time).
    pub(crate) fn run_clock_all(&mut self, hours: u8, minutes: u8, minute_ms: u32, critical: bool) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut().filter(|(_, c)| c.player.own_time.is_none()) {
            let build = |event_id| Outbound::RunClock {
                event_id,
                hours,
                minutes,
                minute_ms,
            };
            // Both lanes yield Option (droppable-full or critical-overflow): a None recipient is skipped (an
            // overflowed critical stream is a dead link the session prunes).
            let pkt = if critical {
                c.reliable.enqueue_critical(now, build)
            } else {
                c.reliable.enqueue(now, build)
            };
            if let Some(pkt) = pkt {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// World freeze (`SetTime` to every player on the world clock). Critical: frozen time has no periodic resync to heal
    /// a loss.
    pub(crate) fn set_time_all(&mut self, hours: u8, minutes: u8) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut().filter(|(_, c)| c.player.own_time.is_none()) {
            // `None` = the recipient's critical queue overflowed (hard cap): a dead link the session prunes; skip.
            if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::SetTime {
                event_id,
                hours,
                minutes,
            }) {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// Records a player's per-death respawn decision (delay + spawn) — pure server-side policy state, no
    /// packet. `PlayerNotFound` if the id is gone. The facade (`ServerApi::set_respawn`) validates the spawn first.
    pub(crate) fn set_respawn(&mut self, id: u32, delay: Duration, spawn: SpawnPoint) -> Result<(), RespawnSetError> {
        let c = self.clients.by_id_mut(id).ok_or(RespawnSetError::NotFound)?;
        // A respawn decision is a reaction to a death: only valid while the player is dead (post-commit, pre-revive).
        // A live or already-respawning player (is_alive() true in both) is a misuse — reject it.
        if c.player.is_alive() {
            return Err(RespawnSetError::NotDead);
        }
        c.player.set_respawn(delay, spawn);
        Ok(())
    }

    /// Arms a player's connect spawn by id (no packet; the grant rides the client's RequestSpawn pull). `NotFound` /
    /// `AlreadySpawned`. Values validated by the facade.
    pub(crate) fn arm_connect_spawn(
        &mut self,
        id: u32,
        spawn: SpawnPoint,
        skin: u32,
        variant: u16,
    ) -> Result<(), ArmSpawnError> {
        let c = self.clients.by_id_mut(id).ok_or(ArmSpawnError::NotFound)?;
        if c.player.arm_connect_spawn(spawn, skin, variant) {
            Ok(())
        } else {
            Err(ArmSpawnError::AlreadySpawned)
        }
    }

    /// Absolute `SetHealth`/`SetArmor` onto the player's own stream (`vital` picks which); range validated by the facade.
    pub(crate) fn set_vital(&mut self, id: u32, vital: Vital, value: f32) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        send_set_vital(c, vital, value, false, now)
            .map(|pkt| Send::one(addr, pkt))
            .ok_or(ReliableSendError::QueueFull)
    }

    /// Whether health and armor commands may go to player `id` (`PlayerState::takes_vital_commands`); None if absent.
    pub(crate) fn takes_vital_commands(&self, id: u32) -> Option<bool> {
        self.clients.by_id(id).map(|c| c.player.takes_vital_commands())
    }

    /// `PlayerState::takes_teleport` of player `id`; None if no such player.
    pub(crate) fn takes_teleport(&self, id: u32) -> Option<bool> {
        self.clients.by_id(id).map(|c| c.player.takes_teleport())
    }

    /// Whether a vital revision a client at `addr` echoes is one the server sent: no honest client echoes a later one.
    pub(crate) fn vital_echo_valid(&self, addr: SocketAddr, echo: u16) -> bool {
        self.clients
            .get(&addr)
            .is_some_and(|c| c.player.vitals.echo_valid(echo))
    }

    /// Takes a victim's damage report into its health count, `floor` the least a credited one takes.
    pub(crate) fn count_report(
        &mut self,
        victim: SocketAddr,
        report: ReportVitals,
        credited: bool,
        floor: f32,
        now: Instant,
    ) {
        if let Some(c) = self.clients.get_mut(&victim) {
            let wait = c.death_wait();
            c.player.count_report(report, credited, floor, wait, now);
        }
    }

    /// Counts the frames that waited out their reports, then commits the deaths the server counted whose victims sent no
    /// `DeathReport` in time: each gets `SetHealth(0)` and is dead for the server from here. Looks only at the players on
    /// the death watch whose moment has come.
    pub(crate) fn commit_due_deaths(&mut self, now: Instant) -> Vec<ServerDeath> {
        let mut out = Vec::new();
        let mut due = Vec::new();
        while let Some(id) = self.deaths.pop_due(now) {
            due.push(id);
        }
        due.sort_unstable();
        due.dedup();
        for &id in &due {
            if let Some((&addr, c)) = self.clients.entry_by_id_mut(id) {
                out.extend(commit_due_death(addr, c, now));
            }
        }
        // After the pass: a death still due (its lane overflowed) is looked at again on the next tick, not in this loop.
        for id in due {
            if let Some(c) = self.clients.by_id_mut(id) {
                c.player.death_watched = None;
                c.player.watch_death();
            }
        }
        out
    }

    /// Inventory mutation packet onto the player's own stream (`action` picks it); ranges validated by the facade.
    pub(crate) fn weapon_action(&mut self, id: u32, action: WeaponAction) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        // Same store-after-enqueue contract as the weapon grant — the packet carries the next
        // inventory rev; the store (and its rev) commits only once the packet is actually queued.
        let rev = c.player.next_weapon_rev();
        let enqueued = match action {
            WeaponAction::Take { weapon_type } => {
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::TakeWeapon {
                    event_id,
                    weapon_type,
                    rev,
                });
                if pkt.is_some() {
                    c.player.apply_take_weapon(weapon_type, rev);
                }
                pkt
            }
            WeaponAction::SetAmmo {
                weapon_type,
                ammo,
                clip,
            } => {
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::SetWeaponAmmo {
                    event_id,
                    weapon_type,
                    ammo,
                    clip: clip.unwrap_or(AMMO_CLIP_UNSET),
                    rev,
                });
                if pkt.is_some() {
                    c.player.apply_set_ammo(weapon_type, ammo, clip, rev);
                }
                pkt
            }
            WeaponAction::Clear => {
                let pkt = c
                    .reliable
                    .enqueue(now, |event_id| Outbound::ClearWeapons { event_id, rev });
                if pkt.is_some() {
                    c.player.apply_clear_weapons(rev);
                }
                pkt
            }
            WeaponAction::SetArmed { weapon_type } => {
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::SetArmedWeapon {
                    event_id,
                    weapon_type,
                    rev,
                });
                if pkt.is_some() {
                    c.player.apply_set_armed(weapon_type, rev);
                }
                pkt
            }
        };
        enqueued
            .map(|pkt| Send::one(addr, pkt))
            .ok_or(ReliableSendError::QueueFull)
    }

    /// Sets one weapon-skill slot of a player's server-owned skills. The caller
    /// (facade) validates the index/value and re-broadcasts the `PlayerSkills` snapshot — the wire model is
    /// unchanged (the snapshot already carries all 11 values). Returns false if no such player is connected.
    pub(crate) fn set_weapon_skill(&mut self, id: u32, skill: usize, value: u16) -> bool {
        let Some(c) = self.clients.by_id_mut(id) else {
            return false;
        };
        // A burst of changes keeps the skills from before it: the client may still fire at those.
        let now = self.now;
        let before = match c.player.previous_skills {
            Some((skills, at)) if now.duration_since(at) < SKILL_CHANGE_GRACE => skills,
            _ => c.player.skills,
        };
        c.player.previous_skills = Some((before, now));
        c.player.skills[skill] = value;
        true
    }

    /// Sets the appearance and sends `SetSkin`; the stored state (carried to others by `PlayerTraits`) is committed only
    /// after the packet is queued. Model validated by the facade (catalog, variant != 0).
    pub(crate) fn set_skin(&mut self, id: u32, model: u32, variant: u16) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetSkin {
                event_id,
                model,
                variant,
            })
            .ok_or(ReliableSendError::QueueFull)?;
        // Commit the stored appearance only once the owner's SetSkin is queued: on QueueFull above we returned without
        // mutating, so remotes keep showing the old look in lockstep with the owner not changing.
        let changed = c.player.skin != model;
        c.player.skin = model;
        c.player.variant = variant;
        c.player.traits_dirty = true;
        if changed {
            self.drop_entity_surfaces(EntityKey::Player(id));
        }
        Ok(Send::one(addr, pkt))
    }

    /// `set_skin` on the critical lane edge: the base of a resource ped model whose run goes (ADR 0080). The number is
    /// freed right after, so the change must reach the client and the players it is shown to even over a full queue.
    /// Empty when the player is gone; a client whose queue is past its hard cap gets nothing (the session then ends the
    /// connection).
    pub(crate) fn set_skin_critical(&mut self, id: u32, model: u32, variant: u16) -> Vec<Send> {
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let changed = c.player.skin != model;
        c.player.skin = model;
        c.player.variant = variant;
        let mut out: Vec<Send> = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::SetSkin {
                event_id,
                model,
                variant,
            })
            .map(|pkt| Send::one(addr, pkt))
            .into_iter()
            .collect();
        if changed {
            self.drop_entity_surfaces(EntityKey::Player(id));
        }
        out.extend(self.send_traits_to_viewers_critical(id));
        out
    }

    /// `SetWalkingStyle` with store-after-enqueue (others get the stored value in `PlayerTraits`). Style validated by the
    /// facade.
    pub(crate) fn set_walking_style(&mut self, id: u32, style: u8) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetWalkingStyle { event_id, style })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.walk_style = style;
        c.player.traits_dirty = true;
        Ok(Send::one(addr, pkt))
    }

    /// `SetFightingStyle` with store-after-enqueue (others get the stored value in `PlayerTraits`). Style validated by
    /// the facade.
    pub(crate) fn set_fighting_style(&mut self, id: u32, style: u8) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetFightingStyle { event_id, style })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.fight_style = style;
        c.player.traits_dirty = true;
        Ok(Send::one(addr, pkt))
    }

    /// `SetFrozen` with store-after-enqueue, then the vehicle the player drives follows. No packet for no change.
    pub(crate) fn set_frozen(&mut self, id: u32, frozen: bool) -> Result<Vec<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.frozen_by_mode == frozen {
            return Ok(Vec::new());
        }
        let taken = frozen || c.player.camera != Camera::Own;
        let mut out = Vec::new();
        if taken != c.player.frozen {
            let pkt = c
                .reliable
                .enqueue(now, |event_id| Outbound::SetFrozen {
                    event_id,
                    frozen: taken,
                })
                .ok_or(ReliableSendError::QueueFull)?;
            c.player.frozen = taken;
            c.player.input.settle_keys();
            c.player.freeze_anchor = c.player.last_pos;
            if taken {
                c.player.release_control();
            }
            out.push(Send::one(addr, pkt));
        }
        c.player.frozen_by_mode = frozen;
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    /// `SetHeadless` with store-after-enqueue (others get the stored value in `PlayerTraits`).
    pub(crate) fn set_headless(&mut self, id: u32, headless: bool) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetHeadless { event_id, headless })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.headless = headless;
        c.player.traits_dirty = true;
        Ok(Send::one(addr, pkt))
    }

    /// `SetDamageProof` of `classes` with store-after-enqueue (others get them in `PlayerTraits`); nothing for no change.
    pub(crate) fn set_damage_proof(&mut self, id: u32, classes: u8) -> Result<Option<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.damage_proof.classes() == classes {
            return Ok(None);
        }
        let mut event = 0;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| {
                event = event_id;
                Outbound::SetDamageProof { event_id, classes }
            })
            .ok_or(ReliableSendError::QueueFull)?;
        // A shot noted before its client learns of the protection may still be refused there: it no longer counts as
        // unfelt.
        if classes & !c.player.damage_proof.classes() & DamageClass::Players.bit() != 0 {
            c.player.pending_hits.clear();
        }
        c.player.damage_proof.set(classes, event, now);
        c.player.traits_dirty = true;
        Ok(Some(Send::one(addr, pkt)))
    }

    /// The damage classes player `id` is protected from, None for no such player.
    pub(crate) fn damage_proof_of(&self, id: u32) -> Option<u8> {
        self.clients.by_id(id).map(|c| c.player.damage_proof.classes())
    }

    /// `SetDisabledControls` of `controls` with store-after-enqueue; nothing for no change.
    pub(crate) fn set_disabled_controls(&mut self, id: u32, controls: u16) -> Result<Option<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.disabled_controls == controls {
            return Ok(None);
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetDisabledControls { event_id, controls })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.disabled_controls = controls;
        // Not left for the next frame: until then `player:keys()` would still report a disabled control's key.
        if let Some((previous, current)) = c.player.drop_control_keys(controls) {
            self.push_event(GameEvent::KeyChange(crate::event::PlayerKeyChange {
                player: PlayerId(id),
                previous,
                current,
            }));
        }
        Ok(Some(Send::one(addr, pkt)))
    }

    /// The controls player `id` may not use, None for no such player.
    pub(crate) fn disabled_controls_of(&self, id: u32) -> Option<u16> {
        self.clients.by_id(id).map(|c| c.player.disabled_controls)
    }

    /// Whether the player at `addr` is protected from damage of `class` now: the server credits none of it.
    pub(crate) fn damage_proof_refuses(&self, addr: &SocketAddr, class: DamageClass) -> bool {
        self.clients
            .get(addr)
            .is_some_and(|c| c.player.damage_proof.refuses(class))
    }

    /// Hides the player from the others or shows it again. A seated player stays as it is: its vehicle would name an
    /// occupant nobody was shown. Nothing for no change.
    pub(crate) fn set_visible(&mut self, id: u32, visible: bool) -> Result<Vec<Send>, VisibilityError> {
        let seated = self.vehicle_seat_of(id).is_some();
        let c = self.clients.by_id_mut(id).ok_or(VisibilityError::PlayerNotFound)?;
        if c.player.hidden != visible {
            return Ok(Vec::new());
        }
        if seated && !visible {
            return Err(VisibilityError::Seated);
        }
        c.player.hidden = !visible;
        Ok(self.reconcile_streaming())
    }

    /// Stores the subject's nametag and tells the viewers it is shown to, each only if what it sees changed. The state
    /// always lands: a viewer whose queue is full gets it from the next reconcile.
    pub(super) fn update_nametag(
        &mut self,
        id: u32,
        change: impl FnOnce(&mut Nametag),
    ) -> Result<Vec<Send>, ReliableSendError> {
        let c = self.clients.by_id_mut(id).ok_or(ReliableSendError::PlayerNotFound)?;
        let before = c.player.nametag;
        change(&mut c.player.nametag);
        let after = c.player.nametag;
        let same_look = before.text == after.text && before.distance == after.distance && before.color == after.color;
        Ok(self.send_nametag(id, |me| !same_look || before.shown_to(me) != after.shown_to(me)))
    }

    // Sends the subject's nametag, with its name, to the viewers it is shown to that `changed_for` picks. One whose queue is
    // full gets it from the next reconcile.
    fn send_nametag(&mut self, id: u32, changed_for: impl Fn(u32) -> bool) -> Vec<Send> {
        let now = self.now;
        let Some(c) = self.clients.by_id(id) else {
            return Vec::new();
        };
        let (token, name, nametag) = (c.conn.token, c.player.name, c.player.nametag);
        let mut out = Vec::new();
        for (&addr, viewer) in self.clients.iter_mut() {
            let me = viewer.player.id;
            if !viewer.player.streamed_players.contains(id) || !changed_for(me) {
                continue;
            }
            match viewer
                .reliable
                .enqueue(now, |event_id| nametag.packet(id, token, name, me, event_id))
            {
                Some(pkt) => {
                    viewer.player.owed_nametags.remove(id);
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    viewer.player.owed_nametags.insert(id);
                    warn!(from = %addr, "reliable tx queue full - nametag delayed for this recipient");
                }
            }
        }
        out
    }

    pub(crate) fn set_nametag_visible(&mut self, id: u32, visible: bool) -> Result<Vec<Send>, ReliableSendError> {
        self.update_nametag(id, |n| n.visible = visible)
    }

    /// One viewer's own say over the subject's nametag; None leaves it to `set_nametag_visible`.
    pub(crate) fn set_nametag_visible_for(
        &mut self,
        id: u32,
        viewer: u32,
        visible: Option<bool>,
    ) -> Result<Vec<Send>, ReliableSendError> {
        self.update_nametag(id, |n| {
            n.forget_viewer(viewer);
            match visible {
                Some(true) => n.shown_to.insert(viewer),
                Some(false) => n.hidden_from.insert(viewer),
                None => {}
            }
        })
    }

    pub(crate) fn nametag_shown_to(&self, id: u32, viewer: u32) -> Option<bool> {
        let c = self.clients.by_id(id)?;
        Some(c.player.nametag.shown_to(viewer))
    }

    pub(crate) fn set_nametag_text(
        &mut self,
        id: u32,
        text: [u8; NAMETAG_TEXT_LEN],
    ) -> Result<Vec<Send>, ReliableSendError> {
        self.update_nametag(id, |n| n.text = text)
    }

    pub(crate) fn set_nametag_distance(&mut self, id: u32, distance: f32) -> Result<Vec<Send>, ReliableSendError> {
        self.update_nametag(id, |n| n.distance = distance)
    }

    /// The color the mode gives the player, None to leave it to its team; false if the player is gone. The caller then runs
    /// `sync_player_colors`.
    pub(crate) fn set_player_color(&mut self, id: u32, color: Option<u32>) -> bool {
        let Some(c) = self.clients.by_id_mut(id) else {
            return false;
        };
        c.player.color = color;
        true
    }

    /// Brings every player's drawn color to what the mode's color and its team say, and tells who sees it: the viewers it
    /// is shown to, those with its row, and the player itself. What does not fit a queue goes with the next reconcile.
    pub(crate) fn sync_player_colors(&mut self) -> Vec<Send> {
        let changed: Vec<(u32, u32, [u8; NAME_LEN])> = self
            .clients
            .values()
            .filter_map(|c| {
                let team = c.player.team.and_then(|id| self.teams.get(&id)).map(|t| t.color);
                let color = c.player.color.or(team).unwrap_or(PLAYER_COLOR_DEFAULT);
                (c.player.nametag.color != color).then_some((c.player.id, color, c.player.name))
            })
            .collect();
        let now = self.now;
        let mut out = Vec::new();
        for (id, color, name) in changed {
            out.extend(self.update_nametag(id, |n| n.color = color).unwrap_or_default());
            out.extend(self.send_player_rows(id, name, color, now));
        }
        out
    }

    // Tells the player and those with its row what the row now says. What does not fit a queue goes with the next
    // reconcile.
    pub(super) fn send_player_rows(&mut self, id: u32, name: [u8; NAME_LEN], color: u32, now: Instant) -> Vec<Send> {
        let mut out = Vec::new();
        for (&addr, viewer) in self.clients.iter_mut() {
            if viewer.player.id != id && !viewer.player.listed_players.contains(id) {
                continue;
            }
            let row = viewer.reliable.enqueue(now, |event_id| Outbound::PlayerListEntry {
                id,
                event_id,
                listed: true,
                name,
                color,
            });
            match row {
                Some(pkt) => {
                    viewer.player.owed_list_rows.remove(id);
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    viewer.player.owed_list_rows.insert(id);
                    warn!(from = %addr, "reliable tx queue full - player list row delayed for this recipient");
                }
            }
        }
        out
    }

    /// Stores the player's name, checked by the caller, and sends its list rows and its nametag to the viewers it is shown
    /// to.
    pub(crate) fn set_player_name(&mut self, id: u32, name: [u8; NAME_LEN]) -> Vec<Send> {
        let Some(c) = self.clients.by_id_mut(id) else {
            return Vec::new();
        };
        if c.player.name == name {
            return Vec::new();
        }
        c.player.name = name;
        let color = c.player.nametag.color;
        let mut out = self.send_player_rows(id, name, color, self.now);
        out.extend(self.send_nametag(id, |_| true));
        out
    }

    /// Stores the text over the player, None to take it down, and tells the viewers it is shown to. The state always lands:
    /// a viewer whose queue is full gets it from the next reconcile.
    pub(crate) fn set_chat_bubble(
        &mut self,
        id: u32,
        bubble: Option<ChatBubble>,
    ) -> Result<Vec<Send>, ReliableSendError> {
        let now = self.now;
        let c = self.clients.by_id_mut(id).ok_or(ReliableSendError::PlayerNotFound)?;
        let token = c.conn.token;
        let had = c.player.chat_bubble.is_some_and(|b| b.expires_at > now);
        c.player.chat_bubble = bubble;
        if bubble.is_none() && !had {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for (&addr, viewer) in self.clients.iter_mut() {
            if !viewer.player.streamed_players.contains(id) {
                continue;
            }
            match viewer.reliable.enqueue(now, |event_id| {
                chat_bubble_packet(id, token, bubble.as_ref(), now, event_id)
            }) {
                Some(pkt) => {
                    viewer.player.owed_chat_bubbles.remove(id);
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    viewer.player.owed_chat_bubbles.insert(id);
                    warn!(from = %addr, "reliable tx queue full - chat bubble delayed for this recipient");
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn add_team(&mut self, name: String, color: u32, friendly_fire: bool) -> Option<u32> {
        if self.teams.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.next_team_id;
        self.next_team_id += 1;
        self.teams.insert(
            id,
            Team {
                name,
                color,
                friendly_fire,
            },
        );
        Some(id)
    }

    /// Its members go teamless. False if it is gone.
    pub(crate) fn remove_team(&mut self, id: u32) -> bool {
        if self.teams.remove(&id).is_none() {
            return false;
        }
        for c in self.clients.values_mut().filter(|c| c.player.team == Some(id)) {
            c.player.team = None;
        }
        self.set_team_damage_group(id, NO_DAMAGE_GROUP, true);
        true
    }

    pub(crate) fn team(&self, id: u32) -> Option<&Team> {
        self.teams.get(&id)
    }

    pub(crate) fn team_mut(&mut self, id: u32) -> Option<&mut Team> {
        self.teams.get_mut(&id)
    }

    /// False if it is gone.
    pub(crate) fn set_team_friendly_fire(&mut self, id: u32, friendly_fire: bool) -> bool {
        let Some(team) = self.teams.get_mut(&id) else {
            return false;
        };
        team.friendly_fire = friendly_fire;
        let group = team.damage_group(id);
        self.set_team_damage_group(id, group, false);
        true
    }

    /// The members in id order, or `None` if it is gone.
    pub(crate) fn team_players(&self, id: u32) -> Option<Vec<u32>> {
        self.teams.contains_key(&id).then(|| {
            let mut players: Vec<u32> = self
                .clients
                .values()
                .filter(|c| c.player.team == Some(id))
                .map(|c| c.player.id)
                .collect();
            players.sort_unstable();
            players
        })
    }

    /// Moves a player to a team or out of its team; false if the player is gone. The caller checked that the team exists.
    pub(crate) fn set_player_team(&mut self, player: u32, team: Option<u32>) -> bool {
        let group = team
            .and_then(|id| self.teams.get(&id).map(|t| t.damage_group(id)))
            .unwrap_or(NO_DAMAGE_GROUP);
        let Some(c) = self.clients.by_id_mut(player) else {
            return false;
        };
        c.player.team = team;
        if c.player.damage_group != group {
            c.player.damage_group = group;
            c.player.traits_dirty = true;
            c.player.regrouped = true;
            self.damage_rev = self.damage_rev.wrapping_add(1);
        }
        true
    }

    // The members of `team`, or everyone already moved out of it (`left`: their group is still its id).
    pub(super) fn set_team_damage_group(&mut self, team: u32, group: u32, left: bool) {
        let mut changed = false;
        for c in self.clients.values_mut() {
            let member = if left {
                c.player.damage_group == team
            } else {
                c.player.team == Some(team)
            };
            if member && c.player.damage_group != group {
                c.player.damage_group = group;
                c.player.traits_dirty = true;
                c.player.regrouped = true;
                changed = true;
            }
        }
        self.damage_rev = self.damage_rev.wrapping_add(u32::from(changed));
    }

    pub(super) fn damage_group_of(&self, id: u32) -> u32 {
        self.clients
            .by_id(id)
            .map_or(NO_DAMAGE_GROUP, |c| c.player.damage_group)
    }

    #[cfg(test)]
    pub(crate) fn set_damage_rev(&mut self, rev: u32) {
        self.damage_rev = rev;
    }

    // A server effect is not ordered after the `PlayerTraits` of a team change just made, so it stamps its own.
    pub(super) fn creator_damage_group(&self, creator: Option<(u32, u32)>) -> u32 {
        creator.map_or(NO_DAMAGE_GROUP, |(id, _)| self.damage_group_of(id))
    }

    /// The recipients of a relay by the sender's relation to them, each with what to stamp. A shot or a projectile is
    /// judged by its own stamp: an unreliable packet may overtake the `PlayerTraits` of a team change.
    pub(crate) fn split_by_relation(
        &self,
        sender_id: u32,
        recipients: Vec<SocketAddr>,
    ) -> Vec<(Vec<SocketAddr>, Relation)> {
        let rev = self.damage_rev;
        let group = self.damage_group_of(sender_id);
        let (mates, others): (Vec<SocketAddr>, Vec<SocketAddr>) = recipients.into_iter().partition(|addr| {
            self.clients
                .get(addr)
                .is_some_and(|c| same_damage_group(group, c.player.damage_group))
        });
        [(mates, true), (others, false)]
            .into_iter()
            .filter(|(to, _)| !to.is_empty())
            .map(|(to, teammate)| (to, Relation { rev, teammate }))
            .collect()
    }

    /// A new respawn grant's presentation resets to the owner, on the critical lane (never refused at the soft cap; past the
    /// hard cap the session disconnects): `SetHeadless(0)` while headless, `SetDrunkLevel(0)` while drunk, `SetOnFire(0)`
    /// after an ignite this life. The
    /// grant itself is unreliable, so these keep a later `set_headless` / a late ignite in delivery order on the client.
    pub(crate) fn respawn_presentation_resets(&mut self, id: u32) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return out;
        };
        if c.player.headless
            && let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::SetHeadless {
                event_id,
                headless: false,
            })
        {
            c.player.headless = false;
            c.player.traits_dirty = true;
            out.push(Send::one(addr, pkt));
        }
        c.player.studio = None;
        if c.player.edit.take().is_some()
            && let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::EditState {
                event_id,
                active: false,
                grid: 0.0,
                angle: 0.0,
                pick: false,
                selected_kind: EDIT_KIND_OBJECT,
                selected: 0,
                camera: None,
            })
        {
            out.push(Send::one(addr, pkt));
        }
        if c.player.camera != Camera::Own
            && let Some(pkt) = c
                .reliable
                .enqueue_critical(now, |event_id| Camera::Own.packet(event_id, 0))
        {
            c.player.show_camera(Camera::Own);
            out.push(Send::one(addr, pkt));
        }
        if c.player.frozen
            && let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::SetFrozen {
                event_id,
                frozen: false,
            })
        {
            c.player.frozen = false;
            c.player.input.settle_keys();
            c.player.frozen_by_mode = false;
            out.push(Send::one(addr, pkt));
        }
        if c.player.drunk_level != 0
            && let Some(pkt) = c
                .reliable
                .enqueue_critical(now, |event_id| Outbound::SetDrunkLevel { event_id, level: 0 })
        {
            c.player.drunk_level = 0;
            out.push(Send::one(addr, pkt));
        }
        if c.player.ignite_sent
            && let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::SetOnFire {
                event_id,
                on_fire: false,
            })
        {
            c.player.ignite_sent = false;
            out.push(Send::one(addr, pkt));
        }
        if c.player.special_sent {
            let rev = c.player.special_rev.wrapping_add(1);
            if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::SetSpecialAction {
                event_id,
                action: SPECIAL_ACTION_NONE,
                rev,
            }) {
                c.player.special_rev = rev;
                c.player.special_action = SPECIAL_ACTION_NONE;
                c.player.special_sent = false;
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// `SetSpecialAction` to the owner at the next rev, store-after-enqueue, after `ClearAnimations` for everyone when
    /// `clear_animation`. Room on the owner's stream for both is checked before either changes anything. Its frames echo
    /// the rev once applied and may then report the action gone.
    pub(crate) fn set_special_action(
        &mut self,
        id: u32,
        action: u8,
        clear_animation: bool,
    ) -> Result<Vec<Send>, ReliableSendError> {
        let now = self.now;
        let Some(c) = self.clients.by_id(id) else {
            return Err(ReliableSendError::PlayerNotFound);
        };
        if c.reliable.droppable_room() < 1 + usize::from(clear_animation) {
            return Err(ReliableSendError::QueueFull);
        }
        let mut sends = if clear_animation {
            self.broadcast_clear_animations(id)
        } else {
            Vec::new()
        };
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let rev = c.player.special_rev.wrapping_add(1);
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetSpecialAction { event_id, action, rev })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.special_rev = rev;
        // The same action again keeps its uses: the owner's client keeps the item and its count.
        if c.player.special_action != action {
            c.player.special_action = action;
            c.player.special_uses = 0;
            c.player.special_use_at = None;
        }
        c.player.special_sent |= action != SPECIAL_ACTION_NONE;
        sends.push(Send::one(addr, pkt));
        Ok(sends)
    }

    /// `SetVelocity` to the owner, units per step. Nothing is stored; once its frames echo it as applied, they may move as
    /// fast for a moment.
    pub(crate) fn set_velocity(&mut self, id: u32, vel: [f32; 3]) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let rev = c.player.next_physics_rev().ok_or(ReliableSendError::QueueFull)?;
        let life = c.player.life_epoch;
        let mut event = 0;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| {
                event = event_id;
                Outbound::SetVelocity {
                    event_id,
                    vel,
                    life,
                    rev,
                }
            })
            .ok_or(ReliableSendError::QueueFull)?;
        let speed = vel.iter().map(|v| v * v).sum::<f32>().sqrt() * STEPS_PER_SECOND;
        c.player.queue_physics(rev, event, PhysicsCommand::Throw(speed), now);
        c.player.input.settle();
        Ok(Send::one(addr, pkt))
    }

    /// A sound or audio stream command to the owner. Nothing is stored: what its client plays is its own.
    pub(crate) fn audio_command(
        &mut self,
        id: u32,
        packet: impl FnMut(u32) -> Outbound,
    ) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c.reliable.enqueue(now, packet).ok_or(ReliableSendError::QueueFull)?;
        Ok(Send::one(addr, pkt))
    }

    /// Sets the body's own gravity, None for the world gravity its client was sent, store-after-enqueue: the
    /// `SetGravity` of the gravity it makes the body's goes out first, if that changes.
    pub(crate) fn set_own_gravity(&mut self, id: u32, own: Option<f32>) -> Result<Option<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let gravity = own
            .or_else(|| c.shown_elements.world_gravity())
            .unwrap_or(DEFAULT_GRAVITY);
        let send = send_body_gravity(addr, c, gravity, now)?;
        c.player.own_gravity = own;
        Ok(send)
    }

    /// `SetDrunkLevel` to the owner, store-after-enqueue. No packet for no change.
    pub(crate) fn set_drunk_level(&mut self, id: u32, level: u8) -> Result<Option<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.drunk_level == level {
            return Ok(None);
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetDrunkLevel { event_id, level })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.drunk_level = level;
        Ok(Some(Send::one(addr, pkt)))
    }

    /// Raises the drunk level by `step` for a sip the server accepted, up to 255. Critical: the sip is already counted and
    /// relayed, so the level must not be lost to a full queue.
    pub(crate) fn raise_drunk_level(&mut self, id: u32, step: u8) -> Option<Send> {
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let level = c.player.drunk_level.saturating_add(step);
        if c.player.drunk_level == level {
            return None;
        }
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::SetDrunkLevel { event_id, level })?;
        c.player.drunk_level = level;
        Some(Send::one(addr, pkt))
    }

    /// `SetPlayerStats` to the owner, store-after-enqueue. No packet for no change.
    pub(crate) fn set_player_stats(
        &mut self,
        id: u32,
        stamina: u16,
        lung_capacity: u16,
    ) -> Result<Option<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if (c.player.stamina, c.player.lung_capacity) == (stamina, lung_capacity) {
            return Ok(None);
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetPlayerStats {
                event_id,
                stamina,
                lung_capacity,
            })
            .ok_or(ReliableSendError::QueueFull)?;
        (c.player.stamina, c.player.lung_capacity) = (stamina, lung_capacity);
        Ok(Some(Send::one(addr, pkt)))
    }

    /// `SetWorldBounds` to the owner, store-after-enqueue. No packet for no change.
    pub(crate) fn set_world_bounds(
        &mut self,
        id: u32,
        bounds: Option<([f32; 2], [f32; 2])>,
    ) -> Result<Option<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.world_bounds == bounds {
            return Ok(None);
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetWorldBounds { event_id, bounds })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.world_bounds = bounds;
        c.player.rebase_in_world_bounds(now);
        // And the vehicle it drives: its client moves that to the edge.
        let driven = self.vehicles.seat_of(id).filter(|&(_, seat)| seat == 0);
        if let Some(v) = driven.and_then(|(vehicle, _)| self.vehicles.get_mut(vehicle)) {
            let held = within_bounds(v.pos, bounds);
            if held != v.pos {
                v.mover.place(held, v.clock.moment(now));
            }
        }
        Ok(Some(Send::one(addr, pkt)))
    }

    /// `SetOnFire` to the owner. Nothing is stored: whether the player burns is its own `Frame.on_fire`.
    pub(crate) fn set_on_fire(&mut self, id: u32, on_fire: bool) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetOnFire { event_id, on_fire })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.ignite_sent |= on_fire;
        Ok(Send::one(addr, pkt))
    }

    /// `TeleportPlayer` plus the server scope: the destination `area` becomes `scope.interior` and the last-known position
    /// is seeded to the destination, then streaming is reconciled in the same response. Committed only after the teleport is
    /// queued. Returns the teleport plus streaming deltas.
    /// With `ground` the client stands the player on the ground under `pos` x, y, and `pos` z only guesses where. `through`
    /// is the entrance that moves it, if one does; its camera turns with it then: a player that holds its forward key would
    /// walk back into the door otherwise.
    pub(crate) fn teleport(
        &mut self,
        id: u32,
        pos: [f32; 3],
        heading: f32,
        area: i32,
        ground: bool,
        through: Option<Passage>,
    ) -> Result<Vec<Send>, ReliableSendError> {
        self.flush_stream_batch(); // the floor still missing is counted against the objects shown
        let now = self.now;
        let seated = self.vehicle_seat_of(id).is_some();
        let driving_rc = self.remote_vehicle_of(id).is_some();
        let landing_objects = self.objects_wanted_at(id, pos, area).0.min(LANDING_OBJECTS_REQUIRED);
        let actor_hides = self.actors_stale_at(id, pos, area);
        let Some(c) = self.clients.by_id(id) else {
            return Err(ReliableSendError::PlayerNotFound);
        };
        let landing_scope = WorldScope {
            virtual_world: c.player.scope.virtual_world,
            interior: area,
            instance: 0,
        };
        let landing_removals = self
            .world_elements
            .removal_bundles_at(landing_scope, pos, &c.shown_elements);
        // A teleport takes the player out of its seat, and one into another interior off its RC: the vehicle stays where
        // it is. Both precede the teleport on its stream. They are critical and take queue room too, so room for all, and
        // for the floor, is checked before anything changes.
        let interior_changes = c.player.scope != landing_scope;
        let release_rc = driving_rc && interior_changes;
        if c.reliable.droppable_room()
            < 1 + usize::from(seated) + usize::from(release_rc) + landing_objects + actor_hides + landing_removals
        {
            return Err(ReliableSendError::QueueFull);
        }
        let mut sends = if seated {
            self.free_seat(id).map(|(_, _, out)| out).unwrap_or_default()
        } else {
            Vec::new()
        };
        // An RC stays in the scope it was given in. Let go without a streaming pass: the RC's new syncer would take
        // the room reserved for the teleport, so it is decided by the pass after it.
        if release_rc {
            sends.extend(self.release_remote_vehicle_of(id));
        }
        // On the same ordered stream ahead of the teleport, so the client has the floor when it lands. A landing pass
        // leaves their places to the actor hides, the removals and the teleport after it.
        sends.extend(self.stream_objects_to(id, pos, area, 1 + actor_hides + landing_removals));
        sends.extend(self.hide_actors_away_from(id, pos, area));
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Err(ReliableSendError::PlayerNotFound);
        };
        // All the removals of where it lands ahead too: a ground teleport must not stand on a roof they take away.
        self.world_elements.sync_removals_at(
            landing_scope,
            pos,
            &mut c.shown_elements,
            &mut c.reliable,
            addr,
            now,
            &mut sends,
        );
        let mut event = 0;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| {
                event = event_id;
                Outbound::TeleportPlayer {
                    event_id,
                    pos,
                    heading,
                    area,
                    ground,
                    camera_behind: through.is_some(),
                }
            })
            .ok_or(ReliableSendError::QueueFull)?;
        // Teleport into `area`'s interior: keep server scope consistent with the physical destination, and seed the
        // last-known position there so the streaming filter reflects where the player lands (same rationale as the
        // join snapshot — no pop-in / no stale visibility until the first PlayerSync).
        c.player.scope = landing_scope;
        // Ahead of the streaming pass, which shows it the markers there.
        match through {
            Some(passage) => self.world_elements.entrances.pass(id, passage),
            None => self.world_elements.entrances.forget_put(id, area),
        }
        if ground {
            c.player.warp_to_ground(pos, event, now);
        } else {
            c.player.warp_to(pos, now);
        }
        sends.push(Send::one(addr, pkt));
        // The client is in the new interior once it applied the teleport, so the fence follows it.
        if interior_changes {
            sends.extend(self.fence_scope_change(id));
        }
        sends.extend(self.reconcile_streaming());
        Ok(sends)
    }

    /// Sets the virtual world (server-only, no packet, no move) and reconciles streaming. A seated player leaves its vehicle
    /// first. None if no such player.
    pub(crate) fn set_virtual_world(&mut self, id: u32, virtual_world: u32) -> Option<Vec<Send>> {
        let now = self.now;
        let c = self.clients.by_id_mut(id)?;
        let mut sends = Vec::new();
        if c.player.scope.virtual_world != virtual_world {
            // One on foot in a mod shop stays in its instance until `step_shops` puts it out: it is still in there.
            c.player.scope.virtual_world = virtual_world;
            // Its carrier stays in the world it leaves: the body goes on at the carrier's speed, as off any carrier.
            c.player.settle_carrier(None, None, 0.0, now);
            sends.extend(self.vacate_for_scope_change(id));
            sends.extend(self.fence_scope_change(id));
        }
        sends.extend(self.reconcile_streaming());
        Some(sends)
    }

    // An occupant is always in its vehicle's scope (relays about it reach exactly the vehicle's observers), so a player whose
    // scope changes is taken out of its seat, like `remove_player_from_vehicle`. The vehicle stays in its own scope.
    pub(super) fn vacate_for_scope_change(&mut self, id: u32) -> Vec<Send> {
        let mut out = self.release_remote(id).map(|(_, out)| out).unwrap_or_default();
        out.extend(self.vacate_player(id).map(|(_, _, out)| out).unwrap_or_default());
        out
    }

    /// One funnel for every `Grant` onto the player's own stream; validated by the facade.
    pub(crate) fn grant_to(&mut self, id: u32, grant: Grant) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let properties = &self.weapon_properties;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let enqueued = match grant {
            Grant::Weapon {
                weapon_type,
                ammo,
                set_as_current,
            } => {
                // Stamp the next inventory rev on the packet and commit the store mutation only
                // after a successful enqueue (store-after-enqueue, like set_skin) — on QueueFull neither the
                // client nor the store changes, and the rev stays in lockstep with what is on the wire.
                let rev = c.player.next_weapon_rev();
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::GiveWeapon {
                    event_id,
                    weapon_type,
                    ammo,
                    set_as_current,
                    rev,
                });
                if pkt.is_some() {
                    let clip = properties.clip(weapon_type, c.player.weapon_tier(weapon_type));
                    c.player.apply_give_weapon(weapon_type, ammo, clip, set_as_current, rev);
                }
                pkt
            }
            Grant::Health { amount, max } => {
                let rev = c.player.vitals.next_rev();
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::GiveHealth {
                    event_id,
                    amount,
                    max,
                    rev,
                });
                if let Some(Outbound::GiveHealth { event_id, .. }) = pkt {
                    c.player
                        .vitals
                        .commit_add(Vital::Health, amount, max, rev, event_id, now);
                }
                pkt
            }
            Grant::Armor { amount, max } => {
                let rev = c.player.vitals.next_rev();
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::GiveArmor {
                    event_id,
                    amount,
                    max,
                    rev,
                });
                if let Some(Outbound::GiveArmor { event_id, .. }) = pkt {
                    c.player
                        .vitals
                        .commit_add(Vital::Armor, amount, max, rev, event_id, now);
                }
                pkt
            }
        };
        enqueued
            .map(|pkt| Send::one(addr, pkt))
            .ok_or(ReliableSendError::QueueFull)
    }

    /// Enqueues a `ServerMessage` onto `id`'s OWN reliable tx stream (recipient-implicit — a
    /// server->single-player text line, the single-recipient server message primitive). Returns the (addr, packet) to send, or
    /// a `ReliableSendError` (no such player / reliable queue full). `text` is built one layer up (the facade).
    pub(crate) fn send_message(
        &mut self,
        id: u32,
        text: [u8; CHAT_LEN],
        segment_count: u8,
        segments: [ChatSegment; CHAT_SEGMENTS],
    ) -> Result<Send, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        match c.reliable.enqueue(now, |event_id| Outbound::ServerMessage {
            event_id,
            text: Box::new(text),
            segment_count,
            segments,
        }) {
            Some(pkt) => Ok(Send::one(addr, pkt)),
            None => Err(ReliableSendError::QueueFull),
        }
    }

    /// The same `ServerMessage` to every player `to` accepts, each on its own stream; a full queue skips that recipient
    /// (no event_id consumed).
    pub(crate) fn send_message_to(
        &mut self,
        text: [u8; CHAT_LEN],
        segment_count: u8,
        segments: [ChatSegment; CHAT_SEGMENTS],
        to: impl Fn(u32) -> bool,
    ) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            if !to(c.player.id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::ServerMessage {
                event_id,
                text: Box::new(text),
                segment_count,
                segments,
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - server message dropped for this recipient"),
            }
        }
        out
    }
}

/// `SetGravity` of `gravity` to the owner, store-after-enqueue; the movement check and others go by it once its frames
/// echo it as applied. No packet for no change.
pub(super) fn send_body_gravity(
    addr: SocketAddr,
    c: &mut Client,
    gravity: f32,
    now: Instant,
) -> Result<Option<Send>, ReliableSendError> {
    if c.player.gravity == gravity {
        return Ok(None);
    }
    let rev = c.player.next_physics_rev().ok_or(ReliableSendError::QueueFull)?;
    let mut event = 0;
    let pkt = c
        .reliable
        .enqueue(now, |event_id| {
            event = event_id;
            Outbound::SetGravity { event_id, gravity, rev }
        })
        .ok_or(ReliableSendError::QueueFull)?;
    c.player.gravity = gravity;
    c.player
        .queue_physics(rev, event, PhysicsCommand::Gravity(gravity), now);
    Ok(Some(Send::one(addr, pkt)))
}
