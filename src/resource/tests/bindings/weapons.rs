//! Weapon bindings: explosions, fire, weapon properties, drive-by and damage multipliers.

use super::*;
use crate::test_support::Harness;

#[test]
fn explosions_and_satchel_detonations_from_lua() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_detonate_satchels", dlmp.root, function(player)
                probe("detonate " .. player:id())
                return false
            end)
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                probe("explode " .. tostring(dlmp.create_explosion({ x = 1, y = 2, z = 3, type = 2, creator = p })))
                probe("plain " .. tostring(dlmp.create_explosion({ x = 1, y = 2, z = 3, type = 12, virtual_world = 1 })))
                local ok, err = dlmp.create_explosion({ x = 1, y = 2, z = 3, type = 13 })
                probe("type " .. tostring(ok) .. " " .. tostring(err:find("out of range") ~= nil))
                ok, err = dlmp.create_explosion({ x = 1, y = 2, z = 3, type = 0, creator = p, virtual_world = 2 })
                probe("world " .. tostring(ok) .. " " .. tostring(err:find("another virtual world") ~= nil))
                ok, err = dlmp.detonate_satchels(p)
                probe("satchels " .. tostring(ok) .. " " .. tostring(err:find("no live satchel") ~= nil))
                probe("bad " .. tostring(pcall(dlmp.create_explosion, { x = 1, y = 2, z = 3 })))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = { h.tick_timers(base + Duration::from_millis(60)) };
    assert!(
        sends.iter().any(|s| matches!(
            s.packet,
            Outbound::CreateExplosion {
                kind: 2,
                creator: Some((0, _)),
                ..
            }
        )),
        "the creator's own copy blows up too"
    );
    let refused = {
        h.run_in_dispatch(|h| {
            h.dispatch_player_detonate_satchels(&crate::sdk::SatchelDetonateRequest { player: PlayerId(0) })
        })
        .0
    };
    assert!(refused, "a handler returning false keeps the satchels");
    assert_eq!(
        *log.borrow(),
        vec![
            "explode true",
            "plain true",
            "type nil true",
            "world nil true",
            "satchels nil true",
            "bad false",
            "detonate 0",
        ]
    );
}

#[test]
fn fire_from_lua() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                probe("fire " .. tostring(dlmp.create_fire({ x = 1, y = 2, z = 3, size = 3, creator = p })))
                probe("plain " .. tostring(dlmp.create_fire({ x = 1, y = 2, z = 3, virtual_world = 1 })))
                local ok, err = dlmp.create_fire({ x = 1, y = 2, z = 3, size = 4 })
                probe("size " .. tostring(ok) .. " " .. tostring(err:find("out of range") ~= nil))
                ok, err = dlmp.create_fire({ x = 1, y = 2, z = 3, creator = p, interior = 4 })
                probe("world " .. tostring(ok) .. " " .. tostring(err:find("another virtual world") ~= nil))
                probe("out " .. tostring(dlmp.extinguish_fire({ x = 1, y = 2, z = 3 })))
                ok, err = dlmp.extinguish_fire({ x = 1, y = 2, z = 3, radius = 0 })
                probe("radius " .. tostring(ok) .. " " .. tostring(err:find("out of range") ~= nil))
                probe("bad " .. tostring(pcall(dlmp.create_fire, { x = 1, y = 2 })))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = { h.tick_timers(base + Duration::from_millis(60)) };
    let fires: Vec<_> = sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::CreateFire { size, creator, .. } => Some((size, creator.map(|c| c.0))),
            _ => None,
        })
        .collect();
    assert_eq!(fires, vec![(3.0, Some(0))], "the world-1 fire reaches nobody");
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::ExtinguishFire { radius, .. } if radius == crate::sdk::DEFAULT_EXTINGUISH_RADIUS
    )));
    assert_eq!(
        *log.borrow(),
        vec![
            "fire true",
            "plain true",
            "size nil true",
            "world nil true",
            "out true",
            "radius nil true",
            "bad false",
        ]
    );
}

#[test]
fn weapon_properties_and_allowed_weapons_from_lua() {
    // A property reads the game's own until set; a wrong tier, name or entry is a refusal (nil, err).
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("range " .. dlmp.weapon_property(31, nil, "range"))
                probe("set " .. tostring(dlmp.set_weapon_property(31, "pro", "damage", 50)))
                probe("damage " .. dlmp.weapon_property(31, "pro", "damage"))
                local ok, err = dlmp.set_weapon_property(31, "elite", "damage", 50)
                probe("tier " .. tostring(ok) .. " " .. tostring(err ~= nil))
                ok, err = dlmp.set_weapon_property(31, "std", "speed", 1)
                probe("name " .. tostring(ok) .. " " .. tostring(err ~= nil))
                ok, err = dlmp.set_weapon_property(33, "pro", "damage", 1)
                probe("entry " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe("move_and_fire " .. tostring(dlmp.weapon_property(24, nil, "move_and_fire")))
                probe("set " .. tostring(dlmp.set_weapon_property(24, nil, "move_and_fire", true)))
                probe("move_and_fire " .. tostring(dlmp.weapon_property(24, nil, "move_and_fire")))
                ok, err = dlmp.set_weapon_property(24, "pro", "heavy", true)
                probe("heavy " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe("number flag " .. tostring(pcall(dlmp.set_weapon_property, 24, nil, "heavy", 1)))
                probe("move_speed " .. dlmp.weapon_property(24, "pro", "move_speed"))
                probe("set " .. tostring(dlmp.set_weapon_property(24, nil, "anim_breakout_time", 0.25)))
                probe("anim_breakout_time " .. dlmp.weapon_property(24, nil, "anim_breakout_time"))
                probe("boolean breakout " .. tostring(pcall(dlmp.set_weapon_property, 24, nil, "anim_breakout_time", true)))
                probe("allowed " .. tostring(dlmp.is_weapon_allowed(38)))
                probe("ban " .. tostring(dlmp.set_weapon_allowed(38, false)))
                probe("allowed " .. tostring(dlmp.is_weapon_allowed(38)))
            end)
            "#,
    );
    {
        let at = h.session.now() + Duration::from_millis(60);
        h.tick_timers(at);
    }
    assert!(!h.session.api().weapon_allowed(38));
    assert_eq!(
        *log.borrow(),
        vec![
            "range 90.0",
            "set true",
            "damage 50.0",
            "tier nil true",
            "name nil true",
            "entry nil true",
            "move_and_fire false",
            "set true",
            "move_and_fire true",
            "heavy nil true",
            "number flag false",
            "move_speed 1.5",
            "set true",
            "anim_breakout_time 0.25",
            "boolean breakout false",
            "allowed true",
            "ban true",
            "allowed false",
        ]
    );
}

#[test]
fn driveby_interval_is_set_and_read_from_lua() {
    // A valid interval applies, nil restores the default; a weapon without drive-by or an out-of-range interval is a
    // refusal (nil, err), not a Lua error.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("default " .. tostring(dlmp.driveby_interval(31)))
                probe("set " .. tostring(dlmp.set_driveby_interval(31, 60)))
                probe("now " .. dlmp.driveby_interval(31))
                local ok, err = dlmp.set_driveby_interval(38, 100)
                probe("minigun " .. tostring(ok) .. " " .. tostring(err ~= nil))
                ok, err = dlmp.set_driveby_interval(31, 10)
                probe("fast " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe("none " .. tostring(dlmp.driveby_interval(38)))
                dlmp.set_driveby_interval(24, 500)
                assert(dlmp.set_driveby_interval(24, nil))
                probe("reset " .. tostring(dlmp.driveby_interval(24)))
            end)
            "#,
    );
    {
        let at = h.session.now() + Duration::from_millis(60);
        h.tick_timers(at);
    }
    assert_eq!(h.session.api().driveby_interval(31), Some(60));
    assert_eq!(
        *log.borrow(),
        vec![
            "default nil",
            "set true",
            "now 60",
            "minigun nil true",
            "fast nil true",
            "none nil",
            "reset nil",
        ]
    );
}

#[test]
fn glitches_and_a_forced_reload_from_lua() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("default " .. tostring(dlmp.is_glitch_allowed("fast_fire")))
                probe("set " .. tostring(dlmp.set_glitch_allowed("fast_fire", true)))
                probe("fire " .. tostring(dlmp.is_glitch_allowed("fast_fire")))
                probe("reload " .. tostring(dlmp.is_glitch_allowed("quick_reload")))
                local ok, err = dlmp.set_glitch_allowed("fast_sprint", true)
                probe("unknown " .. tostring(ok) .. " " .. tostring(err:find("unknown weapon glitch") ~= nil))
                ok, err = dlmp.is_glitch_allowed("fast_sprint")
                probe("unknown " .. tostring(ok) .. " " .. tostring(err:find("unknown weapon glitch") ~= nil))
                local p = dlmp.get_player(0)
                ok, err = p:reload_weapon()
                probe("unarmed " .. tostring(ok) .. " " .. tostring(err:find("needs a reload") ~= nil))
                p:give_weapon(31, 100, true)
                p:set_ammo(31, 100, 10)
                probe("reload " .. tostring(p:reload_weapon()))
            end)
            "#,
    );
    let at = h.session.now() + Duration::from_millis(60);
    let sends = h.tick_timers(at);
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ReloadWeapon { weapon_type: 31, .. }))
    );
    assert_eq!(
        *log.borrow(),
        vec![
            "default false",
            "set true",
            "fire true",
            "reload false",
            "unknown nil true",
            "unknown nil true",
            "unarmed nil true",
            "reload true",
        ]
    );
}

#[test]
fn damage_multiplier_is_set_and_read_from_lua() {
    // A valid multiplier applies, nil restores the game's own; a weapon without one or a value out of range is a refusal
    // (nil, err), not a Lua error.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("default " .. dlmp.damage_multiplier(51))
                probe("set " .. tostring(dlmp.set_damage_multiplier(51, 0.5)))
                probe("now " .. dlmp.damage_multiplier(51))
                local ok, err = dlmp.set_damage_multiplier(24, 2)
                probe("deagle " .. tostring(ok) .. " " .. tostring(err ~= nil))
                ok, err = dlmp.set_damage_multiplier(8, 11)
                probe("high " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe("none " .. tostring(dlmp.damage_multiplier(24)))
                dlmp.set_damage_multiplier(8, 3)
                assert(dlmp.set_damage_multiplier(8, nil))
                probe("reset " .. dlmp.damage_multiplier(8))
            end)
            "#,
    );
    {
        let at = h.session.now() + Duration::from_millis(60);
        h.tick_timers(at);
    }
    assert_eq!(h.session.api().damage_multiplier(51), Some(0.5));
    assert_eq!(
        *log.borrow(),
        vec![
            "default 1.0",
            "set true",
            "now 0.5",
            "deagle nil true",
            "high nil true",
            "none nil",
            "reset 1.0",
        ]
    );
}

#[test]
fn projectiles_from_lua() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                local x, y, z = p:position()
                probe("rocket " .. tostring(dlmp.create_projectile({
                    type = 19, x = x, y = y, z = z + 30, dx = 0, dy = 0, dz = -1, creator = p,
                })))
                probe("bomb " .. tostring(dlmp.create_projectile({ type = 21, x = x, y = y, z = z + 300 })))
                local ok, err = dlmp.create_projectile({ type = 19, x = x, y = y, z = z })
                probe("aimless " .. tostring(ok) .. " " .. tostring(err:find("needs one") ~= nil))
                ok, err = dlmp.create_projectile({ type = 39, x = x, y = y, z = z })
                probe("satchel " .. tostring(ok) .. " " .. tostring(err:find("not one the server launches") ~= nil))
                probe("half " .. tostring(pcall(dlmp.create_projectile, { type = 16, x = x, y = y, z = z, dx = 1 })))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::CreateProjectile {
            weapon: 19,
            creator: Some((0, _)),
            forward,
            ..
        } if forward == [0.0, 0.0, -1.0]
    )));
    assert_eq!(
        *log.borrow(),
        vec![
            "rocket true",
            "bomb true",
            "aimless nil true",
            "satchel nil true",
            "half false"
        ]
    );
}

#[test]
fn a_world_weapon_belongs_to_its_resource_and_names_itself_in_the_damage_it_deals() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            dlmp.add_event_handler("player_damage", dlmp.root, function(victim, attacker, weapon, part, amount, shooter)
                probe("shot " .. tostring(attacker) .. " " .. tostring(shooter))
            end)
            function make()
                local p = dlmp.get_player(0)
                local x, y, z = p:position()
                w = assert(dlmp.create_weapon({ weapon = 31, x = x, y = y + 10, z = z, rz = 180 }))
                assert(tostring(w) == "weapon:" .. w:id())
                assert(w:weapon() == 31)
                assert(select(3, w:rotation()) == 180)
                assert(w:aim_target() == nil)
                assert(w:aim_at(p) and w:aim_target() == p)
                assert(w:aim_at(x, y, z) and select(2, w:aim_target()) == y)
                assert(w:stop_aiming() and w:aim_target() == nil)
                assert(not w:is_firing() and w:set_firing(true) and w:is_firing())
                assert(w:fire())
                assert(w:set_fire_interval(500) and w:fire_interval() == 500)
                local bad, err = w:set_fire_interval(1)
                assert(bad == nil and err ~= nil)
                assert(w:set_fire_interval(nil) and w:fire_interval() ~= 500)
                local launcher, why = dlmp.create_weapon({ weapon = 35, x = x, y = y, z = z })
                assert(launcher == nil and why:find("cannot stand in the world"), why)
                return true
            end
            function destroy()
                assert(dlmp.destroy_weapon(w))
                local gone, reason = w:position()
                assert(gone == nil and reason ~= nil)
                return true
            end
        "#;
    let (owner, owner_log) = start_with_probe(&mut h, "owner", script);
    let (_other, other_log) = start_with_probe(&mut h, "other", script);
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(owner).expect("vm").load(code).eval::<bool>().expect("eval"))
            .0
    };
    assert!(eval(&mut h, "return make()"));
    let weapon = h.host.registries.borrow().owned.every::<crate::sdk::WorldWeaponId>()[0];
    h.run_in_dispatch(|h| {
        h.dispatch_player_damage(&crate::event::PlayerDamage {
            victim: PlayerId(0),
            attacker: None,
            actor: None,
            world_weapon: Some(weapon),
            weapon: 31,
            body_part: 3,
            amount: 10.0,
        });
    });
    assert_eq!(*owner_log.borrow(), vec![format!("shot nil weapon:{}", weapon.0)]);
    assert_eq!(*other_log.borrow(), vec!["shot nil nil"]);
    assert!(eval(&mut h, "return destroy()"));
    assert!(h.session.api().world_weapon(weapon).is_none());

    // A stop takes the rest back.
    assert!(eval(&mut h, "return make()"));
    let survivor = h.host.registries.borrow().owned.every::<crate::sdk::WorldWeaponId>()[0];
    h.run_in_dispatch(|h| h.stop_resource(owner)).0.expect("stopped");
    assert!(h.session.api().world_weapon(survivor).is_none());
}

#[test]
fn weapon_info_and_find_weapon_from_lua() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function info(weapon)
                local i = dlmp.weapon_info(weapon)
                probe(string.format("[%s] %s", weapon, i and i.name .. " " .. tostring(i.slot) or "nil"))
            end
            local function find(text)
                local weapon, err = dlmp.find_weapon(text)
                probe(string.format("[%s] %s", tostring(text), weapon or err))
            end
            for _, weapon in ipairs({ 31, 0, 51, 47, -1 }) do
                info(weapon)
            end
            for _, text in ipairs({ "m4", "Desert", "pistol", 22, "19", "goggles" }) do
                find(text)
            end
            find(nil)
            probe("[1.5] raises " .. tostring(not pcall(dlmp.find_weapon, 1.5)))
        "#,
    );
    assert_eq!(
        *log.borrow(),
        vec![
            "[31] M4 5",
            "[0] Fist nil",
            "[51] Explosion nil",
            "[47] nil",
            "[-1] nil",
            "[m4] 31",
            "[Desert] 24",
            "[pistol] 23",
            "[22] 22",
            "[19] no such weapon 19",
            "[goggles] 'goggles' matches 2 weapons: Night Vision Goggles (44), Thermal Goggles (45)",
            "[nil] no weapon number or name given",
            "[1.5] raises true",
        ]
    );
}
