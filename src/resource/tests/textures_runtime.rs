//! Textures of the game's models a resource retextures (ADR 0082): declared in the manifest and checked at start.

use std::path::PathBuf;

use crate::protocol::{Outbound, resource_texture_entries};
use crate::resource_models::{sample_glb, textured_glb};
use crate::test_support::{Harness, addr, connect};

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![128; (w * h * 4) as usize]).unwrap();
    writer.finish().unwrap();
    out
}

fn fixture(name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_textures_{}_{name}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), "").expect("fixture");
    std::fs::write(dir.join("barrel.png"), png(4, 4)).expect("fixture");
    std::fs::write(dir.join("wide.png"), png(4096, 1)).expect("fixture");
    std::fs::write(dir.join("notes.png"), b"not an image").expect("fixture");
    std::fs::write(dir.join("crate.glb"), sample_glb()).expect("fixture");
    dir
}

#[test]
fn a_resource_s_texture_reaches_clients_with_its_image() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture(
        "barrels",
        "[textures.barrel]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"barrel.png\"\n",
    );
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    id.expect("starts");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceTextures { count: 1, .. }))
    );
    let store = h.host.client_store();
    let store = store.read().unwrap();
    let files = &store["barrels"].files;
    assert_eq!(files.len(), 1);
    assert!(files[0].path.starts_with("_images/") && files[0].path.ends_with(".image"));
    assert_eq!(&files[0].bytes[..4], b"DLMI", "the image compiled");
}

#[test]
fn a_texture_that_breaks_the_rules_refuses_the_start() {
    let cases = [
        (
            "resnumber",
            "[textures.t]\nmodel = 1194\ntexture = \"x\"\nimage = \"barrel.png\"\n",
            "1194 is no object, weapon, vehicle or skin model of the game",
        ),
        (
            "player",
            "[textures.t]\nmodel = 0\ntexture = \"x\"\nimage = \"barrel.png\"\n",
            "0 is no object, weapon, vehicle or skin model of the game",
        ),
        (
            "upper",
            "[textures.t]\nmodel = 1225\ntexture = \"Redallu\"\nimage = \"barrel.png\"\n",
            "must be the game's texture name of [a-z0-9_-]",
        ),
        (
            "prefixed",
            "[textures.t]\nmodel = 1225\ntexture = \"t_redallu.bc\"\nimage = \"barrel.png\"\n",
            "must be the game's texture name of [a-z0-9_-]",
        ),
        (
            "twice",
            "[textures.a]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"barrel.png\"\n\n\
             [textures.b]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"barrel.png\"\n",
            "textures 'a' and 'b' both retexture 'redallu' of game model 1225",
        ),
        (
            "modellesstwice",
            "[textures.a]\ntexture = \"road*\"\nimage = \"barrel.png\"\n\n\
             [textures.b]\ntexture = \"road*\"\nimage = \"barrel.png\"\n",
            "textures 'a' and 'b' both retexture 'road*' of every game model",
        ),
        (
            "badpattern",
            "[textures.t]\ntexture = \"road[0-9]\"\nimage = \"barrel.png\"\n",
            "or a pattern of one with * and ?",
        ),
        (
            "modellessscreen",
            "[screens.tv]\npage = \"s.lua\"\nwidth = 256\nheight = 256\n\n\
             [textures.t]\ntexture = \"cj_tv*\"\nscreen = \"tv\"\n",
            "texture 't': a screen needs the model whose entities draw it",
        ),
        (
            "replaced",
            "[models.pole]\nmesh = \"crate.glb\"\nbase = 3095\nreplaces = 1308\n\n\
             [textures.t]\nmodel = 1308\ntexture = \"telgrphpole02\"\nimage = \"barrel.png\"\n",
            "model 'pole' replaces game model 1308, which then draws none of its textures",
        ),
        (
            "wide",
            "[textures.t]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"wide.png\"\n",
            "the image is 4096 x 1, over 2048 pixels on a side",
        ),
        (
            "notimage",
            "[textures.t]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"notes.png\"\n",
            "the image is not a PNG or a JPEG",
        ),
        (
            "missing",
            "[textures.t]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"none.png\"\n",
            "texture 't': 'none.png'",
        ),
        (
            "outside",
            "[textures.t]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"../barrel.png\"\n",
            "must be a plain relative path inside the resource",
        ),
    ];
    for (name, manifest, expected) in cases {
        let mut h = Harness::new();
        let dir = fixture(name, manifest);
        let err = h
            .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
            .0
            .expect_err(name)
            .to_string();
        assert!(err.contains(expected), "{name}: {err}");
    }
}

#[test]
fn a_pattern_with_or_without_a_model_reaches_clients() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture(
        "patterns",
        "[textures.roads]\ntexture = \"road?_*\"\nimage = \"barrel.png\"\n\n\
         [textures.barrels]\nmodel = 1225\ntexture = \"red*\"\nimage = \"barrel.png\"\n",
    );
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    id.expect("starts");
    let entries: Vec<(u16, String)> = sends
        .iter()
        .flat_map(|s| match &s.packet {
            Outbound::ResourceTextures { count, entries, .. } => resource_texture_entries(*count, &entries[..])
                .expect("entries parse")
                .into_iter()
                .map(|(model, _, name)| (model, name))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(
        entries,
        vec![(1225, "red*".to_string()), (0, "road?_*".to_string())],
        "in the order of their names, model 0 for every model of the game"
    );
}

#[test]
fn the_same_pattern_of_every_model_is_held_by_one_resource_naming_both() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let first = fixture("mapwide", "[textures.all]\ntexture = \"*\"\nimage = \"barrel.png\"\n");
    h.run_in_dispatch(|h| h.start_resource_from_dir(&first))
        .0
        .expect("starts");
    let second = fixture(
        "mapwide2",
        "[textures.every]\ntexture = \"*\"\nimage = \"barrel.png\"\n",
    );
    let err = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&second))
        .0
        .expect_err("refused")
        .to_string();
    assert!(
        err.contains(
            "texture 'every' of 'mapwide2' retextures '*' of every game model, which texture 'all' of the running \
             resource 'mapwide' retextures"
        ),
        "{err}"
    );
    // Another pattern, or the same one of one model, ranks apart: clients choose between them.
    let third = fixture(
        "roads",
        "[textures.wet]\ntexture = \"road*\"\nimage = \"barrel.png\"\n\n\
         [textures.barrel]\nmodel = 1225\ntexture = \"*\"\nimage = \"barrel.png\"\n",
    );
    h.run_in_dispatch(|h| h.start_resource_from_dir(&third))
        .0
        .expect("starts");
}

#[test]
fn a_texture_of_a_vehicle_a_skin_and_a_weapon_starts() {
    let mut h = Harness::new();
    let dir = fixture(
        "looks",
        "[textures.car]\nmodel = 492\ntexture = \"sabre92interior128\"\nimage = \"barrel.png\"\n\n\
         [textures.ped]\nmodel = 9\ntexture = \"bfori_clothes\"\nimage = \"barrel.png\"\n\n\
         [textures.gun]\nmodel = 356\ntexture = \"m4\"\nimage = \"barrel.png\"\n",
    );
    h.run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("starts");
}

#[test]
fn a_second_resource_with_the_same_texture_is_refused_by_both_names() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let first = fixture(
        "city",
        "[textures.barrel]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"barrel.png\"\n",
    );
    h.run_in_dispatch(|h| h.start_resource_from_dir(&first))
        .0
        .expect("starts");
    let second = fixture(
        "town",
        "[textures.drum]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"barrel.png\"\n",
    );
    let err = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&second))
        .0
        .expect_err("refused")
        .to_string();
    assert!(
        err.contains(
            "texture 'drum' of 'town' retextures 'redallu' of game model 1225, which texture 'barrel' of the running \
             resource 'city' retextures"
        ),
        "{err}"
    );
    assert!(h.host.client_store().read().unwrap().get("town").is_none());
}

#[test]
fn model_textures_names_what_a_game_model_or_a_resource_model_draws_and_nil_for_another_number() {
    let mut h = Harness::new();
    let dir = fixture(
        "painted",
        "[models.box]\nmesh = \"box.glb\"\nbase = 3095\n\n[models.plain]\nmesh = \"crate.glb\"\nbase = 3095\n\n\
         [models.livery]\nmesh = \"livery.glb\"\nbase = 3095\n",
    );
    std::fs::write(dir.join("box.glb"), textured_glb("box_paint", &png(4, 4))).expect("fixture");
    std::fs::write(dir.join("livery.glb"), textured_glb("paintjob", &png(4, 4))).expect("fixture");
    std::fs::write(
        dir.join("s.lua"),
        r#"
        function names(model)
            local textures = dlmp.model_textures(model)
            return textures == nil and "nil" or table.concat(textures, ",")
        end
        "#,
    )
    .expect("fixture");
    let id = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("starts");
    let mut names = |model: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return names({model})"))
                .eval::<String>()
                .expect("eval")
        })
        .0
    };
    assert!(names("1225").split(',').any(|n| n == "redallu"));
    assert!(names("9").split(',').any(|n| n == "bfori_clothes"));
    assert_eq!(names(r#"dlmp.get_model("box")"#), "box_paint");
    // A material without a name takes no texture.
    assert_eq!(names(r#"dlmp.get_model("plain")"#), "");
    // `paintjob` names the livery, not a material.
    assert_eq!(names(r#"dlmp.get_model("livery")"#), "");
    // The player character, a lod model, numbers past the game's and no number at all.
    for other in ["0", "784", "20000", "-1", "70000"] {
        assert_eq!(names(other), "nil", "{other}");
    }
}

#[test]
fn model_texture_size_gives_the_size_of_a_texture_of_a_game_model_and_nil_for_another() {
    let mut h = Harness::new();
    let dir = fixture("sized", "[models.box]\nmesh = \"box.glb\"\nbase = 3095\n");
    std::fs::write(dir.join("box.glb"), textured_glb("box_paint", &png(4, 4))).expect("fixture");
    std::fs::write(
        dir.join("s.lua"),
        r#"
        function size(model, texture)
            local width, height = dlmp.model_texture_size(model, texture)
            return width == nil and tostring(height) or width .. "x" .. height
        end
        "#,
    )
    .expect("fixture");
    let id = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("starts");
    let mut size = |args: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return size({args})"))
                .eval::<String>()
                .expect("eval")
        })
        .0
    };
    assert_eq!(size(r#"955, "cj_sprunk_dirty""#), "512x1024");
    assert_eq!(size(r#"414, "mule92adverts256""#), "1024x512");
    // A texture the model does not draw, a variant's own name, a pattern, a resource model and numbers past the game's.
    for other in [
        r#"955, "mule92adverts256""#,
        r#"9, "bfori_clothes_var1""#,
        r#"955, "cj_sprunk*""#,
        r#"dlmp.get_model("box"), "box_paint""#,
        r#"0, "cj_sprunk_dirty""#,
        r#"-1, "cj_sprunk_dirty""#,
        r#"70000, "cj_sprunk_dirty""#,
    ] {
        assert_eq!(size(other), "nil", "{other}");
    }
}
