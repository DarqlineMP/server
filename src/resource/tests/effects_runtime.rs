//! Effects of resources (ADR 0107): declared in the manifest and checked at start, announced with numbers of their own,
//! changed for every player by `dlmp.set_effect`, put on entities by `set_effect` and shown or hidden for one player on a
//! game model as its texture is.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use super::super::ResourceId;
use crate::protocol::{
    EFFECT_GLOW, EFFECT_OVERLAY, EFFECT_SCROLL, EFFECT_TINT, EFFECT_UV_SCALE, EFFECT_VALUE_FIELDS, ENTITY_OBJECT,
    ENTITY_TEXTURE_ENTRY_LEN, EffectOverlay, EffectValues, Outbound, ResourceEffectEntry, padded_text,
    resource_effect_entries,
};
use crate::session::Send;
use crate::test_support::{Harness, addr, connect, deliver_departures, hello_of, join, nm_at};

fn fixture(tag: &str, name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_effects_{}_{tag}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), "").expect("fixture");
    dir
}

const NEON: &str = r#"
[effects.neon]
model = 1225
texture = "redallu"
tint = [1.0, 0.25, 0.25, 1.0]
glow = { color = [1.0, 0.5, 0.0], strength = 4.0 }

[effects.belt]
scroll = [0.0, -0.5]
uv_scale = 2.0

[effects.ghost]
opacity = 0.4
"#;

fn start(h: &mut Harness, tag: &str, name: &str, manifest: &str) -> (ResourceId, Vec<Send>) {
    let dir = fixture(tag, name, manifest);
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    (id.expect("starts"), sends)
}

fn refusal(h: &mut Harness, tag: &str, name: &str, manifest: &str) -> String {
    let dir = fixture(tag, name, manifest);
    h.run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect_err(tag)
        .to_string()
}

fn eval(h: &mut Harness, id: ResourceId, code: &str) -> (String, Vec<Send>) {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
}

// The sends of a newcomer's handshake at `a`.
fn newcomer(h: &mut Harness, a: SocketAddr) -> Vec<Send> {
    deliver_departures(&mut h.session);
    h.session.client_hello(&hello_of(nm_at(a)), a)
}

// The effects ResourceEffects announced among `sends`.
fn effects_announced(sends: &[Send]) -> Vec<ResourceEffectEntry> {
    sends
        .iter()
        .flat_map(|s| match &s.packet {
            Outbound::ResourceEffects { count, entries, .. } => {
                resource_effect_entries(*count, &entries[..]).expect("entries parse")
            }
            _ => Vec::new(),
        })
        .collect()
}

// An EffectValues: (to, effect, the values reached, the values they move to, what is left of each move).
type ValuesSent = (SocketAddr, u16, EffectValues, EffectValues, [u32; EFFECT_VALUE_FIELDS]);

// The EffectValues among `sends`.
fn values_sent(sends: &[Send]) -> Vec<ValuesSent> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::EffectValues {
                effect,
                from,
                to,
                duration_ms,
                ..
            } => Some((s.to[0], effect, from, to, duration_ms)),
            _ => None,
        })
        .collect()
}

// The changes that started each value's move, of each EffectValues among `sends`.
fn moves_sent(sends: &[Send]) -> Vec<[u32; EFFECT_VALUE_FIELDS]> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::EffectValues { moves, .. } => Some(moves),
            _ => None,
        })
        .collect()
}

// A PNG of 4 x 4 pixels.
fn png_fixture() -> Vec<u8> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 4, 4);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[200; 64]).unwrap();
    }
    png
}

// An EntityEffects set: (kind, id, [(effect, texture name)]).
type EffectSet = (u8, u32, Vec<(u16, String)>);

// The EntityEffects sets among `sends`.
fn entity_effects(sends: &[Send]) -> Vec<EffectSet> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::EntityEffects {
                kind,
                id,
                count,
                entries,
                ..
            } => Some((
                *kind,
                *id,
                entries[..usize::from(*count) * ENTITY_TEXTURE_ENTRY_LEN]
                    .chunks(ENTITY_TEXTURE_ENTRY_LEN)
                    .map(|e| {
                        (
                            u16::from_le_bytes([e[0], e[1]]),
                            padded_text(&e[4..]).expect("a name").to_string(),
                        )
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_resource_s_effects_reach_clients_with_their_numbers_targets_and_values() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (_, sends) = start(&mut h, "announce", "lights", NEON);
    let mut got = effects_announced(&sends);
    got.sort_by_key(|e| e.properties);
    assert_eq!(got.len(), 3);
    let numbers: Vec<u16> = got.iter().map(|e| e.effect).collect();
    assert!(numbers.iter().all(|&n| n != 0) && numbers[0] != numbers[1] && numbers[1] != numbers[2]);
    let neon = got
        .iter()
        .find(|e| e.properties == EFFECT_TINT | EFFECT_GLOW)
        .expect("neon");
    assert_eq!((neon.model, neon.texture.as_str()), (1225, "redallu"));
    assert_eq!(neon.values.tint, [1.0, 0.25, 0.25, 1.0]);
    assert_eq!((neon.values.glow, neon.values.glow_strength), ([1.0, 0.5, 0.0], 4.0));
    let belt = got
        .iter()
        .find(|e| e.properties == EFFECT_SCROLL | EFFECT_UV_SCALE)
        .expect("belt");
    assert_eq!((belt.model, belt.texture.as_str()), (0, ""));
    assert_eq!((belt.values.scroll, belt.values.uv_scale), ([0.0, -0.5], 2.0));
    assert_eq!(belt.values.tint, [1.0; 4], "an undeclared property keeps its default");
    // A run of effects alone has no file to fetch.
    let store = h.host.client_store();
    assert!(store.read().unwrap()["lights"].files.is_empty());
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::ResourceFiles { .. })),
        "no manifest to fetch"
    );
}

#[test]
fn an_effect_that_breaks_the_rules_refuses_the_start() {
    let cases = [
        (
            "upper",
            "[effects.Neon]\ntint = [1, 1, 1, 1]\n",
            "effect 'Neon' needs a name of [a-z0-9_-]",
        ),
        ("empty", "[effects.e]\n", "an effect declares at least one of"),
        (
            "scrollglow",
            "[effects.e]\nscroll = [1, 0]\nglow = { strength = 2 }\n",
            "scroll draws with no glow, opacity or uv_offset",
        ),
        (
            "scrollopacity",
            "[effects.e]\nscroll = [1, 0]\nopacity = 0.5\n",
            "scroll draws with no glow",
        ),
        (
            "scrolloffset",
            "[effects.e]\nscroll = [1, 0]\nuv_offset = [0.5, 0]\n",
            "scroll draws with no glow",
        ),
        (
            "tint",
            "[effects.e]\ntint = [11, 1, 1, 1]\n",
            "tint is red, green and blue of 0..10",
        ),
        ("alpha", "[effects.e]\ntint = [1, 1, 1, 2]\n", "alpha of 0..1"),
        (
            "glowcolor",
            "[effects.e]\nglow = { color = [2, 0, 0] }\n",
            "a glow's color is red, green and blue of 0..1",
        ),
        (
            "strength",
            "[effects.e]\nglow = { strength = 101 }\n",
            "a glow's strength is 0..100",
        ),
        ("opacity", "[effects.e]\nopacity = -0.1\n", "opacity is 0..1"),
        ("scroll", "[effects.e]\nscroll = [0, 101]\n", "scroll is -100..100"),
        ("scale", "[effects.e]\nuv_scale = 0\n", "uv_scale is 0.01..100"),
        (
            "offset",
            "[effects.e]\nuv_offset = [0, -200]\n",
            "uv_offset is -100..100",
        ),
        (
            "notexture",
            "[effects.e]\ntint = [1, 1, 1, 1]\nmodel = 1225\n",
            "model needs the texture of the model",
        ),
        (
            "players",
            "[effects.e]\ntint = [1, 1, 1, 1]\nplayers = \"chosen\"\n",
            "players needs the texture of a game model",
        ),
        (
            "texname",
            "[effects.e]\ntint = [1, 1, 1, 1]\nmodel = 1225\ntexture = \"T_Red\"\n",
            "must be the game's texture name",
        ),
        (
            "patternname",
            "[effects.e]\ntint = [1, 1, 1, 1]\ntexture = \"road[1]*\"\n",
            "or a pattern of one with * and ?",
        ),
        (
            "modellesstwice",
            "[effects.a]\ntint = [1, 1, 1, 1]\ntexture = \"*\"\n\n[effects.b]\nopacity = 0.5\ntexture = \"*\"\n",
            "effects 'a' and 'b' both draw on '*' of every game model",
        ),
        (
            "resnumber",
            "[effects.e]\ntint = [1, 1, 1, 1]\nmodel = 1194\ntexture = \"x\"\n",
            "1194 is no object, weapon, vehicle or skin model of the game",
        ),
        (
            "scrollcar",
            "[effects.e]\nscroll = [1, 0]\nmodel = 411\ntexture = \"infernus92body128\"\n",
            "scroll draws only on objects, weapons and the map, not on vehicle or skin model 411",
        ),
        (
            "twice",
            "[effects.a]\ntint = [1, 1, 1, 1]\nmodel = 1225\ntexture = \"redallu\"\n\n[effects.b]\nopacity = 0.5\nmodel = \
             1225\ntexture = \"redallu\"\n",
            "effects 'a' and 'b' both draw on 'redallu' of game model 1225",
        ),
        (
            "unknown",
            "[effects.e]\ntint = [1, 1, 1, 1]\nshine = 1\n",
            "unknown field",
        ),
        ("shortlist", "[effects.e]\ntint = [1, 1, 1]\n", "tint"),
    ];
    for (tag, manifest, expected) in cases {
        let mut h = Harness::new();
        let err = refusal(&mut h, tag, "fx", manifest);
        assert!(err.contains(expected), "{tag}: {err}");
    }
}

#[test]
fn a_second_resource_with_an_effect_on_the_same_texture_is_refused_and_an_image_beside_it_is_not() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    start(&mut h, "first", "city", NEON);
    let err = refusal(
        &mut h,
        "second",
        "town",
        "[effects.red]\ntint = [1, 0, 0, 1]\nmodel = 1225\ntexture = \"redallu\"\n",
    );
    assert!(
        err.contains(
            "effect 'red' of 'town' draws on 'redallu' of game model 1225, which effect 'neon' of the running \
             resource 'city' draws on"
        ),
        "{err}"
    );
    // A texture of the same game model's texture: one surface draws one image and one effect.
    let dir = fixture(
        "image",
        "paint",
        "[textures.barrel]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"b.png\"\n",
    );
    std::fs::write(dir.join("b.png"), png_fixture()).expect("fixture");
    h.run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("an image beside the effect starts");
}

#[test]
fn set_effect_changes_the_values_for_every_player_and_a_newcomer_gets_the_latest() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, sends) = start(&mut h, "values", "lights", NEON);
    let neon = effects_announced(&sends)
        .into_iter()
        .find(|e| e.model == 1225)
        .expect("neon")
        .effect;
    let (out, sends) = eval(
        &mut h,
        id,
        r#"local ok, err = dlmp.set_effect("neon", { tint = { 0.5, 0.5, 1, 1 }, glow = { strength = 0 } }, 2000)
           return tostring(ok or err)"#,
    );
    assert_eq!(out, "true");
    let sent = values_sent(&sends);
    assert_eq!(sent.len(), 1);
    let (to, effect, from, values, left) = sent[0];
    assert_eq!((to, effect), (addr(1), neon));
    assert_eq!(left, [2000, 0, 2000, 0, 0, 0, 0], "the values it names move");
    assert_eq!(
        (from.tint, from.glow_strength),
        ([1.0, 0.25, 0.25, 1.0], 4.0),
        "from the declared ones"
    );
    assert_eq!(values.tint, [0.5, 0.5, 1.0, 1.0]);
    assert_eq!(
        (values.glow, values.glow_strength),
        ([1.0, 0.5, 0.0], 0.0),
        "the glow's color it did not name stays"
    );
    assert!(values_sent(&h.session.tick()).is_empty(), "every client has the latest");

    // A newcomer a quarter of the way through the change gets the effects with the values the others draw, then those
    // values with what is left of each move.
    h.session.advance(Duration::from_millis(500));
    let sends = newcomer(&mut h, addr(2));
    let reached = effects_announced(&sends)
        .into_iter()
        .find(|e| e.effect == neon)
        .expect("neon")
        .values;
    assert_eq!(
        (reached.tint, reached.glow_strength),
        ([0.875, 0.3125, 0.4375, 1.0], 3.0)
    );
    let announced = sends
        .iter()
        .position(|s| s.to[0] == addr(2) && matches!(s.packet, Outbound::ResourceEffects { .. }))
        .expect("the effects");
    let latest = sends
        .iter()
        .position(|s| s.to[0] == addr(2) && matches!(s.packet, Outbound::EffectValues { .. }))
        .expect("the latest values");
    assert!(announced < latest);
    let (_, effect, from, values, left) = values_sent(&sends[latest..latest + 1])[0];
    assert_eq!(
        (effect, values.tint, left),
        (neon, [0.5, 0.5, 1.0, 1.0], [1500, 0, 1500, 0, 0, 0, 0])
    );
    assert_eq!((from.tint, from.glow_strength), ([0.875, 0.3125, 0.4375, 1.0], 3.0));
}

#[test]
fn a_change_of_one_value_leaves_the_move_of_another_under_way() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "apart", "lights", NEON);
    let (_, first) = eval(
        &mut h,
        id,
        r#"return tostring(dlmp.set_effect("neon", { tint = { 0, 0, 0, 1 } }, 2000))"#,
    );
    h.session.advance(Duration::from_millis(1000));
    let (out, sends) = eval(
        &mut h,
        id,
        r#"return tostring(dlmp.set_effect("neon", { glow = { strength = 1 } }))"#,
    );
    assert_eq!(out, "true");
    let (_, _, from, values, left) = values_sent(&sends)[0];
    assert_eq!(left, [1000, 0, 0, 0, 0, 0, 0], "the tint keeps moving");
    assert_eq!(
        (from.tint, values.tint),
        ([0.5, 0.125, 0.125, 1.0], [0.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(
        (from.glow_strength, values.glow_strength),
        (1.0, 1.0),
        "the strength steps at once"
    );
    let (tint, both) = (moves_sent(&first)[0], moves_sent(&sends)[0]);
    assert_eq!(tint, [tint[0], 0, 0, 0, 0, 0, 0]);
    assert_ne!(tint[0], 0);
    assert_eq!(
        both,
        [tint[0], 0, both[2], 0, 0, 0, 0],
        "the tint's move is the one under way"
    );
    assert!(both[2] != 0 && both[2] != tint[0], "the strength's move is a new one");
}

#[test]
fn a_change_of_an_undeclared_property_or_out_of_range_is_refused() {
    let mut h = Harness::new();
    let (id, _) = start(&mut h, "limits", "lights", NEON);
    let (out, _) = eval(
        &mut h,
        id,
        r#"
        local results = {}
        local function try(...)
            local ok, err = dlmp.set_effect(...)
            results[#results + 1] = tostring(ok or err)
        end
        try("nothing", { opacity = 1 })
        try("ghost", { glow = { strength = 1 } })
        try("ghost", { opacity = 1.5 })
        try("belt", { scroll = { 0, 200 } })
        try("ghost", { opacity = 0.5 }, 600001)
        try("lights.ghost", { opacity = 0.1 }, 600000)
        return table.concat(results, "|")
        "#,
    );
    let results: Vec<&str> = out.split('|').collect();
    assert!(results[0].contains("no effect of that name"), "{out}");
    assert!(results[1].contains("the effect declares no glow"), "{out}");
    assert!(results[2].contains("opacity is 0..1"), "{out}");
    assert!(results[3].contains("scroll is -100..100"), "{out}");
    assert!(results[4].contains("0..600000 ms"), "{out}");
    assert_eq!(results[5], "true", "a resource names an effect as <resource>.<effect>");
    for bad in [
        r#"dlmp.set_effect("ghost", { shine = 1 })"#,
        r#"dlmp.set_effect("neon", { tint = { 1, 1, 1 } })"#,
        r#"dlmp.set_effect("neon", { glow = { colour = { 1, 1, 1 } } })"#,
    ] {
        let (out, _) = eval(
            &mut h,
            id,
            &format!("local ok, err = pcall(function() {bad} end) return tostring(ok) .. ' ' .. tostring(err)"),
        );
        assert!(out.starts_with("false"), "{bad}: {out}");
    }
}

#[test]
fn an_object_takes_an_effect_lists_it_and_gives_it_back() {
    let mut h = Harness::new();
    join(&mut h.session, addr(1));
    let (id, sends) = start(&mut h, "object", "lights", NEON);
    let belt = effects_announced(&sends)
        .into_iter()
        .find(|e| e.properties & EFFECT_SCROLL != 0)
        .expect("belt")
        .effect;
    let (out, mut sends) = eval(
        &mut h,
        id,
        r#"
        local x, y, z = dlmp.get_player(0):position()
        crate = dlmp.create_object({ model = 1225, x = x + 3, y = y, z = z })
        local ok, err = crate:set_effect("redallu", "belt")
        return tostring(ok or err) .. " " .. tostring(crate:effects().redallu)
        "#,
    );
    assert_eq!(out, "true lights.belt");
    sends.extend(h.session.tick());
    let sets = entity_effects(&sends);
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].0, ENTITY_OBJECT);
    assert_eq!(sets[0].2, vec![(belt, "redallu".to_string())]);

    let (out, mut sends) = eval(
        &mut h,
        id,
        r#"local ok, err = crate:set_effect("redallu", nil) return tostring(ok or err) .. " " .. tostring(next(crate:effects()))"#,
    );
    assert_eq!(out, "true nil");
    sends.extend(h.session.tick());
    assert_eq!(entity_effects(&sends)[0].2, Vec::new(), "the empty set takes it off");
}

#[test]
fn an_effect_on_a_vehicle_player_or_actor_is_checked() {
    let mut h = Harness::new();
    join(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "checks", "lights", NEON);
    let (out, _) = eval(
        &mut h,
        id,
        r#"
        local results = {}
        local function try(ok, err) results[#results + 1] = tostring(ok or err) end
        local p = dlmp.get_player(0)
        local x, y, z = p:position()
        local car = dlmp.create_vehicle({ model = 411, x = x + 5, y = y, z = z })
        try(car:set_effect("infernus92body128", "belt"))
        try(car:set_effect("paintjob", "neon"))
        try(car:set_effect("infernus92body128", "nothing"))
        try(car:set_effect("T_Body", "neon"))
        try(p:set_effect("bfori_clothes", "ghost"))
        for i = 1, 17 do try(car:set_effect("t" .. i, "ghost")) end
        return table.concat(results, "|")
        "#,
    );
    let results: Vec<&str> = out.split('|').collect();
    assert!(results[0].contains("a scrolling effect draws only on objects"), "{out}");
    assert!(results[1].contains("not on the paintjob"), "{out}");
    assert!(results[2].contains("no effect of that name"), "{out}");
    assert!(results[3].contains("no texture name"), "{out}");
    assert_eq!(results[4], "true");
    assert!(results[5..21].iter().all(|r| *r == "true"), "{out}");
    assert!(results[21].contains("at most 16 effects"), "{out}");
}

#[test]
fn a_stop_takes_its_effects_off_the_entities_and_drops_their_values() {
    let mut h = Harness::new();
    join(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "stop", "lights", NEON);
    let (_, mut sends) = eval(
        &mut h,
        id,
        r#"
        local x, y, z = dlmp.get_player(0):position()
        crate = dlmp.create_object({ model = 1225, x = x + 3, y = y, z = z })
        crate:set_effect("redallu", "ghost")
        dlmp.set_effect("ghost", { opacity = 0.9 }, 100)
        return ""
        "#,
    );
    sends.extend(h.session.tick());
    assert_eq!(entity_effects(&sends).len(), 1);
    let (stopped, mut sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    sends.extend(h.session.tick());
    assert!(
        entity_effects(&sends).iter().all(|set| set.2.is_empty()),
        "the object's effects went with the run"
    );
    assert!(values_sent(&newcomer(&mut h, addr(2))).is_empty());
}

// The first byte of the effect bits of each `ResourceLooks` of `name` sent to `to`.
#[test]
fn an_effect_of_a_pattern_without_a_model_reaches_clients_for_every_model() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (_, sends) = start(
        &mut h,
        "pattern",
        "dusk",
        "[effects.night]\ntint = [0.4, 0.4, 0.6, 1]\ntexture = \"*\"\n\n[effects.roads]\nscroll = [0, 1]\ntexture = \
         \"road?_*\"\n\n[effects.signs]\nglow = { strength = 2 }\nmodel = 1225\ntexture = \"red*\"\n",
    );
    let targets: Vec<(u16, String)> = effects_announced(&sends)
        .into_iter()
        .map(|e| (e.model, e.texture))
        .collect();
    assert_eq!(
        targets,
        vec![
            (0, "*".to_string()),
            (0, "road?_*".to_string()),
            (1225, "red*".to_string())
        ],
        "in the order of their names, model 0 for every model of the game"
    );
}

#[test]
fn the_same_pattern_without_a_model_is_held_by_one_resource_and_another_pattern_is_not() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    start(
        &mut h,
        "held_first",
        "city",
        "[effects.night]\ntint = [0.4, 0.4, 0.6, 1]\ntexture = \"*\"\n",
    );
    let err = refusal(
        &mut h,
        "held_second",
        "town",
        "[effects.dark]\ntint = [0.2, 0.2, 0.2, 1]\ntexture = \"*\"\n",
    );
    assert!(
        err.contains(
            "effect 'dark' of 'town' draws on '*' of every game model, which effect 'night' of the running resource \
             'city' draws on"
        ),
        "{err}"
    );
    start(
        &mut h,
        "held_other",
        "roads",
        "[effects.wet]\ntint = [0.8, 0.8, 0.9, 1]\ntexture = \"road*\"\n\n[effects.near]\ntint = [1, 0, 0, 1]\nmodel = \
         1225\ntexture = \"*\"\n",
    );
}

#[test]
fn show_retexture_with_no_model_hides_an_effect_of_every_model_from_one_player() {
    let mut h = Harness::new();
    let a = addr(1);
    let pa = connect(&mut h.session, a).id.0;
    let (id, sends) = start(
        &mut h,
        "everywhere",
        "dusk",
        "[effects.night]\ntint = [0.4, 0.4, 0.6, 1]\ntexture = \"*\"\n",
    );
    assert_eq!(effect_looks_to(&sends, a, "dusk"), vec![1]);
    let (out, sends) = eval(
        &mut h,
        id,
        &format!(
            "local p = dlmp.get_player({pa}) local ok = p:show_retexture(nil, '*', false) \
             local _, err = p:show_retexture(0, '*', true) \
             return tostring(ok) .. ' ' .. tostring(p:is_retexture_shown(nil, '*')) .. ' ' .. tostring(err)"
        ),
    );
    assert_eq!(
        out,
        "true false no running resource retextures that texture of game model 0"
    );
    assert_eq!(effect_looks_to(&sends, a, "dusk"), vec![0]);
}

fn effect_looks_to(sends: &[Send], to: SocketAddr, name: &str) -> Vec<u8> {
    sends
        .iter()
        .filter(|s| s.to.contains(&to))
        .filter_map(|s| match &s.packet {
            Outbound::ResourceLooks {
                name: field, effects, ..
            } if field.starts_with(name.as_bytes()) && field[name.len()] == 0 => Some(effects[0]),
            _ => None,
        })
        .collect()
}

#[test]
fn show_retexture_shows_a_chosen_effect_of_a_game_model_to_one_player() {
    let mut h = Harness::new();
    let a = addr(1);
    let pa = connect(&mut h.session, a).id.0;
    let (id, sends) = start(
        &mut h,
        "chosen",
        "lights",
        "[effects.neon]\ntint = [1, 0, 0, 1]\nmodel = 1225\ntexture = \"redallu\"\nplayers = \"chosen\"\n",
    );
    assert_eq!(
        effect_looks_to(&sends, a, "lights"),
        vec![0],
        "nobody sees a chosen effect"
    );
    let (out, sends) = eval(
        &mut h,
        id,
        &format!(
            "local p = dlmp.get_player({pa}) local ok = p:show_retexture(1225, 'redallu', true) return tostring(ok) .. \
             ' ' .. tostring(p:is_retexture_shown(1225, 'redallu'))"
        ),
    );
    assert_eq!(out, "true true");
    assert_eq!(effect_looks_to(&sends, a, "lights"), vec![1]);
}

#[test]
fn a_texture_s_choice_follows_its_image_and_outlives_the_stop_of_its_effect() {
    let mut h = Harness::new();
    let a = addr(1);
    let pa = connect(&mut h.session, a).id.0;
    let (lights, _) = start(
        &mut h,
        "shared_effect",
        "lights",
        "[effects.neon]\ntint = [1, 0, 0, 1]\nmodel = 1225\ntexture = \"redallu\"\nplayers = \"chosen\"\n",
    );
    let dir = fixture(
        "shared_image",
        "paint",
        "[textures.barrel]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"b.png\"\n",
    );
    std::fs::write(dir.join("b.png"), png_fixture()).expect("fixture");
    let paint = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("starts");
    let shown = format!("return tostring(dlmp.get_player({pa}):is_retexture_shown(1225, 'redallu'))");
    assert_eq!(
        eval(&mut h, lights, &shown).0,
        "true",
        "the image's players rule, whichever resource started first"
    );
    eval(
        &mut h,
        lights,
        &format!("return tostring(dlmp.get_player({pa}):show_retexture(1225, 'redallu', false))"),
    );
    let (stopped, mut sends) = h.run_in_dispatch(|h| h.stop_resource(lights));
    stopped.expect("stops");
    sends.extend(h.session.tick());
    assert!(
        !sends
            .iter()
            .any(|s| matches!(&s.packet, Outbound::ResourceLooks { name, .. } if name.starts_with(b"paint\0"))),
        "the image keeps the choice its client has"
    );
    assert_eq!(
        eval(&mut h, paint, &shown).0,
        "false",
        "the choice outlives the effect's run"
    );
}

const STICKERS: &str = r#"
[images.logo]
file = "logo.png"

[effects.sticker]
model = 955
texture = "cj_sprunk_dirty"
overlay = { image = "logo", rect = [0.3, 0.25, 0.4, 0.5], tint = [0.6, 0.6, 0.6] }

[effects.decal]
tint = [1.0, 0.8, 0.8, 1.0]
overlay = { image = "logo" }
"#;

// The number ResourceImages gave image `index` of the start among `sends`.
fn image_numbers(sends: &[Send]) -> Vec<u16> {
    sends
        .iter()
        .flat_map(|s| match &s.packet {
            Outbound::ResourceImages { count, entries, .. } => entries[..usize::from(*count) * 4]
                .chunks(4)
                .map(|e| u16::from_le_bytes([e[0], e[1]]))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn an_overlay_names_the_number_of_its_image_with_its_rect_and_tint() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture("overlay", "stickers", STICKERS);
    std::fs::write(dir.join("logo.png"), png_fixture()).expect("fixture");
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    let id = id.expect("starts");
    let images = image_numbers(&sends);
    assert_eq!(images.len(), 1);
    let mut got = effects_announced(&sends);
    got.sort_by_key(|e| e.model);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].properties, EFFECT_TINT | EFFECT_OVERLAY);
    assert_eq!(
        got[0].overlay,
        Some(EffectOverlay {
            image: images[0],
            rect: EffectOverlay::WHOLE,
            tint: EffectOverlay::NO_TINT,
        }),
        "the whole texture without a tint by default"
    );
    assert_eq!((got[1].model, got[1].texture.as_str()), (955, "cj_sprunk_dirty"));
    assert_eq!(got[1].properties, EFFECT_OVERLAY);
    assert_eq!(
        got[1].overlay,
        Some(EffectOverlay {
            image: images[0],
            rect: [0.3, 0.25, 0.4, 0.5],
            tint: [0.6, 0.6, 0.6],
        })
    );
    // The declaration fixes the overlay: a script changes the other values only.
    let (out, _) = eval(
        &mut h,
        id,
        r#"
        local ok, err = pcall(function() dlmp.set_effect("decal", { overlay = { image = "logo" } }) end)
        local tinted, why = dlmp.set_effect("decal", { tint = { 1, 1, 1, 1 } }, 500)
        return tostring(ok) .. " " .. tostring(err):match("fixed by its declaration") .. " " .. tostring(tinted or why)
        "#,
    );
    assert_eq!(out, "false fixed by its declaration true");
}

#[test]
fn an_overlay_that_breaks_the_rules_refuses_the_start() {
    let cases = [
        (
            "no_image",
            "[effects.s]\noverlay = { image = \"logo\" }\n",
            "overlay image 'logo' is not in [images]",
        ),
        (
            "rect_start",
            "[images.logo]\nfile = \"logo.png\"\n[effects.s]\noverlay = { image = \"logo\", rect = [1.5, 0, 0.5, 0.5] }\n",
            "an overlay's rect starts at x and y of 0..1",
        ),
        (
            "rect_size",
            "[images.logo]\nfile = \"logo.png\"\n[effects.s]\noverlay = { image = \"logo\", rect = [0, 0, 0, 0.5] }\n",
            "a width and a height above 0, up to 1",
        ),
        (
            "tint",
            "[images.logo]\nfile = \"logo.png\"\n[effects.s]\noverlay = { image = \"logo\", tint = [2, 1, 1] }\n",
            "an overlay's tint is red, green and blue of 0..1",
        ),
        (
            "field",
            "[images.logo]\nfile = \"logo.png\"\n[effects.s]\noverlay = { image = \"logo\", place = [0, 0, 1, 1] }\n",
            "unknown field",
        ),
    ];
    for (tag, manifest, expected) in cases {
        let mut h = Harness::new();
        let dir = fixture(tag, "stickers", manifest);
        std::fs::write(dir.join("logo.png"), png_fixture()).expect("fixture");
        let err = h
            .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
            .0
            .expect_err(tag)
            .to_string();
        assert!(err.contains(expected), "{tag}: {err}");
    }
}
