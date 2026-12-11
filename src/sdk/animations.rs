//! Clips of resource animation blocks (ADR 0088): `<resource>.<block>` libraries for `apply_animation`, and a player's or
//! an actor's clips of the game replaced by clips of such blocks.

use crate::ids::{ActorId, PlayerId};
use crate::protocol::{MAX_ANIMATION_REPLACEMENTS, game_anim_block_str_ok, game_anim_clip_str_ok};
use crate::roster::{AnimationReplacement, EntityKey};
use crate::send::Send;

use super::ServerApi;
use super::error::ApiError;

fn gone(key: EntityKey) -> ApiError {
    match key {
        EntityKey::Actor(id) => ApiError::ActorNotFound(ActorId(id)),
        EntityKey::Player(id) | EntityKey::Vehicle(id) | EntityKey::Object(id) => {
            ApiError::PlayerNotFound(PlayerId(id))
        }
    }
}

fn game_clip_ok(lib: &str, name: &str) -> Result<(), ApiError> {
    if game_anim_block_str_ok(lib) && game_anim_clip_str_ok(name) {
        Ok(())
    } else {
        Err(ApiError::InvalidGameClip)
    }
}

impl ServerApi<'_> {
    /// Checks that a library with a dot names a block of a running resource that has clip `name`: a library of the game
    /// is not checked, as the server has no catalog of the game's animations.
    pub(super) fn resource_clip_ok(&self, lib: &str, name: &str) -> Result<(), ApiError> {
        if !lib.contains('.') {
            return Ok(());
        }
        self.roster
            .resource_clip(lib, name)
            .map(|_| ())
            .ok_or(ApiError::UnknownResourceClip)
    }

    /// Makes player or actor `key` play `with` (`<resource>.<block>/<clip>`) wherever the game plays its clip
    /// `lib`/`name` for it; a later call for the same game clip replaces the earlier one. Clients it is shown to get the
    /// set from the next streaming pass, which runs here.
    pub(crate) fn replace_animation(
        &mut self,
        key: EntityKey,
        lib: &str,
        name: &str,
        with: &str,
    ) -> Result<Vec<Send>, ApiError> {
        game_clip_ok(lib, name)?;
        let (block, clip) = with
            .split_once('/')
            .and_then(|(block, clip)| self.roster.resource_clip(block, clip))
            .ok_or(ApiError::UnknownResourceClip)?;
        if self.roster_has_no(key) {
            return Err(gone(key));
        }
        let mut entries = self.roster.animation_replacements(key).to_vec();
        let entry = AnimationReplacement {
            lib: lib.to_string(),
            name: name.to_string(),
            block,
            clip,
        };
        let at = entries
            .iter()
            .position(|e| e.lib.eq_ignore_ascii_case(lib) && e.name.eq_ignore_ascii_case(name));
        match at {
            Some(at) if entries[at] == entry => return Ok(Vec::new()),
            Some(at) => entries[at] = entry,
            None if entries.len() >= MAX_ANIMATION_REPLACEMENTS => return Err(ApiError::TooManyAnimationReplacements),
            None => entries.push(entry),
        }
        self.roster.set_animation_replacements(key, entries);
        Ok(self.roster.reconcile_streaming())
    }

    /// Gives player or actor `key` the game's clip `lib`/`name` back, or with None every one it replaced.
    pub(crate) fn restore_animation(
        &mut self,
        key: EntityKey,
        clip: Option<(&str, &str)>,
    ) -> Result<Vec<Send>, ApiError> {
        if let Some((lib, name)) = clip {
            game_clip_ok(lib, name)?;
        }
        if self.roster_has_no(key) {
            return Err(gone(key));
        }
        let mut entries = self.roster.animation_replacements(key).to_vec();
        let before = entries.len();
        entries.retain(|e| {
            clip.is_some_and(|(lib, name)| !(e.lib.eq_ignore_ascii_case(lib) && e.name.eq_ignore_ascii_case(name)))
        });
        if entries.len() == before {
            return Ok(Vec::new());
        }
        self.roster.set_animation_replacements(key, entries);
        Ok(self.roster.reconcile_streaming())
    }

    /// The replacements of player or actor `key` as (`<lib>/<name>`, `<resource>.<block>/<clip>`); None when it is gone.
    pub(crate) fn replaced_animations(&self, key: EntityKey) -> Option<Vec<(String, String)>> {
        if self.roster_has_no(key) {
            return None;
        }
        Some(
            self.roster
                .animation_replacements(key)
                .iter()
                .filter_map(|e| {
                    let with = self.roster.resource_clip_name(e.block, e.clip)?;
                    Some((format!("{}/{}", e.lib, e.name), with))
                })
                .collect(),
        )
    }

    fn roster_has_no(&self, key: EntityKey) -> bool {
        matches!(key, EntityKey::Vehicle(_)) || self.roster.entity_model(key).is_none()
    }
}
