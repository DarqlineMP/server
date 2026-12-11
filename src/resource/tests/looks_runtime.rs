//! Replacements and textures of the game's models shown to some players (ADR 0081): the manifest's default, a script's
//! choice for one player, a late connection and the stop of the declaring resource.

use std::net::SocketAddr;
use std::path::PathBuf;

use crate::protocol::Outbound;
use crate::resource::ResourceId;
use crate::resource_models::sample_glb;
use crate::session::Send;
use crate::test_support::{Harness, addr, connect, hello_of, nm_at};

const SCRIPT: &str = r#"
    function call(id, method, ...)
        local ok, err = dlmp.get_player(id)[method](dlmp.get_player(id), ...)
        if ok == nil then
            return err
        end
        return tostring(ok)
    end
"#;

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[128; 64]).unwrap();
    writer.finish().unwrap();
    out
}

fn fixture(name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_looks_{}_{name}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), SCRIPT).expect("fixture");
    std::fs::write(dir.join("crate.glb"), sample_glb()).expect("fixture");
    std::fs::write(dir.join("barrel.png"), png()).expect("fixture");
    dir
}

// A crate stands for every telegraph pole for the chosen players, a barrel texture for every player until one is hidden.
const PACK: &str = "[models.crate]
mesh = \"crate.glb\"
base = 3095

[models.pole]
mesh = \"crate.glb\"
base = 3095
replaces = 1308
players = \"chosen\"

[textures.barrel]
model = 1225
texture = \"redallu\"
image = \"barrel.png\"
";

// The (model bits, texture bits) of each `ResourceLooks` of `name` sent to `to`, first byte of each.
fn looks_to(sends: &[Send], to: SocketAddr, name: &str) -> Vec<(u8, u8)> {
    sends
        .iter()
        .filter(|s| s.to.contains(&to))
        .filter_map(|s| match &s.packet {
            Outbound::ResourceLooks {
                name: field,
                models,
                textures,
                ..
            } if field.starts_with(name.as_bytes()) && field[name.len()] == 0 => Some((models[0], textures[0])),
            _ => None,
        })
        .collect()
}

fn call(h: &mut Harness, id: ResourceId, code: &str) -> (String, Vec<Send>) {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
}

#[test]
fn a_chosen_replacement_shows_only_to_the_players_a_script_shows_it_to() {
    let mut h = Harness::new();
    let (a, b) = (addr(1), addr(2));
    let pa = connect(&mut h.session, a).id.0;
    let pb = connect(&mut h.session, b).id.0;
    let pack = fixture("hd", PACK);
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&pack));
    let pack_id = id.expect("starts");
    // Bit 1: the pole is the second model; nobody chose it, every player sees the barrel.
    assert_eq!(looks_to(&sends, a, "hd"), vec![(0, 1)]);
    assert_eq!(looks_to(&sends, b, "hd"), vec![(0, 1)]);

    let gm = fixture("gm", "");
    let gm_id = h.run_in_dispatch(|h| h.start_resource_from_dir(&gm)).0.expect("starts");
    let (ok, sends) = call(
        &mut h,
        gm_id,
        &format!("return call({pa}, 'show_replacement', 1308, true)"),
    );
    assert_eq!(ok, "true");
    assert_eq!(looks_to(&sends, a, "hd"), vec![(0b10, 1)]);
    assert!(
        looks_to(&sends, b, "hd").is_empty(),
        "the other player keeps the game's pole"
    );
    let (again, sends) = call(
        &mut h,
        gm_id,
        &format!("return call({pa}, 'show_replacement', 1308, true)"),
    );
    assert_eq!(again, "true");
    assert!(looks_to(&sends, a, "hd").is_empty(), "the same choice sends nothing");
    let shown = |h: &mut Harness, p: u32| call(h, gm_id, &format!("return call({p}, 'is_replacement_shown', 1308)")).0;
    assert_eq!(shown(&mut h, pa), "true");
    assert_eq!(shown(&mut h, pb), "false");

    // A texture shown to every player is hidden from one.
    let (ok, sends) = call(
        &mut h,
        gm_id,
        &format!("return call({pb}, 'show_retexture', 1225, 'redallu', false)"),
    );
    assert_eq!(ok, "true");
    assert_eq!(looks_to(&sends, b, "hd"), vec![(0, 0)]);
    let (seen, _) = call(
        &mut h,
        gm_id,
        &format!("return call({pb}, 'is_retexture_shown', 1225, 'redallu')"),
    );
    assert_eq!(seen, "false");

    // What no running resource declares fails.
    for (code, err) in [
        (
            format!("return call({pa}, 'show_replacement', 1309, true)"),
            "no running resource replaces game model 1309",
        ),
        (
            format!("return call({pa}, 'show_replacement', 70000, true)"),
            "no running resource replaces game model 70000",
        ),
        (
            format!("return call({pa}, 'is_retexture_shown', 1225, 'other')"),
            "no running resource retextures that texture of game model 1225",
        ),
    ] {
        assert_eq!(call(&mut h, gm_id, &code).0, err, "{code}");
    }

    // A late connection sees the manifest's default.
    let c = addr(3);
    let sends = h.session.client_hello(&hello_of(nm_at(c)), c);
    h.session.seal_reliable();
    assert_eq!(looks_to(&sends, c, "hd"), vec![(0, 1)]);

    // The stop takes every choice with it: the next start shows the defaults again.
    let (restarted, sends) = h.run_in_dispatch(|h| {
        h.stop_resource(pack_id).expect("stops");
        h.start_resource_from_dir(&pack)
    });
    restarted.expect("restarts");
    assert_eq!(looks_to(&sends, a, "hd"), vec![(0, 1)]);
    assert_eq!(looks_to(&sends, b, "hd"), vec![(0, 1)]);
    assert_eq!(shown(&mut h, pa), "false");
}

#[test]
fn many_choices_in_one_callback_send_one_set() {
    let mut h = Harness::new();
    let a = addr(1);
    let pa = connect(&mut h.session, a).id.0;
    let pack = fixture("hd_many", PACK);
    h.run_in_dispatch(|h| h.start_resource_from_dir(&pack))
        .0
        .expect("starts");
    let gm = fixture("gm_many", "");
    let gm_id = h.run_in_dispatch(|h| h.start_resource_from_dir(&gm)).0.expect("starts");
    let (ok, sends) = call(
        &mut h,
        gm_id,
        &format!(
            "for i = 1, 600 do call({pa}, 'show_replacement', 1308, i % 2 == 0)              call({pa}, 'show_retexture', 1225, 'redallu', i % 2 == 1) end return 'done'"
        ),
    );
    assert_eq!(ok, "done");
    assert_eq!(
        looks_to(&sends, a, "hd_many"),
        vec![(0b10, 0)],
        "one set, the last choice of each"
    );
    assert_eq!(h.session.api().players().len(), 1, "the player keeps its connection");
}

#[test]
fn a_run_without_replacements_or_textures_is_sent_no_looks() {
    let mut h = Harness::new();
    let a = addr(1);
    connect(&mut h.session, a);
    let dir = fixture("plain", "[models.crate]\nmesh = \"crate.glb\"\nbase = 3095\n");
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    id.expect("starts");
    assert!(looks_to(&sends, a, "plain").is_empty());
}

#[test]
fn players_is_refused_on_a_model_that_replaces_nothing_and_with_another_value() {
    let mut h = Harness::new();
    for (name, manifest, err) in [
        (
            "noreplace",
            "[models.crate]\nmesh = \"crate.glb\"\nbase = 3095\nplayers = \"chosen\"\n",
            "players is only for a model that replaces a game model",
        ),
        (
            "badvalue",
            "[models.pole]\nmesh = \"crate.glb\"\nbase = 3095\nreplaces = 1308\nplayers = \"some\"\n",
            "unknown variant `some`",
        ),
    ] {
        let dir = fixture(name, manifest);
        let err_text = h
            .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
            .0
            .expect_err("refused")
            .to_string();
        assert!(err_text.contains(err), "{name}: {err_text}");
    }
}
