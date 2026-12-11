//! A reload of a running resource's models (ADR 0074): the models whose files changed go in place under their numbers,
//! the start's files keep their indexes, and a change a running start keeps is refused with the models as they were.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::protocol::Outbound;
use crate::resource::{ResourceError, ResourceHost, ResourceId};
use crate::resource_models::images::encode_png;
use crate::resource_models::{sample_glb, textured_glb};
use crate::session::Send;
use crate::test_support::{Harness, addr, connect};

const SCRIPT: &str = r#"
    function place()
        local object = dlmp.create_object({ model = dlmp.get_model("stage"), x = 0, y = 0, z = 10 })
        return object and tostring(object:id()) or "refused"
    end
    function reload(resource)
        reloaded = nil
        local ok, err = dlmp.reload_models(resource, function(changed, why)
            reloaded = changed and table.concat(changed, ",") or ("failed: " .. why)
        end)
        return ok and "asked" or err
    end
"#;

const MODELS: &str = "[models.stage]
mesh = \"stage.glb\"
base = 3095

[models.pillar]
mesh = \"pillar.glb\"
base = 3095

[textures.barrel]
model = 1225
texture = \"redallu\"
image = \"barrel.png\"
";

fn png(color: u8) -> Vec<u8> {
    encode_png(4, 4, &[color; 64])
}

fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_reload_{}_{name}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    write_manifest(&dir, MODELS);
    std::fs::write(dir.join("s.lua"), SCRIPT).expect("fixture");
    std::fs::write(dir.join("stage.glb"), textured_glb("Paint", &png(200))).expect("fixture");
    std::fs::write(dir.join("pillar.glb"), sample_glb()).expect("fixture");
    std::fs::write(dir.join("barrel.png"), png(90)).expect("fixture");
    dir
}

fn write_manifest(dir: &Path, models: &str) {
    let name = dir.file_name().unwrap().to_str().unwrap();
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{models}"),
    )
    .expect("fixture");
}

fn reload(h: &mut Harness, dir: &Path, name: &str) -> (Result<Vec<String>, ResourceError>, Vec<Send>) {
    let prepared = ResourceHost::prepare_models(dir, &h.host.prepare_options(), &h.host.client_store());
    h.run_in_dispatch(|host| host.reload_models_prepared(name, prepared?))
}

fn running(h: &Harness, name: &str) -> Arc<crate::client_files::ClientResource> {
    h.host.client_store().read().unwrap()[name].clone()
}

fn call(h: &mut Harness, id: ResourceId, code: &str) -> String {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
        .0
}

// (generation, sha256) of each ResourceFiles in `sends`.
fn manifests(sends: &[Send]) -> Vec<(u32, [u8; 32])> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::ResourceFiles { generation, sha256, .. } => Some((*generation, *sha256)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_reload_puts_the_changed_models_in_place_under_their_numbers() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture("stagecraft");
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    let id = id.expect("starts");
    let started = manifests(&sends);
    assert_eq!(started.len(), 1);
    let before = running(&h, "stagecraft");
    let numbers = (
        h.session.api().resource_model("stagecraft", "stage"),
        h.session.api().resource_model("stagecraft", "pillar"),
    );
    let object = call(&mut h, id, "return place()");
    assert_ne!(object, "refused");

    std::fs::write(dir.join("stage.glb"), textured_glb("Paint", &png(30))).expect("edit");
    let (changed, sends) = reload(&mut h, &dir, "stagecraft");
    assert_eq!(changed.expect("reloads"), ["stage"]);
    let after = running(&h, "stagecraft");
    assert_eq!(
        manifests(&sends),
        [(started[0].0, after.manifest_sha256)],
        "the renewed manifest of the same start"
    );
    assert_ne!(after.manifest_sha256, started[0].1);
    assert!(
        !sends.iter().any(|s| matches!(
            s.packet,
            Outbound::ResourceModels { .. } | Outbound::ResourceRemove { .. } | Outbound::ResourceTextures { .. }
        )),
        "nothing else of the start is announced again"
    );
    assert_eq!(
        (
            h.session.api().resource_model("stagecraft", "stage"),
            h.session.api().resource_model("stagecraft", "pillar"),
        ),
        numbers
    );
    assert!(
        h.session
            .api()
            .object_exists(crate::sdk::ObjectId(object.parse().unwrap())),
        "the object of the model stands"
    );

    // Every file keeps its index: the stage's file holds its new model, its old image gives its place to the new one.
    assert_eq!(after.files.len(), before.files.len());
    let stage = |r: &crate::client_files::ClientResource| r.models.iter().find(|m| m.name == "stage").unwrap().clone();
    assert_eq!(stage(&after).file, stage(&before).file);
    let at = |r: &crate::client_files::ClientResource, file: u16| r.files[usize::from(file)].sha256;
    assert_ne!(at(&after, stage(&after).file), at(&before, stage(&before).file));
    let pillar = before.models.iter().find(|m| m.name == "pillar").unwrap().file;
    assert_eq!(at(&after, pillar), at(&before, pillar));
    let crate::client_files::TextureSource::File(barrel) = before.textures[0].source else {
        panic!("the texture draws an image");
    };
    assert_eq!(after.textures[0].source, before.textures[0].source);
    assert_eq!(at(&after, barrel), at(&before, barrel), "the texture's image stays");
    let old_image = before
        .files
        .iter()
        .position(|f| f.sha256 == stage(&before).images[0])
        .unwrap();
    assert_eq!(after.files[old_image].sha256, stage(&after).images[0]);

    let (unchanged, sends) = reload(&mut h, &dir, "stagecraft");
    assert_eq!(unchanged.expect("reloads"), Vec::<String>::new());
    assert!(manifests(&sends).is_empty(), "nothing changed, nothing is announced");
    assert!(Arc::ptr_eq(&running(&h, "stagecraft"), &after));
}

#[test]
fn a_change_a_running_start_keeps_is_refused_and_the_models_stay() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture("rigid");
    h.run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("starts");
    let before = running(&h, "rigid");
    let refused = |h: &mut Harness, models: &str, why: &str| {
        write_manifest(&dir, models);
        let (result, sends) = reload(h, &dir, "rigid");
        let err = result.expect_err(models).to_string();
        assert!(err.contains(why), "{err}");
        assert!(sends.is_empty());
        assert!(Arc::ptr_eq(&running(h, "rigid"), &before));
    };
    // A base the game would refuse is refused before; any other one is the model's change of base.
    let (_, mut models, images) = ResourceHost::compile_models_in(&dir, &h.host.prepare_options()).expect("compiles");
    models[0].base = 3096;
    let err = before.with_reloaded_models(models, images).expect_err("a new base");
    assert!(err.contains("its base changed"), "{err}");
    refused(
        &mut h,
        &MODELS.replace("[models.pillar]", "[models.column]"),
        "no longer declared",
    );
    refused(
        &mut h,
        &format!("{MODELS}\n[models.extra]\nmesh = \"pillar.glb\"\nbase = 3095\n"),
        "'extra' is new",
    );
    refused(
        &mut h,
        &MODELS.replacen("base = 3095\n", "base = 3095\nreplaces = 1308\n", 1),
        "what it replaces",
    );
    refused(
        &mut h,
        &MODELS.replacen(
            "base = 3095
",
            "base = 3095
hours = [20, 6]
",
            1,
        ),
        "whether it has hours of the day",
    );
    write_manifest(&dir, MODELS);
    std::fs::write(dir.join("stage.glb"), b"not a glb").expect("edit");
    let (result, sends) = reload(&mut h, &dir, "rigid");
    assert!(result.expect_err("a broken file").to_string().contains("model 'stage'"));
    assert!(sends.is_empty());
    assert!(Arc::ptr_eq(&running(&h, "rigid"), &before));

    std::fs::write(dir.join("stage.glb"), textured_glb("Paint", &png(200))).expect("edit");
    let (result, _) = reload(&mut h, &dir, "nobody");
    assert!(matches!(result, Err(ResourceError::UnknownResource)));
}

#[test]
fn a_script_asks_for_a_reload_and_hears_how_it_ended() {
    let mut h = Harness::new();
    let dir = fixture("scripted");
    let id = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("starts");
    assert_eq!(call(&mut h, id, "return reload('scripted')"), "asked");
    assert_eq!(
        call(&mut h, id, "return reload('scripted')"),
        "the models of 'scripted' are being read already"
    );
    let asked = h.host.take_model_reloads();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, "scripted");
    assert!(h.host.take_model_reloads().is_empty(), "begun once");

    std::fs::write(dir.join("pillar.glb"), textured_glb("Stone", &png(7))).expect("edit");
    let (changed, _) = reload(&mut h, &dir, "scripted");
    h.run_in_dispatch(|host| host.deliver_model_reload(asked[0].0, changed.map_err(|e| e.to_string())));
    assert_eq!(call(&mut h, id, "return reloaded"), "pillar");

    assert_eq!(call(&mut h, id, "return reload('nobody')"), "asked");
    let asked = h.host.take_model_reloads();
    h.run_in_dispatch(|host| host.deliver_model_reload(asked[0].0, Err("resource 'nobody' is not running".into())));
    assert_eq!(
        call(&mut h, id, "return reloaded"),
        "failed: resource 'nobody' is not running"
    );
}

fn model_of(name: &str, bytes: u8, images: &[[u8; 32]], materials: &[&str]) -> crate::resource_models::DeclaredModel {
    crate::resource_models::DeclaredModel {
        name: name.to_string(),
        base: 3095,
        replaces: None,
        chosen: false,
        compiled: crate::resource_models::CompiledModel {
            bytes: vec![bytes; 16],
            reach: 3.0,
            tuning: None,
            breakable: false,
            timed_or_moving: false,
            timed: false,
            material_names: materials.iter().map(|m| Some(m.to_string())).collect(),
            images: images.to_vec(),
        },
    }
}

#[test]
fn a_reload_keeps_the_files_the_resource_lists_itself() {
    use crate::client_files::{ClientResource, DeclaredParts, image_file_path};
    use crate::resource_models::images::test_image;
    // A file the resource lists itself at the path a compiled image would have.
    let (own_ref, own) = test_image(1);
    let (old_ref, old) = test_image(2);
    let (new_ref, new) = test_image(3);
    let run = ClientResource::with_parts(
        "own",
        1,
        vec![(image_file_path(&own.sha256), own.bytes.clone())],
        DeclaredParts {
            models: vec![model_of("crate", 1, &[old_ref.sha256], &["Wood"])],
            image_files: vec![old],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(run.declared_files, 1);

    let (reloaded, changed) = run
        .with_reloaded_models(vec![model_of("crate", 2, &[new_ref.sha256], &["Wood"])], vec![new])
        .expect("the same models");
    assert_eq!(changed, ["crate"]);
    assert_eq!(reloaded.files.len(), run.files.len(), "the old image gives its place");
    assert_eq!(
        reloaded.files[0].sha256, own_ref.sha256,
        "the resource's own file stays"
    );
    assert!(reloaded.files.iter().any(|f| f.sha256 == new_ref.sha256));
}
