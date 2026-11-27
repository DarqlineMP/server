//! The player camera: what it shows, the move to a fixed shot, spectating and the controls a camera takes away.

use super::*;

/// What a player's camera shows. Spectate names its target by token: a reused id is another player.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum Camera {
    #[default]
    Own,
    Fixed {
        pos: [f32; 3],
        look_at: [f32; 3],
    },
    Spectate {
        target: u32,
        token: u32,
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
                token,
                prev_action,
                next_action,
            } => (
                CAMERA_SPECTATE,
                [0.0; 3],
                [0.0; 3],
                Some((target, token)),
                prev_action,
                next_action,
            ),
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
        let move_from = (transition_ms > 0).then(|| {
            let players = self
                .clients
                .values()
                .map(|c| (c.player.id, (c.player.last_pos, c.player.scope)))
                .collect();
            player.stream_center(&players)
        });
        if let Camera::Spectate { target, token, .. } = camera {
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

    /// A spectate whose target left or changed world ends: the camera returns to its player, once, on the critical lane
    /// (the gamemode learns from `spectate_lost` and may pick a new target there).
    pub(super) fn end_lost_spectates(&mut self, now: Instant) -> Vec<Send> {
        let targets: HashMap<u32, (u32, WorldScope, bool)> = self
            .clients
            .values()
            .map(|c| (c.player.id, (c.conn.token, c.player.scope, c.player.is_hidden())))
            .collect();
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            let Camera::Spectate { target, token, .. } = c.player.camera else {
                continue;
            };
            let live = targets.get(&target).filter(|(t, _, _)| *t == token);
            if live.is_some_and(|(_, scope, hidden)| *scope == c.player.scope && !hidden) {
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
                    target: live.map(|_| PlayerId(target)),
                }),
            );
        }
        out
    }
}
