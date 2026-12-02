//! The player camera: what it shows, the move to a fixed shot, spectating and the controls a camera takes away.

use super::*;

/// What a spectate camera follows. A player is named by token: a reused id is another player. Vehicle ids are never
/// reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameraTarget {
    Player { id: u32, token: u32 },
    Vehicle(u32),
}

/// What a player's camera shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum Camera {
    #[default]
    Own,
    Fixed {
        pos: [f32; 3],
        look_at: [f32; 3],
    },
    Spectate {
        target: CameraTarget,
        prev_action: u32,
        next_action: u32,
    },
    /// Flown by the player in its edit session; `pos` is its last report.
    Free {
        pos: [f32; 3],
    },
}

impl Camera {
    pub(super) fn packet(self, event_id: u32, transition_ms: u32) -> Outbound {
        let (mode, pos, look_at, target, prev_action, next_action) = match self {
            Camera::Own => (CAMERA_OWN, [0.0; 3], [0.0; 3], None, 0, 0),
            Camera::Fixed { pos, look_at } => (CAMERA_FIXED, pos, look_at, None, 0, 0),
            Camera::Spectate {
                target,
                prev_action,
                next_action,
            } => {
                let (mode, target) = match target {
                    CameraTarget::Player { id, token } => (CAMERA_SPECTATE, (id, token)),
                    CameraTarget::Vehicle(id) => (CAMERA_SPECTATE_VEHICLE, (id, 0)),
                };
                (mode, [0.0; 3], [0.0; 3], Some(target), prev_action, next_action)
            }
            Camera::Free { .. } => (CAMERA_FREE, [0.0; 3], [0.0; 3], None, 0, 0),
        };
        Outbound::SetCamera {
            event_id,
            mode,
            pos,
            look_at,
            transition_ms,
            target,
            prev_action,
            next_action,
        }
    }
}

/// Why a camera was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameraError {
    PlayerNotFound,
    QueueFull,
    SpectatesItself,
    TargetNotFound,
    TargetNotSpawned,
    TargetInOtherWorld,
    /// An edit session flies the camera until it ends.
    InEditSession,
}

/// A fixed camera on its way to its shot, from the view it had: the client moves it along this cosine ease, on a clock
/// of its own. So this one only runs while the client has the packet and keeps sending frames, which stop when its game
/// stalls and start with its spawn.
#[derive(Debug, Clone, Copy)]
pub(super) struct CameraMove {
    pub(super) from: [f32; 3],
    pub(super) event_id: u32, // its `SetCamera`
    pub(super) elapsed: Duration,
    pub(super) advanced_at: Instant,
    pub(super) duration: Duration,
}

impl CameraMove {
    pub(super) fn advance(&mut self, running: bool, now: Instant) {
        if running {
            self.elapsed += now.saturating_duration_since(self.advanced_at);
        }
        self.advanced_at = now;
    }

    pub(super) fn center(&self, to: [f32; 3]) -> [f32; 3] {
        let t = (self.elapsed.as_secs_f32() / self.duration.as_secs_f32()).min(1.0);
        let eased = (1.0 - (t * std::f32::consts::PI).cos()) * 0.5;
        std::array::from_fn(|i| self.from[i] + (to[i] - self.from[i]) * eased)
    }
}

/// `SetFrozen` when the camera just changed whether the player has its controls.
pub(super) fn sync_camera_controls(addr: SocketAddr, c: &mut Client, taken: bool, now: Instant) -> Option<Send> {
    if taken == c.player.frozen {
        return None;
    }
    let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::SetFrozen {
        event_id,
        frozen: taken,
    })?;
    c.player.frozen = taken;
    if taken {
        c.player.release_control();
    }
    c.player.freeze_anchor = c.player.last_pos;
    Some(Send::one(addr, pkt))
}

impl Roster {
    /// `SetCamera` with store-after-enqueue. A camera that is not the player's own takes its controls while it lasts;
    /// the world is streamed around the new camera at once, around its way there during a transition.
    pub(crate) fn set_camera(&mut self, id: u32, camera: Camera, transition_ms: u32) -> Result<Vec<Send>, CameraError> {
        let player = &self.clients.by_id(id).ok_or(CameraError::PlayerNotFound)?.player;
        if player.edit.is_some() {
            return Err(CameraError::InEditSession);
        }
        let scope = player.scope;
        let now = self.now;
        let move_from =
            (transition_ms > 0).then(|| player.stream_center(&self.player_places(), &self.vehicle_places()));
        match camera {
            Camera::Spectate {
                target: CameraTarget::Player { id: target, token },
                ..
            } => {
                if target == id {
                    return Err(CameraError::SpectatesItself);
                }
                let t = self
                    .clients
                    .by_id(target)
                    .filter(|c| c.conn.token == token)
                    .ok_or(CameraError::TargetNotFound)?;
                if !t.player.is_spawned() {
                    return Err(CameraError::TargetNotSpawned);
                }
                if t.player.scope != scope {
                    return Err(CameraError::TargetInOtherWorld);
                }
            }
            Camera::Spectate {
                target: CameraTarget::Vehicle(target),
                ..
            } => {
                let v = self
                    .vehicles
                    .iter()
                    .find(|v| v.id == target)
                    .ok_or(CameraError::TargetNotFound)?;
                if v.scope != scope {
                    return Err(CameraError::TargetInOtherWorld);
                }
            }
            _ => {}
        }
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(CameraError::PlayerNotFound)?;
        let taken = c.player.frozen_by_mode || camera != Camera::Own;
        if c.reliable.droppable_room() < 1 + usize::from(taken != c.player.frozen) {
            return Err(CameraError::QueueFull);
        }
        // In this order on the ordered lane: a player never holds its controls under a camera that is not its own.
        let mut out = Vec::new();
        if taken {
            out.extend(sync_camera_controls(addr, c, true, now));
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| camera.packet(event_id, transition_ms))
            .ok_or(CameraError::QueueFull)?;
        c.player.camera = camera;
        c.player.camera_move = move_from.map(|from| CameraMove {
            from,
            event_id: c.reliable.sent(),
            elapsed: Duration::ZERO,
            advanced_at: now,
            duration: Duration::from_millis(transition_ms.into()),
        });
        out.push(Send::one(addr, pkt));
        if !taken {
            out.extend(sync_camera_controls(addr, c, false, now));
        }
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    /// A spectate whose target is gone or not in the spectator's world ends: the camera returns to its player, once, on
    /// the critical lane (the gamemode learns from `spectate_lost` and may pick a new target there).
    pub(super) fn end_lost_spectates(&mut self, now: Instant) -> Vec<Send> {
        let players: HashMap<u32, (u32, WorldScope, bool)> = self
            .clients
            .values()
            .map(|c| (c.player.id, (c.conn.token, c.player.scope, c.player.is_hidden())))
            .collect();
        let vehicles: HashMap<u32, WorldScope> = self.vehicles.iter().map(|v| (v.id, v.scope)).collect();
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            let Camera::Spectate { target, .. } = c.player.camera else {
                continue;
            };
            // Where the target is now and whether the spectator may see it there; None once it is gone.
            let live = match target {
                CameraTarget::Player { id, token } => players
                    .get(&id)
                    .filter(|(t, _, _)| *t == token)
                    .map(|&(_, scope, hidden)| (scope, !hidden)),
                CameraTarget::Vehicle(id) => vehicles.get(&id).map(|&scope| (scope, true)),
            };
            if live.is_some_and(|(scope, visible)| scope == c.player.scope && visible) {
                continue;
            }
            let Some(pkt) = c
                .reliable
                .enqueue_critical(now, |event_id| Camera::Own.packet(event_id, 0))
            else {
                continue;
            };
            c.player.camera = Camera::Own;
            out.push(Send::one(addr, pkt));
            let taken = c.player.frozen_by_mode;
            out.extend(sync_camera_controls(addr, c, taken, now));
            self.events.push(
                self.now,
                GameEvent::SpectateLoss(SpectateLoss {
                    player: PlayerId(c.player.id),
                    target: live.map(|_| match target {
                        CameraTarget::Player { id, .. } => SpectateTarget::Player(PlayerId(id)),
                        CameraTarget::Vehicle(id) => SpectateTarget::Vehicle(VehicleId(id)),
                    }),
                }),
            );
        }
        out
    }
}
