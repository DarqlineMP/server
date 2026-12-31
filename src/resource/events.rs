//! The game event stream into Lua: built-in events by element and priority, refusable requests, commands and the
//! console. See docs/adr/0048-game-event-stream.md.

use super::*;
use crate::event::{ActorDamage, ActorDeath, PlayerDamage, PlayerDeath, PlayerRoleChange, RedirectEvent};
use crate::resource::bindings::entrance_table;
use crate::resource::handles::{LuaActor, LuaWorldWeapon};
use crate::sdk::{ActorId, EntranceUse, ModShopLeave, ShopAct, ShopPlace, ShopRequest, WorldWeaponId};

/// What the core answers a `select_group` naming an entity of another resource with.
const STUDIO_FOREIGN: &str = "only zones of this map";

impl ResourceHost {
    /// Dispatches one event: exact element, or an ancestor of the source for propagating handlers; ordered by priority then
    /// registration. The handler set is snapshotted first, so callbacks may register/remove freely.
    pub(super) fn dispatch_event(&self, event: &str, source: ElementId, fail_fast: bool) -> Result<(), ResourceError> {
        self.dispatch_event_with(event, source, fail_fast, |lua| LuaElement(source).into_lua_multi(lua))
            .map(|_| ())
    }

    /// Dispatch core: `args` builds each callback's arguments in the target VM
    /// (userdata/tables are per-VM, so they cannot be prebuilt once).
    fn dispatch_event_with(
        &self,
        event: &str,
        source: ElementId,
        fail_fast: bool,
        args: impl Fn(&Lua) -> mlua::Result<MultiValue>,
    ) -> Result<Refusal, ResourceError> {
        self.dispatch_event_per_resource(event, source, fail_fast, |_, lua| args(lua))
    }

    /// As `dispatch_event_with`, for arguments that differ by the resource whose handler runs.
    fn dispatch_event_per_resource(
        &self,
        event: &str,
        source: ElementId,
        fail_fast: bool,
        args: impl Fn(ResourceId, &Lua) -> mlua::Result<MultiValue>,
    ) -> Result<Refusal, ResourceError> {
        self.dispatch_event_in(None, event, source, fail_fast, args)
    }

    /// The dispatch core; `only` keeps the handlers of one resource, for an event no other resource may hear.
    fn dispatch_event_in(
        &self,
        only: Option<ResourceId>,
        event: &str,
        source: ElementId,
        fail_fast: bool,
        args: impl Fn(ResourceId, &Lua) -> mlua::Result<MultiValue>,
    ) -> Result<Refusal, ResourceError> {
        self.dispatch_request_in(only, event, source, fail_fast, None, args)
    }

    /// `dispatch_event_in` for an event that is a request of `issuer`: each handler gets it from `dlmp.issuer()`.
    fn dispatch_request_in(
        &self,
        only: Option<ResourceId>,
        event: &str,
        source: ElementId,
        fail_fast: bool,
        issuer: Option<&crate::sdk::Issuer>,
        args: impl Fn(ResourceId, &Lua) -> mlua::Result<MultiValue>,
    ) -> Result<Refusal, ResourceError> {
        let matched: Vec<(ResourceId, mlua::Function)> = {
            let reg = self.registries.borrow();
            let mut m: Vec<_> = reg
                .events
                .iter()
                .filter(|h| {
                    only.is_none_or(|rid| h.resource == rid)
                        && h.event == event
                        && (h.element == source || (h.propagate && is_ancestor(h.element, source)))
                })
                .collect();
            m.sort_by_key(|h| (h.priority.rank(), h.seq));
            m.iter().map(|h| (h.resource, h.func.clone())).collect()
        };

        // Whether a handler returned an explicit `false` or failed (an error or the time guard): a refusable event fails
        // closed, so a broken handler cannot let through what it meant to forbid. The rest still run.
        let mut refusal = Refusal::default();
        for (rid, func) in matched {
            let Some(entry) = self.entry_of(rid) else { continue };
            set_context(&entry.lua, Some(event), Some(source));
            let guard = entry.watchdog.arm(Call::new(CallKind::Event, event, &func));
            let result = self.with_issuer(rid, issuer.cloned(), || {
                args(rid, &entry.lua).and_then(|a| func.call::<MultiValue>(a))
            });
            // A handler that caught the guard's error itself (`pcall`) still ran past its time.
            let result = match result {
                Ok(_) if guard.expired() => Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into())),
                r => r,
            };
            drop(guard);
            if let Some(entry) = self.entry_of(rid) {
                clear_context(&entry.lua);
            }
            match result {
                Ok(values) => {
                    if let Some(Value::Boolean(false)) = values.front() {
                        refusal.refused = true;
                        if let (None, Some(Value::String(reason))) = (&refusal.reason, values.get(1)) {
                            refusal.reason = Some(reason.to_string_lossy());
                        }
                    }
                }
                Err(e) => {
                    if fail_fast {
                        return Err(ResourceError::Script(format!("'{event}' handler: {e}")));
                    }
                    warn!(target: SCRIPT_ERRORS, "'{event}' handler error: {e}");
                    refusal.refused = true;
                    refusal.failed = true;
                }
            }
        }
        Ok(refusal)
    }

    /// Dispatches an event a handler can refuse (`REFUSABLE_EVENTS`); what the handlers decided, a failed dispatch
    /// refusing.
    fn dispatch_refusal(
        &self,
        event: &str,
        source: ElementId,
        args: impl Fn(&Lua) -> mlua::Result<MultiValue>,
    ) -> Refusal {
        debug_assert!(REFUSABLE_EVENTS.contains(&event), "{event} is not listed as refusable");
        self.dispatch_event_with(event, source, false, args).unwrap_or(Refusal {
            refused: true,
            reason: None,
            failed: true,
        })
    }

    /// Whether a handler refused the event (`dispatch_refusal`).
    fn dispatch_refusable(
        &self,
        event: &str,
        source: ElementId,
        args: impl Fn(&Lua) -> mlua::Result<MultiValue>,
    ) -> bool {
        self.dispatch_refusal(event, source, args).refused
    }

    /// One player as an event argument: the VM's handle of that connection, made the first time it is passed.
    fn player_handle(&self, id: PlayerId) -> PlayerArg {
        PlayerArg(LuaPlayer::new(id, &self.dispatch))
    }

    /// The issuer of a request that player `id` makes now; None when no player has the id.
    fn player_issuer(&self, id: PlayerId) -> Option<crate::sdk::Issuer> {
        dispatch::read(&self.dispatch, |api| api.player_issuer(id))
            .ok()
            .flatten()
    }

    /// Runs `f` as resource `rid` handling the request of `issuer` (ADR 0132 §Issuers): `dlmp.issuer()` in `f`, and in
    /// the tasks `f` starts, returns it; with None, `f` handles no request. Each call is a request of its own, so an
    /// issuer kept from one fails in the next. The request was made in the step its event was raised in, or now.
    fn with_issuer<R>(&self, rid: ResourceId, issuer: Option<crate::sdk::Issuer>, f: impl FnOnce() -> R) -> R {
        let binding = issuer.map(|issuer| {
            let at = {
                let ctx = self.dispatch.borrow();
                ctx.raised.or(ctx.now).unwrap_or_else(std::time::Instant::now)
            };
            let mut reg = self.registries.borrow_mut();
            reg.next_issuer_serial += 1;
            let binding = registry::IssuerBinding {
                serial: reg.next_issuer_serial,
                issuer,
                at,
            };
            (rid, binding)
        });
        let outer = std::mem::replace(&mut self.registries.borrow_mut().issuer_binding, binding);
        let result = f();
        self.registries.borrow_mut().issuer_binding = outer;
        result
    }

    fn player_connected(&self, id: PlayerId) -> bool {
        matches!(dispatch::read(&self.dispatch, |api| api.player(id).is_some()), Ok(true))
    }

    /// The resource that created the object, if one did.
    fn object_owner(&self, object: ObjectId) -> Option<ResourceId> {
        self.registries.borrow().owned.owner_of(object)
    }

    fn actor_owner(&self, actor: ActorId) -> Option<ResourceId> {
        self.registries.borrow().owned.owner_of(actor)
    }

    fn actor_handle(&self, id: ActorId) -> LuaActor {
        LuaActor {
            id,
            ctx: self.dispatch.clone(),
        }
    }

    // The actor or world weapon whose shot it was, and the resource that owns it: only that resource is given it.
    fn shooter_owner(&self, actor: Option<ActorId>, weapon: Option<WorldWeaponId>) -> Option<ResourceId> {
        let owned = &self.registries.borrow().owned;
        actor
            .and_then(|a| owned.owner_of(a))
            .or_else(|| weapon.and_then(|w| owned.owner_of(w)))
    }

    // The handle of the actor or world weapon whose shot it was for resource `rid` when it owns it (`owner`), nil for
    // any other resource.
    fn owned_shooter(
        &self,
        lua: &Lua,
        actor: Option<ActorId>,
        weapon: Option<WorldWeaponId>,
        owner: Option<ResourceId>,
        rid: ResourceId,
    ) -> mlua::Result<Value> {
        if owner != Some(rid) {
            return Ok(Value::Nil);
        }
        if let Some(a) = actor {
            return Ok(Value::UserData(lua.create_userdata(self.actor_handle(a))?));
        }
        match weapon {
            Some(id) => Ok(Value::UserData(lua.create_userdata(LuaWorldWeapon {
                id,
                ctx: self.dispatch.clone(),
            })?)),
            None => Ok(Value::Nil),
        }
    }

    /// One vehicle as a fresh handle for the given dispatch.
    fn vehicle_handle(&self, id: VehicleId) -> LuaVehicle {
        LuaVehicle {
            id,
            ctx: self.dispatch.clone(),
        }
    }

    // --- event dispatch: one call per built-in event, under `with_api`; errors are isolated per callback.

    /// `player_connecting(name, ip)`, sourced at the root: no player exists yet. A handler refuses by `false`, optionally
    /// with a reason as a second value; the first reason given wins.
    pub fn dispatch_player_connecting(&self, name: &str, ip: IpAddr) -> Refusal {
        let ip = ip.to_string();
        self.dispatch_refusal("player_connecting", ElementId::Root, |lua| {
            (name, ip.as_str()).into_lua_multi(lua)
        })
    }

    /// `player_auth(pending)` to the auth resource alone (ADR 0052). A handler decides through the handle, now or later; one
    /// that fails rejects the connection, so a broken auth resource lets nobody in.
    pub fn dispatch_player_auth(&self, event: PendingAuthEvent) {
        let Some(rid) = self.auth_resource_id() else {
            return; // stopped since: `end_auth` already turned the connection away
        };
        let name = self.entry_of(rid).map(|e| e.name.clone()).unwrap_or_default();
        // The tasks the handler starts sign this connection in (ADR 0068).
        let outer = self
            .registries
            .borrow_mut()
            .task_binding
            .replace((rid, (event.id, event.token)));
        let result = self.dispatch_event_in(Some(rid), "player_auth", ElementId::Root, false, |_, lua| {
            LuaPending::new(event.id, event.token, &self.dispatch, rid, &name, &self.registries).into_lua_multi(lua)
        });
        self.registries.borrow_mut().task_binding = outer;
        if result.is_ok_and(|r| !r.failed) {
            return;
        }
        let _ = dispatch::access(&self.dispatch, |api, sends| {
            // Already decided by the handler before it failed: that decision stands.
            if let Ok(rejected) = api.fail_pending(event.id, event.token, AUTH_FAILED_TEXT) {
                sends.extend(rejected);
            }
        });
    }

    /// `auth_request(request)` to the auth resource alone: a request over the secure control channel, from a connection
    /// waiting for login or from a player. An error is the status the request ends with when nobody will answer it:
    /// `Unavailable` when no auth resource runs, it has no handler or its handler failed, `Forbidden` when the page
    /// that asked is not in a view the auth resource has open for that connection.
    pub fn dispatch_auth_request(&self, event: AuthRequestEvent) -> Result<(), dlmp_control::wire::Status> {
        use dlmp_control::wire::Status;
        let rid = self.auth_resource_id().ok_or(Status::Unavailable)?;
        let (heard, own_view) = {
            let reg = self.registries.borrow();
            let heard = reg
                .events
                .iter()
                .any(|h| h.resource == rid && h.event == "auth_request");
            let own_view = reg
                .views
                .iter()
                .any(|v| v.resource == rid && v.player == event.id && v.view.0 == event.view);
            (heard, own_view)
        };
        let open = own_view
            && matches!(
                dispatch::read(&self.dispatch, |api| api
                    .view_is_open(event.id, crate::sdk::ViewId(event.view))),
                Ok(true)
            );
        if !open {
            return Err(Status::Forbidden);
        }
        if !heard {
            return Err(Status::Unavailable);
        }
        let name = self.entry_of(rid).map(|e| e.name.clone()).unwrap_or_default();
        self.registries.borrow_mut().auth_address = event.address;
        let result = self.dispatch_event_in(Some(rid), "auth_request", ElementId::Root, false, |_, lua| {
            LuaAuthRequest::new(&event, &self.dispatch, rid, &name, &self.registries).into_lua_multi(lua)
        });
        self.registries.borrow_mut().auth_address = None;
        match result {
            Ok(r) if !r.failed => Ok(()),
            _ => Err(Status::Unavailable),
        }
    }

    /// `player_auth_disconnect(pending, reason)` to the auth resource alone: the connection ended without its decision. The
    /// connection's web auth callback goes with it.
    pub fn dispatch_auth_disconnect(&self, event: PendingDisconnect) {
        self.registries
            .borrow_mut()
            .web_auth
            .retain(|w| (w.player, w.token) != (event.id, event.token));
        tasks::drop_signing_in(&self.registries, (event.id, event.token));
        let Some(rid) = self.auth_resource_id() else {
            return;
        };
        let name = self.entry_of(rid).map(|e| e.name.clone()).unwrap_or_default();
        let reason = match event.reason {
            PendingEnd::Quit => "quit",
            PendingEnd::Timeout => "timeout",
            PendingEnd::AuthTimeout => "auth_timeout",
            PendingEnd::Kicked => "kicked",
            PendingEnd::Error => "error",
            PendingEnd::Replaced => "replaced",
        };
        let _ = self.dispatch_event_in(Some(rid), "player_auth_disconnect", ElementId::Root, false, |_, lua| {
            (
                LuaPending::new(event.id, event.token, &self.dispatch, rid, &name, &self.registries),
                reason,
            )
                .into_lua_multi(lua)
        });
    }

    /// Calls the auth resource back with the outcome of the assertion that spent its ticket (ADR 0055): `(provider,
    /// subject)` or `(nil, reason)`. One ticket, one call.
    pub fn dispatch_auth_identity(&self, event: AuthIdentityEvent) {
        let entry = {
            let mut reg = self.registries.borrow_mut();
            let at = reg
                .web_auth
                .iter()
                .position(|w| w.player == event.id && w.token == event.token);
            at.map(|i| reg.web_auth.remove(i))
        };
        let Some(entry) = entry else { return };
        let Some(vm) = self.entry_of(entry.resource) else {
            return;
        };
        set_context(&vm.lua, None, None);
        let guard = vm
            .watchdog
            .arm(Call::new(CallKind::Callback, "web_auth", &entry.callback));
        let args = match &event.result {
            Ok((provider, subject)) => (provider.as_str(), subject.as_str()).into_lua_multi(&vm.lua),
            Err(reason) => (Value::Nil, *reason).into_lua_multi(&vm.lua),
        };
        let result = args.and_then(|args| entry.callback.call::<()>(args));
        drop(guard);
        if let Some(vm) = self.entry_of(entry.resource) {
            if let Err(e) = result {
                warn!(target: SCRIPT_ERRORS, "resource '{}': web auth callback error: {e}", vm.name);
            }
            clear_context(&vm.lua);
        }
    }

    pub fn dispatch_player_connect(&self, id: PlayerId) {
        let _ = self.dispatch_event_with("player_connect", ElementId::Player(id.0), false, |lua| {
            self.player_handle(id).into_lua_multi(lua)
        });
    }

    pub fn dispatch_player_disconnect(&self, id: PlayerId, reason: &str) {
        let _ = self.dispatch_event_with("player_disconnect", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), reason).into_lua_multi(lua)
        });
        // After the handlers, which still get the handle they knew. The id cannot be reused before this: `event_dispatch` runs it
        // ahead of the next packet.
        if let Some(life) = self.dispatch.borrow_mut().player_lives.remove(&id.0) {
            life.set(false);
        }
    }

    pub fn dispatch_player_spawn(&self, id: PlayerId) {
        let _ = self.dispatch_event_with("player_spawn", ElementId::Player(id.0), false, |lua| {
            self.player_handle(id).into_lua_multi(lua)
        });
    }

    /// `player_pause(player, paused)`: the player's game paused (menu open) or resumed. Observe-only.
    pub fn dispatch_player_pause(&self, id: PlayerId, paused: bool) {
        let _ = self.dispatch_event_with("player_pause", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), paused).into_lua_multi(lua)
        });
    }

    /// `player_voice(player, speaking)`: the player started or stopped speaking in voice chat. Observe-only.
    pub fn dispatch_player_voice(&self, id: PlayerId, speaking: bool) {
        let _ = self.dispatch_event_with("player_voice", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), speaking).into_lua_multi(lua)
        });
    }

    /// `voice_channel_join(channel, player)` / `voice_channel_leave(channel, player)`: a resource added the player to
    /// the channel or took it out. The channel is parented to its creator's resource_root. Dropped when an earlier
    /// handler of the pass removed the channel or the player.
    pub fn dispatch_voice_channel_event(&self, change: &crate::event::VoiceChannelChange) {
        let live = dispatch::read(&self.dispatch, |api| {
            api.voice_channel(change.channel).is_some() && api.player(change.player).is_some()
        });
        if !matches!(live, Ok(true)) {
            return;
        }
        let owner = self.registries.borrow().owned.owner_of(change.channel);
        let source = ElementId::VoiceChannel {
            id: change.channel.0,
            owner,
        };
        let name = if change.joined {
            "voice_channel_join"
        } else {
            "voice_channel_leave"
        };
        let _ = self.dispatch_event_with(name, source, false, |lua| {
            (
                handles::LuaVoiceChannel {
                    id: change.channel,
                    ctx: self.dispatch.clone(),
                },
                self.player_handle(change.player),
            )
                .into_lua_multi(lua)
        });
    }

    /// `player_waypoint(player, x, y)`: the player set a waypoint on its map, or took it off (`x`, `y` nil); the game
    /// takes it off on arrival. Observe-only.
    pub fn dispatch_player_waypoint(&self, id: PlayerId, pos: Option<[f32; 2]>) {
        let _ = self.dispatch_event_with("player_waypoint", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), pos.map(|p| p[0]), pos.map(|p| p[1])).into_lua_multi(lua)
        });
    }

    /// `player_weapon_switch(player, previous, current)`: the held weapon changed (0 = fists). Observe-only.
    pub fn dispatch_player_weapon_switch(&self, id: PlayerId, previous: u32, current: u32) {
        let _ = self.dispatch_event_with("player_weapon_switch", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), previous, current).into_lua_multi(lua)
        });
    }

    /// `player_death(victim, killer|nil, weapon, body_part)` (ADR 0029); appended args keep 1-arg handlers working.
    /// Observe-only.
    pub fn dispatch_player_death(&self, death: &PlayerDeath) {
        let owner = self.shooter_owner(death.actor, death.world_weapon);
        let _ =
            self.dispatch_event_per_resource("player_death", ElementId::Player(death.player.0), false, |rid, lua| {
                (
                    self.player_handle(death.player),
                    death.killer.map(|k| self.player_handle(k)),
                    death.weapon,
                    death.body_part,
                    self.owned_shooter(lua, death.actor, death.world_weapon, owner, rid)?,
                )
                    .into_lua_multi(lua)
            });
    }

    /// `player_damage(victim, attacker|nil, weapon, body_part, amount, shooter|nil)`, source = the victim; the actor or
    /// world weapon whose shot it was goes only to the resource that owns it. Observe-only.
    pub fn dispatch_player_damage(&self, damage: &PlayerDamage) {
        let owner = self.shooter_owner(damage.actor, damage.world_weapon);
        let _ = self.dispatch_event_per_resource(
            "player_damage",
            ElementId::Player(damage.victim.0),
            false,
            |rid, lua| {
                (
                    self.player_handle(damage.victim),
                    damage.attacker.map(|a| self.player_handle(a)),
                    damage.weapon,
                    damage.body_part,
                    damage.amount,
                    self.owned_shooter(lua, damage.actor, damage.world_weapon, owner, rid)?,
                )
                    .into_lua_multi(lua)
            },
        );
    }

    /// `actor_damage(actor, attacker, weapon, body_part, amount)` and `actor_death(actor, killer|nil, weapon, body_part)`
    /// go only to the resource that owns the actor, as its other events do. Observe-only.
    pub fn dispatch_actor_damage(&self, damage: &ActorDamage) {
        let Some(owner) = self.actor_owner(damage.actor) else {
            return;
        };
        let _ = self.dispatch_event_in(
            Some(owner),
            "actor_damage",
            ElementId::ResourceRoot(owner),
            false,
            |_, lua| {
                (
                    self.actor_handle(damage.actor),
                    self.player_handle(damage.attacker),
                    damage.weapon,
                    damage.body_part,
                    damage.amount,
                )
                    .into_lua_multi(lua)
            },
        );
    }

    pub fn dispatch_actor_death(&self, death: &ActorDeath) {
        let Some(owner) = self.actor_owner(death.actor) else {
            return;
        };
        let _ = self.dispatch_event_in(
            Some(owner),
            "actor_death",
            ElementId::ResourceRoot(owner),
            false,
            |_, lua| {
                (
                    self.actor_handle(death.actor),
                    death.killer.map(|k| self.player_handle(k)),
                    death.weapon,
                    death.body_part,
                )
                    .into_lua_multi(lua)
            },
        );
    }

    /// `player_weapon_fire(player, weapon, x, y, z, hit_player, hit_vehicle, hit_object)`: x, y, z = the end of the ray, at
    /// most one of the hits set. An object goes only to the resource that owns it, as its other events do. Observe-only.
    pub fn dispatch_player_weapon_fire(&self, fire: &PlayerWeaponFire) {
        let object_owner = match fire.hit {
            Some(ShotTarget::Object(object)) => self.object_owner(object),
            _ => None,
        };
        let _ = self.dispatch_event_per_resource(
            "player_weapon_fire",
            ElementId::Player(fire.player.0),
            false,
            |rid, lua| {
                let (hit_player, hit_vehicle, hit_object) = match fire.hit {
                    Some(ShotTarget::Player(id)) => (Some(self.player_handle(id)), None, None),
                    Some(ShotTarget::Vehicle(id)) => (None, Some(self.vehicle_handle(id)), None),
                    Some(ShotTarget::Object(id)) if object_owner == Some(rid) => (
                        None,
                        None,
                        Some(LuaObject {
                            id,
                            ctx: self.dispatch.clone(),
                        }),
                    ),
                    Some(ShotTarget::Object(_)) | None => (None, None, None),
                };
                let [x, y, z] = fire.end;
                (
                    self.player_handle(fire.player),
                    fire.weapon,
                    x,
                    y,
                    z,
                    hit_player,
                    hit_vehicle,
                    hit_object,
                )
                    .into_lua_multi(lua)
            },
        );
    }

    /// `player_key_change(player, key, pressed)` per key that went down or up, in `PLAYER_KEY_NAMES` order. Observe-only.
    pub fn dispatch_player_key_change(&self, change: &PlayerKeyChange) {
        for (bit, key) in PLAYER_KEY_NAMES.iter().enumerate() {
            let mask = 1u32 << bit;
            if (change.previous ^ change.current) & mask == 0 {
                continue;
            }
            // The handler of an earlier key may have kicked the player.
            if !self.player_connected(change.player) {
                return;
            }
            let pressed = change.current & mask != 0;
            let _ = self.dispatch_event_with("player_key_change", ElementId::Player(change.player.0), false, |lua| {
                (self.player_handle(change.player), *key, pressed).into_lua_multi(lua)
            });
        }
    }

    /// `player_weapon_reload(player, weapon)`: the held weapon started reloading. Observe-only.
    pub fn dispatch_player_weapon_reload(&self, id: PlayerId, weapon: u32) {
        // A key handler of the same frame may have kicked the player.
        if !self.player_connected(id) {
            return;
        }
        let _ = self.dispatch_event_with("player_weapon_reload", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), weapon).into_lua_multi(lua)
        });
    }

    /// `player_suspicion(player, class, value, limit, witnesses)`. Observe-only.
    pub fn dispatch_player_suspicion(&self, suspicion: &PlayerSuspicion) {
        // A handler of an earlier suspicion may have kicked the player.
        if !self.player_connected(suspicion.player) {
            return;
        }
        let _ = self.dispatch_event_with(
            "player_suspicion",
            ElementId::Player(suspicion.player.0),
            false,
            |lua| {
                (
                    self.player_handle(suspicion.player),
                    suspicion.class.name(),
                    suspicion.value,
                    suspicion.limit,
                    suspicion.witnesses,
                )
                    .into_lua_multi(lua)
            },
        );
    }

    /// `player_state_change(player, state, previous)`. Observe-only.
    pub fn dispatch_player_state_change(&self, change: &PlayerStateChange) {
        let _ = self.dispatch_event_with(
            "player_state_change",
            ElementId::Player(change.player.0),
            false,
            |lua| {
                (
                    self.player_handle(change.player),
                    args::life_state_name(change.current),
                    args::life_state_name(change.previous),
                )
                    .into_lua_multi(lua)
            },
        );
    }

    /// `player_interior_change(player, interior, previous)`. Observe-only.
    pub fn dispatch_player_interior_change(&self, change: &PlayerInteriorChange) {
        let _ = self.dispatch_event_with(
            "player_interior_change",
            ElementId::Player(change.player.0),
            false,
            |lua| (self.player_handle(change.player), change.current, change.previous).into_lua_multi(lua),
        );
    }

    /// `player_role_change(player, role, held, reason)` (ADR 0132). Observe-only.
    pub fn dispatch_player_role_change(&self, change: &PlayerRoleChange) {
        let _ = self.dispatch_event_with("player_role_change", ElementId::Player(change.player.0), false, |lua| {
            (
                self.player_handle(change.player),
                change.role.as_str(),
                change.held,
                change.reason.name(),
            )
                .into_lua_multi(lua)
        });
    }

    /// `audit(entry)` at the root (ADR 0132 §Audit): a role change or a resource's entry, as plain data. Observe-only.
    pub fn dispatch_audit(&self, entry: &crate::sdk::AuditEntry) {
        let _ = self.dispatch_event_with("audit", ElementId::Root, false, |lua| {
            bindings::roles::audit_table(lua, entry)?.into_lua_multi(lua)
        });
    }

    /// `player_stealth_kill(player, victim)`, sourced at the attacker. Returns whether a handler refused it.
    pub fn dispatch_player_stealth_kill(&self, request: &StealthKillRequest) -> bool {
        self.dispatch_refusable("player_stealth_kill", ElementId::Player(request.attacker.0), |lua| {
            (self.player_handle(request.attacker), self.player_handle(request.victim)).into_lua_multi(lua)
        })
    }

    /// A declared input action's key went down or up -> `player_action(player, name, pressed)`, sourced at the player.
    /// A key the player's client sent is a request: each handler gets the player from `dlmp.issuer()`.
    pub fn dispatch_player_action(&self, input: &crate::sdk::PlayerActionInput) {
        let issuer = if input.from_client {
            self.player_issuer(input.player)
        } else {
            None
        };
        let _ = self.dispatch_request_in(
            None,
            "player_action",
            ElementId::Player(input.player.0),
            false,
            issuer.as_ref(),
            |_, lua| (self.player_handle(input.player), input.name.as_str(), input.pressed).into_lua_multi(lua),
        );
    }

    /// Player-initiated seat change -> `player_enter_vehicle(player, vehicle, seat, jacked)` or
    /// `player_exit_vehicle(player, vehicle, seat, jacker)`, sourced at the player; `jacked` / `jacker` is nil outside
    /// a jack.
    pub fn dispatch_player_vehicle_change(&self, change: &PlayerVehicleChange) {
        let name = if change.entered {
            "player_enter_vehicle"
        } else {
            "player_exit_vehicle"
        };
        let _ = self.dispatch_event_with(name, ElementId::Player(change.player.0), false, |lua| {
            let vehicle = LuaVehicle {
                id: change.vehicle,
                ctx: self.dispatch.clone(),
            };
            let other = change.other.map(|id| self.player_handle(id));
            (self.player_handle(change.player), vehicle, change.seat, other).into_lua_multi(lua)
        });
    }

    /// A player stopped driving its RC -> `player_remote_exit(player, vehicle, reason)` ("exit" or "range"), sourced at
    /// the player.
    pub fn dispatch_player_remote_exit(&self, exit: &PlayerRemoteExit) {
        let reason = match exit.reason {
            RemoteExitReason::Exit => "exit",
            RemoteExitReason::Range => "range",
        };
        let _ = self.dispatch_event_with("player_remote_exit", ElementId::Player(exit.player.0), false, |lua| {
            let vehicle = LuaVehicle {
                id: exit.vehicle,
                ctx: self.dispatch.clone(),
            };
            (self.player_handle(exit.player), vehicle, reason).into_lua_multi(lua)
        });
    }

    /// `player_remote_enter(player, vehicle)`, sourced at the player: it asked to drive the RC by its key. Returns
    /// whether a handler refused (`false`).
    pub fn dispatch_player_remote_enter(&self, request: &RemoteEnterRequest) -> bool {
        self.dispatch_refusable("player_remote_enter", ElementId::Player(request.player.0), |lua| {
            (self.player_handle(request.player), self.vehicle_handle(request.vehicle)).into_lua_multi(lua)
        })
    }

    /// `player_use_entrance(player, entrance, leaving)`, sourced at the player: it walked into the marker of an open
    /// interior entrance. Returns whether a handler refused (`false`).
    pub fn dispatch_player_use_entrance(&self, request: &EntranceUse) -> bool {
        self.dispatch_refusable("player_use_entrance", ElementId::Player(request.player.0), |lua| {
            let id = u32::from(request.passage.entrance) + 1;
            let entrance = dispatch::read(&self.dispatch, |api| api.entrance(id))?
                .map(|view| entrance_table(lua, &view))
                .transpose()?;
            (self.player_handle(request.player), entrance, request.passage.leaving).into_lua_multi(lua)
        })
    }

    /// `player_detonate_satchels(player)`, sourced at the player: it pressed its detonator with a live satchel. Returns
    /// whether a handler refused (`false`).
    pub fn dispatch_player_detonate_satchels(&self, request: &SatchelDetonateRequest) -> bool {
        self.dispatch_refusable("player_detonate_satchels", ElementId::Player(request.player.0), |lua| {
            self.player_handle(request.player).into_lua_multi(lua)
        })
    }

    /// A vehicle blew up -> `vehicle_death(vehicle, cause, killer)`. The source is the vehicle element, parented
    /// to the creating resource's resource_root (an unowned vehicle parents to root), like a pickup.
    pub fn dispatch_vehicle_death(&self, death: &VehicleDeath) {
        let cause = match death.cause {
            VehicleDeathCause::Exploded => "explosion",
            VehicleDeathCause::Drowned => "water",
        };
        let Some(source) = self.vehicle_source(death.vehicle) else {
            return;
        };
        let _ = self.dispatch_event_with("vehicle_death", source, false, |lua| {
            let vehicle = LuaVehicle {
                id: death.vehicle,
                ctx: self.dispatch.clone(),
            };
            let killer = death.killer.map(|p| self.player_handle(p));
            (vehicle, cause, killer).into_lua_multi(lua)
        });
    }

    /// The controlling player's damage report changed a vehicle's visible damage -> `vehicle_damage(vehicle, player)`
    ///, sourced at the vehicle like `vehicle_death`.
    pub fn dispatch_vehicle_damage(&self, change: &VehicleDamageChange) {
        let Some(source) = self.vehicle_source(change.vehicle) else {
            return;
        };
        let _ = self.dispatch_event_with("vehicle_damage", source, false, |lua| {
            let vehicle = LuaVehicle {
                id: change.vehicle,
                ctx: self.dispatch.clone(),
            };
            (vehicle, self.player_handle(change.player)).into_lua_multi(lua)
        });
    }

    /// A driver's control request -> `vehicle_control(vehicle, player, control, on)`, sourced at
    /// the vehicle; `control` is "engine", "lights" or "lock". Returns whether a handler refused it (`false`).
    pub fn dispatch_vehicle_control(&self, request: &VehicleControlRequest) -> bool {
        let control = match request.param {
            VehicleParam::Engine => "engine",
            VehicleParam::Lights => "lights",
            VehicleParam::Locked => "lock",
            VehicleParam::Door(_) => "door",
            VehicleParam::Alarm => "alarm",
            VehicleParam::Siren => "siren",
        };
        let Some(source) = self.vehicle_source(request.vehicle) else {
            return true;
        };
        self.dispatch_refusable("vehicle_control", source, |lua| {
            let vehicle = LuaVehicle {
                id: request.vehicle,
                ctx: self.dispatch.clone(),
            };
            (vehicle, self.player_handle(request.player), control, request.on).into_lua_multi(lua)
        })
    }

    /// `vehicle_start_enter(vehicle, player, seat, jacked)`, sourced at the vehicle, before a player takes a seat by its own
    /// request; `jacked` is the driver it would take the vehicle from, nil outside a jack. Returns whether a handler
    /// refused (`false`).
    pub fn dispatch_vehicle_start_enter(&self, request: &VehicleEnterRequest) -> bool {
        let Some(source) = self.vehicle_source(request.vehicle) else {
            return true;
        };
        self.dispatch_refusable("vehicle_start_enter", source, |lua| {
            (
                self.vehicle_handle(request.vehicle),
                self.player_handle(request.player),
                request.seat,
                request.jacked.map(|id| self.player_handle(id)),
            )
                .into_lua_multi(lua)
        })
    }

    /// `vehicle_syncer(vehicle, syncer, previous)`, sourced at the vehicle: the player syncing it without a driver changed
    /// (nil = nobody). Observe-only.
    pub fn dispatch_vehicle_syncer(&self, change: &VehicleSyncerChange) {
        let Some(source) = self.vehicle_source(change.vehicle) else {
            return;
        };
        let _ = self.dispatch_event_with("vehicle_syncer", source, false, |lua| {
            (
                self.vehicle_handle(change.vehicle),
                change.syncer.map(|id| self.player_handle(id)),
                change.previous.map(|id| self.player_handle(id)),
            )
                .into_lua_multi(lua)
        });
    }

    /// A spectate that ended by itself -> `spectate_lost(player, target)`, sourced at the player; `target` is a player
    /// or a vehicle handle, nil once it is gone. Observe-only.
    pub fn dispatch_spectate_lost(&self, loss: &SpectateLoss) {
        let _ = self.dispatch_event_with("spectate_lost", ElementId::Player(loss.player.0), false, |lua| {
            let target = match loss.target {
                Some(SpectateTarget::Player(id)) => self.player_handle(id).into_lua(lua)?,
                Some(SpectateTarget::Vehicle(id)) => self.vehicle_handle(id).into_lua(lua)?,
                None => Value::Nil,
            };
            (self.player_handle(loss.player), target).into_lua_multi(lua)
        });
    }

    /// Whether any resource handles `event`.
    pub fn has_event_handler(&self, event: &str) -> bool {
        self.registries.borrow().events.iter().any(|h| h.event == event)
    }

    /// `player_stream_in` / `player_stream_out` (`event`) `(player, for_player)`, sourced at `player`. Observe-only.
    pub fn dispatch_player_stream(&self, event: &str, change: PlayerStreamChange) {
        let _ = self.dispatch_event_with(event, ElementId::Player(change.player.0), false, |lua| {
            (self.player_handle(change.player), self.player_handle(change.for_player)).into_lua_multi(lua)
        });
    }

    /// A respawned vehicle -> `vehicle_respawn(vehicle)`, sourced at the vehicle. Observe-only.
    pub fn dispatch_vehicle_respawn(&self, vehicle: VehicleId) {
        let Some(source) = self.vehicle_source(vehicle) else {
            return;
        };
        let _ = self.dispatch_event_with("vehicle_respawn", source, false, |lua| {
            self.vehicle_handle(vehicle).into_lua_multi(lua)
        });
    }

    /// `vehicle_jack(vehicle, jacker, victim)`, sourced at the vehicle. Returns whether a handler refused (`false`).
    pub fn dispatch_vehicle_jack(&self, request: &VehicleJackRequest) -> bool {
        let Some(source) = self.vehicle_source(request.vehicle) else {
            return true;
        };
        self.dispatch_refusable("vehicle_jack", source, |lua| {
            let vehicle = LuaVehicle {
                id: request.vehicle,
                ctx: self.dispatch.clone(),
            };
            (
                vehicle,
                self.player_handle(request.jacker),
                self.player_handle(request.victim),
            )
                .into_lua_multi(lua)
        })
    }

    /// `trailer_attach(trailer, tractor, player)`, sourced at the trailer: the tractor's controller hitched it. Returns
    /// whether a handler refused (`false`).
    pub fn dispatch_trailer_attach(&self, request: &TrailerHitchRequest) -> bool {
        let Some(source) = self.vehicle_source(request.trailer) else {
            return true;
        };
        self.dispatch_refusable("trailer_attach", source, |lua| {
            (
                self.vehicle_handle(request.trailer),
                self.vehicle_handle(request.tractor),
                self.player_handle(request.player),
            )
                .into_lua_multi(lua)
        })
    }

    /// `trailer_detach(trailer, tractor, player)`, sourced at the trailer: the tractor's controller unhitched it.
    pub fn dispatch_trailer_detach(&self, change: &TrailerUnhitch) {
        let Some(source) = self.vehicle_source(change.trailer) else {
            return;
        };
        let _ = self.dispatch_event_with("trailer_detach", source, false, |lua| {
            (
                self.vehicle_handle(change.trailer),
                self.vehicle_handle(change.tractor),
                self.player_handle(change.player),
            )
                .into_lua_multi(lua)
        });
    }

    /// `winch_attach(vehicle, heli, player)`, sourced at the vehicle: the helicopter's controller picked it up with the
    /// winch. Returns whether a handler refused (`false`).
    pub fn dispatch_winch_attach(&self, request: &WinchLiftRequest) -> bool {
        let Some(source) = self.vehicle_source(request.vehicle) else {
            return true;
        };
        self.dispatch_refusable("winch_attach", source, |lua| {
            (
                self.vehicle_handle(request.vehicle),
                self.vehicle_handle(request.heli),
                self.player_handle(request.player),
            )
                .into_lua_multi(lua)
        })
    }

    /// `winch_detach(vehicle, heli, player)`, sourced at the vehicle: the helicopter's controller let it go.
    pub fn dispatch_winch_detach(&self, change: &WinchRelease) {
        let Some(source) = self.vehicle_source(change.vehicle) else {
            return;
        };
        let _ = self.dispatch_event_with("winch_detach", source, false, |lua| {
            (
                self.vehicle_handle(change.vehicle),
                self.vehicle_handle(change.heli),
                self.player_handle(change.player),
            )
                .into_lua_multi(lua)
        });
    }

    /// What a shop is about to do, sourced at the vehicle: `mod_shop_enter(vehicle, player, shop)`,
    /// `vehicle_mod(vehicle, player, component, price)`, `vehicle_paintjob(vehicle, player, paintjob, price)` or
    /// `vehicle_respray(vehicle, player, color1, color2, price, shop)`. Returns whether a handler refused (`false`).
    pub fn dispatch_shop(&self, request: &ShopRequest) -> bool {
        let Some(source) = self.vehicle_source(request.vehicle) else {
            return true;
        };
        let who = || (self.vehicle_handle(request.vehicle), self.player_handle(request.player));
        match request.act {
            ShopAct::Enter { shop } => self.dispatch_refusable("mod_shop_enter", source, |lua| {
                let (vehicle, player) = who();
                (vehicle, player, ShopPlace::ModShop(shop).key()).into_lua_multi(lua)
            }),
            ShopAct::Part { component, price } => self.dispatch_refusable("vehicle_mod", source, |lua| {
                let (vehicle, player) = who();
                (vehicle, player, component, price).into_lua_multi(lua)
            }),
            ShopAct::Paintjob { paintjob, price } => self.dispatch_refusable("vehicle_paintjob", source, |lua| {
                let (vehicle, player) = who();
                (vehicle, player, paintjob, price).into_lua_multi(lua)
            }),
            ShopAct::Colors { colors, price, place } => self.dispatch_refusable("vehicle_respray", source, |lua| {
                let (vehicle, player) = who();
                (vehicle, player, colors[0], colors[1], price, place.key()).into_lua_multi(lua)
            }),
        }
    }

    /// `mod_shop_leave(vehicle, player, shop)`, sourced at the vehicle: it came out of the shop; the player is nil once it
    /// left the server.
    pub fn dispatch_mod_shop_leave(&self, leave: &ModShopLeave) {
        let Some(source) = self.vehicle_source(leave.vehicle) else {
            return;
        };
        // An earlier handler of the same pass may have kicked it.
        let player = leave.player.filter(|&player| {
            matches!(
                dispatch::read(&self.dispatch, |api| api.player(player).is_some()),
                Ok(true)
            )
        });
        let _ = self.dispatch_event_with("mod_shop_leave", source, false, |lua| {
            (
                self.vehicle_handle(leave.vehicle),
                player.map(|player| self.player_handle(player)),
                ShopPlace::ModShop(leave.shop).key(),
            )
                .into_lua_multi(lua)
        });
    }

    /// The element of a vehicle, parented to the creating resource's resource_root (an unowned vehicle parents to
    /// root), like a pickup. None once the vehicle is gone: an earlier handler of the same pass may have removed it, and
    /// its event is dropped (a refusable one counts as refused).
    fn vehicle_source(&self, vehicle: VehicleId) -> Option<ElementId> {
        if !matches!(
            dispatch::read(&self.dispatch, |api| api.vehicle(vehicle).is_some()),
            Ok(true)
        ) {
            return None;
        }
        let owner = self.registries.borrow().owned.owner_of(vehicle);
        Some(ElementId::Vehicle { id: vehicle.0, owner })
    }

    /// Accepted thrown projectile -> `player_projectile_create(player, weapon)`.
    pub fn dispatch_player_projectile_create(&self, id: PlayerId, weapon: u32) {
        let _ = self.dispatch_event_with("player_projectile_create", ElementId::Player(id.0), false, |lua| {
            (self.player_handle(id), weapon).into_lua_multi(lua)
        });
    }

    /// `pickup_interact(player, pickup, info)`; the pickup is parented to its creator's resource_root (operator pickups to
    /// root), so resource_root handlers see only their own.
    pub fn dispatch_pickup_interact(&self, it: &PickupInteracted) {
        let owner = self.registries.borrow().owned.owner_of(it.pickup);
        let source = ElementId::Pickup { id: it.pickup.0, owner };
        let behavior = match it.behavior {
            PickupBehavior::Collectible => "collectible",
            PickupBehavior::Static => "static",
        };
        let _ = self.dispatch_event_with("pickup_interact", source, false, |lua| {
            let info = lua.create_table()?;
            info.set("behavior", behavior)?;
            info.set("model", it.model)?;
            (
                self.player_handle(it.player),
                LuaPickup {
                    id: it.pickup,
                    ctx: self.dispatch.clone(),
                },
                info,
            )
                .into_lua_multi(lua)
        });
    }

    /// A view's page loaded -> `on_ready(view)` of the resource that opened it.
    pub fn dispatch_view_ready(&self, event: &ViewReady) {
        self.call_view(
            event.view,
            (false, false),
            |entry| entry.on_ready.clone(),
            |_| Ok(MultiValue::new()),
        );
    }

    /// A view closed by its client or by another open -> `on_close(view, reason)`; the entry goes.
    pub fn dispatch_view_closed(&self, event: &ViewClosed) {
        let reason = event.reason.as_str();
        self.call_view(
            event.view,
            (true, false),
            |entry| entry.on_close.clone(),
            |lua| reason.into_lua_multi(lua),
        );
    }

    /// An accepted action -> `on_action(view, name, args, revision)`, `args` by field name; an integral number is a Lua
    /// integer. The action is a request of the view's player: `dlmp.issuer()` returns the player.
    pub fn dispatch_view_action(&self, event: &ViewActionEvent) {
        self.call_view(
            event.view,
            (false, true),
            |entry| entry.on_action.clone(),
            |lua| {
                let args = lua.create_table()?;
                for (name, value) in &event.args {
                    let value = match value {
                        ViewValue::Boolean(b) => Value::Boolean(*b),
                        ViewValue::Number(n) if n.fract() == 0.0 && n.abs() <= crate::views::MAX_VIEW_NUMBER => {
                            Value::Integer(*n as i64)
                        }
                        ViewValue::Number(n) => Value::Number(*n),
                        ViewValue::String(s) => Value::String(lua.create_string(s)?),
                    };
                    args.set(name.as_str(), value)?;
                }
                (event.action.as_str(), args, event.revision).into_lua_multi(lua)
            },
        );
    }

    // Calls one callback of the view's entry with the view handle first; `remove` takes the entry out, and with `request`
    // the callback handles a request of the view's player.
    fn call_view(
        &self,
        view: crate::sdk::ViewId,
        (remove, request): (bool, bool),
        pick: impl FnOnce(&registry::ViewEntry) -> Option<mlua::Function>,
        args: impl FnOnce(&Lua) -> mlua::Result<MultiValue>,
    ) {
        let found = {
            let mut reg = self.registries.borrow_mut();
            let at = reg.views.iter().position(|v| v.view == view);
            at.map(|at| {
                let func = pick(&reg.views[at]);
                let entry = &reg.views[at];
                let (resource, player, handle) = (entry.resource, entry.player, entry.handle.clone());
                if remove {
                    reg.views.remove(at);
                }
                (resource, player, handle, func)
            })
        };
        let Some((resource, player, handle, Some(func))) = found else {
            return;
        };
        let Some(host) = self.entry_of(resource) else {
            return;
        };
        set_context(&host.lua, None, None);
        let args = match args(&host.lua) {
            Ok(args) => args,
            Err(e) => {
                warn!(target: SCRIPT_ERRORS, resource = %host.name, "view callback arguments failed: {e}");
                return;
            }
        };
        let mut all = MultiValue::new();
        all.push_back(Value::UserData(handle));
        all.extend(args);
        let issuer = if request { self.player_issuer(player) } else { None };
        let guard = host.watchdog.arm(Call::new(CallKind::Callback, "view", &func));
        let result = self.with_issuer(resource, issuer, || func.call::<Value>(all));
        drop(guard);
        if let Err(e) = result {
            warn!(target: SCRIPT_ERRORS, resource = %host.name, "view callback failed: {e}");
        }
    }

    /// The answer to a dialog -> the callback of the resource that showed it: `callback(player, button, item, text,
    /// values)`, with a 1-based button and item. The answer is a request: `dlmp.issuer()` returns the player.
    pub fn dispatch_dialog_response(&self, response: &DialogResponse) {
        let entry = {
            let mut reg = self.registries.borrow_mut();
            let at = reg.dialogs.iter().position(|d| d.dialog == response.dialog);
            at.map(|at| reg.dialogs.remove(at))
        };
        let Some(entry) = entry else {
            return;
        };
        let Some(host) = self.entry_of(entry.resource) else {
            return;
        };
        set_context(&host.lua, None, None);
        let values = match response
            .values
            .as_deref()
            .map(|v| args::form_values_table(&host.lua, v))
        {
            Some(Ok(table)) => Some(table),
            Some(Err(e)) => {
                warn!(target: SCRIPT_ERRORS, resource = %host.name, "form values failed: {e}");
                return;
            }
            None => None,
        };
        let issuer = self.player_issuer(response.player);
        let guard = host.watchdog.arm(Call::new(CallKind::Callback, "dialog", &entry.func));
        let result = self.with_issuer(entry.resource, issuer, || {
            entry.func.call::<Value>((
                self.player_handle(response.player),
                u32::from(response.button) + 1,
                response.item.map(|i| u32::from(i) + 1),
                response.text.clone(),
                values,
            ))
        });
        drop(guard);
        if let Err(e) = result {
            warn!(target: SCRIPT_ERRORS, resource = %host.name, "dialog callback failed: {e}");
        }
    }

    /// What the player of an edit session did -> the resource that opened it, and only for that resource's own
    /// entities: `entity_select(player, entity|nil, mode)`, `entity_edit(player, entity, x, y, z, rx, ry, rz)` or, for
    /// a gang zone, `entity_edit(player, zone, min_x, min_y, max_x, max_y)`, `edit_end(player)`. See
    /// docs/protocol/editor.md §EntityEdit.
    pub fn dispatch_edit_event(&self, event: &EditEvent) {
        let owner = {
            let reg = self.registries.borrow();
            let owner = reg
                .edit_sessions
                .iter()
                .find(|(_, p)| *p == event.player)
                .map(|(r, _)| *r);
            let entity = match event.kind {
                EditEventKind::Select(e) | EditEventKind::Pick(e) | EditEventKind::Commit { entity: e, .. } => Some(e),
                EditEventKind::Reshape { colshape, .. } => Some(EditEntity::Colshape(colshape)),
                EditEventKind::Deselect | EditEventKind::Ended => None,
            };
            let owns = |owner: ResourceId, entity: EditEntity| reg.owned.owns(owner, entity);
            match (owner, entity) {
                (None, _) => return,
                (Some(owner), Some(entity)) if !owns(owner, entity) => {
                    drop(reg);
                    let _ = dispatch::access(&self.dispatch, |api, sends| {
                        let pick = matches!(event.kind, EditEventKind::Pick(_));
                        sends.extend(api.refuse_edit_pick(event.player, entity, pick));
                    });
                    return;
                }
                (Some(owner), _) => owner,
            }
        };
        let root = ElementId::ResourceRoot(owner);
        let on = |entity: EditEntity| match entity {
            EditEntity::Object(o) => ElementId::Object {
                id: o.0,
                owner: Some(owner),
            },
            EditEntity::Vehicle(v) => ElementId::Vehicle {
                id: v.0,
                owner: Some(owner),
            },
            EditEntity::Pickup(p) => ElementId::Pickup {
                id: p.0,
                owner: Some(owner),
            },
            EditEntity::GangZone(z) => ElementId::GangZone {
                id: z.0,
                owner: Some(owner),
            },
            EditEntity::Colshape(c) => ElementId::Colshape {
                id: c.0,
                owner: Some(owner),
            },
        };
        let handle = |lua: &Lua, entity: EditEntity| self.edit_entity_handle(lua, entity);
        let player = || self.player_handle(event.player);
        let _ = match event.kind {
            EditEventKind::Select(entity) => self.dispatch_event_with("entity_select", on(entity), false, |lua| {
                (player(), handle(lua, entity)?, "select").into_lua_multi(lua)
            }),
            EditEventKind::Pick(entity) => self.dispatch_event_with("entity_select", on(entity), false, |lua| {
                (player(), handle(lua, entity)?, "pick").into_lua_multi(lua)
            }),
            EditEventKind::Deselect => self.dispatch_event_with("entity_select", root, false, |lua| {
                (player(), Value::Nil, "select").into_lua_multi(lua)
            }),
            EditEventKind::Commit { entity, pos, rot } => {
                let rev = match entity {
                    EditEntity::Vehicle(v) => dispatch::read(&self.dispatch, |api| api.vehicle_pose_rev(v))
                        .ok()
                        .flatten()
                        .map(u32::from),
                    EditEntity::Pickup(p) => dispatch::read(&self.dispatch, |api| api.pickup_pose_rev(p))
                        .ok()
                        .flatten(),
                    EditEntity::GangZone(z) => dispatch::read(&self.dispatch, |api| api.gang_zone_rev(z))
                        .ok()
                        .flatten(),
                    EditEntity::Object(_) | EditEntity::Colshape(_) => None,
                };
                let result = self.dispatch_event_with("entity_edit", on(entity), false, |lua| match entity {
                    // A zone's commit carries its min corner in `pos` and its max corner in `rot`.
                    EditEntity::GangZone(_) => {
                        (player(), handle(lua, entity)?, pos[0], pos[1], rot[0], rot[1]).into_lua_multi(lua)
                    }
                    _ => (
                        player(),
                        handle(lua, entity)?,
                        pos[0],
                        pos[1],
                        pos[2],
                        rot[0],
                        rot[1],
                        rot[2],
                    )
                        .into_lua_multi(lua),
                });
                // Applied or not, the proposal leaves the copy: it shows what the server holds.
                let _ = dispatch::access(&self.dispatch, |api, sends| match entity {
                    EditEntity::Object(object) => sends.extend(api.resend_object(event.player, object)),
                    EditEntity::Vehicle(vehicle) => {
                        if let Some(rev) = rev.and_then(|rev| u16::try_from(rev).ok()) {
                            sends.extend(api.resend_vehicle_pose(event.player, vehicle, rev));
                        }
                    }
                    EditEntity::Pickup(pickup) => {
                        if let Some(rev) = rev {
                            sends.extend(api.resend_pickup_pose(event.player, pickup, rev));
                        }
                    }
                    EditEntity::GangZone(zone) => {
                        if let Some(rev) = rev {
                            api.resend_gang_zone(event.player, zone, rev);
                        }
                    }
                    EditEntity::Colshape(_) => {}
                });
                result
            }
            EditEventKind::Reshape { colshape, ref form } => {
                let entity = EditEntity::Colshape(colshape);
                let rev = dispatch::read(&self.dispatch, |api| api.colshape_rev(colshape))
                    .ok()
                    .flatten();
                let result = self.dispatch_event_with("entity_edit", on(entity), false, |lua| {
                    (player(), handle(lua, entity)?, args::colshape_form_table(lua, form)?).into_lua_multi(lua)
                });
                if let Some(rev) = rev {
                    let _ = dispatch::read(&self.dispatch, |api| {
                        api.resend_colshape(event.player, colshape, rev);
                    });
                }
                result
            }
            EditEventKind::Ended => {
                self.registries
                    .borrow_mut()
                    .edit_sessions
                    .retain(|(_, p)| *p != event.player);
                self.dispatch_event_with("edit_end", root, false, |lua| (player(),).into_lua_multi(lua))
            }
        };
    }

    /// The Lua handle of an entity an edit session works on.
    fn edit_entity_handle(&self, lua: &Lua, entity: EditEntity) -> mlua::Result<Value> {
        match entity {
            EditEntity::Object(o) => LuaObject {
                id: o,
                ctx: self.dispatch.clone(),
            }
            .into_lua(lua),
            EditEntity::Vehicle(v) => self.vehicle_handle(v).into_lua(lua),
            EditEntity::Pickup(p) => LuaPickup {
                id: p,
                ctx: self.dispatch.clone(),
            }
            .into_lua(lua),
            EditEntity::GangZone(z) => LuaGangZone {
                id: z,
                ctx: self.dispatch.clone(),
            }
            .into_lua(lua),
            EditEntity::Colshape(c) => LuaColshape {
                id: c,
                ctx: self.dispatch.clone(),
            }
            .into_lua(lua),
        }
    }

    /// What the player of an edit session did in its Studio -> `studio_action(player, name, args)` of the resource that
    /// opened the session. A `select_group` naming an entity of another resource is refused whole, unheard by the
    /// resource. See docs/protocol/editor.md §StudioAction.
    pub fn dispatch_studio_event(&self, event: &StudioEvent) {
        let (owner, foreign) = {
            let reg = self.registries.borrow();
            let owner = reg
                .edit_sessions
                .iter()
                .find(|(_, p)| *p == event.player)
                .map(|(r, _)| *r);
            let foreign = owner.is_some_and(|owner| !event.action.entities.iter().all(|e| reg.owned.owns(owner, *e)));
            (owner, foreign)
        };
        let Some(owner) = owner else {
            return;
        };
        if foreign {
            // The client's tool keeps a group until it hears; the resource's selection stays as it was.
            let _ = dispatch::access(&self.dispatch, |api, sends| {
                if let Ok(packets) = api.studio_answer(event.player, event.action.action, false, STUDIO_FOREIGN) {
                    sends.extend(packets);
                }
            });
            return;
        }
        let a = &event.action;
        // The player's own edits, field values among them: no other resource hears them, not even on the root.
        let source = ElementId::ResourceRoot(owner);
        let _ = self.dispatch_event_in(Some(owner), "studio_action", source, false, |_, lua| {
            let args = lua.create_table()?;
            if !a.target.is_empty() {
                args.set(if a.action == "rows" { "around" } else { "id" }, a.target.as_str())?;
            }
            if !a.key.is_empty() {
                args.set(if a.action == "rows" { "group" } else { "key" }, a.key.as_str())?;
            }
            let value = match &a.value {
                StudioValueArg::None | StudioValueArg::Color(None) => Value::Nil,
                StudioValueArg::Number(n) => Value::Number(*n),
                StudioValueArg::Integer(i) => Value::Integer(*i),
                StudioValueArg::Toggle(on) => Value::Boolean(*on),
                StudioValueArg::Text(text) => Value::String(lua.create_string(text)?),
                StudioValueArg::Color(Some(rgb)) => Value::Integer(i64::from(*rgb)),
            };
            match a.action {
                "rows" => args.set("page", value)?,
                "search" => {
                    args.set("text", value)?;
                    args.set("models", lua.create_sequence_from(a.models.iter().copied())?)?;
                }
                "setting" | "set_field" | "set_attr" | "block" => args.set("value", value)?,
                "select_group" => {
                    let entities = lua.create_table()?;
                    for (i, entity) in a.entities.iter().enumerate() {
                        entities.raw_set(i + 1, self.edit_entity_handle(lua, *entity)?)?;
                    }
                    args.set("entities", entities)?;
                }
                // A rectangle on the ground: `pos` holds its min corner, `rot` its max corner.
                "place_area" => {
                    args.set("min_x", a.pos[0])?;
                    args.set("min_y", a.pos[1])?;
                    args.set("max_x", a.rot[0])?;
                    args.set("max_y", a.rot[1])?;
                }
                "place" => {
                    for (name, v) in ["x", "y", "z", "rx", "ry", "rz"]
                        .iter()
                        .zip(a.pos.iter().chain(a.rot.iter()))
                    {
                        args.set(*name, *v)?;
                    }
                }
                _ => {}
            }
            (self.player_handle(event.player), a.action, args).into_lua_multi(lua)
        });
    }

    /// A move, a pick or a close in a menu -> the callback of the resource that showed it. A close ends the entry. A pick
    /// and a close answer the menu, a request of the player: `dlmp.issuer()` returns the player.
    pub fn dispatch_menu_event(&self, event: &MenuEvent) {
        let (resource, func) = {
            let mut reg = self.registries.borrow_mut();
            let Some(at) = reg
                .menus
                .iter()
                .position(|m| m.menu == event.menu && m.player == event.player)
            else {
                return;
            };
            let entry = &reg.menus[at];
            let resource = entry.resource;
            let func = match event.kind {
                MenuEventKind::Hover(_) => entry.on_hover.clone(),
                MenuEventKind::Select(_) => entry.on_select.clone(),
                MenuEventKind::Close => entry.on_close.clone(),
            };
            if event.kind == MenuEventKind::Close {
                reg.menus.remove(at);
            }
            (resource, func)
        };
        let Some(func) = func else {
            return;
        };
        let Some(host) = self.entry_of(resource) else {
            return;
        };
        set_context(&host.lua, None, None);
        let player = self.player_handle(event.player);
        let issuer = match event.kind {
            MenuEventKind::Hover(_) => None,
            MenuEventKind::Select(_) | MenuEventKind::Close => self.player_issuer(event.player),
        };
        let guard = host.watchdog.arm(Call::new(CallKind::Callback, "menu", &func));
        let result = self.with_issuer(resource, issuer, || match &event.kind {
            MenuEventKind::Hover(name) | MenuEventKind::Select(name) => func.call::<Value>((player, name.clone())),
            MenuEventKind::Close => func.call::<Value>(player),
        });
        drop(guard);
        if let Err(e) = result {
            warn!(target: SCRIPT_ERRORS, resource = %host.name, "menu callback failed: {e}");
        }
    }

    /// An answer or a timeout -> the callback of the resource that showed the offer, once.
    pub fn dispatch_offer_event(&self, event: &OfferEvent) {
        let (resource, func) = {
            let mut reg = self.registries.borrow_mut();
            let Some(at) = reg
                .offers
                .iter()
                .position(|o| o.offer == event.offer && o.player == event.player)
            else {
                return;
            };
            let entry = reg.offers.remove(at);
            (entry.resource, entry.on_answer)
        };
        let Some(func) = func else {
            return;
        };
        let Some(host) = self.entry_of(resource) else {
            return;
        };
        set_context(&host.lua, None, None);
        let player = self.player_handle(event.player);
        let answer = match event.answer {
            OfferAnswer::Accept => "accept",
            OfferAnswer::Decline => "decline",
            OfferAnswer::Timeout => "timeout",
        };
        let guard = host.watchdog.arm(Call::new(CallKind::Callback, "offer", &func));
        let result = func.call::<Value>((player, answer));
        drop(guard);
        if let Err(e) = result {
            warn!(target: SCRIPT_ERRORS, resource = %host.name, "offer callback failed: {e}");
        }
    }

    /// An answer to a move -> the callback of the resource that offered it, once.
    pub fn dispatch_redirect_event(&self, event: &RedirectEvent) {
        let (resource, func) = {
            let mut reg = self.registries.borrow_mut();
            let Some(at) = reg
                .redirects
                .iter()
                .position(|r| r.redirect == event.redirect && r.player == event.player)
            else {
                return;
            };
            let entry = reg.redirects.remove(at);
            (entry.resource, entry.on_answer)
        };
        let Some(func) = func else {
            return;
        };
        let Some(host) = self.entry_of(resource) else {
            return;
        };
        set_context(&host.lua, None, None);
        let player = self.player_handle(event.player);
        let answer = if event.accepted { "accept" } else { "decline" };
        let guard = host.watchdog.arm(Call::new(CallKind::Callback, "redirect", &func));
        let result = func.call::<Value>((player, answer));
        drop(guard);
        if let Err(e) = result {
            warn!(target: SCRIPT_ERRORS, resource = %host.name, "redirect callback failed: {e}");
        }
    }

    /// `checkpoint_enter(player, checkpoint)` / `checkpoint_leave(player, checkpoint)`; the checkpoint is parented to its
    /// creator's resource_root. Dropped when an earlier handler of the pass removed the checkpoint.
    pub fn dispatch_checkpoint_event(&self, event: &CheckpointEvent) {
        let exists = dispatch::read(&self.dispatch, |api| api.checkpoint_player(event.checkpoint).is_some());
        if !matches!(exists, Ok(true)) {
            return;
        }
        let owner = self.registries.borrow().owned.owner_of(event.checkpoint);
        let source = ElementId::Checkpoint {
            id: event.checkpoint.0,
            owner,
        };
        let name = if event.entered {
            "checkpoint_enter"
        } else {
            "checkpoint_leave"
        };
        let _ = self.dispatch_event_with(name, source, false, |lua| {
            (
                self.player_handle(event.player),
                LuaCheckpoint {
                    id: event.checkpoint,
                    ctx: self.dispatch.clone(),
                },
            )
                .into_lua_multi(lua)
        });
    }

    /// `world_marker_enter(player, marker)` / `world_marker_leave(player, marker)`; the marker is parented to its creator's
    /// resource_root. Dropped when an earlier handler of the pass removed the marker.
    pub fn dispatch_world_marker_event(&self, event: &WorldMarkerEvent) {
        let exists = dispatch::read(&self.dispatch, |api| api.world_marker(event.marker).is_some());
        if !matches!(exists, Ok(true)) {
            return;
        }
        let owner = self.registries.borrow().owned.owner_of(event.marker);
        let source = ElementId::WorldMarker {
            id: event.marker.0,
            owner,
        };
        let name = if event.entered {
            "world_marker_enter"
        } else {
            "world_marker_leave"
        };
        let _ = self.dispatch_event_with(name, source, false, |lua| {
            (
                self.player_handle(event.player),
                LuaWorldMarker {
                    id: event.marker,
                    ctx: self.dispatch.clone(),
                },
            )
                .into_lua_multi(lua)
        });
    }

    /// `object_move_end(object)`, parented to its creator's resource_root. Dropped when an earlier handler of the pass removed
    /// the object.
    pub fn dispatch_object_move_end(&self, object: ObjectId) {
        if !matches!(
            dispatch::read(&self.dispatch, |api| api.object_exists(object)),
            Ok(true)
        ) {
            return;
        }
        let owner = self.object_owner(object);
        let source = ElementId::Object { id: object.0, owner };
        let _ = self.dispatch_event_with("object_move_end", source, false, |lua| {
            (LuaObject {
                id: object,
                ctx: self.dispatch.clone(),
            },)
                .into_lua_multi(lua)
        });
    }

    /// `colshape_enter(colshape, player, vehicle)` / `colshape_leave(colshape, player, vehicle)`: one of the two is set; the
    /// colshape is parented to its creator's resource_root. Dropped when an earlier handler of the pass removed the colshape
    /// or the entity: a removal raises no event.
    pub fn dispatch_colshape_event(&self, event: &ColshapeEvent) {
        let live = dispatch::read(&self.dispatch, |api| {
            api.colshape_exists(event.colshape)
                && match event.entity {
                    ColshapeEntity::Player(id) => api.player(id).is_some(),
                    ColshapeEntity::Vehicle(id) => api.vehicle(id).is_some(),
                }
        });
        if !matches!(live, Ok(true)) {
            return;
        }
        let owner = self.registries.borrow().owned.owner_of(event.colshape);
        let source = ElementId::Colshape {
            id: event.colshape.0,
            owner,
        };
        let name = if event.entered {
            "colshape_enter"
        } else {
            "colshape_leave"
        };
        let _ = self.dispatch_event_with(name, source, false, |lua| {
            let (player, vehicle) = match event.entity {
                ColshapeEntity::Player(id) => (Some(self.player_handle(id)), None),
                ColshapeEntity::Vehicle(id) => (None, Some(self.vehicle_handle(id))),
            };
            (
                LuaColshape {
                    id: event.colshape,
                    ctx: self.dispatch.clone(),
                },
                player,
                vehicle,
            )
                .into_lua_multi(lua)
        });
    }

    /// `player_chat`: source = the sender (propagates to root). All handlers run; one returning `false`, failing or timing
    /// out cancels the default broadcast (`nil`/`true` let it through). Returns whether cancelled.
    pub fn dispatch_player_chat(&self, id: PlayerId, text: &str) -> bool {
        self.dispatch_refusable("player_chat", ElementId::Player(id.0), |lua| {
            (self.player_handle(id), text).into_lua_multi(lua)
        })
    }

    /// Dispatches a command line (without `/`) to command handlers in priority order, each token after the name a string
    /// arg. A handler returning `true` consumes it; returns whether consumed (else the caller sends "unknown command"). A bare
    /// line is silently consumed; a handler error neither consumes nor blocks lower handlers. The command is a request:
    /// `dlmp.issuer()` returns the player in each handler.
    pub fn dispatch_command(&self, id: PlayerId, text: &str) -> bool {
        let mut parts = text.split_whitespace();
        let Some(name) = parts.next() else {
            return true; // bare "/" — ignore silently
        };
        let args: Vec<String> = parts.map(str::to_string).collect();

        let matched: Vec<(ResourceId, mlua::Function)> = {
            let reg = self.registries.borrow();
            let mut m: Vec<_> = reg
                .commands
                .iter()
                .filter(|c| {
                    if c.case_sensitive {
                        c.name == name
                    } else {
                        c.name.eq_ignore_ascii_case(name)
                    }
                })
                .collect();
            m.sort_by_key(|c| (c.priority.rank(), c.seq));
            m.iter().map(|c| (c.resource, c.func.clone())).collect()
        };

        let issuer = self.player_issuer(id);
        for (rid, func) in matched {
            let Some(entry) = self.entry_of(rid) else { continue };
            set_context(&entry.lua, None, None);
            let guard = entry.watchdog.arm(Call::new(CallKind::Command, name, &func));
            let result = self.with_issuer(rid, issuer.clone(), || {
                func.call::<Value>((self.player_handle(id), mlua::Variadic::from_iter(args.iter().cloned())))
            });
            drop(guard);
            if let Some(entry) = self.entry_of(rid) {
                clear_context(&entry.lua);
            }
            match result {
                Ok(Value::Boolean(true)) => return true,
                Ok(_) => {}
                Err(e) => warn!(target: SCRIPT_ERRORS, "'/{name}' handler error: {e}"),
            }
        }
        false
    }

    /// A line of the local console for a resource's `add_console_command`; false when none holds its first word.
    pub fn dispatch_console_command(&self, line: &str) -> bool {
        self.run_console_command(line, &crate::sdk::Issuer::Console).is_some()
    }

    /// The right of the resource console command `name`: `Some(None)` for one that names no right, None when no
    /// resource holds it (ADR 0132).
    pub fn console_command_right(&self, name: &str) -> Option<Option<String>> {
        self.registries
            .borrow()
            .console_commands
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.right.clone())
    }

    /// Runs the resource console command that `line` names, in the name of `issuer`: what its handler printed, as an
    /// error when the handler returned `false` (it refused or failed), or the error it raised. None when no resource holds
    /// the command. The handler, and the tasks it starts, get the issuer from `dlmp.issuer()`.
    pub fn run_console_command(&self, line: &str, issuer: &crate::sdk::Issuer) -> Option<Result<String, String>> {
        let mut parts = line.split_whitespace();
        let name = parts.next()?;
        let found = self
            .registries
            .borrow()
            .console_commands
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c.resource, c.func.clone()));
        let (rid, func) = found?;
        let entry = self.entry_of(rid)?;
        let args: Vec<String> = parts.map(str::to_string).collect();
        set_context(&entry.lua, None, None);
        self.dispatch.borrow_mut().console_output = Some(String::new());
        let guard = entry.watchdog.arm(Call::new(CallKind::Console, name, &func));
        let result = self.with_issuer(rid, Some(issuer.clone()), || {
            func.call::<Value>(mlua::Variadic::from_iter(args))
        });
        drop(guard);
        let output = self.dispatch.borrow_mut().console_output.take().unwrap_or_default();
        clear_context(&entry.lua);
        Some(match result {
            Ok(Value::Boolean(false)) => Err(output),
            Ok(_) => Ok(output),
            Err(e) => {
                warn!(target: SCRIPT_ERRORS, "console command '{name}' failed: {e}");
                Err(format!("console command '{name}' failed: {e}"))
            }
        })
    }
}
