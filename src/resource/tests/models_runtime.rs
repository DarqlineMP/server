use std::path::{Path, PathBuf};

use crate::protocol::{Outbound, RESOURCE_MODEL_NUMBERS};
use crate::resource::ResourceError;
use crate::resource_models::ped::sample_ped_glb;
use crate::resource_models::sample_glb;
use crate::test_support::{Harness, addr, connect};

const SCRIPT: &str = r#"
    -- While the scripts load no resource model number resolves: a number of the pool is taken as it is.
    assert(dlmp.default_walking_style_for_skin(1194) == 0)
    function model() return tostring(dlmp.get_model("crate")) end
    function named()
        local model, resource = dlmp.get_model_name(dlmp.get_model("crate"))
        local game = dlmp.get_model_name(1225)
        return model .. "/" .. resource .. "/" .. tostring(game)
    end
    function place()
        local object = dlmp.create_object({ model = dlmp.get_model("crate"), x = 0, y = 0, z = 10 })
        return object and "placed" or "refused"
    end
"#;

fn fixture(name: &str, models: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_models_{}_{name}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{models}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), SCRIPT).expect("fixture");
    std::fs::write(dir.join("crate.glb"), sample_glb()).expect("fixture");
    std::fs::write(dir.join("ped.glb"), sample_ped_glb()).expect("fixture");
    dir
}

fn start(
    h: &mut Harness,
    dir: &Path,
) -> (
    Result<crate::resource::ResourceId, ResourceError>,
    Vec<crate::session::Send>,
) {
    h.run_in_dispatch(|h| h.start_resource_from_dir(dir))
}

#[test]
fn a_resource_s_model_reaches_clients_and_takes_objects() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture("props", "[models.crate]\nmesh = \"crate.glb\"\nbase = 3095\n");
    let (id, sends) = start(&mut h, &dir);
    let id = id.expect("starts");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceModels { count: 1, .. }))
    );
    {
        let store = h.host.client_store();
        let store = store.read().unwrap();
        let files = &store["props"].files;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "_models/crate.model");
        assert_eq!(&files[0].bytes[..4], b"DLMM");
    }

    let call = |h: &mut Harness, f: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return {f}()"))
                .eval::<String>()
                .expect("eval")
        })
        .0
    };
    assert_eq!(call(&mut h, "model"), RESOURCE_MODEL_NUMBERS[0].0.to_string());
    assert_eq!(call(&mut h, "named"), "crate/props/nil");
    assert_eq!(call(&mut h, "place"), "placed");
}

#[test]
fn a_model_that_breaks_the_rules_refuses_the_start() {
    let mut h = Harness::new();
    for (name, models, why) in [
        (
            "carriage",
            "[models.crate]\nmesh = \"crate.glb\"\nbase = 570\n",
            "base 570 must be a vehicle the server spawns",
        ),
        // A carriage that the model replaces passes as a base: the start goes on to the mesh's frames.
        (
            "carriagereplaced",
            "[models.crate]\nmesh = \"crate.glb\"\nbase = 570\nreplaces = 570\n",
            "every node names a vehicle frame",
        ),
        (
            "vehicle",
            "[models.crate]\nmesh = \"crate.glb\"\nbase = 411\n",
            "every node names a vehicle frame",
        ),
        (
            "outside",
            "[models.crate]\nmesh = \"../crate.glb\"\nbase = 3095\n",
            "plain relative path",
        ),
        (
            "missing",
            "[models.crate]\nmesh = \"none.glb\"\nbase = 3095\n",
            "'none.glb'",
        ),
        (
            "notglb",
            "[models.crate]\nmesh = \"s.lua\"\nbase = 3095\n",
            "not a glTF 2.0 binary",
        ),
        (
            "badname",
            "[models.Crate]\nmesh = \"crate.glb\"\nbase = 3095\n",
            "model 'Crate'",
        ),
        (
            "cj",
            "[models.ped]
mesh = \"ped.glb\"
base = 0
",
            "base 0 must be a plain ped skin",
        ),
        (
            "uniform",
            "[models.ped]
mesh = \"ped.glb\"
base = 306
",
            "base 306 must be a plain ped skin",
        ),
        (
            "objectpaintjob",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
paintjobs = [\"crate.glb\"]
",
            "only a vehicle model has paintjobs",
        ),
        (
            "pedhours",
            "[models.ped]
mesh = \"ped.glb\"
base = 22
hours = [22, 6]
",
            "only an object model has hours of the day",
        ),
        (
            "samehours",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
hours = [7, 7]
",
            "two different whole hours from 0 to 23",
        ),
        (
            "latehours",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
hours = [24, 6]
",
            "two different whole hours from 0 to 23",
        ),
        (
            "timedreplacement",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
replaces = 1225
hours = [22, 6]
",
            "replaces a game model has no broken look, pieces, hours of the day or moving",
        ),
        (
            "fourpaintjobs",
            "[models.crate]
mesh = \"crate.glb\"
base = 411
paintjobs = [\"a\", \"b\", \"c\", \"d\"]
",
            "up to 3 paintjobs",
        ),
        (
            "pedcollision",
            "[models.ped]
mesh = \"ped.glb\"
collision = \"crate.glb\"
base = 22
",
            "a ped model has no collision file",
        ),
        (
            "vehiclesurfaces",
            "[models.crate]
mesh = \"crate.glb\"
base = 411
surfaces = { paint = \"wood_solid\" }
",
            "only an object model has surfaces",
        ),
        (
            "pedlods",
            "[models.ped]
mesh = \"ped.glb\"
base = 22
lod_distances = [10.0]
",
            "model 'ped': lod_distances names 1 distances for the glb's 0 levels of detail",
        ),
        (
            "nolevels",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
lod_distances = [10.0]
",
            "model 'crate': lod_distances names 1 distances for the glb's 0 levels of detail",
        ),
        (
            "colsurfaces",
            "[models.crate]
mesh = \"crate.glb\"
collision = \"crate.glb\"
base = 3095
surfaces = { paint = \"wood_solid\" }
",
            "the collision file names its own",
        ),
        (
            "colemptysurfaces",
            "[models.crate]
mesh = \"crate.glb\"
collision = \"crate.glb\"
base = 3095
surfaces = {}
",
            "the collision file names its own",
        ),
        (
            "unknownsurface",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
surfaces = { paint = \"lava\" }
",
            "surface 'lava' of material 'paint' is no surface of the game",
        ),
        (
            "unknownmaterial",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
surfaces = { paint = \"wood_solid\" }
",
            "surfaces name material 'paint', which the glb does not have",
        ),
        (
            "objectasped",
            "[models.ped]
mesh = \"crate.glb\"
base = 22
",
            "exactly one skin",
        ),
        (
            "fixedsize",
            "[models.crate]
mesh = \"crate.glb\"
base = 991
",
            "base 991",
        ),
        (
            "replacesnothing",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
replaces = 1194
",
            "replaces 1194, which is no object or weapon model of the game",
        ),
        (
            "replacesacar",
            "[models.crate]
mesh = \"crate.glb\"
base = 3095
replaces = 411
",
            "is no object or weapon model of the game",
        ),
        (
            "pedreplacesother",
            "[models.ped]
mesh = \"ped.glb\"
base = 22
replaces = 23
",
            "a vehicle or ped model replaces only its base",
        ),
        (
            "twice",
            "[models.a]
mesh = \"crate.glb\"
base = 3095
replaces = 1308

[models.b]
mesh = \"crate.glb\"
base = 3095
replaces = 1308
",
            "models 'a' and 'b' both replace 1308",
        ),
        (
            "a_resource_named_past_length",
            "[models.a_model_named_up_to_the_limit_]
mesh = \"crate.glb\"
base = 3095
",
            "together take up to 57",
        ),
    ] {
        let dir = fixture(name, models);
        let err = start(&mut h, &dir).0.expect_err(name).to_string();
        assert!(err.contains(why), "{name}: {err}");
        assert!(h.host.client_store().read().unwrap().get(name).is_none());
    }
}

#[test]
fn a_resource_s_ped_model_reaches_clients_and_is_worn() {
    let mut h = Harness::new();
    let peer = connect(&mut h.session, addr(1));
    let dir = fixture(
        "peds",
        "[models.ped]
mesh = \"ped.glb\"
base = 22
",
    );
    let (id, _) = start(&mut h, &dir);
    let id = id.expect("starts");
    {
        let store = h.host.client_store();
        let store = store.read().unwrap();
        let files = &store["peds"].files;
        assert_eq!(files[0].path, "_models/ped.model");
        assert_eq!(&files[0].bytes[..4], b"DLMS");
    }
    let script = format!(
        "local p = dlmp.get_player({}); p:set_skin(dlmp.get_model(\"ped\"), 1); return tostring((p:skin()))",
        peer.id.0
    );
    let skin = h
        .run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(script.as_str())
                .eval::<String>()
                .expect("eval")
        })
        .0;
    assert_eq!(skin, RESOURCE_MODEL_NUMBERS[0].0.to_string());
    let gait = "return dlmp.default_walking_style_for_skin(dlmp.get_model(\"ped\")) == dlmp.default_walking_style_for_skin(22)                 and dlmp.default_walking_style_for_skin(22) ~= 0";
    let same = h
        .run_in_dispatch(|h| h.vm_of(id).expect("vm").load(gait).eval::<bool>().expect("eval"))
        .0;
    assert!(same, "a resource ped walks as its base");
}

// The `replaces` of each model the server announced: (model, replaces).
fn replacements_sent(sends: &[crate::session::Send]) -> Vec<(u16, u16)> {
    sends
        .iter()
        .filter_map(|x| match &x.packet {
            Outbound::ResourceModels { count, entries, .. } => Some(
                entries
                    .chunks(crate::protocol::RESOURCE_MODEL_ENTRY_LEN)
                    .take(usize::from(*count))
                    .map(|e| (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[6], e[7]])))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn a_game_model_has_one_replacement_among_the_running_resources() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let pole = "[models.pole]
mesh = \"crate.glb\"
base = 3095
replaces = 1308
";
    let city = fixture("city", pole);
    let (id, sends) = start(&mut h, &city);
    let city_id = id.expect("starts");
    let number = RESOURCE_MODEL_NUMBERS[0].0;
    assert_eq!(replacements_sent(&sends), vec![(number, 1308)]);

    let other = fixture(
        "town",
        "[models.mast]
mesh = \"crate.glb\"
base = 3095
replaces = 1308
",
    );
    let err = start(&mut h, &other).0.expect_err("refused").to_string();
    assert!(
        err.contains(
            "model 'mast' of 'town' replaces game model 1308, which model 'pole' of the running resource 'city'"
        ),
        "{err}"
    );
    assert!(h.host.client_store().read().unwrap().get("town").is_none());

    // Another number, and the same resource again, are fine.
    let lamp = fixture(
        "lamp",
        "[models.lamp]
mesh = \"crate.glb\"
base = 3095
replaces = 1226
",
    );
    start(&mut h, &lamp).0.expect("another number");
    let (restarted, sends) = h.run_in_dispatch(|h| {
        h.stop_resource(city_id).expect("stops");
        h.start_resource_from_dir(&city)
    });
    restarted.expect("restarts");
    assert_eq!(replacements_sent(&sends).len(), 1);
}

#[test]
fn a_vehicle_or_ped_model_replaces_its_base_and_a_weapon_can_be_replaced() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture(
        "looks",
        "[models.gun]
mesh = \"crate.glb\"
base = 3095
replaces = 356

[models.ped]
mesh = \"ped.glb\"
base = 22
replaces = 22
",
    );
    let (id, sends) = start(&mut h, &dir);
    id.expect("starts");
    let mut replaced: Vec<u16> = replacements_sent(&sends).into_iter().map(|(_, r)| r).collect();
    replaced.sort();
    assert_eq!(replaced, vec![22, 356]);
}
