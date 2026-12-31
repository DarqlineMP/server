//! Routes the game event stream (ADR 0048) to the Lua resource host and collects the `Send`s that produces, in delivery
//! order; the server loop puts them on the wire.
//!
//! Every entry point ends with a delivery pass: the events of its step, and those its handlers raise, reach Lua in the
//! order the server committed them. A departed player's id is freed only once its `player_disconnect` was taken, so a
//! later `ClientHello` never gets an id whose departure Lua has not heard of.

use std::net::SocketAddr;

use tracing::{info, warn};

use crate::event::GameEvent;
use crate::event::{DisconnectReason, ServerEvent, SpectateLoss, SpectateTarget, VehicleJackRequest};
use crate::resource::ResourceHost;
use crate::session::{Hello, HelloGate, Send, Session};
use crate::text::name_str;

/// The console words the core answers. They route before any resource's console command, and `dlmp.add_console_command`
/// refuses them; the server binary's tests check that its console planes answer exactly these.
pub const CORE_CONSOLE_COMMANDS: &[&str] = &[
    "resource", "perf", "help", "status", "uptime", "version", "sver", "shutdown", "players", "password", "role",
];

/// At most this many events reach the resources in one delivery pass; the rest wait for the next pass in the same order.
/// Far above a busy step: only handlers that keep raising each other's events reach it, and they must not hold the server.
const EVENTS_PER_PASS: usize = 8192;

/// Before one inbound datagram is handled: what earlier passes left waiting.
pub fn before_packet(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let mut out = Vec::new();
    deliver(session, resources, &mut out);
    out
}

/// Before a hello is answered: what earlier passes left waiting, then `player_connecting` for a new connection the core
/// would admit, then the departure of the session it replaces (`Session::take_over`). Returns the `Send`s and whether the
/// hello may go on to `Session::client_hello`; a refused or closed connection never does, so it holds no slot.
pub fn admit(
    session: &mut Session,
    resources: &mut ResourceHost,
    hello: &Hello,
    from: SocketAddr,
) -> (Vec<Send>, bool) {
    // A departure still waiting holds its player's slot: it goes first, or a full server would refuse this hello.
    let mut out = Vec::new();
    deliver(session, resources, &mut out);
    let hello_name = &hello.name;
    let name = match session.hello_gate(hello, from) {
        HelloGate::Close(code) => {
            session.close(from, code);
            return (out, false);
        }
        HelloGate::Refuse(send) => {
            out.push(*send);
            return (out, false);
        }
        HelloGate::Gamemode(name) => name,
    };
    let (refusal, sends) = {
        let mut api = session.api();
        resources.with_api(&mut api, |host| host.dispatch_player_connecting(&name, from.ip()))
    };
    out.extend(sends);
    // A handler may have kicked: its `player_disconnect` must reach Lua before this connection can reuse the id.
    deliver(session, resources, &mut out);
    if refusal.refused {
        out.push(session.refuse_connecting(from, hello_name, refusal.reason.as_deref()));
        return (out, false);
    }
    // The configured auth resource is the only one who may let anybody in (ADR 0052): not running, nobody gets a slot.
    if session.auth_required() && !resources.auth_running() {
        out.push(session.refuse_auth_unavailable(from, hello_name));
        return (out, false);
    }
    // The session this hello replaces leaves last, once nothing can refuse the hello any more; its `player_disconnect`
    // goes before this connection takes a slot, which may be the one it frees. Behind a backlog over the pass limit the
    // departure would hold that slot past `client_hello`: the holder stays, and the hello gets `name_taken`.
    if !session.has_events() {
        out.extend(session.take_over(hello, from));
        deliver(session, resources, &mut out);
    }
    (out, true)
}

/// After one inbound packet was handled.
pub fn after_packet(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let mut out = Vec::new();
    deliver(session, resources, &mut out);
    out
}

/// Runs the resource timers due at the step time.
pub fn after_timers(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let now = session.now();
    let mut out = {
        let mut api = session.api();
        resources.with_api(&mut api, |host| host.tick_timers(now)).1
    };
    deliver(session, resources, &mut out);
    out
}

/// Server shutdown: every resource stops (`ResourceHost::stop_all`); what their stops send goes out before the exit.
pub fn shutdown(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let mut out = {
        let mut api = session.api();
        resources.with_api(&mut api, |host| host.stop_all()).1
    };
    deliver(session, resources, &mut out);
    out
}

/// Hands storage answers to the callbacks and tasks waiting for them, one at a time, each followed by a delivery pass
/// over the events waiting. A pass is bounded, so an event may still wait when the next answer runs (ADR 0068).
pub fn after_storage(
    session: &mut Session,
    resources: &mut ResourceHost,
    completions: Vec<crate::storage::Completion>,
) -> Vec<Send> {
    answers(session, resources, completions, |host, done| {
        host.deliver_storage(vec![done])
    })
}

/// Hands HTTP answers to the callbacks and tasks waiting for them, as `after_storage` does.
pub fn after_http(session: &mut Session, resources: &mut ResourceHost, done: Vec<crate::fetch::Done>) -> Vec<Send> {
    answers(session, resources, done, |host, done| host.deliver_http(vec![done]))
}

/// Hands the end of a model reload (ADR 0074) to the `dlmp.reload_models` call with `ticket`, as `after_storage` does.
pub fn after_model_reload(
    session: &mut Session,
    resources: &mut ResourceHost,
    ticket: u64,
    result: Result<Vec<String>, String>,
) -> Vec<Send> {
    answers(session, resources, vec![result], |host, result| {
        host.deliver_model_reload(ticket, result)
    })
}

fn answers<A>(
    session: &mut Session,
    resources: &mut ResourceHost,
    answers: Vec<A>,
    hand: impl Fn(&mut ResourceHost, A),
) -> Vec<Send> {
    let mut out = Vec::new();
    for answer in answers {
        dispatch(session, resources, &mut out, |host| hand(host, answer));
        deliver(session, resources, &mut out);
    }
    out
}

/// The password jobs that finished: their callbacks run, and what those raise is delivered.
pub fn after_secrets(
    session: &mut Session,
    resources: &mut ResourceHost,
    done: Vec<crate::secrets::Done>,
) -> Vec<Send> {
    let mut out = {
        let mut api = session.api();
        resources.with_api(&mut api, |host| host.deliver_secrets(done)).1
    };
    deliver(session, resources, &mut out);
    out
}

/// Commits the deaths the server counted whose victims sent no `DeathReport` in time, and routes them like reported ones.
pub fn death_deadlines(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let mut out = session.commit_due_deaths();
    deliver(session, resources, &mut out);
    out
}

/// Ends the offers whose time is up and calls their resources back.
pub fn offer_deadlines(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let mut out = session.expire_offers();
    deliver(session, resources, &mut out);
    out
}

/// A line of the local console for a resource, and what it sends; None when no resource holds it.
pub fn console_command(session: &mut Session, resources: &mut ResourceHost, line: &str) -> Option<Vec<Send>> {
    console_command_answer(session, resources, line, &crate::sdk::Issuer::Console).map(|(sends, _)| sends)
}

/// A console line of `issuer` for a resource, with the command's answer: what its handler printed, or the error it
/// failed with. The caller checked that the issuer may run it.
pub fn console_command_answer(
    session: &mut Session,
    resources: &mut ResourceHost,
    line: &str,
    issuer: &crate::sdk::Issuer,
) -> Option<(Vec<Send>, Result<String, String>)> {
    let (answer, mut out) = {
        let mut api = session.api();
        resources.with_api(&mut api, |host| host.run_console_command(line, issuer))
    };
    let answer = answer?;
    deliver(session, resources, &mut out);
    Some((out, answer))
}

/// After anything else that raised events: the tick (timeouts, streaming, crossings, hits no frame brought in), an
/// operator command.
pub fn lifecycle(session: &mut Session, resources: &mut ResourceHost) -> Vec<Send> {
    let mut out = Vec::new();
    deliver(session, resources, &mut out);
    out
}

// The delivery pass: takes the stream one event at a time, so a handler sees the state the events before it left, and
// what it raises follows in the same pass.
fn deliver(session: &mut Session, resources: &mut ResourceHost, out: &mut Vec<Send>) {
    session.observe_player_changes();
    for _ in 0..EVENTS_PER_PASS {
        let Some((raised, event)) = session.next_event() else {
            break;
        };
        resources.with_event_raised(raised, |resources| route(session, resources, event, out));
    }
    let backlogged = session.has_events();
    if session.note_event_backlog(backlogged) {
        warn!(
            "{EVENTS_PER_PASS} events in one pass, the rest wait for the next: handlers keep raising each other's events"
        );
    }
}

// Dispatches through the facade; what the handlers send goes out after what came before.
fn dispatch<R>(
    session: &mut Session,
    resources: &mut ResourceHost,
    out: &mut Vec<Send>,
    f: impl FnOnce(&mut ResourceHost) -> R,
) -> R {
    let mut api = session.api();
    let (result, sends) = resources.with_api(&mut api, f);
    if out.is_empty() {
        *out = sends;
    } else {
        out.extend(sends);
    }
    result
}

// One event to its handlers; a refusable one is resolved right after them.
fn route(session: &mut Session, resources: &mut ResourceHost, event: GameEvent, out: &mut Vec<Send>) {
    match event {
        GameEvent::Lifecycle(ServerEvent::PlayerConnected { id, name, skin }) => {
            info!(id = id.0, skin, name = %name_str(&name), "[LIFECYCLE] player connected");
        }
        GameEvent::Lifecycle(ServerEvent::PlayerDisconnected { id, reason }) => {
            info!(id = id.0, ?reason, "[LIFECYCLE] player disconnected");
            dispatch(session, resources, out, |host| {
                host.dispatch_player_disconnect(id, disconnect_reason_str(reason))
            });
        }
        GameEvent::Auth(pending) => dispatch(session, resources, out, |host| host.dispatch_player_auth(pending)),
        GameEvent::AuthIdentity(identity) => {
            dispatch(session, resources, out, |host| host.dispatch_auth_identity(identity))
        }
        GameEvent::AuthRequest(request) => {
            let (id, token, request_id) = (request.id, request.token, request.request_id);
            let refused = dispatch(session, resources, out, |host| host.dispatch_auth_request(request));
            if let Err(status) = refused {
                session.refuse_auth_request(id, token, request_id, status);
            }
        }
        GameEvent::AuthDisconnect(ended) => {
            dispatch(session, resources, out, |host| host.dispatch_auth_disconnect(ended))
        }
        GameEvent::Connect(id) => dispatch(session, resources, out, |host| host.dispatch_player_connect(id)),
        // `/rcon` belongs to the core: no handler sees it, and the server loop runs its line after the step (ADR 0132).
        // Any other command no handler consumes gets a notice back, sent outside the dispatch scope.
        GameEvent::Command(cmd) => {
            if let Some(line) = crate::console::player_console_line(&cmd.text) {
                session.queue_player_console(cmd.id, line);
            } else if !dispatch(session, resources, out, |host| host.dispatch_command(cmd.id, &cmd.text)) {
                let name = cmd.text.split_whitespace().next().unwrap_or("");
                match session.api().send_message(cmd.id, &format!("Unknown command: /{name}")) {
                    Ok(send) => out.push(send),
                    Err(e) => warn!("command reply: {e}"),
                }
            }
        }
        // A handler returning `false`, failing or timing out cancels the default broadcast; otherwise the line goes to
        // everyone attributed, outside the dispatch scope.
        GameEvent::Chat(chat) => {
            if !dispatch(session, resources, out, |host| {
                host.dispatch_player_chat(chat.id, &chat.text)
            }) {
                out.extend(session.api().broadcast_chat(chat.id, &chat.text));
            }
        }
        GameEvent::ActionInput(input) => dispatch(session, resources, out, |host| host.dispatch_player_action(&input)),
        // The callbacks of the resource that showed the dialog, menu or offer; another resource's show or a stop has taken
        // them back by then.
        GameEvent::DialogResponse(response) => {
            dispatch(session, resources, out, |host| host.dispatch_dialog_response(&response));
        }
        GameEvent::Menu(event) => dispatch(session, resources, out, |host| host.dispatch_menu_event(&event)),
        GameEvent::ViewReady(event) => dispatch(session, resources, out, |host| host.dispatch_view_ready(&event)),
        GameEvent::ViewClosed(event) => dispatch(session, resources, out, |host| host.dispatch_view_closed(&event)),
        GameEvent::ViewAction(event) => dispatch(session, resources, out, |host| host.dispatch_view_action(&event)),
        GameEvent::Offer(event) => dispatch(session, resources, out, |host| host.dispatch_offer_event(&event)),
        GameEvent::Redirect(event) => dispatch(session, resources, out, |host| host.dispatch_redirect_event(&event)),
        GameEvent::Edit(event) => dispatch(session, resources, out, |host| host.dispatch_edit_event(&event)),
        GameEvent::Studio(event) => dispatch(session, resources, out, |host| host.dispatch_studio_event(&event)),
        GameEvent::PickupTouch(touch) => {
            dispatch(session, resources, out, |host| host.dispatch_pickup_interact(&touch))
        }
        GameEvent::Damage(d) => dispatch(session, resources, out, |host| host.dispatch_player_damage(&d)),
        GameEvent::Death(d) => dispatch(session, resources, out, |host| host.dispatch_player_death(&d)),
        GameEvent::ActorDamage(d) => dispatch(session, resources, out, |host| host.dispatch_actor_damage(&d)),
        GameEvent::ActorDeath(d) => dispatch(session, resources, out, |host| host.dispatch_actor_death(&d)),
        GameEvent::Spawn(id) => dispatch(session, resources, out, |host| host.dispatch_player_spawn(id)),
        GameEvent::Pause(p) => dispatch(session, resources, out, |host| {
            host.dispatch_player_pause(p.player, p.paused)
        }),
        GameEvent::Voice(v) => dispatch(session, resources, out, |host| {
            host.dispatch_player_voice(v.player, v.speaking)
        }),
        GameEvent::VoiceChannel(change) => dispatch(session, resources, out, |host| {
            host.dispatch_voice_channel_event(&change)
        }),
        GameEvent::Waypoint(w) => dispatch(session, resources, out, |host| {
            host.dispatch_player_waypoint(w.player, w.pos)
        }),
        GameEvent::WeaponSwitch(s) => dispatch(session, resources, out, |host| {
            host.dispatch_player_weapon_switch(s.player, s.previous, s.current)
        }),
        // Without a handler nothing is dispatched: the keys of every player change all the time.
        GameEvent::KeyChange(change) => {
            if resources.has_event_handler("player_key_change") {
                dispatch(session, resources, out, |host| host.dispatch_player_key_change(&change));
            }
        }
        GameEvent::WeaponReload(r) => {
            dispatch(session, resources, out, |host| {
                host.dispatch_player_weapon_reload(r.player, r.weapon)
            });
        }
        GameEvent::WeaponFire(fire) => {
            dispatch(session, resources, out, |host| host.dispatch_player_weapon_fire(&fire))
        }
        GameEvent::ProjectileCreate(p) => dispatch(session, resources, out, |host| {
            host.dispatch_player_projectile_create(p.player, p.weapon)
        }),
        GameEvent::Suspicion(s) => dispatch(session, resources, out, |host| host.dispatch_player_suspicion(&s)),
        // A handler may kick a player a later change names, so each is checked right before its dispatch.
        GameEvent::StateChange(change) => {
            if session.api().player(change.player).is_some() {
                dispatch(session, resources, out, |host| {
                    host.dispatch_player_state_change(&change)
                });
            }
        }
        GameEvent::InteriorChange(change) => {
            if session.api().player(change.player).is_some() {
                dispatch(session, resources, out, |host| {
                    host.dispatch_player_interior_change(&change)
                });
            }
        }
        GameEvent::RoleChange(change) => {
            if session.api().player(change.player).is_some() {
                dispatch(session, resources, out, |host| {
                    host.dispatch_player_role_change(&change)
                });
            }
        }
        GameEvent::Audit(entry) => dispatch(session, resources, out, |host| host.dispatch_audit(&entry)),
        GameEvent::StealthKill(r) => {
            let refused = dispatch(session, resources, out, |host| host.dispatch_player_stealth_kill(&r));
            out.extend(session.api().resolve_stealth_kill(r, !refused));
        }
        GameEvent::SatchelDetonation(r) => {
            let refused = dispatch(session, resources, out, |host| {
                host.dispatch_player_detonate_satchels(&r)
            });
            out.extend(session.api().resolve_satchel_detonation(r, !refused));
        }
        // `vehicle_start_enter`, then for a jack `vehicle_jack` unless refused already, then the resolution.
        GameEvent::VehicleEnter(r) => {
            let refused = dispatch(session, resources, out, |host| {
                host.dispatch_vehicle_start_enter(&r)
                    || r.jacked.is_some_and(|victim| {
                        host.dispatch_vehicle_jack(&VehicleJackRequest {
                            vehicle: r.vehicle,
                            jacker: r.player,
                            victim,
                        })
                    })
            });
            out.extend(session.api().resolve_vehicle_enter(r, !refused));
        }
        GameEvent::VehicleChange(change) => {
            dispatch(session, resources, out, |host| {
                host.dispatch_player_vehicle_change(&change)
            });
        }
        GameEvent::VehicleDeath(death) => dispatch(session, resources, out, |host| host.dispatch_vehicle_death(&death)),
        GameEvent::VehicleDamage(change) => {
            dispatch(session, resources, out, |host| host.dispatch_vehicle_damage(&change));
        }
        // A control no handler refused is applied like a gamemode change.
        GameEvent::VehicleControl(r) => {
            if !dispatch(session, resources, out, |host| host.dispatch_vehicle_control(&r)) {
                match session.api().set_vehicle_param(r.vehicle, r.param, r.on) {
                    Ok(sends) => out.extend(sends),
                    Err(e) => warn!("vehicle control of player {} not applied: {e}", r.player.0),
                }
            }
        }
        GameEvent::VehicleRespawn(vehicle) => {
            dispatch(session, resources, out, |host| host.dispatch_vehicle_respawn(vehicle));
        }
        GameEvent::VehicleSyncer(change) => {
            dispatch(session, resources, out, |host| host.dispatch_vehicle_syncer(&change));
        }
        GameEvent::RemoteEnter(r) => {
            let refused = dispatch(session, resources, out, |host| host.dispatch_player_remote_enter(&r));
            out.extend(session.api().resolve_remote_enter(r, !refused));
        }
        GameEvent::RemoteExit(exit) => {
            dispatch(session, resources, out, |host| host.dispatch_player_remote_exit(&exit))
        }
        GameEvent::TrailerHitch(r) => {
            let refused = dispatch(session, resources, out, |host| host.dispatch_trailer_attach(&r));
            out.extend(session.api().resolve_trailer_hitch(r, !refused));
        }
        GameEvent::TrailerUnhitch(u) => dispatch(session, resources, out, |host| host.dispatch_trailer_detach(&u)),
        GameEvent::WinchLift(r) => {
            let refused = dispatch(session, resources, out, |host| host.dispatch_winch_attach(&r));
            out.extend(session.api().resolve_winch_lift(r, !refused));
        }
        GameEvent::Shop(r) => {
            // A handler of an event before it may have shut the shop or taken the vehicle away.
            let refused = !session.api().shop_request_holds(&r)
                || dispatch(session, resources, out, |host| host.dispatch_shop(&r));
            out.extend(session.api().resolve_shop(r, !refused));
        }
        GameEvent::ModShopLeave(leave) => {
            dispatch(session, resources, out, |host| host.dispatch_mod_shop_leave(&leave))
        }
        GameEvent::EntranceUse(r) => {
            let refused = !session.api().entrance_use_holds(&r)
                || dispatch(session, resources, out, |host| host.dispatch_player_use_entrance(&r));
            out.extend(session.api().resolve_entrance_use(r, !refused));
        }
        GameEvent::WinchRelease(r) => dispatch(session, resources, out, |host| host.dispatch_winch_detach(&r)),
        // A handler may start another spectate or kick a player a later loss names, so each is checked right before its
        // dispatch.
        GameEvent::SpectateLoss(loss) => {
            let api = session.api();
            if api.player(loss.player).is_none() {
                return;
            }
            let loss = SpectateLoss {
                target: loss.target.filter(|&target| match target {
                    SpectateTarget::Player(id) => api.player(id).is_some(),
                    SpectateTarget::Vehicle(id) => api.vehicle(id).is_some(),
                }),
                ..loss
            };
            dispatch(session, resources, out, |host| host.dispatch_spectate_lost(&loss));
        }
        // Without a handler nothing is dispatched: a join alone changes two sets per player.
        GameEvent::PlayerStream(change) => {
            let event = if change.shown {
                "player_stream_in"
            } else {
                "player_stream_out"
            };
            let api = session.api();
            if !resources.has_event_handler(event)
                || api.player(change.player).is_none()
                || api.player(change.for_player).is_none()
            {
                return;
            }
            dispatch(session, resources, out, |host| {
                host.dispatch_player_stream(event, change)
            });
        }
        GameEvent::Checkpoint(event) => {
            dispatch(session, resources, out, |host| host.dispatch_checkpoint_event(&event))
        }
        GameEvent::WorldMarker(event) => {
            dispatch(session, resources, out, |host| host.dispatch_world_marker_event(&event))
        }
        GameEvent::Colshape(event) => dispatch(session, resources, out, |host| host.dispatch_colshape_event(&event)),
        GameEvent::ObjectMoveEnd(object) => {
            dispatch(session, resources, out, |host| host.dispatch_object_move_end(object));
        }
    }
}

// The `player_disconnect` reason string handed to Lua (mirrors the DisconnectReason variants).
fn disconnect_reason_str(reason: DisconnectReason) -> &'static str {
    match reason {
        DisconnectReason::Quit => "quit",
        DisconnectReason::Timeout => "timeout",
        DisconnectReason::Kicked => "kicked",
        DisconnectReason::Overflow => "overflow",
        DisconnectReason::Replaced => "replaced",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::net::SocketAddr;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use crate::ids::PlayerId;
    use crate::protocol::{Inbound, PROTOCOL_VERSION};
    use crate::test_support::{Harness, addr, connect_as, hello_proving, name_field};

    fn press(session: &mut Session, a: SocketAddr, event_id: u32, action_id: u32) {
        session.handle(
            Inbound::ActionInput {
                event_id,
                action_id,
                pressed: true,
            },
            a,
        );
    }

    fn name_of(session: &mut Session, id: u32) -> String {
        name_str(&session.api().player(PlayerId(id)).expect("player").name)
    }

    // Starts `script` with a `probe(text)` log; `player_disconnect` handlers log whom their handle names when they run,
    // so one that ran after the id was reused would name the newcomer instead of nil.
    fn start(h: &mut Harness, script: &str) -> Rc<RefCell<Vec<String>>> {
        let log = Rc::new(RefCell::new(Vec::new()));
        let probe_log = log.clone();
        let (started, _sends) = h.run_in_dispatch(|host| {
            host.start_resource("t", vec![("server.lua".into(), script.into())], move |lua| {
                let l = probe_log.clone();
                let probe = lua
                    .create_function(move |_, s: String| {
                        l.borrow_mut().push(s);
                        Ok(())
                    })
                    .expect("create probe");
                lua.globals().set("probe", probe).expect("set probe");
            })
        });
        started.expect("resource must start");
        log
    }

    #[test]
    fn the_events_of_a_pass_reach_lua_in_the_order_they_were_raised() {
        let mut h = Harness::new();
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                probe("disconnect " .. p:id())
            end)
            dlmp.add_event_handler("vehicle_respawn", dlmp.root, function()
                probe("respawn")
            end)
            dlmp.set_timer(50, 1, function()
                local v = dlmp.create_vehicle({ model = 411, x = 0, y = 0, z = 3 })
                dlmp.get_player(0):kick("bye")
                dlmp.respawn_vehicle(v)
            end)
            "#,
        );
        connect_as(&mut h.session, addr(1), name_field("first")); // id 0
        after_packet(&mut h.session, &mut h.host);
        h.session.advance(Duration::from_millis(60));
        after_timers(&mut h.session, &mut h.host);
        assert_eq!(*log.borrow(), vec!["disconnect 0", "respawn"], "the kick came first");
    }

    #[test]
    fn handlers_that_keep_raising_each_others_events_hold_one_pass_to_its_limit() {
        let mut h = Harness::new();
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("vehicle_respawn", dlmp.root, function(v)
                probe("respawn")
                dlmp.respawn_vehicle(v)
            end)
            dlmp.set_timer(50, 1, function()
                dlmp.respawn_vehicle(dlmp.create_vehicle({ model = 411, x = 0, y = 0, z = 3 }))
            end)
            "#,
        );
        h.session.advance(Duration::from_millis(60));
        after_timers(&mut h.session, &mut h.host);
        assert_eq!(log.borrow().len(), EVENTS_PER_PASS);
        assert!(h.session.has_events(), "the chain waits for the next pass");
        after_packet(&mut h.session, &mut h.host);
        assert_eq!(log.borrow().len(), 2 * EVENTS_PER_PASS, "and goes on in it");
    }

    #[test]
    fn a_rejoin_of_the_same_device_hears_its_old_session_leave_and_takes_its_slot_on_a_full_server() {
        let mut h = Harness::new();
        h.session.set_identity(crate::identity::Identity::from_seed([0x42; 32]));
        h.session.set_max_players(1);
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
                probe("connecting " .. name)
            end)
            dlmp.add_event_handler("player_connect", dlmp.root, function(p)
                probe("connect " .. p:id() .. " " .. p:name())
            end)
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p, reason)
                probe("disconnect " .. p:id() .. " " .. reason)
            end)
            "#,
        );
        let hello = hello_proving(&h.session, name_field("neo"), 0x33);
        for from in [addr(1), addr(2)] {
            let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, from);
            assert!(admitted);
            h.session.client_hello(&hello, from);
            after_packet(&mut h.session, &mut h.host);
        }
        assert_eq!(
            *log.borrow(),
            vec![
                "connecting neo",
                "connect 0 neo",
                "connecting neo",
                "disconnect 0 replaced",
                "connect 0 neo"
            ]
        );
    }

    #[test]
    fn a_player_handle_reads_the_address_of_its_own_connection_until_it_leaves() {
        let mut h = Harness::new();
        h.session.set_identity(crate::identity::Identity::from_seed([0x42; 32]));
        let log = start(
            &mut h,
            r#"
            local held
            local function ip_of(p)
                local ip, err = p:ip()
                return tostring(ip) .. ", " .. tostring(err)
            end
            dlmp.add_event_handler("player_connecting", dlmp.root, function(_, ip)
                probe("connecting " .. ip)
            end)
            dlmp.add_event_handler("player_connect", dlmp.root, function(p)
                probe("connect " .. ip_of(p) .. " held " .. ip_of(held or p))
                held = held or p
            end)
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p, reason)
                probe("disconnect " .. reason .. " " .. ip_of(p))
            end)
            "#,
        );
        let hello = hello_proving(&h.session, name_field("neo"), 0x33);
        for from in ["127.0.0.2:5555", "127.0.0.3:5555"] {
            let from: SocketAddr = from.parse().expect("addr");
            let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, from);
            assert!(admitted);
            h.session.client_hello(&hello, from);
            after_packet(&mut h.session, &mut h.host);
        }
        assert_eq!(
            *log.borrow(),
            vec![
                "connecting 127.0.0.2",
                "connect 127.0.0.2, nil held 127.0.0.2, nil",
                "connecting 127.0.0.3",
                "disconnect replaced nil, player 0 not found",
                "connect 127.0.0.3, nil held nil, player 0 not found",
            ]
        );
    }

    #[test]
    fn a_rejoin_the_gamemode_refuses_leaves_the_old_session_in_place() {
        let mut h = Harness::new();
        h.session.set_identity(crate::identity::Identity::from_seed([0x42; 32]));
        let log = start(
            &mut h,
            r#"
            local seen = 0
            dlmp.add_event_handler("player_connecting", dlmp.root, function()
                seen = seen + 1
                return seen == 1
            end)
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p, reason)
                probe("disconnect " .. p:id() .. " " .. reason)
            end)
            "#,
        );
        let hello = hello_proving(&h.session, name_field("neo"), 0x33);
        let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, addr(1));
        assert!(admitted);
        h.session.client_hello(&hello, addr(1));
        after_packet(&mut h.session, &mut h.host);

        let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, addr(2));
        assert!(!admitted);
        assert!(log.borrow().is_empty(), "nobody left");
        assert_eq!(name_of(&mut h.session, 0), "neo");
    }

    #[test]
    fn a_rejoin_behind_an_event_backlog_leaves_the_old_session_and_gets_name_taken() {
        let mut h = Harness::new();
        h.session.set_identity(crate::identity::Identity::from_seed([0x42; 32]));
        h.session.set_max_players(1);
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p, reason)
                probe("disconnect " .. p:id() .. " " .. reason)
            end)
            dlmp.add_event_handler("vehicle_respawn", dlmp.root, function(v)
                dlmp.respawn_vehicle(v)
            end)
            dlmp.set_timer(50, 1, function()
                dlmp.respawn_vehicle(dlmp.create_vehicle({ model = 411, x = 0, y = 0, z = 3 }))
            end)
            "#,
        );
        let hello = hello_proving(&h.session, name_field("neo"), 0x33);
        let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, addr(1));
        assert!(admitted);
        h.session.client_hello(&hello, addr(1));
        after_packet(&mut h.session, &mut h.host);
        h.session.advance(Duration::from_millis(60));
        after_timers(&mut h.session, &mut h.host);
        assert!(h.session.has_events(), "the chain never ends");

        let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, addr(2));
        assert!(admitted);
        let answer = h.session.client_hello(&hello, addr(2));
        assert!(
            matches!(
                answer.first().map(|s| &s.packet),
                Some(crate::protocol::Outbound::ConnectReject {
                    reason: crate::protocol::ConnectRefusal::NameTaken,
                    ..
                })
            ),
            "{answer:?}"
        );
        assert!(log.borrow().is_empty(), "nobody left");
        assert_eq!(name_of(&mut h.session, 0), "neo");
    }

    #[test]
    fn a_hello_first_hears_a_departure_an_earlier_pass_left_waiting_and_takes_its_id() {
        let mut h = Harness::new();
        let log = start(
            &mut h,
            &format!(
                r#"
            local respawns = 0
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                probe("disconnect " .. p:id())
            end)
            dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
                probe("connecting " .. name)
            end)
            dlmp.add_event_handler("vehicle_respawn", dlmp.root, function(v)
                respawns = respawns + 1
                if respawns < {EVENTS_PER_PASS} then
                    dlmp.respawn_vehicle(v)
                else
                    dlmp.get_player(0):kick("bye")
                end
            end)
            dlmp.set_timer(50, 1, function()
                dlmp.respawn_vehicle(dlmp.create_vehicle({{ model = 411, x = 0, y = 0, z = 3 }}))
            end)
            "#
            ),
        );
        connect_as(&mut h.session, addr(1), name_field("first")); // id 0
        connect_as(&mut h.session, addr(2), name_field("second")); // id 1
        after_packet(&mut h.session, &mut h.host);
        log.borrow_mut().clear();
        h.session.advance(Duration::from_millis(60));
        after_timers(&mut h.session, &mut h.host);
        assert!(log.borrow().is_empty(), "the kick waits behind the pass limit");

        // On a full server the waiting departure is what frees the slot this hello needs.
        let newcomer = addr(3);
        let hello = crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: name_field("third"),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        };
        let (_, admitted) = admit(&mut h.session, &mut h.host, &hello, newcomer);
        assert!(admitted);
        assert_eq!(
            *log.borrow(),
            vec!["disconnect 0", "connecting third"],
            "the departure goes first"
        );
        h.session.client_hello(&hello, newcomer);
        assert_eq!(name_of(&mut h.session, 0), "third");
    }

    #[test]
    fn a_kick_from_a_timer_and_its_chain_reach_player_disconnect_before_the_id_is_reused() {
        let mut h = Harness::new();
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p, reason)
                probe(p:id() .. " " .. reason .. " " .. tostring(p:name()))
                if p:id() == 0 then
                    dlmp.get_player(1):kick("chain")
                end
            end)
            dlmp.set_timer(50, 1, function()
                dlmp.get_player(0):kick("bye")
            end)
            "#,
        );
        connect_as(&mut h.session, addr(1), name_field("first")); // id 0
        connect_as(&mut h.session, addr(2), name_field("second")); // id 1
        after_packet(&mut h.session, &mut h.host);

        h.session.advance(Duration::from_millis(60));
        after_timers(&mut h.session, &mut h.host);
        assert_eq!(*log.borrow(), vec!["0 kicked nil", "1 kicked nil"]);

        // The freed id goes to the next connection; nothing is left to reach it as the kicked player.
        connect_as(&mut h.session, addr(3), name_field("third"));
        assert_eq!(name_of(&mut h.session, 0), "third");
        after_packet(&mut h.session, &mut h.host);
        assert_eq!(log.borrow().len(), 2);
    }

    #[test]
    fn a_release_that_kicks_ends_its_players_queue_and_the_rest_settle_in_the_same_pass() {
        let mut h = Harness::new();
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                probe("gone " .. p:id())
            end)
            dlmp.add_event_handler("player_action", dlmp.root, function(p, name, pressed)
                if not pressed then
                    probe(p:id() .. " " .. name)
                end
                if name == "a" and not pressed then
                    dlmp.unregister_action("b")
                    p:kick("bye")
                end
            end)
            dlmp.set_timer(50, 1, function()
                dlmp.register_action("a", "", nil)
                dlmp.register_action("b", "", nil)
            end)
            dlmp.set_timer(100, 1, function()
                dlmp.unregister_action("a")
            end)
            "#,
        );
        connect_as(&mut h.session, addr(1), name_field("first")); // id 0
        connect_as(&mut h.session, addr(2), name_field("second")); // id 1
        after_packet(&mut h.session, &mut h.host);
        let start_at = h.session.now();
        h.session.set_now(start_at + Duration::from_millis(60));
        after_timers(&mut h.session, &mut h.host);

        press(&mut h.session, addr(1), 1, 1); // a
        press(&mut h.session, addr(1), 2, 2); // b
        press(&mut h.session, addr(2), 1, 2); // b
        after_packet(&mut h.session, &mut h.host);

        h.session.set_now(start_at + Duration::from_millis(110));
        after_timers(&mut h.session, &mut h.host);
        assert_eq!(
            *log.borrow(),
            vec!["0 a", "1 b", "gone 0"],
            "the kicked player's b never fires, the other's fires before the pass ends"
        );

        connect_as(&mut h.session, addr(3), name_field("third"));
        assert_eq!(name_of(&mut h.session, 0), "third");
        after_packet(&mut h.session, &mut h.host);
        assert_eq!(log.borrow().len(), 3, "the reused id inherits nothing");
    }

    #[test]
    fn a_kick_from_an_event_handler_reaches_player_disconnect_in_the_same_packet_pass() {
        let mut h = Harness::new();
        let log = start(
            &mut h,
            r#"
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p, reason)
                probe(p:id() .. " " .. reason .. " " .. tostring(p:name()))
            end)
            dlmp.add_event_handler("player_connect", dlmp.root, function(p)
                if p:id() == 1 then
                    dlmp.get_player(0):kick("bye")
                end
            end)
            "#,
        );
        connect_as(&mut h.session, addr(1), name_field("first")); // id 0
        after_packet(&mut h.session, &mut h.host);
        connect_as(&mut h.session, addr(2), name_field("second")); // id 1: its connect kicks id 0
        after_packet(&mut h.session, &mut h.host);
        assert_eq!(*log.borrow(), vec!["0 kicked nil"]);

        connect_as(&mut h.session, addr(3), name_field("third"));
        assert_eq!(name_of(&mut h.session, 0), "third");
        after_packet(&mut h.session, &mut h.host);
        assert_eq!(log.borrow().len(), 1);
    }
}
