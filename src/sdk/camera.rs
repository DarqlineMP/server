//! A player's camera: fixed, spectating and reset.

use crate::ids::PlayerId;
use crate::protocol::camera_point_ok;
use crate::roster::{Camera, CameraError};
use crate::send::Send;

use super::ServerApi;
use super::error::ApiError;

/// What a player's camera shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraView {
    Own,
    Fixed {
        pos: [f32; 3],
        look_at: [f32; 3],
    },
    Spectate(PlayerId),
    /// Flown by the player in its edit session.
    Free,
}

pub use crate::protocol::{MAX_CAMERA_TRANSITION_MS, MIN_CAMERA_LOOK_DISTANCE};

impl ServerApi<'_> {
    /// Fixes the player's camera at `pos`, looking at `look_at`, moving there from the current view over `transition_ms`
    /// (0 = at once, at most `MAX_CAMERA_TRANSITION_MS`). A camera other than its own takes the player's controls while it
    /// lasts and streams its world around the camera. A new respawn grant ends it. Valid in PreSpawn (from the spawn on) or
    /// dead.
    pub fn set_camera_fixed(
        &mut self,
        id: PlayerId,
        pos: [f32; 3],
        look_at: [f32; 3],
        transition_ms: u32,
    ) -> Result<Vec<Send>, ApiError> {
        if !camera_point_ok(pos) || !camera_point_ok(look_at) {
            return Err(ApiError::InvalidPosition);
        }
        let reach: f32 = pos.iter().zip(&look_at).map(|(a, b)| (a - b) * (a - b)).sum();
        if reach < MIN_CAMERA_LOOK_DISTANCE * MIN_CAMERA_LOOK_DISTANCE {
            return Err(ApiError::InvalidCamera("the camera looks at its own position"));
        }
        if transition_ms > MAX_CAMERA_TRANSITION_MS {
            return Err(ApiError::InvalidCamera("the transition is too long"));
        }
        self.set_camera(id, Camera::Fixed { pos, look_at }, transition_ms)
    }

    /// Follows `target` with the player's camera, on foot and in a vehicle. The target must be spawned and in the player's
    /// world; when it leaves that world or the server the camera returns (`spectate_lost`). `prev` / `next` name
    /// the declared actions the spectator panel shows for changing the target; the gamemode handles their presses.
    pub fn spectate(
        &mut self,
        id: PlayerId,
        target: PlayerId,
        prev: Option<&str>,
        next: Option<&str>,
    ) -> Result<Vec<Send>, ApiError> {
        let action = |name: Option<&str>| match name {
            None => Ok(0),
            Some(name) => self
                .roster
                .input_actions()
                .iter()
                .find(|a| a.name == name)
                .map(|a| a.id)
                .ok_or(ApiError::InvalidCamera("no action of that name")),
        };
        let (prev_action, next_action) = (action(prev)?, action(next)?);
        let token = self
            .roster
            .player_token(target.0)
            .ok_or(ApiError::InvalidCamera("the target is gone"))?;
        self.set_camera(
            id,
            Camera::Spectate {
                target: target.0,
                token,
                prev_action,
                next_action,
            },
            0,
        )
    }

    /// Returns the camera to the player and, unless `set_frozen` holds them, its controls.
    pub fn reset_camera(&mut self, id: PlayerId) -> Result<Vec<Send>, ApiError> {
        self.set_camera(id, Camera::Own, 0)
    }

    fn set_camera(&mut self, id: PlayerId, camera: Camera, transition_ms: u32) -> Result<Vec<Send>, ApiError> {
        match self.roster.set_camera(id.0, camera, transition_ms) {
            Ok(sends) => Ok(sends),
            Err(CameraError::PlayerNotFound) => Err(ApiError::PlayerNotFound(id)),
            Err(CameraError::QueueFull) => Err(ApiError::ReliableQueueFull),
            Err(CameraError::SpectatesItself) => Err(ApiError::InvalidCamera("a player cannot spectate itself")),
            Err(CameraError::TargetNotFound) => Err(ApiError::InvalidCamera("the target is gone")),
            Err(CameraError::TargetNotSpawned) => Err(ApiError::InvalidCamera("the target has not spawned")),
            Err(CameraError::TargetInOtherWorld) => Err(ApiError::InvalidCamera("the target is in another world")),
            Err(CameraError::InEditSession) => Err(ApiError::InvalidCamera("the player is in an edit session")),
        }
    }
}
