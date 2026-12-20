//! Input actions the gamemode declares and the presses it hears.

use super::*;

/// A script action a resource declared, server-wide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InputAction {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) default_key: u8,
    pub(crate) default_mods: u8,
}

impl InputAction {
    pub(super) fn declare(&self, event_id: u32) -> Outbound {
        let mut name = [0u8; ACTION_NAME_LEN];
        name[..self.name.len()].copy_from_slice(self.name.as_bytes());
        let mut description = [0u8; ACTION_DESCRIPTION_LEN];
        description[..self.description.len()].copy_from_slice(self.description.as_bytes());
        Outbound::ActionDeclare {
            event_id,
            action_id: self.id,
            default_key: self.default_key,
            default_mods: self.default_mods,
            name,
            description,
        }
    }
}

/// Why an `ActionInput` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionInputError {
    NotDeclared,
    /// The same edge twice: a press and a release alternate.
    Repeated,
}

impl Roster {
    pub(crate) fn input_actions(&self) -> &[InputAction] {
        &self.input_actions
    }

    pub(crate) fn platform_keys(&self) -> [u8; PLATFORM_ACTIONS] {
        self.platform_keys
    }

    /// Declares a script action (validated by the facade) to everyone.
    pub(crate) fn declare_input_action(
        &mut self,
        name: &str,
        description: &str,
        default_key: u8,
        default_mods: u8,
    ) -> Vec<Send> {
        let action = InputAction {
            id: self.next_input_action,
            name: name.to_owned(),
            description: description.to_owned(),
            default_key,
            default_mods,
        };
        self.next_input_action += 1;
        let now = self.now;
        let sends = self
            .clients
            .iter_mut()
            .filter_map(|(&addr, c)| {
                let pkt = c.reliable.enqueue_critical(now, |event_id| action.declare(event_id))?;
                Some(Send::one(addr, pkt))
            })
            .collect();
        self.input_actions.push(action);
        sends
    }

    /// Takes a declared action back from everyone, wherever its key is. A press still on the way is refused by its id;
    /// whoever held the action gets a release in the event stream, as the client will not send one.
    pub(crate) fn remove_input_action(&mut self, name: &str) -> Vec<Send> {
        let Some(at) = self.input_actions.iter().position(|a| a.name == name) else {
            return vec![];
        };
        let action_id = self.input_actions.remove(at).id;
        let now = self.now;
        let mut sends = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            if c.actions_down.remove(&action_id) {
                self.events.push(
                    self.now,
                    GameEvent::ActionInput(PlayerActionInput {
                        player: PlayerId(c.player.id),
                        name: name.to_owned(),
                        pressed: false,
                        from_client: false,
                    }),
                );
            }
            let prompt = c.hud.hide_action_prompt_of(action_id);
            enqueue_hud(addr, c, prompt, now, &mut sends);
            let removed = c
                .reliable
                .enqueue_critical(now, |event_id| Outbound::ActionRemove { event_id, action_id });
            sends.extend(removed.map(|pkt| Send::one(addr, pkt)));
        }
        sends
    }

    /// Stores the platform default keys (validated by the facade) and sends them to everyone.
    pub(crate) fn set_platform_keys(&mut self, keys: [u8; PLATFORM_ACTIONS]) -> Vec<Send> {
        self.platform_keys = keys;
        let now = self.now;
        self.clients
            .iter_mut()
            .filter_map(|(&addr, c)| {
                let pkt = c
                    .reliable
                    .enqueue_critical(now, |event_id| Outbound::PlatformKeys { event_id, keys })?;
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// What one player needs after its connect: changed platform keys and every declared action. A client starts at the
    /// default platform keys and no actions.
    pub(crate) fn send_input_actions(&mut self, id: u32) -> Vec<Send> {
        let keys = self.platform_keys;
        let actions = &self.input_actions;
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return vec![];
        };
        let mut out = Vec::new();
        if keys != DEFAULT_PLATFORM_KEYS
            && let Some(pkt) = c
                .reliable
                .enqueue_critical(now, |event_id| Outbound::PlatformKeys { event_id, keys })
        {
            out.push(Send::one(addr, pkt));
        }
        for action in actions {
            if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| action.declare(event_id)) {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// Queues a press or release of a declared action from `addr`, or says why it was dropped.
    pub(crate) fn accept_action_input(
        &mut self,
        addr: SocketAddr,
        action_id: u32,
        pressed: bool,
    ) -> Result<(), ActionInputError> {
        let action = self
            .input_actions
            .iter()
            .find(|a| a.id == action_id)
            .ok_or(ActionInputError::NotDeclared)?;
        let c = self.clients.get_mut(&addr).ok_or(ActionInputError::NotDeclared)?;
        let alternated = if pressed {
            c.actions_down.insert(action_id)
        } else {
            c.actions_down.remove(&action_id)
        };
        if !alternated {
            return Err(ActionInputError::Repeated);
        }
        self.events.push(
            self.now,
            GameEvent::ActionInput(PlayerActionInput {
                player: PlayerId(c.player.id),
                name: action.name.clone(),
                pressed,
                from_client: true,
            }),
        );
        Ok(())
    }
}
