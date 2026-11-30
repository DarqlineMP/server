use std::path::{Path, PathBuf};

use crate::protocol::{Outbound, RESOURCE_MODEL_NUMBERS};
use crate::resource::ResourceError;
use crate::resource_models::sample_glb;
use crate::test_support::{Harness, addr, connect};

const SCRIPT: &str = r#"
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
            "vehicle",
            "[models.crate]\nmesh = \"crate.glb\"\nbase = 411\n",
            "base 411",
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
            "fixedsize",
            "[models.crate]
mesh = \"crate.glb\"
base = 991
",
            "base 991",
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
