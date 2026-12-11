//! Images of entity textures (ADR 0087): declared in the manifest, checked at start and announced with their files.

use std::path::PathBuf;

use crate::protocol::Outbound;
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
        .join(format!("dlmp_images_{}_{name}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), "").expect("fixture");
    std::fs::write(dir.join("livery.png"), png(4, 4)).expect("fixture");
    std::fs::write(dir.join("wide.png"), png(4096, 1)).expect("fixture");
    std::fs::write(dir.join("notes.png"), b"not an image").expect("fixture");
    dir
}

#[test]
fn a_resource_s_images_reach_clients_with_their_files() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture("liveries", "[images.police]\nfile = \"livery.png\"\n");
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    id.expect("starts");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceImages { count: 1, .. }))
    );
    let store = h.host.client_store();
    let store = store.read().unwrap();
    let files = &store["liveries"].files;
    assert_eq!(files.len(), 1);
    assert!(files[0].path.starts_with("_images/") && files[0].path.ends_with(".image"));
    assert_eq!(&files[0].bytes[..4], b"DLMI", "the image compiled");
}

#[test]
fn an_image_that_breaks_the_rules_refuses_the_start() {
    let cases = [
        (
            "upper",
            "[images.Police]\nfile = \"livery.png\"\n",
            "image 'Police' needs a name of [a-z0-9_-]",
        ),
        (
            "wide",
            "[images.w]\nfile = \"wide.png\"\n",
            "the image is 4096 x 1, over 2048 pixels on a side",
        ),
        (
            "notimage",
            "[images.n]\nfile = \"notes.png\"\n",
            "the image is not a PNG or a JPEG",
        ),
        ("missing", "[images.m]\nfile = \"none.png\"\n", "image 'm': 'none.png'"),
        (
            "outside",
            "[images.o]\nfile = \"../livery.png\"\n",
            "must be a plain relative path inside the resource",
        ),
        (
            "unknown",
            "[images.u]\nfile = \"livery.png\"\nmodel = 1\n",
            "unknown field",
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
