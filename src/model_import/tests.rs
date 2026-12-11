//! Tests on the files of `testdata/`, written by `testdata/build_fixtures.py` as the tools of SA Classic mods write them.

use super::*;
use crate::test_support::TempDir;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/model_import/testdata")
        .join(name)
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).expect("a fixture")
}

const MANIFEST: &str = "name = \"props\"\ntype = \"library\"\n\n[server]\nscripts = [\"server.lua\"]\n";

/// A server folder with the resource `props` and its manifest.
fn server(tag: &str) -> (TempDir, PathBuf) {
    let dir = TempDir::new(tag);
    let resources = dir.0.join("resources");
    std::fs::create_dir_all(resources.join("props")).expect("a folder");
    std::fs::write(resources.join("props/resource.toml"), MANIFEST).expect("a manifest");
    std::fs::write(resources.join("props/server.lua"), "").expect("a script");
    (dir, resources)
}

fn import_fixture(resources: &Path, dff: &str, name: &str, options: &Options) -> Result<Report, ImportError> {
    import(resources, "props", name, &fixture(dff), options, None)
}

fn has_note(report: &Report, kind: NoteKind, reason: &str) -> Vec<String> {
    report
        .notes
        .iter()
        .find(|n| n.kind == kind && n.reason.contains(reason))
        .map(|n| n.items.clone())
        .unwrap_or_else(|| panic!("no note '{reason}' in {:?}", report.notes))
}

fn glb_json(glb: &[u8]) -> serde_json::Value {
    let len = u32::from_le_bytes(glb[12..16].try_into().expect("a header")) as usize;
    serde_json::from_slice(&glb[20..20 + len]).expect("JSON")
}

#[test]
fn reads_the_frames_atomics_and_materials_of_a_dff() {
    let clump = dff::parse(&read("crate.dff")).expect("a clump");
    let names: Vec<&str> = clump.frames.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["crate", "crate_dam"]);
    assert_eq!(clump.frames[0].matrix[14], 5.0);
    assert_eq!(clump.atomics.len(), 2);
    let whole = &clump.geometries[0];
    assert_eq!((whole.positions.len(), whole.triangles.len()), (24, 12));
    assert!(whole.normals.is_some() && whole.uvs.is_some() && whole.modulate);
    let textures: Vec<_> = whole.materials.iter().map(|m| m.texture.as_deref()).collect();
    assert_eq!(textures, [Some("crate_wood"), Some("crate_grate")]);
    // The top of the box is the grate, and each face turns counter-clockwise seen from outside.
    for (t, material) in &whole.triangles {
        let [a, b, c] = t.map(|v| whole.positions[v as usize]);
        let n = [
            (b[1] - a[1]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[1] - a[1]),
            (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]),
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]),
        ];
        let center = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0 - [0.0, 0.0, 0.5][k]);
        assert!(n.iter().zip(center).map(|(n, c)| n * c).sum::<f32>() > 0.0);
        assert_eq!(*material == 1, a[2] == 1.0 && b[2] == 1.0 && c[2] == 1.0);
    }
    assert!(clump.unsupported.contains(&Unsupported::Prelight));
    assert!(clump.unsupported.contains(&Unsupported::Reflections));
}

#[test]
fn reads_a_skin_and_its_bone_hierarchy() {
    let clump = dff::parse(&read("courier.dff")).expect("a clump");
    assert_eq!(clump.frames.len(), 33);
    let hierarchy = clump.frames[1]
        .hierarchy
        .as_ref()
        .expect("the hierarchy on the root bone");
    assert_eq!(hierarchy.len(), 32);
    assert_eq!((hierarchy[0], hierarchy[6], hierarchy[31]), (0, 8, 54));
    assert_eq!(clump.frames[2].bone, Some(1));
    let skin = clump.geometries[0].skin.as_ref().expect("a skin");
    assert_eq!(skin.inverse.len(), 32);
    // The flag in each matrix row is not part of the matrix.
    assert!(skin.inverse.iter().all(|m| m[3] == 0.0 && m[15] == 1.0));
    assert_eq!(skin.bones.len(), clump.geometries[0].positions.len());
}

#[test]
fn decodes_every_texture_format() {
    let dict = txd::parse(&read("crate.txd")).expect("a TXD");
    assert!(dict.skipped.is_empty());
    let pixel = |name: &str, x: usize, y: usize| -> [u8; 4] {
        let t = dict.textures.iter().find(|t| t.name == name).expect("a texture");
        let at = (y * t.width as usize + x) * 4;
        t.rgba[at..at + 4].try_into().expect("a pixel")
    };
    // DXT1 of Direct3D 9: 4 x 4 checks.
    assert_eq!(pixel("crate_wood", 0, 0), [206, 150, 90, 255]);
    assert_eq!(pixel("crate_wood", 4, 0), [132, 89, 49, 255]);
    assert_eq!(pixel("crate_wood", 4, 4), [206, 150, 90, 255]);
    // 8888 of Direct3D 8 with alpha.
    assert_eq!(pixel("crate_grate", 0, 0), [66, 65, 66, 255]);
    assert_eq!(pixel("crate_grate", 5, 1), [0, 0, 0, 0]);
    // A palette of 256 colors.
    assert_eq!(pixel("crate_broken", 0, 0), [132, 89, 49, 255]);
    assert_eq!(pixel("crate_broken", 8, 0), [206, 150, 90, 255]);
    let dict = txd::parse(&read("roadster.txd")).expect("a TXD");
    let body = &dict.textures[0];
    // DXT5 of Direct3D 9 and 565 of Direct3D 8.
    assert_eq!(&body.rgba[..4], &[255, 255, 255, 255]);
    assert_eq!(&body.rgba[8 * 4..8 * 4 + 4], &[132, 130, 132, 255]);
    assert_eq!(&dict.textures[1].rgba[..4], &[33, 32, 33, 255]);
}

#[test]
fn reads_col1_col2_and_col3_and_writes_col3() {
    let models = col::parse(&read("crate.col")).expect("a COL file");
    assert_eq!(models.len(), 2);
    assert_eq!((models[0].name.as_str(), models[0].version), ("other", 2));
    assert_eq!(models[0].spheres[0].radius, 1.0);
    let crate_col = &models[1];
    assert_eq!((crate_col.name.as_str(), crate_col.version), ("crate", 1));
    assert_eq!(crate_col.boxes[0].max, [0.5, 0.5, 1.0]);
    assert_eq!((crate_col.vertices.len(), crate_col.faces.len()), (4, 2));
    assert_eq!(crate_col.faces[0].1, 9);

    let written = col::write_col3(crate_col, "crate");
    let again = col::parse(&written).expect("COL3");
    assert_eq!(again.len(), 1);
    let m = &again[0];
    assert_eq!((m.name.as_str(), m.version), ("crate", 3));
    assert_eq!(
        (&m.spheres, &m.boxes, &m.faces),
        (&crate_col.spheres, &crate_col.boxes, &crate_col.faces)
    );
    assert_eq!(m.vertices, crate_col.vertices);

    let clump = dff::parse(&read("roadster.dff")).expect("a clump");
    let inside = col::parse(clump.collision.as_deref().expect("a collision in the DFF")).expect("COL3");
    assert_eq!(
        (inside[0].spheres.len(), inside[0].boxes.len(), inside[0].lines),
        (5, 1, 4)
    );
    assert_eq!(inside[0].spheres[4].radius, -0.05);
}

#[test]
fn imports_an_object_with_its_textures_collision_and_damaged_look() {
    let (_dir, resources) = server("import-object");
    let options = Options {
        base: Some(3095),
        ..Options::default()
    };
    let report = import_fixture(&resources, "crate.dff", "crate", &options).expect("imported");
    assert_eq!(report.files, ["props/models/crate.glb", "props/models/crate.col"]);
    let manifest = std::fs::read_to_string(resources.join("props/resource.toml")).expect("a manifest");
    assert!(
        manifest.ends_with(
            "\n\n[models.crate]\nmesh = \"models/crate.glb\"\ncollision = \"models/crate.col\"\nbase = 3095\n"
        )
    );
    // The collision named after the DFF, not the first of the file.
    let col = col::parse(&std::fs::read(resources.join("props/models/crate.col")).expect("written")).expect("COL3");
    assert_eq!(
        (col[0].spheres.len(), col[0].boxes.len(), col[0].faces.len()),
        (1, 1, 2)
    );
    assert!(report.sources.iter().any(|s| s.contains("'crate' of the 2")));

    let glb = std::fs::read(resources.join("props/models/crate.glb")).expect("written");
    let json = glb_json(&glb);
    let nodes: Vec<&str> = json["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|n| n["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(nodes, ["model", "broken"]);
    // Drawn where the atomic is, not where its frame stands; glTF's Y is up.
    let position = &json["accessors"][json["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .expect("an accessor") as usize];
    assert_eq!(position["min"][1].as_f64(), Some(0.0));
    assert_eq!(position["max"][1].as_f64(), Some(1.0));
    let modes: Vec<Option<&str>> = json["materials"]
        .as_array()
        .expect("materials")
        .iter()
        .map(|m| m["alphaMode"].as_str())
        .collect();
    assert_eq!(modes, [None, Some("MASK"), None]);
    assert_eq!(json["images"].as_array().map(Vec::len), Some(3));
    assert!(has_note(&report, NoteKind::Skipped, "vertex colors").is_empty());
    has_note(&report, NoteKind::Skipped, "reflection");

    let again = import_fixture(&resources, "crate.dff", "crate", &options).expect_err("declared");
    assert!(again.message.contains("already declares"), "{}", again.message);
}

#[test]
fn imports_a_vehicle_frame_by_frame() {
    let (_dir, resources) = server("import-vehicle");
    let options = Options {
        replaces: Some(451),
        ..Options::default()
    };
    let report = import_fixture(&resources, "roadster.dff", "roadster", &options).expect("imported");
    assert!(
        report.manifest.ends_with("base = 451\nreplaces = 451\n"),
        "{}",
        report.manifest
    );
    let json = glb_json(&std::fs::read(resources.join("props/models/roadster.glb")).expect("written"));
    let nodes = json["nodes"].as_array().expect("nodes");
    let names: Vec<&str> = nodes.iter().map(|n| n["name"].as_str().expect("a name")).collect();
    for frame in [
        "chassis",
        "wheel_rf",
        "wheel_lf",
        "wheel_rb",
        "wheel_lb",
        "door_lf",
        "door_lf_ok",
        "door_lf_dam",
        "door_rf",
        "door_rf_ok",
        "ped_frontseat",
        "headlights",
        "petrolcap",
    ] {
        assert!(names.contains(&frame), "no node {frame} in {names:?}");
    }
    assert_eq!(names.len(), 19);
    // A plate point stands in the middle of a side's plate quads, turned with them; on a side with only a plate's back,
    // on that, as the game's own vehicles draw their text. Every plate takes the scale that fits the smaller text: the
    // front one, 88% of a back 0.34 m wide and 35% of it 0.171 m high.
    let matrix = |name: &str| -> Vec<f64> {
        nodes[names.iter().position(|n| *n == name).expect("a plate")]["matrix"]
            .as_array()
            .expect("a matrix")
            .iter()
            .map(|v| v.as_f64().expect("a number"))
            .collect()
    };
    let height = 0.02f64.hypot(0.17);
    let scale = (0.88 * 0.34 / 0.2625f64).min(0.35 * height / 0.0558);
    let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    let rear = matrix("plate");
    assert!(
        near(
            &rear[..11],
            &[scale, 0.0, 0.0, 0.0, 0.0, scale, 0.0, 0.0, 0.0, 0.0, scale]
        ),
        "{rear:?}"
    );
    // At game (0, -2.265, -0.1525): glTF's Z is the game's -Y.
    assert!(near(&rear[12..15], &[0.0, -0.1525, 2.265]), "{rear:?}");
    let front = matrix("plate_front");
    // Up the back (game axes) and out of it, leaning back by its tilt.
    let up = [0.0, -0.02 / height, 0.17 / height];
    let out = [0.0, 0.17 / height, 0.02 / height];
    // glTF's Y column is the game's up: it leans toward +Z, the game's -Y.
    assert!(near(&front[4..7], &[0.0, scale * up[2], -scale * up[1]]), "{front:?}");
    // A tenth of the back's height below its middle, 1 cm in front of it.
    let at: Vec<f64> = (0..3)
        .map(|k| [0.0, 2.26, -0.155][k] - 0.1 * height * up[k] + 0.01 * out[k])
        .collect();
    assert!(near(&front[12..15], &[at[0], at[2], -at[1]]), "{front:?}");
    // Every wheel draws the one wheel of the file as the file models it, its hub to +X, turned by no frame: the game
    // turns the left ones half round as it draws them.
    for wheel in ["wheel_rf", "wheel_lf", "wheel_rb", "wheel_lb"] {
        let node = &nodes[names.iter().position(|n| *n == wheel).expect("a wheel")];
        assert!(node.get("matrix").is_none_or(|m| m.as_array().expect("a matrix")[..12]
            == [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(serde_json::Value::from)));
        let hub = &json["meshes"][node["mesh"].as_u64().expect("a mesh") as usize]["primitives"][1];
        let bounds = &json["accessors"][hub["attributes"]["POSITION"].as_u64().expect("positions") as usize];
        let x = [
            bounds["min"][0].as_f64().expect("min"),
            bounds["max"][0].as_f64().expect("max"),
        ];
        assert!(x.iter().all(|x| *x > 0.11), "{wheel}: hub at x {x:?}");
    }
    // A wheel of its own keeps the place of its frame under the hub: its tire stands centered on the axle.
    let rb = &nodes[names.iter().position(|n| *n == "wheel_rb").expect("a wheel")];
    let tire = &json["meshes"][rb["mesh"].as_u64().expect("a mesh") as usize]["primitives"][0];
    let bounds = &json["accessors"][tire["attributes"]["POSITION"].as_u64().expect("positions") as usize];
    let up = [
        bounds["min"][1].as_f64().expect("min"),
        bounds["max"][1].as_f64().expect("max"),
    ];
    assert!(
        (up[0] + 0.34).abs() < 1e-3 && (up[1] - 0.34).abs() < 1e-3,
        "wheel_rb: tire from {up:?}"
    );
    let materials: Vec<&str> = json["materials"]
        .as_array()
        .expect("materials")
        .iter()
        .map(|m| m["name"].as_str().expect("a name"))
        .collect();
    for role in [
        "color1_roadster_body",
        "color2",
        "glass_vehiclegeneric256",
        "light_fl_vehiclelights128",
        "light_rr_vehiclelights128",
        "plateback_carpback",
        "decal_vehiclescratch64",
        "shatter_vehicleshatter128",
    ] {
        assert!(materials.contains(&role), "no material {role} in {materials:?}");
    }
    // A translucent material that is no window draws as a decal, in the game's texture and with its opacity.
    let decal = json["materials"]
        .as_array()
        .expect("materials")
        .iter()
        .find(|m| m["name"] == "decal_vehiclescratch64")
        .expect("a decal");
    assert_eq!(decal["alphaMode"], "BLEND");
    assert_eq!(decal["extras"]["game_texture"], "vehiclescratch64");
    let alpha = decal["pbrMetallicRoughness"]["baseColorFactor"][3]
        .as_f64()
        .expect("an alpha");
    assert!((alpha - 242.0 / 255.0).abs() < 1e-6, "{alpha}");
    assert!(
        !materials.iter().any(|m| m.contains("carplate")),
        "the plate quads are not drawn: {materials:?}"
    );
    // Of two petrol caps the game takes the one it finds first: the last child of their parent in the file.
    assert!(near(&matrix("petrolcap")[12..15], &[0.92, 0.05, 1.0]));
    // A part without geometry far off the model stays on its parent; such a point goes.
    let misc = &nodes[names.iter().position(|n| *n == "misc_a").expect("misc_a")];
    assert!(misc.get("matrix").is_none(), "{misc}");
    assert!(!names.contains(&"ped_backseat"));
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "points past 32 m"),
        ["ped_backseat"]
    );
    assert_eq!(
        has_note(&report, NoteKind::Changed, "placed on their parent"),
        ["misc_a"]
    );
    // The light bar on the root frame draws with the body, in its place; its damaged look under it never shows.
    let chassis = &nodes[names.iter().position(|n| *n == "chassis").expect("a chassis")];
    let top = json["meshes"][chassis["mesh"].as_u64().expect("a mesh") as usize]["primitives"]
        .as_array()
        .expect("primitives")
        .iter()
        .map(|p| {
            json["accessors"][p["attributes"]["POSITION"].as_u64().expect("positions") as usize]["max"][1]
                .as_f64()
                .expect("max")
        })
        .fold(f64::MIN, f64::max);
    assert!((top - 0.8).abs() < 1e-3, "the body reaches up to {top}");
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "damaged looks of no part"),
        ["lightbar_dam"]
    );
    assert_eq!(has_note(&report, NoteKind::Skipped, "low-detail"), ["chassis_vlo"]);
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "no frame of the base's kind"),
        ["supercharger"]
    );
    has_note(&report, NoteKind::Changed, "third and fourth paint colors");
    has_note(&report, NoteKind::Skipped, "collision lines");
    // Cracked glass draws as SA DE's own, which needs no texture of the model's.
    assert!(
        !report
            .notes
            .iter()
            .any(|n| n.reason.contains("in none of the TXD files") && n.items.iter().any(|i| i == "vehicleshatter128")),
        "{:?}",
        report.notes
    );
    has_note(&report, NoteKind::Changed, "radius below 0");
    assert!(report.sources.iter().any(|s| s.contains("of the DFF")));
    let col = col::parse(&std::fs::read(resources.join("props/models/roadster.col")).expect("written")).expect("COL3");
    assert_eq!(col[0].spheres[4].radius, 0.05);
}

#[test]
fn a_boat_without_a_chassis_draws_its_hull_as_its_body() {
    let (_dir, resources) = server("import-boat");
    let options = Options {
        replaces: Some(473),
        ..Options::default()
    };
    let report = import_fixture(&resources, "skiff.dff", "skiff", &options).expect("imported");
    assert!(
        report.notes.iter().all(|n| !n.reason.contains("outside")),
        "{:?}",
        report.notes
    );
    let json = glb_json(&std::fs::read(resources.join("props/models/skiff.glb")).expect("written"));
    let nodes = json["nodes"].as_array().expect("nodes");
    let chassis = nodes
        .iter()
        .find(|n| n["name"] == "chassis")
        .expect("a chassis made at the origin");
    assert!(
        chassis
            .get("matrix")
            .is_none_or(|m| m.as_array().expect("a matrix")[12..15] == [0.0, 0.0, 0.0].map(serde_json::Value::from))
    );
    let hull = &json["meshes"][chassis["mesh"].as_u64().expect("the hull") as usize]["primitives"][0];
    let bounds = &json["accessors"][hull["attributes"]["POSITION"].as_u64().expect("positions") as usize];
    // The hull's frame stands 0.35 m up and 0.3 m forward: glTF's Y is the game's Z, its Z the game's -Y.
    assert!(
        (bounds["max"][1].as_f64().expect("max") - 0.65).abs() < 1e-3,
        "{bounds}"
    );
    assert!((bounds["min"][2].as_f64().expect("min") + 2.3).abs() < 1e-3, "{bounds}");
}

/// Imports the skiff from `dff` and gives the report and the glb's JSON.
fn import_skiff_bytes(tag: &str, dff: &[u8]) -> (Report, serde_json::Value) {
    let (dir, resources) = server(tag);
    let source = dir.0.join("skiff.dff");
    std::fs::write(&source, dff).expect("a DFF");
    let options = Options {
        replaces: Some(473),
        ..Options::default()
    };
    let report = import(&resources, "props", "skiff", &source, &options, None).expect("imported");
    let json = glb_json(&std::fs::read(resources.join("props/models/skiff.glb")).expect("written"));
    (report, json)
}

/// The node `name` of a glb.
fn node_named(json: &serde_json::Value, name: &str) -> serde_json::Value {
    json["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|n| n["name"] == name)
        .unwrap_or_else(|| panic!("a node '{name}'"))
        .clone()
}

/// Asserts that the node `name` draws a solid body material.
fn assert_solid(json: &serde_json::Value, name: &str) {
    let mesh = node_named(json, name)["mesh"].as_u64().expect("a mesh") as usize;
    let material = json["meshes"][mesh]["primitives"][0]["material"]
        .as_u64()
        .expect("a material") as usize;
    let material = &json["materials"][material];
    assert_eq!(
        material["pbrMetallicRoughness"]["baseColorFactor"][3], 1.0,
        "{name}: {material}"
    );
    assert!(material.get("alphaMode").is_none(), "{name}: {material}");
    assert_eq!(
        material_role(material["name"].as_str().expect("a name")),
        material_role("body"),
        "{name}: {material}"
    );
}

#[test]
fn a_propeller_draws_its_blades_solid_without_its_blur() {
    let (report, json) = import_skiff_bytes("import-propeller", &read("skiff.dff"));
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "the blur of a spinning rotor"),
        ["moving_prop", "moving_prop2"]
    );
    assert_eq!(
        has_note(&report, NoteKind::Changed, "translucent rotors and propellers"),
        ["static_prop", "static_prop2"]
    );
    for moving in ["moving_prop", "moving_prop2"] {
        assert!(
            node_named(&json, moving).get("mesh").is_none(),
            "{moving} keeps its frame and draws nothing"
        );
    }
    for still in ["static_prop", "static_prop2"] {
        assert_solid(&json, still);
    }
    // The flaps' material is fully clear: the game draws nothing of them, though it moves their frames.
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "fully clear materials"),
        ["boat_rearflap_right", "boat_rearflap_left"]
    );
    for flap in ["boat_rearflap_right", "boat_rearflap_left"] {
        assert!(node_named(&json, flap).get("mesh").is_none(), "{flap}");
    }
    // A blur without blades beside it is all the model draws of that propeller: it stays, solid as SA DE draws its own.
    let mut dff = read("skiff.dff");
    rename(&mut dff, b"static_prop2", b"static_bar_2");
    let (report, json) = import_skiff_bytes("import-blur-alone", &dff);
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "the blur of a spinning rotor"),
        ["moving_prop"]
    );
    assert_solid(&json, "moving_prop2");
    // So is a blur beside a frame whose geometry has no triangles.
    let mut dff = read("skiff.dff");
    rename(&mut dff, b"static_prop2", b"static_bar_2");
    rename(&mut dff, b"static_bar_3", b"static_prop2");
    let (report, json) = import_skiff_bytes("import-blur-beside-nothing", &dff);
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "the blur of a spinning rotor"),
        ["moving_prop"]
    );
    assert_solid(&json, "moving_prop2");
}

#[test]
fn imports_a_skin_on_the_game_bones() {
    let (_dir, resources) = server("import-ped");
    let options = Options {
        base: Some(22),
        ..Options::default()
    };
    let report = import_fixture(&resources, "courier.dff", "courier", &options).expect("imported");
    assert_eq!(report.files, ["props/models/courier.glb"]);
    let json = glb_json(&std::fs::read(resources.join("props/models/courier.glb")).expect("written"));
    let joints = json["skins"][0]["joints"].as_array().expect("joints");
    assert_eq!(joints.len(), 32);
    let first = &json["nodes"][joints[0].as_u64().expect("a node") as usize];
    assert_eq!(first["name"], "Root");
    let clavicle = json["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .any(|n| n["name"] == "Bip01_L_Clavicle");
    assert!(clavicle);
}

#[test]
fn refuses_a_base_of_another_kind_and_leaves_nothing_when_the_server_refuses() {
    let (_dir, resources) = server("import-refused");
    let wrong = Options {
        base: Some(451),
        ..Options::default()
    };
    let e = import_fixture(&resources, "crate.dff", "crate", &wrong).expect_err("an object as a car");
    assert!(e.message.contains("base 451 is a vehicle"), "{}", e.message);
    let missing = import_fixture(&resources, "crate.dff", "crate", &Options::default()).expect_err("no base");
    assert!(missing.message.contains("--base"), "{}", missing.message);

    // A breakable model cannot replace a game model, so the damaged look is left out; 1 is no object, so the server
    // refuses the model and the import takes back what it wrote.
    let refused = Options {
        base: Some(3095),
        replaces: Some(1),
        ..Options::default()
    };
    let e = import_fixture(&resources, "crate.dff", "crate", &refused).expect_err("refused by the server");
    assert!(e.message.contains("refuses"), "{}", e.message);
    assert!(!resources.join("props/models/crate.glb").exists());
    assert!(!resources.join("props/models/crate.col").exists());
    assert_eq!(
        std::fs::read_to_string(resources.join("props/resource.toml")).expect("a manifest"),
        MANIFEST
    );
    has_note(e.report.as_ref().expect("a report"), NoteKind::Skipped, "damaged look");
}

/// A 4 by 4 texture: its left half solid, its top right quarter clear and its bottom right quarter translucent.
fn atlas() -> txd::Texture {
    let rgba = (0..16)
        .flat_map(|i| {
            let alpha = match (i % 4 < 2, i / 4 < 2) {
                (true, _) => 255,
                (false, true) => 0,
                (false, false) => 128,
            };
            [200, 100, 50, alpha]
        })
        .collect();
    txd::Texture {
        name: "atlas".to_owned(),
        width: 4,
        height: 4,
        rgba,
    }
}

#[test]
fn a_triangle_draws_the_alpha_of_the_texels_it_covers() {
    let t = atlas();
    assert_eq!(
        covered_alpha(&t, [[0.0, 0.0], [0.5, 0.0], [0.0, 1.0]]),
        Some(Alpha::Opaque)
    );
    assert_eq!(
        covered_alpha(&t, [[0.5, 0.0], [1.0, 0.0], [1.0, 0.5]]),
        Some(Alpha::Cutout)
    );
    assert_eq!(
        covered_alpha(&t, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]),
        Some(Alpha::Blend)
    );
    // A translucent texel the edge crosses, center inside, does not count beside whole solid ones; alone it does.
    assert_eq!(
        covered_alpha(&t, [[0.0, 0.5], [1.0, 0.5], [0.0, 1.0]]),
        Some(Alpha::Opaque)
    );
    assert_eq!(
        covered_alpha(&t, [[0.5, 0.5], [0.75, 0.5], [0.5, 0.75]]),
        Some(Alpha::Blend)
    );
    // The texture repeats past 0 to 1.
    assert_eq!(
        covered_alpha(&t, [[2.0, -1.0], [2.5, -1.0], [2.0, 0.0]]),
        Some(Alpha::Opaque)
    );
    assert_eq!(
        covered_alpha(&t, [[-0.5, 1.5], [0.0, 1.5], [0.0, 2.0]]),
        Some(Alpha::Blend)
    );
    // A triangle too small to cover a texel's center takes the texel under it.
    assert_eq!(
        covered_alpha(&t, [[0.8, 0.8], [0.81, 0.8], [0.8, 0.81]]),
        Some(Alpha::Blend)
    );
    assert_eq!(
        covered_alpha(&t, [[0.1, 0.1], [0.1, 0.1], [0.1, 0.1]]),
        Some(Alpha::Opaque)
    );
    assert_eq!(covered_alpha(&t, [[f32::NAN, 0.0], [0.5, 0.0], [0.0, 1.0]]), None);
    assert_eq!(covered_alpha(&t, [[0.0, 0.0], [100.0, 0.0], [0.0, 100.0]]), None);
    // Coordinates far out neither overflow nor walk a line of no texels.
    assert_eq!(covered_alpha(&t, [[-1e30, 0.0], [1e30, 0.0], [0.0, 1.0]]), None);
    assert_eq!(covered_alpha(&t, [[0.0, -1e15], [0.0, 1e15], [0.0, 0.0]]), None);
}

#[test]
fn a_texture_named_as_the_game_s_decals_draws_a_decal_from_the_txd_too() {
    // Alpha 242 on every texel draws solid by itself.
    let mut scratch = atlas();
    scratch.name = "vehiclescratch64".to_owned();
    scratch.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 242);
    let mut looks = Looks {
        textures: HashMap::from([("vehiclescratch64".to_owned(), scratch)]),
        images: HashMap::new(),
        texture_alphas: HashMap::new(),
        materials: Vec::new(),
        vehicle_materials: Vec::new(),
        light_bars: Vec::new(),
        sirens: Vec::new(),
        names: Vec::new(),
    };
    let mut b = gltf::Builder::default();
    let mut report = Report::default();
    let m = dff::Material {
        color: [255; 4],
        texture: Some("VehicleScratch64".to_owned()),
    };
    let i = looks.vehicle_material(&mut b, &m, true, Alpha::Opaque, &mut report);
    let json = glb_json(&b.finish());
    assert_eq!(
        material_role(json["materials"][i]["name"].as_str().unwrap()),
        10,
        "a decal"
    );
    assert!(!json["materials"][i]["pbrMetallicRoughness"]["baseColorTexture"].is_null());
}

#[test]
fn a_material_draws_translucent_only_on_the_triangles_that_show_its_alpha() {
    // One material on the atlas: a triangle on its solid half and one on its translucent quarter.
    let g = dff::Geometry {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
        ],
        uvs: Some(vec![
            [0.0, 0.0],
            [0.5, 0.0],
            [0.0, 1.0],
            [0.5, 0.5],
            [1.0, 0.5],
            [1.0, 1.0],
        ]),
        triangles: vec![([0, 1, 2], 0), ([3, 4, 5], 0)],
        materials: vec![dff::Material {
            color: [255; 4],
            texture: Some("Atlas".to_owned()),
        }],
        modulate: true,
        ..dff::Geometry::default()
    };
    let mut looks = Looks {
        textures: HashMap::from([("atlas".to_owned(), atlas())]),
        images: HashMap::new(),
        texture_alphas: HashMap::new(),
        materials: Vec::new(),
        vehicle_materials: Vec::new(),
        light_bars: Vec::new(),
        sirens: Vec::new(),
        names: Vec::new(),
    };
    let mut b = gltf::Builder::default();
    let mut report = Report::default();
    let vehicle = primitives(
        &g,
        &IDENTITY,
        |t| {
            let texels = looks.triangle_alpha(&g, t);
            Some(looks.vehicle_material(&mut b, &g.materials[g.triangles[t].1], true, texels, &mut report))
        },
        None,
    );
    let object = primitives(
        &g,
        &IDENTITY,
        |t| {
            let alpha = looks.triangle_alpha(&g, t);
            Some(looks.material(&mut b, &g.materials[g.triangles[t].1], true, Some(alpha), &mut report))
        },
        None,
    );
    let json = glb_json(&b.finish());
    let m = |p: &gltf::Primitive| &json["materials"][p.material];
    assert_eq!(vehicle.len(), 2);
    assert!(vehicle.iter().all(|p| p.indices.len() == 3));
    assert_eq!(material_role(m(&vehicle[0])["name"].as_str().unwrap()), 0, "the body");
    assert!(m(&vehicle[0])["alphaMode"].is_null());
    assert_eq!(material_role(m(&vehicle[1])["name"].as_str().unwrap()), 10, "a decal");
    assert_eq!(m(&vehicle[1])["alphaMode"], "BLEND");
    // Both draw the texture.
    assert_eq!(
        m(&vehicle[0])["pbrMetallicRoughness"]["baseColorTexture"],
        m(&vehicle[1])["pbrMetallicRoughness"]["baseColorTexture"]
    );
    assert_eq!(object.len(), 2);
    assert!(m(&object[0])["alphaMode"].is_null());
    assert_eq!(m(&object[1])["alphaMode"], "BLEND");
}

#[test]
fn a_texture_name_does_not_change_the_role_of_a_vehicle_material() {
    let mut looks = Looks {
        textures: HashMap::new(),
        images: HashMap::new(),
        texture_alphas: HashMap::new(),
        materials: Vec::new(),
        vehicle_materials: Vec::new(),
        light_bars: Vec::new(),
        sirens: Vec::new(),
        names: Vec::new(),
    };
    let mut b = gltf::Builder::default();
    let mut report = Report::default();
    for (color, texture) in [
        ([255, 0, 175, 255], "color1_detail"),
        ([60, 255, 0, 255], "vehiclegrunge256"),
        ([200, 200, 200, 255], "vehiclechrome128"),
    ] {
        let m = dff::Material {
            color,
            texture: Some(texture.to_owned()),
        };
        looks.vehicle_material(&mut b, &m, true, Alpha::Opaque, &mut report);
    }
    let json = glb_json(&b.finish());
    let names: Vec<&str> = json["materials"]
        .as_array()
        .expect("materials")
        .iter()
        .map(|m| m["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["color2", "color1_vehiclegrunge256", "body"]);
}

#[test]
fn a_light_bar_texture_is_found_by_its_words() {
    for name in ["sirens", "elm_64", "ELM64", "police_siren2", "Siren"] {
        assert!(is_light_bar_texture(name), "{name}");
    }
    for name in ["helmet_0", "elmocomcam", "lightbar64", "vehiclelights128", "elmo"] {
        assert!(!is_light_bar_texture(name), "{name}");
    }
}

#[test]
fn a_light_bar_draws_solid_as_two_halves_split_by_side() {
    let image = |name: &str| txd::Texture {
        name: name.to_owned(),
        width: 4,
        height: 4,
        rgba: [255, 0, 0, 200].repeat(16),
    };
    let mut looks = Looks {
        textures: HashMap::from([("elm_64".to_owned(), image("elm_64")), ("bar".to_owned(), image("bar"))]),
        images: HashMap::new(),
        texture_alphas: HashMap::new(),
        materials: Vec::new(),
        vehicle_materials: Vec::new(),
        light_bars: Vec::new(),
        sirens: vec!["bar".to_owned()],
        names: Vec::new(),
    };
    let mut b = gltf::Builder::default();
    let mut report = Report::default();
    let material = |color: [u8; 4], texture: &str| dff::Material {
        color,
        texture: Some(texture.to_owned()),
    };
    // Light bar mods mark each light with a color code and lay a translucent cover over them: all draw solid in the
    // texture's own colors, as one look. A texture `Options::sirens` names is a light bar too.
    let coded = looks.vehicle_material(
        &mut b,
        &material([254, 0, 0, 255], "elm_64"),
        true,
        Alpha::Opaque,
        &mut report,
    );
    let cover = looks.vehicle_material(
        &mut b,
        &material([255, 255, 255, 204], "ELM_64"),
        true,
        Alpha::Opaque,
        &mut report,
    );
    let named = looks.vehicle_material(
        &mut b,
        &material([255, 255, 255, 255], "Bar"),
        true,
        Alpha::Opaque,
        &mut report,
    );
    assert_eq!(coded, cover);
    assert_ne!(coded, named);
    assert_eq!(looks.light_bars.len(), 2);
    assert_eq!(has_note(&report, NoteKind::Changed, "light bars"), ["elm_64", "Bar"]);

    // Two triangles of a part standing 1 m to the right: one under its frame, one 1.5 m to its left.
    let mut world: Matrix = std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 });
    world[12] = 1.0;
    let left_x = -1.5;
    let p = gltf::Primitive {
        positions: vec![
            gl_point([0.0, 0.0, 0.0]),
            gl_point([0.1, 0.0, 0.0]),
            gl_point([0.0, 0.0, 0.1]),
            gl_point([left_x, 0.0, 0.0]),
            gl_point([left_x + 0.1, 0.0, 0.0]),
            gl_point([left_x, 0.0, 0.1]),
        ],
        uvs: Some((0..6).map(|i| [i as f32, 0.0]).collect()),
        indices: vec![0, 1, 2, 3, 4, 5],
        material: coded,
        ..gltf::Primitive::default()
    };
    let other = gltf::Primitive {
        material: 99,
        ..p.clone()
    };
    let split = looks.split_light_bars(vec![p, other], &world);
    let right = looks.light_bars[0].1;
    assert_eq!(
        split
            .iter()
            .map(|p| (p.material, p.indices.len(), p.positions.len()))
            .collect::<Vec<_>>(),
        [(coded, 3, 3), (right, 3, 3), (99, 6, 6)]
    );
    assert_eq!(
        split[0].uvs.as_ref().expect("uvs")[0],
        [3.0, 0.0],
        "the left half keeps its own vertices"
    );

    let json = glb_json(&b.finish());
    let m = |i: usize| &json["materials"][i];
    assert_eq!(m(coded)["name"], "siren_l_elm_64");
    assert_eq!(m(right)["name"], "siren_r_elm_64");
    assert_eq!(m(named)["name"], "siren_l_Bar");
    for i in [coded, right] {
        assert_eq!(
            material_role(m(i)["name"].as_str().expect("a name")),
            [12, 13][usize::from(i == right)]
        );
        assert!(m(i)["alphaMode"].is_null(), "solid: {}", m(i));
        assert_eq!(
            m(i)["pbrMetallicRoughness"]["baseColorFactor"],
            json!([1.0, 1.0, 1.0, 1.0])
        );
        assert!(m(i)["pbrMetallicRoughness"]["baseColorTexture"]["index"].is_u64());
    }
}

#[test]
fn a_light_bar_named_on_the_command_line_gets_its_halves_and_siren_points() {
    // The hubs as the light bar: those of the left wheels are its left half, those of the right wheels its right one.
    let options = Options {
        sirens: vec!["Roadster_Hub".to_owned()],
        ..turismo()
    };
    let (dir, resources) = server("import-siren");
    let source = dir.0.join("source");
    std::fs::create_dir_all(&source).expect("a folder");
    std::fs::write(source.join("roadster.dff"), read("roadster.dff")).expect("a DFF");
    std::fs::write(source.join("roadster.txd"), read("roadster.txd")).expect("a TXD");
    let report = import(
        &resources,
        "props",
        "roadster",
        &source.join("roadster.dff"),
        &options,
        None,
    )
    .expect("imported");
    assert_eq!(
        has_note(&report, NoteKind::Changed, "siren points"),
        ["siren_l", "siren_r"]
    );
    let json = glb_json(&std::fs::read(resources.join("props/models/roadster.glb")).expect("written"));
    let nodes = json["nodes"].as_array().expect("nodes");
    let chassis = nodes.iter().position(|n| n["name"] == "chassis").expect("a chassis");
    let place = |name: &str| {
        let n = nodes.iter().find(|n| n["name"] == name).expect(name);
        assert!(
            nodes[chassis]["children"]
                .as_array()
                .expect("children")
                .iter()
                .any(|c| nodes[c.as_u64().unwrap() as usize]["name"] == name)
        );
        let m = n["matrix"].as_array().expect("a matrix");
        [12, 13, 14].map(|k| m[k].as_f64().expect("a number"))
    };
    // Over the middle of the hubs of each side, 0.1 m above their top, on the chassis (glTF axes: Y up, Z back).
    for (name, x) in [("siren_l", -0.69), ("siren_r", 0.95)] {
        let at = place(name);
        assert!((at[0] - x).abs() < 1e-3 && at[2].abs() < 1e-3, "{name} at {at:?}");
    }
    let wheel = |name: &str| {
        let n = nodes.iter().find(|n| n["name"] == name).expect(name);
        json["meshes"][n["mesh"].as_u64().expect("a mesh") as usize]["primitives"]
            .as_array()
            .expect("primitives")
            .iter()
            .map(|p| json["materials"][p["material"].as_u64().expect("a material") as usize]["name"].clone())
            .collect::<Vec<_>>()
    };
    assert!(
        wheel("wheel_lb").contains(&json!("siren_l_roadster_hub")),
        "{:?}",
        wheel("wheel_lb")
    );
    assert!(
        wheel("wheel_rb").contains(&json!("siren_r_roadster_hub")),
        "{:?}",
        wheel("wheel_rb")
    );
}

#[test]
fn a_texture_the_game_draws_as_its_own_is_no_light_bar() {
    let (dir, resources) = server("import-siren-own");
    let source = dir.0.join("source");
    std::fs::create_dir_all(&source).expect("a folder");
    std::fs::write(source.join("roadster.dff"), read("roadster.dff")).expect("a DFF");
    std::fs::write(source.join("roadster.txd"), read("roadster.txd")).expect("a TXD");
    for texture in ["CarPBack", "carplate", "vehicleshatter128"] {
        let options = Options {
            sirens: vec![texture.to_owned()],
            ..turismo()
        };
        let error = import(
            &resources,
            "props",
            "roadster",
            &source.join("roadster.dff"),
            &options,
            None,
        )
        .expect_err("refused");
        assert!(error.to_string().contains(&format!("--siren {texture}:")), "{error}");
    }
}

#[test]
fn reads_past_the_lines_of_a_col1_model() {
    let f = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let mut body = b"lined".to_vec();
    body.resize(22, 0);
    body.extend([0, 0]);
    body.extend(f(&[2.0, 0.0, 0.0, 0.5, -1.0, -1.0, 0.0, 1.0, 1.0, 1.0]));
    body.extend(0u32.to_le_bytes());
    body.extend(1u32.to_le_bytes());
    body.extend(f(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0]));
    body.extend(1u32.to_le_bytes());
    body.extend(f(&[-0.5, -0.5, 0.0, 0.5, 0.5, 1.0]));
    body.extend([9, 0, 0, 0]);
    body.extend(0u32.to_le_bytes());
    body.extend(0u32.to_le_bytes());
    let mut file = b"COLL".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    let m = &col::parse(&file).expect("a COL1 file")[0];
    assert_eq!(m.lines, 1);
    assert_eq!(m.boxes[0].max, [0.5, 0.5, 1.0]);
}

#[test]
fn refuses_a_model_the_rest_of_the_resource_conflicts_with() {
    let (_dir, resources) = server("import-replaces-twice");
    let options = Options {
        base: Some(3095),
        replaces: Some(3095),
        ..Options::default()
    };
    import_fixture(&resources, "crate.dff", "crate", &options).expect("imported");
    let manifest = std::fs::read_to_string(resources.join("props/resource.toml")).expect("a manifest");
    let e = import_fixture(&resources, "crate.dff", "crate_copy", &options).expect_err("3095 replaced twice");
    assert!(e.message.contains("both replace 3095"), "{}", e.message);
    assert!(!resources.join("props/models/crate_copy.glb").exists());
    assert!(resources.join("props/models/crate.glb").is_file());
    assert_eq!(
        std::fs::read_to_string(resources.join("props/resource.toml")).expect("a manifest"),
        manifest
    );
}

#[test]
fn reads_the_version_of_a_library_stamp() {
    // SA Classic's RenderWare 3.6.0.3, and a stream of 3.1 from before stamps.
    assert_eq!(rw::version_of(0x1803_FFFF), 0x3_6003);
    assert_eq!(rw::version_of(0x310), 0x3_1000);
}

#[test]
fn a_vehicle_material_draws_its_color_and_the_game_s_shared_textures() {
    let texture = txd::Texture {
        name: "trim".to_owned(),
        width: 4,
        height: 4,
        rgba: [200, 100, 50, 255].repeat(16),
    };
    let sticker = txd::Texture {
        name: "sticker".to_owned(),
        width: 4,
        height: 4,
        rgba: [255, 255, 255, 128].repeat(16),
    };
    let mut looks = Looks {
        textures: HashMap::from([("trim".to_owned(), texture), ("sticker".to_owned(), sticker)]),
        images: HashMap::new(),
        texture_alphas: HashMap::new(),
        materials: Vec::new(),
        vehicle_materials: Vec::new(),
        light_bars: Vec::new(),
        sirens: Vec::new(),
        names: Vec::new(),
    };
    let mut b = gltf::Builder::default();
    let mut report = Report::default();
    let material = |color: [u8; 4], texture: Option<&str>| dff::Material {
        color,
        texture: texture.map(str::to_owned),
    };
    // A grey body in the game's shared texture, the same grey on a texture of the TXD files, the first paint in the
    // game's grunge, which takes the vehicle's color instead, and the plate's back.
    let shared = looks.vehicle_material(
        &mut b,
        &material([94, 94, 94, 255], Some("vehiclegeneric256")),
        true,
        Alpha::Opaque,
        &mut report,
    );
    let own = looks.vehicle_material(
        &mut b,
        &material([94, 94, 94, 255], Some("trim")),
        true,
        Alpha::Opaque,
        &mut report,
    );
    let paint = looks.vehicle_material(
        &mut b,
        &material([60, 255, 0, 255], Some("VehicleGrunge256")),
        true,
        Alpha::Opaque,
        &mut report,
    );
    let back = looks.vehicle_material(
        &mut b,
        &material([255; 4], Some("carpback")),
        true,
        Alpha::Opaque,
        &mut report,
    );
    // A plate's back in a paint code and see-through is still the plate's back.
    let painted_back = looks.vehicle_material(
        &mut b,
        &material([60, 255, 0, 128], Some("CarPBack")),
        true,
        Alpha::Opaque,
        &mut report,
    );
    // A solid material on a texture with alpha is a decal, which glTF draws blended too.
    let sticker = looks.vehicle_material(
        &mut b,
        &material([255; 4], Some("sticker")),
        true,
        Alpha::Blend,
        &mut report,
    );
    let glb = b.finish();
    let json = glb_json(&glb);
    let m = |i: usize| &json["materials"][i];
    let grey = f64::from(94.0f32 / 255.0);
    assert_eq!(m(shared)["extras"]["game_texture"], "vehiclegeneric256");
    assert!(m(shared)["pbrMetallicRoughness"]["baseColorTexture"].is_null());
    assert_eq!(
        m(shared)["pbrMetallicRoughness"]["baseColorFactor"],
        json!([grey, grey, grey, 1.0])
    );
    assert!(m(own)["extras"].is_null());
    assert_eq!(
        m(own)["pbrMetallicRoughness"]["baseColorFactor"],
        json!([grey, grey, grey, 1.0])
    );
    let t = m(own)["pbrMetallicRoughness"]["baseColorTexture"]["index"]
        .as_u64()
        .expect("a texture") as usize;
    assert_eq!(
        json["images"][json["textures"][t]["source"].as_u64().unwrap() as usize]["name"],
        "trim"
    );
    assert_eq!(m(paint)["extras"]["game_texture"], "vehiclegrunge256");
    assert_eq!(
        m(paint)["pbrMetallicRoughness"]["baseColorFactor"],
        json!([1.0, 1.0, 1.0, 1.0])
    );
    assert_eq!(material_role(m(paint)["name"].as_str().unwrap()), 1);
    assert_eq!(material_role(m(back)["name"].as_str().unwrap()), 9, "the plate's back");
    assert_eq!(painted_back, back);
    assert_eq!(material_role(m(sticker)["name"].as_str().unwrap()), 10, "a decal");
    assert_eq!(m(sticker)["alphaMode"], "BLEND");
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.reason.contains("shared vehicle textures of the game")
                && n.items == ["vehiclegeneric256", "VehicleGrunge256"]),
        "{:?}",
        report.notes
    );
    assert!(!report.notes.iter().any(|n| n.reason.contains("none of the TXD files")));
}

/// Imports the roadster with its DFF bytes changed by `change`, its TXD beside it as the fixture has it.
fn import_changed_roadster(
    tag: &str,
    options: &Options,
    change: impl FnOnce(&mut Vec<u8>),
) -> Result<Report, ImportError> {
    let (dir, resources) = server(tag);
    let mut dff = read("roadster.dff");
    change(&mut dff);
    let source = dir.0.join("source");
    std::fs::create_dir_all(&source).expect("a folder");
    std::fs::write(source.join("roadster.dff"), &dff).expect("a DFF");
    std::fs::write(source.join("roadster.txd"), read("roadster.txd")).expect("a TXD");
    import(
        &resources,
        "props",
        "roadster",
        &source.join("roadster.dff"),
        options,
        None,
    )
}

fn turismo() -> Options {
    Options {
        replaces: Some(451),
        ..Options::default()
    }
}

/// The size field of the DFF's clump, the file's first chunk.
fn set_clump_size(dff: &mut [u8], size: u32) {
    dff[4..8].copy_from_slice(&size.to_le_bytes());
}

#[test]
fn reads_a_clump_whose_size_does_not_match_its_parts_as_the_game_does() {
    // A collision editor grew the collision without the clump's size: its extension runs past the clump.
    import_changed_roadster("import-short-clump", &turismo(), |dff| {
        let size = u32::try_from(dff.len() - 12 - 12).expect("a size");
        set_clump_size(dff, size);
    })
    .expect("the parts after the clump's end are read on");
    // A clump that says it runs past the end of the file.
    import_changed_roadster("import-long-clump", &turismo(), |dff| {
        let size = u32::try_from(dff.len() + 1000).expect("a size");
        set_clump_size(dff, size);
    })
    .expect("a clump past the end of the file is read to its extension");
    // A clump that ends right before its extension, on the border of a part.
    let report = import_changed_roadster("import-clump-before-extension", &turismo(), |dff| {
        let collision = dff
            .windows(4)
            .position(|w| w == 0x253F2FAu32.to_le_bytes())
            .expect("a collision");
        let size = u32::try_from(collision - 12 - 12).expect("a size");
        set_clump_size(dff, size);
    })
    .expect("the clump's extension is read");
    assert!(
        report.sources.iter().any(|s| s.contains("of the DFF")),
        "{:?}",
        report.sources
    );
    // A file that ends inside the clump's header is refused.
    let err = dff::parse(&[0x10, 0, 0, 0, 0, 0, 0, 0]).expect_err("a clump without its header");
    assert!(err.contains("ends inside the header"), "{err}");
    // A first clump without an extension does not take the extension of the clump after it.
    let chunk = |id: u32, body: &[u8]| -> Vec<u8> {
        let size = u32::try_from(body.len()).expect("a size");
        [
            &id.to_le_bytes()[..],
            &size.to_le_bytes(),
            &0x1803_FFFFu32.to_le_bytes(),
            body,
        ]
        .concat()
    };
    let empty = chunk(
        0x10,
        &[
            chunk(0x01, &[0; 12]),
            chunk(0x0E, &chunk(0x01, &[0; 4])),
            chunk(0x1A, &chunk(0x01, &[0; 4])),
        ]
        .concat(),
    );
    let mut second = read("roadster.dff");
    let collision = second
        .windows(4)
        .position(|w| w == 0x253F2FAu32.to_le_bytes())
        .expect("a collision");
    set_clump_size(&mut second, u32::try_from(collision - 24).expect("a size"));
    let clump = dff::parse(&[empty, second].concat()).expect("the first clump");
    assert!(clump.frames.is_empty() && clump.collision.is_none());
}

/// The parent field of frame `i` in the roadster's frame list, which follows the clump's struct.
fn set_frame_parent(dff: &mut [u8], i: usize, parent: i32) {
    let at = 64 + 56 * i + 48;
    dff[at..at + 4].copy_from_slice(&parent.to_le_bytes());
}

fn rename(dff: &mut [u8], from: &[u8], to: &[u8]) {
    let at = dff.windows(from.len()).position(|w| w == from).expect("a name");
    dff[at..at + to.len()].copy_from_slice(to);
}

#[test]
fn a_damaged_look_under_a_part_that_breaks_is_the_part_s_whatever_its_name() {
    let mut dff = read("roadster.dff");
    rename(&mut dff, b"door_lf_dam", b"dent_lf_dam");
    let (report, nodes) = import_roadster_bytes("import-dent", &dff);
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "damaged looks of no part"),
        ["lightbar_dam"]
    );
    let dam = nodes
        .iter()
        .find(|n| n["name"] == "door_lf_dam")
        .expect("the door's damaged look");
    assert!(dam["mesh"].is_u64(), "{dam}");
    assert!(!nodes.iter().any(|n| n["name"] == "dent_lf_dam"));
    // Deeper, under a part of its own that hangs on the door: the light bar's damaged look moves onto the door.
    let mut dff = read("roadster.dff");
    rename(&mut dff, b"supercharger", b"misc_b_dummy");
    set_frame_parent(&mut dff, 20, 9);
    set_frame_parent(&mut dff, 23, 20);
    let (report, nodes) = import_roadster_bytes("import-deep-dent", &dff);
    assert!(
        !report
            .notes
            .iter()
            .any(|n| n.reason.contains("damaged looks of no part")),
        "{:?}",
        report.notes
    );
    assert!(nodes.iter().any(|n| n["name"] == "misc_b"));
}

/// Imports the roadster from `dff`, its TXD beside it, and gives the report and the glb's nodes.
fn import_roadster_bytes(tag: &str, dff: &[u8]) -> (Report, Vec<serde_json::Value>) {
    let (dir, resources) = server(tag);
    let source = dir.0.join("source");
    std::fs::create_dir_all(&source).expect("a folder");
    std::fs::write(source.join("roadster.dff"), dff).expect("a DFF");
    std::fs::write(source.join("roadster.txd"), read("roadster.txd")).expect("a TXD");
    let report = import(
        &resources,
        "props",
        "roadster",
        &source.join("roadster.dff"),
        &turismo(),
        None,
    )
    .expect("imported");
    let json = glb_json(&std::fs::read(resources.join("props/models/roadster.glb")).expect("written"));
    (report, json["nodes"].as_array().expect("nodes").clone())
}

#[test]
fn a_fully_clear_plate_back_holds_no_plate_text() {
    let mut dff = read("roadster.dff");
    // The alpha of the `carpback` material: its color ends 61 bytes before its texture's name.
    let at = dff.windows(8).position(|w| w == b"carpback").expect("a plate's back") - 61;
    dff[at] = 0;
    let (report, nodes) = import_roadster_bytes("import-clear-plate-back", &dff);
    assert_eq!(
        has_note(&report, NoteKind::Skipped, "fully clear materials"),
        ["chassis"]
    );
    let names: Vec<&str> = nodes.iter().filter_map(|n| n["name"].as_str()).collect();
    assert!(
        names.contains(&"plate"),
        "the rear plate stands on its plate quads: {names:?}"
    );
    assert!(!names.contains(&"plate_front"), "{names:?}");
}

#[test]
fn a_collision_inside_the_dff_the_game_cannot_read_is_none() {
    let report = import_changed_roadster("import-bad-collision", &turismo(), |dff| {
        let at = dff.windows(4).position(|w| w == b"COL3").expect("a collision");
        dff[at..at + 4].copy_from_slice(b"XXXX");
    })
    .expect("imported without the collision");
    has_note(&report, NoteKind::Skipped, "no COLL, COL2 or COL3 data");
}

#[test]
fn texture_coordinates_that_are_not_numbers_are_set_to_0() {
    let report = import_changed_roadster("import-nan-uv", &turismo(), |dff| {
        // The first geometry's struct: its four header words come before the texture coordinates.
        let geometry = dff
            .windows(4)
            .position(|w| w == 0x0Fu32.to_le_bytes())
            .expect("a geometry");
        let uv = geometry + 12 + 12 + 16;
        dff[uv..uv + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    })
    .expect("imported");
    has_note(&report, NoteKind::Skipped, "texture coordinates that are not numbers");
}

#[test]
fn a_part_the_base_moves_that_the_model_lacks_is_added_without_geometry() {
    // The Packer moves misc_a and misc_b; the roadster has only an empty misc_a.
    let options = Options {
        base: Some(443),
        ..Options::default()
    };
    let report = import_changed_roadster("import-base-part", &options, |_| {}).expect("imported");
    assert_eq!(
        has_note(&report, NoteKind::Changed, "the model lacks: added without geometry"),
        ["misc_b"]
    );
}

#[test]
fn extras_are_numbered_again_without_a_gap() {
    let mut names: Vec<String> = ["chassis", "extra4", "extra1", "extra2"].map(String::from).to_vec();
    assert_eq!(close_extra_gaps(names.iter_mut()), vec!["extra4".to_owned()]);
    assert_eq!(names, ["chassis", "extra3", "extra1", "extra2"]);
    assert!(close_extra_gaps(names.iter_mut()).is_empty());
}
