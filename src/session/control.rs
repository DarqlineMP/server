//! The control channel's side of the session: what its connections bring is decided against the game connections here,
//! auth requests join the event stream and everything else waits for the server loop.

use dlmp_control::wire::{OperatorReply, Status};

use crate::control::plane::{Game, GameBinding};
use crate::control::{Input, Operator, Output, SessionKey};
use crate::event::{AuthRequestEvent, GameEvent};
use crate::ids::PlayerId;
use crate::protocol::SERVER_KEY_LEN;
use crate::roster::Roster;

use super::Session;

struct View<'a> {
    roster: &'a Roster,
    server_key: [u8; SERVER_KEY_LEN],
    auth: bool,
}

impl Game for View<'_> {
    fn binding(&self, player_id: u32) -> Option<GameBinding> {
        self.roster.control_binding(player_id)
    }

    fn auth_configured(&self) -> bool {
        self.auth
    }

    fn server_key(&self) -> [u8; SERVER_KEY_LEN] {
        self.server_key
    }
}

impl Session {
    /// The TCP port of the control channel that `ServerHello` announces (the server config's). Panics on 0.
    pub fn set_control_port(&mut self, port: u16) {
        assert_ne!(port, 0, "the control port is 1..65535");
        self.control_port = port;
    }

    /// The operators of the server config: who may open the channel's operator role.
    pub fn set_operators(&mut self, operators: Vec<Operator>) {
        self.control.plane.set_operators(operators);
    }

    /// Takes what a control channel connection brought, at the step time.
    pub fn control_input(&mut self, input: Input) {
        let now = self.roster.now();
        let view = View {
            roster: &self.roster,
            server_key: self.identity.public_key(),
            auth: self.auth_timeout.is_some(),
        };
        let out = self.control.plane.input(now, input, &view);
        self.absorb_control(out);
    }

    pub(super) fn control_tick(&mut self) {
        let now = self.roster.now();
        let view = View {
            roster: &self.roster,
            server_key: self.identity.public_key(),
            auth: self.auth_timeout.is_some(),
        };
        let out = self.control.plane.tick(now, &view);
        self.absorb_control(out);
    }

    // An auth request goes to the auth resource through the event stream, in order with the game's events.
    fn absorb_control(&mut self, out: Vec<Output>) {
        for output in out {
            match output {
                Output::Auth(call) => {
                    let address = self
                        .roster
                        .pending(call.id, call.token)
                        .map(|p| p.addr)
                        .or_else(|| self.roster.addr_of(call.id))
                        .map(|addr| addr.ip())
                        .filter(|&ip| crate::tcp::limited(ip, self.roster.limit_local()))
                        .map(crate::tcp::peer_key);
                    self.roster.push_event(GameEvent::AuthRequest(AuthRequestEvent {
                        id: PlayerId(call.id),
                        token: call.token,
                        request_id: call.request_id,
                        view: call.request.view_id,
                        action: call.request.action,
                        fields: call.request.fields,
                        address,
                    }));
                }
                other => self.control.out.push(other),
            }
        }
    }

    /// What the channel decided since the last call: frames to write, connections to close, console lines to run.
    pub fn take_control_output(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.control.out)
    }

    /// The console's answer to an operator's line.
    pub fn complete_operator_request(&mut self, session: SessionKey, request_id: u32, reply: &OperatorReply) {
        let (_, out) = self.control.plane.complete(session, request_id, reply.encode());
        self.control.out.extend(out);
    }

    /// Ends an operator's line the console will not run, with the reason as its status.
    pub fn refuse_operator_request(&mut self, session: SessionKey, request_id: u32, status: Status) {
        let out = self.control.plane.fail(session, request_id, status);
        self.control.out.extend(out);
    }

    /// Ends an auth request the auth resource will not answer, with the reason as its status.
    pub fn refuse_auth_request(&mut self, id: PlayerId, token: u32, request_id: u32, status: Status) {
        let key = SessionKey::Player { id: id.0, token };
        let out = self.control.plane.fail(key, request_id, status);
        self.control.out.extend(out);
    }

    /// Tells every control channel connection that the server stops.
    pub fn stop_control(&mut self) {
        let out = self.control.plane.shutdown();
        self.control.out.extend(out);
    }
}
