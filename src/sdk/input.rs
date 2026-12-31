//! Input actions: server actions, platform action keys and action prompts (ADR 0037).

use crate::hud::{HudOwner, HudTarget};
use crate::ids::PlayerId;
use crate::input_actions;
use crate::input_actions::PlatformAction;
use crate::send::Send;

use super::ServerApi;
use super::error::ApiError;
use super::hud::hud_text;

impl ServerApi<'_> {
    /// Declares a script action on every client; a newcomer gets it on connect. The player picks the key, the server only
    /// hears the action fire.
    pub fn register_action(
        &mut self,
        name: &str,
        description: &str,
        default_key: Option<input_actions::Chord>,
    ) -> Result<Vec<Send>, ApiError> {
        if !input_actions::name_is_valid(name) {
            return Err(ApiError::InvalidActionName);
        }
        if !input_actions::description_is_valid(description) {
            return Err(ApiError::InvalidActionDescription);
        }
        if self.roster.input_actions().iter().any(|a| a.name == name) {
            return Err(ApiError::ActionExists);
        }
        if self.roster.input_actions().len() >= input_actions::MAX_INPUT_ACTIONS {
            return Err(ApiError::TooManyActions);
        }
        let chord = default_key.unwrap_or_default();
        if default_key.is_some() && !self.server_chord_is_free(chord) {
            return Err(ApiError::ActionKeyTaken);
        }
        Ok(self
            .roster
            .declare_input_action(name, description, chord.key, chord.mods))
    }

    /// Takes a declared action back from every client.
    pub fn unregister_action(&mut self, name: &str) -> Result<Vec<Send>, ApiError> {
        if !self.roster.input_actions().iter().any(|a| a.name == name) {
            return Err(ApiError::ActionNotFound);
        }
        Ok(self.roster.remove_input_action(name))
    }

    /// Moves the default key of a platform action, or turns the action off (`None`). The action's own stock key is
    /// refused only while a script action has it; a player's own choice of key stays theirs.
    pub fn set_platform_action_key(&mut self, action: PlatformAction, key: Option<u8>) -> Result<Vec<Send>, ApiError> {
        let slot = action as usize;
        let mut keys = self.roster.platform_keys();
        if keys[slot] == key.unwrap_or(0) {
            return Ok(vec![]);
        }
        if let Some(key) = key {
            let chord = input_actions::Chord::plain(key);
            let free = if key == action.stock_key() {
                !self.is_declared_default(chord)
            } else {
                PlatformAction::with_stock_key(chord).is_none() && self.server_chord_is_free(chord)
            };
            if !free {
                return Err(ApiError::ActionKeyTaken);
            }
        }
        keys[slot] = key.unwrap_or(0);
        Ok(self.roster.set_platform_keys(keys))
    }

    /// Puts a platform action back on its stock key; refused while a script action has that key.
    pub fn reset_platform_action_key(&mut self, action: PlatformAction) -> Result<Vec<Send>, ApiError> {
        self.set_platform_action_key(action, Some(action.stock_key()))
    }

    // Free for a script action: neither the client's nor the game's, nor another action's default right now. The stock
    // key of a moved or turned-off platform action is free; whose resource may take it is the caller's to check. A chord
    // with modifiers is nobody's stock key: the core and the game read plain keys.
    fn server_chord_is_free(&self, chord: input_actions::Chord) -> bool {
        let plain_is_free = chord.mods != 0
            || (!self.roster.platform_keys().contains(&chord.key)
                && (PlatformAction::with_stock_key(chord).is_some()
                    || input_actions::key_is_free_for_server(chord.key)));
        plain_is_free && crate::protocol::key_is_bindable(chord.key) && !self.is_declared_default(chord)
    }

    fn is_declared_default(&self, chord: input_actions::Chord) -> bool {
        self.roster
            .input_actions()
            .iter()
            .any(|a| a.default_key == chord.key && a.default_mods == chord.mods)
    }

    /// Shows one player the prompt of a declared action in its one slot, replacing the last. The client adds the key the
    /// player has for the action; the press comes through `player_action` as any other.
    pub fn show_action_prompt(
        &mut self,
        id: PlayerId,
        owner: HudOwner,
        action: &str,
        text: &str,
    ) -> Result<Vec<Send>, ApiError> {
        let action_id = self
            .roster
            .input_actions()
            .iter()
            .find(|a| a.name == action)
            .map(|a| a.id)
            .ok_or(ApiError::ActionNotFound)?;
        let text = hud_text(text)?;
        if text[0] == 0 {
            return Err(ApiError::InvalidHud("empty action prompt"));
        }
        self.write_hud(HudTarget::Player(id.0), |state, _| {
            state.show_action_prompt(owner, action_id, text)
        })
    }

    /// Hides the player's prompt; with `action`, only a prompt of that action, so a caller does not take down the
    /// prompt another resource has shown since.
    pub fn hide_action_prompt(&mut self, id: PlayerId, action: Option<&str>) -> Result<Vec<Send>, ApiError> {
        let Some(action) = action else {
            return self.write_hud(HudTarget::Player(id.0), |state, _| state.hide_action_prompt());
        };
        let action_id = self
            .roster
            .input_actions()
            .iter()
            .find(|a| a.name == action)
            .map(|a| a.id)
            .ok_or(ApiError::ActionNotFound)?;
        self.write_hud(HudTarget::Player(id.0), |state, _| {
            state.hide_action_prompt_of(action_id)
        })
    }
}
