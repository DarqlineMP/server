//! Animation blocks of resources (ADR 0088): declared in the manifest, checked at start and announced with their files.

use std::path::PathBuf;

use crate::protocol::Outbound;
use crate::resource_animations::tests::{block, clip};
use crate::test_support::{Harness, addr, connect};

fn fixture(name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_animations_{}_{name}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), "").expect("fixture");
    std::fs::write(dir.join("dances.ifp"), block(&[clip("wave", &[0, 22, 23], 3)])).expect("fixture");
    std::fs::write(dir.join("broken.ifp"), block(&[clip("wave", &[0, 0], 1)])).expect("fixture");
    dir
}

#[test]
fn a_resource_s_blocks_reach_clients_with_their_files() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let dir = fixture("moves", "[animations.dances]\nfile = \"dances.ifp\"\n");
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    id.expect("starts");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceAnimations { count: 1, .. }))
    );
    let store = h.host.client_store();
    let store = store.read().unwrap();
    let files = &store["moves"].files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "_animations/dances.ifp");
    assert_eq!(&files[0].bytes[..], &block(&[clip("wave", &[0, 22, 23], 3)])[..]);
}

#[test]
fn a_block_that_breaks_the_rules_refuses_the_start() {
    let cases = [
        (
            "upper",
            "[animations.Dances]\nfile = \"dances.ifp\"\n",
            "animation block 'Dances' needs a name of [a-z0-9_-]",
        ),
        (
            "long",
            "[animations.a_block_name_of_twenty_seven]\nfile = \"dances.ifp\"\n",
            "within 31 bytes",
        ),
        (
            "broken",
            "[animations.b]\nfile = \"broken.ifp\"\n",
            "bone 0 has two sequences",
        ),
        (
            "missing",
            "[animations.m]\nfile = \"none.ifp\"\n",
            "animation block 'm': 'none.ifp'",
        ),
        (
            "outside",
            "[animations.o]\nfile = \"../dances.ifp\"\n",
            "must be a plain relative path inside the resource",
        ),
        (
            "unknown",
            "[animations.u]\nfile = \"dances.ifp\"\nloop = true\n",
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
