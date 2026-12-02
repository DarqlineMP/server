//! The Lua face of the headless world in a test file: the world handle a test gets, and the virtual players it joins.
//! Reference: resources/.types/dlmp_test.lua.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use mlua::{Lua, MultiValue, Table, UserData, UserDataMethods, UserDataRef};

use super::world::{SLICE, World};

/// How fast a virtual player walks, in m/s: a run, under the server's limit for a body on foot.
const RUN_SPEED: f32 = 7.0;
/// The longest `advance` takes in one call: a day.
const MAX_ADVANCE_MS: f64 = 86_400_000.0;

/// The world handle a test function gets.
pub(super) struct WorldRef(pub Rc<RefCell<World>>);

/// A virtual player: a client of the world that joined it.
pub(super) struct PlayerRef {
    world: Rc<RefCell<World>>,
    index: usize,
}

fn fail<T>(message: impl Into<String>) -> mlua::Result<T> {
    Err(mlua::Error::runtime(message.into()))
}

impl UserData for WorldRef {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("join", |_, this, name: Option<String>| {
            this.join(name)
                .map_err(|reason| mlua::Error::runtime(format!("the connection was refused: {reason}")))
        });
        methods.add_method("try_join", |_, this, name: Option<String>| {
            Ok(match this.join(name) {
                Ok(player) => (Some(player), None),
                Err(reason) => (None, Some(reason)),
            })
        });
        methods.add_method("advance", |_, this, ms: f64| {
            if !(0.0..=MAX_ADVANCE_MS).contains(&ms) {
                return fail(format!("advance takes 0..{MAX_ADVANCE_MS} ms"));
            }
            this.0
                .borrow_mut()
                .advance(Duration::from_secs_f64(ms / 1000.0))
                .map_err(mlua::Error::runtime)
        });
        methods.add_method(
            "call",
            |lua, this, (resource, func, args): (String, String, MultiValue)| {
                this.0.borrow_mut().call(lua, &resource, &func, args)
            },
        );
    }
}

impl WorldRef {
    // A virtual player named `name` (`player<n>` by default) joins; the server's reason when it is refused.
    fn join(&self, name: Option<String>) -> Result<PlayerRef, String> {
        let mut world = self.0.borrow_mut();
        let name = name.unwrap_or_else(|| format!("player{}", world.client_count() + 1));
        let index = world.join(&name)?;
        Ok(PlayerRef {
            world: self.0.clone(),
            index,
        })
    }
}

impl PlayerRef {
    // The player's own lane must be open, and its body alive for what only a living body does.
    fn alive(&self, world: &World, what: &str) -> mlua::Result<()> {
        let client = world.client(self.index);
        if !client.is_open() {
            return fail(format!("{} cannot {what}: not connected", client.name));
        }
        if !client.spawned || !client.frame.alive {
            return fail(format!("{} cannot {what}: not alive", client.name));
        }
        Ok(())
    }

    fn walk_to(&self, target: [f32; 3]) -> mlua::Result<()> {
        let mut world = self.world.borrow_mut();
        self.alive(&world, "walk")?;
        let step = RUN_SPEED * SLICE.as_secs_f32();
        loop {
            let frame = &mut world.client_mut(self.index).frame;
            let delta = [0, 1, 2].map(|i| target[i] - frame.pos[i]);
            let distance = delta.iter().map(|d| d * d).sum::<f32>().sqrt();
            if !distance.is_finite() {
                return fail("walk_to takes finite coordinates");
            }
            let arrived = distance <= step;
            if arrived {
                frame.pos = target;
                frame.vel = [0.0; 3];
            } else {
                let dir = delta.map(|d| d / distance);
                frame.pos = [0, 1, 2].map(|i| frame.pos[i] + dir[i] * step);
                // Per game step, as the game reports it.
                frame.vel = dir.map(|d| d * RUN_SPEED / 50.0);
                frame.yaw = dir[1].atan2(dir[0]).to_degrees();
            }
            world.finish_slice().map_err(mlua::Error::runtime)?;
            if arrived {
                return Ok(());
            }
            self.alive(&world, "walk")?;
        }
    }

    fn send(
        &self,
        make: impl FnOnce(&mut super::client::Client) -> mlua::Result<crate::protocol::Inbound>,
    ) -> mlua::Result<()> {
        let mut world = self.world.borrow_mut();
        let client = world.client_mut(self.index);
        if !client.is_open() {
            return fail(format!("{} is not connected", client.name));
        }
        let packet = make(client)?;
        world.send(self.index, packet).map_err(mlua::Error::runtime)
    }

    fn action(&self, name: &str, pressed: bool) -> mlua::Result<()> {
        self.send(|client| match client.actions.get(name) {
            Some(&id) => Ok(client.action(id, pressed)),
            None => fail(format!("no action '{name}' is declared to {}", client.name)),
        })
    }
}

impl UserData for PlayerRef {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // What the game sends.
        methods.add_method("chat", |_, this, text: String| {
            this.send(|client| client.chat(&text).map_or_else(|| fail("the line is too long"), Ok))
        });
        methods.add_method("command", |_, this, text: String| {
            let text = text.strip_prefix('/').unwrap_or(&text).to_string();
            this.send(|client| {
                client
                    .command(&text)
                    .map_or_else(|| fail("the command is too long"), Ok)
            })
        });
        methods.add_method("press", |_, this, name: String| this.action(&name, true));
        methods.add_method("release", |_, this, name: String| this.action(&name, false));
        methods.add_method("walk_to", |_, this, (x, y, z): (f32, f32, f32)| this.walk_to([x, y, z]));
        methods.add_method("pickup", |_, this, id: u32| {
            let at = {
                let world = this.world.borrow();
                let client = world.client(this.index);
                match client.pickups.get(&id) {
                    Some(pickup) => pickup.pos,
                    None => return fail(format!("pickup {id} is not shown to {}", client.name)),
                }
            };
            this.walk_to(at)?;
            this.send(|client| Ok(client.pickup_touch(id)))
        });
        methods.add_method("die", |_, this, killer: Option<UserDataRef<PlayerRef>>| {
            {
                let world = this.world.borrow();
                this.alive(&world, "die")?;
            }
            if let Some(killer) = killer {
                if !Rc::ptr_eq(&killer.world, &this.world) || killer.index == this.index {
                    return fail("the killer must be another player of the same world");
                }
                let killer_id = {
                    let world = killer.world.borrow();
                    let client = world.client(killer.index);
                    match client.id {
                        Some(id) if client.is_open() => id.0,
                        _ => return fail(format!("{} is not connected", client.name)),
                    }
                };
                this.send(|client| match client.tokens.get(&killer_id) {
                    Some(&token) => Ok(client.lethal_punch((killer_id, token))),
                    None => fail(format!("player {killer_id} is not shown to {}", client.name)),
                })?;
            }
            this.send(|client| Ok(client.death()))
        });
        methods.add_method("leave", |_, this, ()| {
            this.world.borrow_mut().leave(this.index).map_err(mlua::Error::runtime)
        });

        // What the client was told.
        methods.add_method("name", |_, this, ()| {
            Ok(this.world.borrow().client(this.index).name.clone())
        });
        methods.add_method("is_connected", |_, this, ()| {
            Ok(this.world.borrow().client(this.index).is_open())
        });
        methods.add_method("disconnect_reason", |_, this, ()| {
            Ok(this.world.borrow().client(this.index).closed.clone())
        });
        methods.add_method("is_spawned", |_, this, ()| {
            let world = this.world.borrow();
            let client = world.client(this.index);
            Ok(client.is_open() && client.spawned)
        });
        methods.add_method("messages", |lua, this, ()| {
            let world = this.world.borrow();
            let list = lua.create_table()?;
            for message in &world.client(this.index).messages {
                let row = lua.create_table()?;
                row.set("text", message.text.as_str())?;
                row.set("from", message.from.as_deref())?;
                list.push(row)?;
            }
            Ok(list)
        });
        methods.add_method("last_message", |_, this, ()| {
            Ok(this
                .world
                .borrow()
                .client(this.index)
                .messages
                .last()
                .map(|m| m.text.clone()))
        });
        methods.add_method("pickups", |lua, this, ()| {
            let world = this.world.borrow();
            let list = lua.create_table()?;
            for (id, pickup) in &world.client(this.index).pickups {
                let row: Table = lua.create_table()?;
                row.set("id", *id)?;
                row.set("model", pickup.model)?;
                row.set("x", pickup.pos[0])?;
                row.set("y", pickup.pos[1])?;
                row.set("z", pickup.pos[2])?;
                list.push(row)?;
            }
            Ok(list)
        });

        // The server's view of the player.
        methods.add_method("id", |_, this, ()| {
            let mut world = this.world.borrow_mut();
            Ok(world.player(this.index).map(|p| p.id.0))
        });
        methods.add_method("is_alive", |_, this, ()| {
            Ok(this
                .world
                .borrow_mut()
                .player(this.index)
                .is_some_and(|p| p.spawned && p.alive))
        });
        methods.add_method("health", |_, this, ()| {
            Ok(this.world.borrow_mut().player(this.index).map(|p| p.health))
        });
        methods.add_method("armor", |_, this, ()| {
            Ok(this.world.borrow_mut().player(this.index).map(|p| p.armor))
        });
        methods.add_method("money", |_, this, ()| {
            Ok(this.world.borrow_mut().player(this.index).map(|p| p.money))
        });
        methods.add_method("interior", |_, this, ()| {
            Ok(this.world.borrow_mut().player(this.index).map(|p| p.interior))
        });
        methods.add_method("virtual_world", |_, this, ()| {
            Ok(this.world.borrow_mut().player(this.index).map(|p| p.virtual_world))
        });
        methods.add_method("position", |_, this, ()| {
            Ok(match this.world.borrow_mut().player(this.index) {
                Some(p) => (Some(p.pos[0]), Some(p.pos[1]), Some(p.pos[2])),
                None => (None, None, None),
            })
        });
    }
}

/// Installs the globals a test file sees besides the libraries of a resource's sandbox (base without code loading,
/// `table`, `string`, `math`): `assert_eq`, `assert_near`, and a `print` that writes to the test's log. Standard output
/// may carry the MCP messages.
pub(super) fn install_helpers(lua: &Lua) -> mlua::Result<()> {
    for name in ["load", "loadfile", "dofile"] {
        lua.globals().set(name, mlua::Value::Nil)?;
    }
    let tostring: mlua::Function = lua.globals().get("tostring")?;
    let print = lua.create_function(move |_, args: MultiValue| {
        let mut parts = Vec::with_capacity(args.len());
        for value in args {
            parts.push(tostring.call::<mlua::String>(value)?.to_string_lossy());
        }
        tracing::info!(target: "test", "{}", parts.join("\t"));
        Ok(())
    })?;
    lua.globals().set("print", print)?;
    lua.load(
        r#"
        function assert_eq(actual, expected, message)
            if actual ~= expected then
                local prefix = message and (tostring(message) .. ": ") or ""
                error(prefix .. "expected " .. tostring(expected) .. ", got " .. tostring(actual), 2)
            end
            return actual
        end

        function assert_near(actual, expected, tolerance, message)
            tolerance = tolerance or 0.01
            if type(actual) ~= "number" or not (math.abs(actual - expected) <= tolerance) then
                local prefix = message and (tostring(message) .. ": ") or ""
                error(prefix .. "expected " .. tostring(expected) .. " within " .. tostring(tolerance) .. ", got "
                    .. tostring(actual), 2)
            end
            return actual
        end
        "#,
    )
    .set_name("=helpers")
    .exec()
}
