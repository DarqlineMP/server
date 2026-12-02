use super::*;

#[test]
fn weapon_shot_hit_round_trips_and_a_bad_kind_is_malformed() {
    let shot = |hit| Inbound::WeaponShot {
        order: 2,
        weapon: 24,
        start: [0.0; 3],
        end: [1.0; 3],
        props_rev: 0,
        hit,
    };
    for hit in [
        ShotHit::None,
        ShotHit::Player { id: 7, token: 8 },
        ShotHit::Vehicle { id: 9, epoch: 2 },
        ShotHit::Object { id: 11 },
    ] {
        assert_eq!(Inbound::decode(&shot(hit).encode()), Some(shot(hit)));
    }
    let mut bad_kind = shot(ShotHit::Player { id: 7, token: 8 }).encode();
    bad_kind[35] = 4;
    assert_eq!(Inbound::decode(&bad_kind), None);
    let mut none_with_id = shot(ShotHit::None).encode();
    none_with_id[36] = 1;
    assert_eq!(Inbound::decode(&none_with_id), None);
    let mut none_with_generation = shot(ShotHit::None).encode();
    none_with_generation[40] = 1;
    assert_eq!(Inbound::decode(&none_with_generation), None);
    let mut epoch_past_u8 = shot(ShotHit::Vehicle { id: 9, epoch: 2 }).encode();
    epoch_past_u8[41] = 1;
    assert_eq!(Inbound::decode(&epoch_past_u8), None);
    let mut object_with_generation = shot(ShotHit::Object { id: 11 }).encode();
    object_with_generation[40] = 1;
    assert_eq!(Inbound::decode(&object_with_generation), None);
}

#[test]
fn connect_reject_carries_no_signature_and_its_reason_is_checked() {
    let mut reject = Outbound::ConnectReject {
        reason: ConnectRefusal::Banned,
        text: padded(b"Cheating"),
        ban_seconds: u32::MAX,
    }
    .encode();
    assert_eq!(reject.len(), 26);
    for bad in [0, 11, 255] {
        reject[1] = bad;
        assert_eq!(Outbound::decode(&reject), None, "reason {bad}");
    }
}

#[test]
fn decode_hello_carries_version_and_name() {
    let pkt = Inbound::ClientHello {
        version: PROTOCOL_VERSION,
        name: name("darkstussy"),
        password_proof: [0; 32],
        credential: crate::protocol::HelloCredential::NONE,
    };
    assert_eq!(Inbound::decode(&pkt.encode()), Some(pkt));
}

#[test]
fn hello_version_is_a_little_endian_u16() {
    let pkt = Inbound::ClientHello {
        version: 0x0302,
        name: name("neo"),
        password_proof: [0; 32],
        credential: crate::protocol::HelloCredential::NONE,
    };
    let bytes = pkt.encode();
    assert_eq!(bytes.len(), 195);
    assert_eq!(bytes[1..3], [0x02, 0x03]);
    assert_eq!(Inbound::decode(&bytes), Some(pkt));
    let hello = Outbound::ServerHello {
        version: 0x0302,
        id: 1,
        token: 2,
        player_token: 3,
        time_hours: 12,
        time_minutes: 0,
        weather: 1,
        driveby_intervals: [0; DRIVEBY_WEAPON_COUNT],
        garage_doors: 0,
        client_files_port: 23278,
        control_port: 23279,
        auth_pending: true,
        voice: true,
    };
    let mut bytes = hello.encode();
    assert_eq!(bytes.len(), 60);
    assert_eq!(bytes[1..3], [0x02, 0x03]);
    assert_eq!(Outbound::decode(&bytes), Some(hello));
    // The PreAuth flag follows the two ports: 0 or 1 only.
    let port_at = 1 + 2 + 4 + 8 + 4 + 3 + DRIVEBY_WEAPON_COUNT * 2 + 8;
    assert_eq!(bytes[port_at + 4], 1);
    bytes[port_at + 4] = 2;
    assert_eq!(Outbound::decode(&bytes), None);
    bytes[port_at + 4] = 1;
    // The voice flag closes the packet, under the same rule.
    assert_eq!(bytes[port_at + 5], 1);
    bytes[port_at + 5] = 2;
    assert_eq!(Outbound::decode(&bytes), None);
    bytes[port_at + 5] = 0;
    assert!(matches!(
        Outbound::decode(&bytes),
        Some(Outbound::ServerHello { voice: false, .. })
    ));
    bytes[port_at + 5] = 1;
    // The client-files port sits after the garage doors; no server announces port 0.
    assert_eq!(bytes[port_at..port_at + 2], 23278u16.to_le_bytes());
    bytes[port_at..port_at + 2].fill(0);
    assert_eq!(Outbound::decode(&bytes), None);
    bytes[port_at..port_at + 2].copy_from_slice(&23278u16.to_le_bytes());
    // The control channel's port follows it, under the same rule.
    assert_eq!(bytes[port_at + 2..port_at + 4], 23279u16.to_le_bytes());
    bytes[port_at + 2..port_at + 4].fill(0);
    assert_eq!(Outbound::decode(&bytes), None);
}

#[test]
fn hellos_of_earlier_revisions_are_rejected() {
    // 138: a one-byte version, 30 bytes; 139: no nonce, 31 bytes; a 20-byte name, 63 bytes. No compatibility path decodes
    // any of them.
    let short_name: [u8; 20] = padded(b"neo");
    let mut legacy = vec![0x01, 138];
    legacy.extend_from_slice(&short_name);
    legacy.extend_from_slice(&0u64.to_le_bytes());
    assert_eq!(legacy.len(), 30);
    assert_eq!(Inbound::decode(&legacy), None);
    let mut no_nonce = vec![0x01, 139, 0];
    no_nonce.extend_from_slice(&short_name);
    no_nonce.extend_from_slice(&0u64.to_le_bytes());
    assert_eq!(no_nonce.len(), 31);
    assert_eq!(Inbound::decode(&no_nonce), None);
    let mut narrow = vec![0x01, 140, 0];
    narrow.extend_from_slice(&short_name);
    narrow.extend_from_slice(&0u64.to_le_bytes());
    narrow.extend_from_slice(&[0; NONCE_LEN]);
    assert_eq!(narrow.len(), 63);
    assert_eq!(Inbound::decode(&narrow), None);
    // A 64-byte name without the password proof: 107 bytes.
    let mut no_proof = vec![0x01, 140, 0];
    no_proof.extend_from_slice(&name("neo"));
    no_proof.extend_from_slice(&0u64.to_le_bytes());
    no_proof.extend_from_slice(&[0; NONCE_LEN]);
    assert_eq!(no_proof.len(), 107);
    assert_eq!(Inbound::decode(&no_proof), None);
    // Without the credential: 139 bytes.
    let mut no_credential = no_proof;
    no_credential.extend_from_slice(&[0; 32]);
    assert_eq!(no_credential.len(), 139);
    assert_eq!(Inbound::decode(&no_credential), None);
    // With the cookie and the nonce of the plain UDP handshake: 235 bytes.
    let mut with_cookie = vec![0x01, 162, 0];
    with_cookie.extend_from_slice(&name("neo"));
    with_cookie.extend_from_slice(&0u64.to_le_bytes());
    with_cookie.extend_from_slice(&[0; NONCE_LEN + 32 + 32 + 64]);
    assert_eq!(with_cookie.len(), 235);
    assert_eq!(Inbound::decode(&with_cookie), None);
}

#[test]
fn the_credential_proof_binds_the_server_and_the_connection() {
    use ed25519_dalek::{Signer, SigningKey};
    let signer = SigningKey::from_bytes(&[0x33; 32]);
    let server = [0x42; 32];
    let binding = [0x5A; BINDING_LEN];
    let credential = crate::protocol::HelloCredential {
        key: signer.verifying_key().to_bytes(),
        proof: signer
            .sign(&crate::protocol::credential_message(&server, &binding))
            .to_bytes(),
    };
    assert!(credential.present());
    assert!(credential.verify(&server, &binding));
    assert!(!credential.verify(&[0x43; 32], &binding), "another server");
    assert!(!credential.verify(&server, &[0; BINDING_LEN]), "another connection");
    let other = SigningKey::from_bytes(&[0x34; 32]).verifying_key().to_bytes();
    assert!(
        !crate::protocol::HelloCredential {
            key: other,
            ..credential
        }
        .verify(&server, &binding)
    );
    // The identity point signs for nothing.
    let mut weak = [0u8; 32];
    weak[0] = 1;
    assert!(
        !crate::protocol::HelloCredential {
            key: weak,
            ..credential
        }
        .verify(&server, &binding)
    );
    assert!(!crate::protocol::HelloCredential::NONE.present());
}

#[test]
fn the_password_key_is_pbkdf2_salted_by_the_server() {
    // Python: hashlib.pbkdf2_hmac("sha256", "\u043f\u0430\u0440\u043e\u043b\u044c".encode(),
    //     b"DarqlineMP password\0" + bytes([0x42] * 32), 600000, 32)
    let expected = [
        0xab, 0x8e, 0x21, 0x6b, 0x3f, 0x9b, 0x9d, 0x68, 0x0d, 0xe5, 0xff, 0x17, 0x42, 0x06, 0xf2, 0x5f, 0xe6, 0x1b,
        0xe6, 0xcc, 0x5c, 0x0b, 0x8d, 0x3e, 0x93, 0x49, 0x77, 0x8f, 0x72, 0x1a, 0x8d, 0xe9,
    ];
    assert_eq!(password_key("пароль".as_bytes(), &[0x42; 32]), expected);
}

#[test]
fn the_password_proof_binds_the_key_server_and_connection() {
    let server = [0x42; 32];
    let (key, other) = ([1; 32], [2; 32]);
    let binding = [0x5A; BINDING_LEN];
    let proof = password_proof(&key, &server, &binding);
    assert!(password_proof_ok(&key, &server, &binding, &proof));
    assert!(!password_proof_ok(&other, &server, &binding, &proof));
    assert!(!password_proof_ok(&key, &[0x43; 32], &binding, &proof));
    assert!(!password_proof_ok(&key, &server, &[0x5B; BINDING_LEN], &proof));
}

#[test]
fn frame_roundtrips_and_rejects_short() {
    let f = frame();
    let mut w = Writer::default();
    f.encode_into(&mut w);
    let b = w.finish();
    assert_eq!(b.len(), Frame::SIZE);
    assert_eq!(Frame::decode(&b), Some(f));
    assert_eq!(Frame::decode(&b[..Frame::SIZE - 1]), None); // too short
}

#[test]
fn frame_decode_rejects_non_finite() {
    let mut f = frame();
    f.pos[1] = f32::NAN;
    let mut w = Writer::default();
    f.encode_into(&mut w);
    assert_eq!(Frame::decode(&w.finish()), None); // NaN rejected
    f.pos[1] = f32::INFINITY;
    let mut w = Writer::default();
    f.encode_into(&mut w);
    assert_eq!(Frame::decode(&w.finish()), None); // Inf rejected
    let mut f = frame();
    f.jet_angle = f32::NAN;
    let mut w = Writer::default();
    f.encode_into(&mut w);
    assert_eq!(Frame::decode(&w.finish()), None, "the jetpack controls are guarded too");
}

#[test]
fn frame_decode_rejects_angles_out_of_bounds() {
    let encoded = |f: Frame| {
        let mut w = Writer::default();
        f.encode_into(&mut w);
        w.finish()
    };
    for yaw in [-180.0, 180.0] {
        let f = Frame {
            yaw,
            cam_yaw: std::f32::consts::PI,
            ..frame()
        };
        assert_eq!(Frame::decode(&encoded(f)), Some(f), "the bounds themselves are valid");
    }
    for yaw in [180.01, -180.01, 1e10, -1e30, f32::MAX] {
        assert_eq!(Frame::decode(&encoded(Frame { yaw, ..frame() })), None, "yaw {yaw}");
    }
    for cam_yaw in [3.15, -3.15, 1e30] {
        assert_eq!(
            Frame::decode(&encoded(Frame { cam_yaw, ..frame() })),
            None,
            "cam_yaw {cam_yaw}"
        );
    }
}

#[test]
fn spawn_and_teleport_decode_reject_an_area_out_of_range() {
    for area in [-1, MAX_AREA + 1] {
        for p in [
            Outbound::SpawnPlayer {
                spawn: [1.0, 2.0, 3.0],
                heading: 0.0,
                area,
                skin: 9,
                variant: 1,
            },
            Outbound::RespawnPlayer {
                spawn: [1.0, 2.0, 3.0],
                heading: 0.0,
                area,
            },
            Outbound::TeleportPlayer {
                event_id: 1,
                pos: [1.0, 2.0, 3.0],
                heading: 0.0,
                area,
                ground: false,
            },
        ] {
            assert_eq!(Outbound::decode(&p.encode()), None, "{p:?}");
        }
    }
}

#[test]
fn blip_decode_rejects_a_size_or_flags_out_of_range() {
    let blip = |size: f32, flags: u8| Outbound::Blip {
        event_id: 1,
        blip_id: 2,
        active: true,
        sprite: 0,
        color: 0x112233,
        pos: [1.0, 2.0, 3.0],
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        size,
        flags,
    };
    for ok in [
        blip(MIN_BLIP_SIZE, 0),
        blip(MAX_BLIP_SIZE, BLIP_PULSE | BLIP_SHORT_RANGE),
    ] {
        assert_eq!(Outbound::decode(&ok.encode()), Some(ok.clone()));
    }
    for bad in [
        blip(MIN_BLIP_SIZE - 0.01, 0),
        blip(MAX_BLIP_SIZE + 0.01, 0),
        blip(f32::NAN, 0),
        blip(f32::INFINITY, 0),
        blip(1.0, 4),
        blip(1.0, 0x80),
    ] {
        assert_eq!(Outbound::decode(&bad.encode()), None, "{bad:?}");
    }
}

#[test]
fn player_sync_roundtrips_with_token_and_seq() {
    let pkt = Inbound::PlayerSync {
        seq: 42,
        frame: frame(),
    };
    assert_eq!(Inbound::decode(&pkt.encode()), Some(pkt));
}

#[test]
fn decode_rejects_empty_wrong_length_unknown() {
    assert_eq!(Inbound::decode(&[]), None); // empty
    assert_eq!(Inbound::decode(&[0x03, 0x00, 0x00]), None); // PlayerSync wrong length
    assert_eq!(Inbound::decode(&[0x01]), None); // ClientHello missing payload (exact-length)
    assert_eq!(Inbound::decode(&[0xFF]), None); // unknown id
    // PlayerSync one byte too long is also rejected (strict exact-length).
    let mut too_long = Inbound::PlayerSync { seq: 1, frame: frame() }.encode();
    too_long.push(0);
    assert_eq!(Inbound::decode(&too_long), None);
}

#[test]
fn hitscan_weapon_set() {
    // Instant-hit guns accepted; melee/throwable/projectile and garbage rejected.
    for w in [22, 24, 30, 34, 38] {
        assert!(is_hitscan_weapon(w), "weapon {w} should be hitscan");
    }
    for w in [0, 4, 16, 35, 37, 39, 999] {
        assert!(!is_hitscan_weapon(w), "weapon {w} should not be hitscan");
    }
}

#[test]
fn vehicle_ordnance_set() {
    // The Hunter fires rockets; the Hydra rockets, heat-seeking rockets and flares; nothing else launches any.
    assert!(is_vehicle_ordnance(MODEL_HUNTER, WEAPON_ROCKET));
    assert!(!is_vehicle_ordnance(MODEL_HUNTER, WEAPON_ROCKET_HS));
    assert!(!is_vehicle_ordnance(MODEL_HUNTER, WEAPON_FLARE));
    for w in [WEAPON_ROCKET, WEAPON_ROCKET_HS, WEAPON_FLARE] {
        assert!(is_vehicle_ordnance(MODEL_HYDRA, w));
        assert!(!is_vehicle_ordnance(411, w));
    }
    assert!(!is_vehicle_ordnance(MODEL_HYDRA, 16));
}

#[test]
fn melee_weapon_set() {
    // Contact weapons accepted; everything else rejected. Disjoint from the hitscan set.
    for w in [0, 1, 4, 9, 10, 15, 46] {
        assert!(is_melee_weapon(w), "weapon {w} should be close-range");
        assert!(!is_hitscan_weapon(w), "close-range weapon {w} must not also be hitscan");
    }
    for w in [16, 18, 19, 20, 22, 34, 37, 38, 39, 40, 41, 42, 43, 44, 45, 999] {
        assert!(!is_melee_weapon(w), "weapon {w} should not be close-range");
    }
}

#[test]
fn projectile_weapon_set() {
    // Grenade (16), teargas (17), molotov (18), the rockets (19, 20) and the satchel charge (39) are relayed;
    // hitscan, the flare (an aircraft's only) and other weapons are not.
    assert!(is_projectile_weapon(16), "grenade should be a projectile");
    assert!(is_projectile_weapon(17), "teargas should be a projectile");
    assert!(is_projectile_weapon(18), "molotov should be a projectile");
    assert!(is_projectile_weapon(19), "rocket should be a projectile");
    assert!(is_projectile_weapon(20), "heat-seeking rocket should be a projectile");
    assert!(is_projectile_weapon(39), "satchel should be a projectile");
    for w in [0, 15, 21, 24, 35, 38, 40, 58, 999] {
        assert!(
            !is_projectile_weapon(w),
            "weapon {w} should not be a projectile this slice"
        );
    }
}

#[test]
fn projectile_create_roundtrips() {
    let pkt = Inbound::ProjectileCreate {
        event_id: 7,
        seen_event: 41,
        weapon: 19,
        origin: [12.5, -34.0, 7.25],
        velocity: [0.87, -0.12, 0.34],
        forward: [0.6, -0.8, 0.0],
        from_vehicle: true,
        target: Some((7, 1)),
    };
    assert_eq!(Inbound::decode(&pkt.encode()), Some(pkt));
    // Non-finite origin/velocity/forward rejected.
    let mut bad = pkt.encode();
    bad[9..13].copy_from_slice(&f32::NAN.to_le_bytes()); // origin.x at offset 1 + 8
    assert_eq!(Inbound::decode(&bad), None);
    let mut bad_vel = pkt.encode();
    bad_vel[21..25].copy_from_slice(&f32::INFINITY.to_le_bytes()); // velocity.x at offset 1 + 20
    assert_eq!(Inbound::decode(&bad_vel), None);
    let mut bad_fwd = pkt.encode();
    bad_fwd[33..37].copy_from_slice(&f32::NAN.to_le_bytes()); // forward.x at offset 1 + 32
    assert_eq!(Inbound::decode(&bad_fwd), None);
    // The vehicle flag is 0 / 1; the target's "none" value decodes to None.
    let mut bad_flag = pkt.encode();
    bad_flag[45] = 2; // from_vehicle at offset 1 + 44
    assert_eq!(Inbound::decode(&bad_flag), None);
    let untargeted = Inbound::ProjectileCreate {
        event_id: 2,
        seen_event: 0,
        weapon: 19,
        origin: [0.0; 3],
        velocity: [0.0; 3],
        forward: [0.0; 3],
        from_vehicle: false,
        target: None,
    };
    let bytes = untargeted.encode();
    assert_eq!(bytes[46..50], NO_VEHICLE.to_le_bytes());
    assert_eq!(bytes[50], 0, "an absent target's epoch");
    assert_eq!(Inbound::decode(&bytes), Some(untargeted));
}

#[test]
fn remote_projectile_create_roundtrips() {
    let pkt = Outbound::RemoteProjectileCreate {
        id: 3,
        player_token: 0x11223344,
        event_id: 9,
        weapon: 19,
        origin: [100.0, 200.0, 15.0],
        velocity: [1.2, -0.5, 0.9],
        forward: [0.0, 1.0, 0.0],
        launcher: Some((4, 2)),
        target: None,
        relation: Relation::default(),
    };
    assert_eq!(Outbound::decode(&pkt.encode()), Some(pkt.clone()));
    // An absent target carries epoch 0; any other epoch is malformed.
    let mut bad = pkt.encode();
    // A vehicle reference is a u32 id and a u8 epoch.
    let target_epoch = 1 + 52 + 5 + 4;
    assert_eq!(bad[target_epoch], 0);
    bad[target_epoch] = 1;
    assert_eq!(Outbound::decode(&bad), None);
}

#[test]
fn satchel_detonate_roundtrips() {
    let pkt = Inbound::SatchelDetonate { event_id: 42 };
    assert_eq!(Inbound::decode(&pkt.encode()), Some(pkt));
    // Wrong length rejected.
    let mut short = pkt.encode();
    short.pop();
    assert_eq!(Inbound::decode(&short), None);
}

#[test]
fn remote_satchel_detonate_roundtrips() {
    let pkt = Outbound::RemoteSatchelDetonate {
        id: 5,
        player_token: 0x0BADF00D,
        event_id: 11,
        relation: Relation::default(),
    };
    assert_eq!(Outbound::decode(&pkt.encode()), Some(pkt.clone()));
}

#[test]
fn create_explosion_rejects_an_unknown_type_a_non_finite_point_and_a_bad_creator() {
    let pkt = |pos: [f32; 3], kind: u8| Outbound::CreateExplosion {
        event_id: 1,
        pos,
        kind,
        creator: None,
        relation: Relation::default(),
    };
    let ok = pkt([1.0, 2.0, 3.0], MAX_EXPLOSION_TYPE);
    assert_eq!(Outbound::decode(&ok.encode()), Some(ok.clone()));
    assert_eq!(
        Outbound::decode(&pkt([1.0, 2.0, 3.0], MAX_EXPLOSION_TYPE + 1).encode()),
        None
    );
    assert_eq!(Outbound::decode(&pkt([f32::NAN, 2.0, 3.0], 0).encode()), None);
    assert_eq!(Outbound::decode(&pkt([1.0, f32::INFINITY, 3.0], 0).encode()), None);
    assert_eq!(Outbound::decode(&pkt([1.0e9, 2.0, 3.0], 0).encode()), None);
    let mut bad_ref = ok.encode();
    bad_ref[18] = 2; // creator presence byte
    assert_eq!(Outbound::decode(&bad_ref), None);
}

#[test]
fn create_fire_rejects_a_size_out_of_range_a_point_outside_the_world_and_a_bad_creator() {
    let pkt = |pos: [f32; 3], size: f32| Outbound::CreateFire {
        event_id: 1,
        pos,
        size,
        creator: None,
        relation: Relation::default(),
    };
    for size in [MIN_FIRE_SIZE, MAX_FIRE_SIZE] {
        let ok = pkt([1.0, 2.0, 3.0], size);
        assert_eq!(Outbound::decode(&ok.encode()), Some(ok.clone()));
    }
    for size in [0.99, 3.01, f32::NAN, f32::INFINITY] {
        assert_eq!(
            Outbound::decode(&pkt([1.0, 2.0, 3.0], size).encode()),
            None,
            "size {size}"
        );
    }
    assert_eq!(Outbound::decode(&pkt([f32::NAN, 2.0, 3.0], 1.0).encode()), None);
    assert_eq!(Outbound::decode(&pkt([1.0e9, 2.0, 3.0], 1.0).encode()), None);
    let mut bad_ref = pkt([1.0, 2.0, 3.0], 1.0).encode();
    bad_ref[21] = 2; // creator presence byte
    assert_eq!(Outbound::decode(&bad_ref), None);
}

#[test]
fn extinguish_fire_rejects_a_radius_out_of_range_and_a_point_outside_the_world() {
    let pkt = |pos: [f32; 3], radius: f32| Outbound::ExtinguishFire {
        event_id: 1,
        pos,
        radius,
    };
    let ok = pkt([1.0, 2.0, 3.0], MAX_EXTINGUISH_RADIUS);
    assert_eq!(Outbound::decode(&ok.encode()), Some(ok.clone()));
    for radius in [0.0, -1.0, MAX_EXTINGUISH_RADIUS + 0.01, f32::NAN] {
        assert_eq!(
            Outbound::decode(&pkt([1.0, 2.0, 3.0], radius).encode()),
            None,
            "radius {radius}"
        );
    }
    assert_eq!(Outbound::decode(&pkt([1.0, f32::INFINITY, 3.0], 1.0).encode()), None);
    assert_eq!(Outbound::decode(&pkt([1.0, 2.0, -500.0], 1.0).encode()), None);
}

#[test]
fn stealth_kill_request_roundtrips() {
    let pkt = Inbound::StealthKillRequest {
        event_id: 7,
        target_id: 3,
        target_token: 0xDEADBEEF,
    };
    assert_eq!(Inbound::decode(&pkt.encode()), Some(pkt));
}

#[test]
fn remote_stealth_kill_roundtrips() {
    let pkt = Outbound::RemoteStealthKill {
        attacker_id: 2,
        attacker_token: 0x0BADF00D,
        victim_id: 5,
        victim_token: 0xDEADBEEF,
        event_id: 9,
    };
    assert_eq!(Outbound::decode(&pkt.encode()), Some(pkt.clone()));
}

#[test]
fn stealth_kill_packets_reject_wrong_payload_length() {
    // Strict length decode: a truncated or padded payload is refused, never partially parsed.
    let mut short = Inbound::StealthKillRequest {
        event_id: 2,
        target_id: 3,
        target_token: 4,
    }
    .encode();
    short.pop();
    assert_eq!(Inbound::decode(&short), None);
    let mut long = Outbound::RemoteStealthKill {
        attacker_id: 1,
        attacker_token: 2,
        victim_id: 3,
        victim_token: 4,
        event_id: 5,
    }
    .encode();
    long.push(0);
    assert_eq!(Outbound::decode(&long), None);
}

#[test]
fn grantable_weapon_set() {
    // Holdable ped weapons across the range are grantable; unarmed, the 19..=21 vehicle-weapon gap and
    // out-of-range ids are not.
    for w in [1, 9, 16, 18, 22, 34, 38, MAX_WEAPON_TYPE] {
        assert!(is_valid_weapon_type(w), "weapon {w} should be grantable");
    }
    for w in [0, 19, 20, 21, MAX_WEAPON_TYPE + 1, 999] {
        assert!(!is_valid_weapon_type(w), "weapon {w} should not be grantable");
    }
}

#[test]
fn inbound_roundtrips() {
    for p in [
        Inbound::ClientHello {
            version: PROTOCOL_VERSION,
            name: name("neo"),
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        Inbound::PlayerSync { seq: 5, frame: frame() },
        Inbound::ClientChat {
            event_id: 8,
            text: chat("hello world"),
        },
        Inbound::ClientAck { ack: 12 },
        Inbound::WeaponShot {
            order: 11,
            weapon: 30,
            start: [1.0, 2.0, 3.0],
            end: [4.0, 5.0, 6.0],
            props_rev: 0,
            hit: ShotHit::None,
        },
        Inbound::DamageReport(DamageReportBody {
            damage_seq: 2,
            attacker_id: 1,
            attacker_token: 0x99,
            shot_order: 11,
            weapon: 24,
            body_part: 3,
            requested_damage: 23.1,
            applied_hp_delta: -23.1,
            applied_armor_delta: 0.0,
            hp_after: 76.9,
            armor_after: 50.0,
            vital_rev: 0,
        }),
        Inbound::RespawnRequest,
        Inbound::RequestSpawn,
        Inbound::PickupTouch {
            event_id: 8,
            pickup_id: 7,
        },
        Inbound::DeathReport {
            event_id: 9,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        Inbound::ClientPong { nonce: 0xA1B2_C3D4 },
    ] {
        assert_eq!(Inbound::decode(&p.encode()), Some(p));
    }
}

#[test]
fn keepalive_and_pong_decode_only_at_their_length() {
    let pong = Inbound::ClientPong { nonce: 2 }.encode();
    assert_eq!(pong.len(), 5);
    assert_eq!(Inbound::decode(&pong[..4]), None);
    let mut long = pong.clone();
    long.push(0);
    assert_eq!(Inbound::decode(&long), None);

    let keepalive = Outbound::ServerKeepalive { nonce: 1, rtt_ms: 2 }.encode();
    assert_eq!(keepalive.len(), 7);
    assert_eq!(
        Outbound::decode(&keepalive[..1]),
        None,
        "the empty keepalive of the previous revision"
    );
    let mut long = keepalive.clone();
    long.push(0);
    assert_eq!(Outbound::decode(&long), None);
}

#[test]
fn outbound_roundtrips() {
    for p in [
        Outbound::ServerKeepalive {
            nonce: 0xA1B2_C3D4,
            rtt_ms: KEEPALIVE_NO_RTT,
        },
        Outbound::ServerHello {
            version: PROTOCOL_VERSION,
            id: 5,
            token: 0xABCD_EF01_2345_6789,
            player_token: 0xABCDEF,
            time_hours: 12,
            time_minutes: 0,
            weather: 1,
            driveby_intervals: [0, 0, 300, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            garage_doors: 1 << 49,
            client_files_port: 65535,
            control_port: 1,
            auth_pending: false,
            voice: false,
        },
        Outbound::VoicePolicy {
            event_id: 3,
            may_transmit: false,
        },
        Outbound::VoiceChannels {
            event_id: 4,
            channels: Vec::new(),
        },
        Outbound::AuthAccepted { event_id: 1 },
        Outbound::SpawnPlayer {
            spawn: [10.0, 20.0, 30.0],
            heading: 0.5,
            area: 4,
            skin: 9,
            variant: 1234,
        },
        Outbound::PlayerLeave {
            id: 7,
            player_token: 0x1234,
        },
        Outbound::PlayerStreamOut {
            id: 7,
            player_token: 0x1234,
            event_id: 3,
            last_seq: 0xFFFF_FFFE,
            last_shot_order: 0xFFFF_FFFD,
        },
        Outbound::RemotePlayerSync {
            id: 1,
            player_token: 0x99,
            seq: 12,
            frame: frame(),
            skin: 9,
            variant: 4321,
            walk_style: 127,
            fight_style: 6,
            headless: true,
            damage_group: 7,
            relation: Relation { rev: 9, teammate: true },
            gravity: 0.004,
        },
        Outbound::ChatMessage {
            id: 3,
            event_id: 8,
            name: name("morpheus"),
            color: 0xFF8000,
            text: Box::new(chat("the matrix has you")),
        },
        Outbound::ServerAck { ack: 12 },
        Outbound::RemoteWeaponShot {
            id: 2,
            player_token: 0x99,
            order: 7,
            weapon: 30,
            start: [1.0, 2.0, 3.0],
            end: [4.0, 5.0, 6.0],
            props_rev: 0xFFFE,
            relation: Relation::default(),
            rewind: Some(ShotRewind::Body([7.0, 8.0, 9.0])),
        },
        Outbound::RespawnPlayer {
            spawn: [1.5, -2.5, 3.5],
            heading: 1.25,
            area: 18,
        },
        Outbound::PlayerSkills {
            id: 2,
            player_token: 0x99,
            event_id: 5,
            skills: [200, 210, 220, 230, 240, 250, 260, 270, 280, 290, 999],
        },
        Outbound::KickNotify {
            reason: reason("kicked by operator"),
        },
        Outbound::ConnectReject {
            reason: ConnectRefusal::Gamemode,
            text: padded(b"Members only"),
            ban_seconds: 0,
        },
        Outbound::ConnectReject {
            reason: ConnectRefusal::Banned,
            text: padded(b"Cheating"),
            ban_seconds: 3600,
        },
        Outbound::PlayerWasted {
            id: 2,
            player_token: 0x99,
            event_id: 5,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        Outbound::PlayerSpawned {
            id: 2,
            player_token: 0x99,
            event_id: 6,
            spawn: [1.5, -2.5, 3.5],
            heading: 1.25,
            sync_seq: 77,
        },
        Outbound::SetHealth {
            event_id: 5,
            value: 50.0,
            rev: 1,
        },
        Outbound::SetArmor {
            event_id: 6,
            value: 0.0,
            rev: 2,
        },
        Outbound::SetSkin {
            event_id: 7,
            model: 9,
            variant: 12345,
        },
        Outbound::SetTime {
            event_id: 8,
            hours: 23,
            minutes: 59,
        },
        Outbound::SetWeather {
            event_id: 9,
            weather: 22,
        },
        Outbound::RunClock {
            event_id: 10,
            hours: 6,
            minutes: 30,
            minute_ms: 1000,
        },
        Outbound::DriveByIntervals {
            event_id: 11,
            intervals: [294, 394, 794, 1054, 294, 314, 114, 94, 114, 114, 114, 354],
        },
        Outbound::GarageDoors {
            event_id: 12,
            open: (1 << 0) | (1 << 24),
        },
        Outbound::VehicleTuning {
            event_id: 13,
            vehicle_id: 4,
            components: tuned_components(),
            paintjob: 2,
            plate: *b"DLMP 133",
            dirt: 7,
            flags: VEHICLE_TUNING_TAXI_LIGHT,
            nitro: 9,
        },
        Outbound::VehicleTuning {
            event_id: 14,
            vehicle_id: 4,
            components: [0; VEHICLE_COMPONENT_SLOTS],
            paintjob: TUNING_UNSET,
            plate: [0; VEHICLE_PLATE_LEN],
            dirt: TUNING_UNSET,
            flags: 0,
            nitro: 0,
        },
        Outbound::VehicleHandling {
            event_id: 15,
            vehicle_id: 4,
            mask: tuned_handling().0,
            values: tuned_handling().1,
        },
        Outbound::SetWalkingStyle {
            event_id: 11,
            style: 127,
        },
        Outbound::SetFightingStyle { event_id: 12, style: 5 },
        Outbound::SetHeadless {
            event_id: 13,
            headless: true,
        },
        Outbound::SetFrozen {
            event_id: 13,
            frozen: true,
        },
        Outbound::PlayerNametag {
            id: 7,
            player_token: 0x1234,
            event_id: 14,
            shown: false,
            distance: 45.0,
            text: [b'x'; NAMETAG_TEXT_LEN],
            color: PLAYER_COLOR_DEFAULT,
            name: name("Александр_Константинович_Смирнов"),
        },
        Outbound::PlayerChatBubble {
            id: 7,
            player_token: 0x1234,
            event_id: 14,
            time_ms: 5000,
            distance: 45.0,
            color: PLAYER_COLOR_DEFAULT,
            text: Box::new([b'x'; CHAT_BUBBLE_TEXT_LEN]),
        },
        Outbound::PlayerListEntry {
            id: 7,
            event_id: 14,
            listed: true,
            name: [b'x'; NAME_LEN],
            color: 0x40FF80,
        },
        Outbound::SetCamera {
            event_id: 14,
            mode: 2,
            pos: [0.0; 3],
            look_at: [0.0; 3],
            transition_ms: 0,
            target: Some((3, 77)),
            prev_action: 1,
            next_action: 2,
        },
        Outbound::SetOnFire {
            event_id: 14,
            on_fire: false,
        },
        Outbound::SetSpecialAction {
            event_id: 15,
            action: SPECIAL_ACTION_JETPACK,
            rev: 0x0102,
        },
    ] {
        assert_eq!(Outbound::decode(&p.encode()), Some(p));
    }
    let mut past_max = Outbound::SetSpecialAction {
        event_id: 16,
        action: MAX_SPECIAL_ACTION,
        rev: 1,
    }
    .encode();
    assert!(Outbound::decode(&past_max).is_some(), "the top action decodes");
    past_max[5] = MAX_SPECIAL_ACTION + 1; // id + event_id, then the action
    assert_eq!(
        Outbound::decode(&past_max),
        None,
        "an action past the top is a strict drop"
    );
}

#[test]
fn body_physics_packets_decode_only_what_the_client_may_apply() {
    let bad_velocity = Outbound::SetVelocity {
        event_id: 1,
        vel: [MAX_SET_VELOCITY, 0.1, 0.0],
        life: 0,
        rev: 0,
    };
    assert_eq!(Outbound::decode(&bad_velocity.encode()), None, "past the limit");
    let mut nan = Outbound::SetVelocity {
        event_id: 1,
        vel: [0.0; 3],
        life: 0,
        rev: 0,
    }
    .encode();
    nan[5..9].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(Outbound::decode(&nan), None);
    for gravity in [f32::NAN, MAX_GRAVITY + 0.01, -MAX_GRAVITY - 0.01] {
        let mut b = Outbound::SetGravity {
            event_id: 1,
            gravity: 0.0,
            rev: 0,
        }
        .encode();
        b[5..9].copy_from_slice(&gravity.to_le_bytes());
        assert_eq!(Outbound::decode(&b), None, "{gravity}");
    }
    let mut stats = Outbound::SetPlayerStats {
        event_id: 1,
        stamina: MAX_PLAYER_STAT,
        lung_capacity: 0,
    }
    .encode();
    assert!(Outbound::decode(&stats).is_some());
    stats[5..7].copy_from_slice(&(MAX_PLAYER_STAT + 1).to_le_bytes());
    assert_eq!(Outbound::decode(&stats), None);
    let mut bounds = Outbound::SetWorldBounds {
        event_id: 1,
        bounds: Some(([0.0, 0.0], [10.0, 10.0])),
    }
    .encode();
    assert!(Outbound::decode(&bounds).is_some());
    let mut flag = bounds.clone();
    flag[5] = 2;
    assert_eq!(Outbound::decode(&flag), None, "a flag is 0 or 1");
    let mut off = bounds.clone();
    off[5] = 0;
    assert_eq!(Outbound::decode(&off), None, "no corners without bounds");
    bounds[14..18].copy_from_slice(&(-1.0f32).to_le_bytes()); // max x below min x
    assert_eq!(Outbound::decode(&bounds), None);
}

#[test]
fn remote_sync_layout() {
    let bytes = Outbound::RemotePlayerSync {
        id: 2,
        player_token: 0x77,
        seq: 8,
        frame: frame(),
        skin: 7,
        variant: 555,
        walk_style: 127,
        fight_style: 16,
        headless: true,
        damage_group: 0x0102_0304,
        relation: Relation { rev: 9, teammate: true },
        gravity: 0.004,
    }
    .encode();
    assert_eq!(bytes[0], PKT_REMOTE_PLAYER_SYNC);
    assert_eq!(u32::from_le_bytes(bytes[1..5].try_into().unwrap()), 2); // id
    assert_eq!(u32::from_le_bytes(bytes[5..9].try_into().unwrap()), 0x77); // player_token
    assert_eq!(u32::from_le_bytes(bytes[9..13].try_into().unwrap()), 8); // seq
    let tail = 13 + Frame::SIZE;
    assert_eq!(u32::from_le_bytes(bytes[tail..tail + 4].try_into().unwrap()), 7); // skin
    // variant (u16) after the skin: the name rides in PlayerNametag
    assert_eq!(u16::from_le_bytes(bytes[tail + 4..tail + 6].try_into().unwrap()), 555);
    // walk_style (u8) appended after variant
    assert_eq!(bytes[tail + 6], 127);
    // fight_style (u8) appended after walk_style
    assert_eq!(bytes[tail + 7], 16);
    // headless (u8) appended after fight_style
    assert_eq!(bytes[tail + 8], 1);
    // damage_group (u32) appended after headless
    assert_eq!(
        u32::from_le_bytes(bytes[tail + 9..tail + 13].try_into().unwrap()),
        0x0102_0304
    );
    // gravity (f32) appended after the relation
    let at = tail + 13 + 5; // the relation: u32 rev, u8 teammate
    assert_eq!(f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()), 0.004);
    assert_eq!(at + 4, bytes.len());
}

#[test]
fn vehicle_shot_decode_rejects_bad_counts_rays_and_padding() {
    let good = Inbound::VehicleShot {
        order: 2,
        vehicle_id: 3,
        count: 1,
        rays: [([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]), ([0.0; 3], [0.0; 3])],
        props_rev: 0,
    }
    .encode();
    assert!(Inbound::decode(&good).is_some());
    let count_at = 1 + 8;
    for bad_count in [0u8, 3] {
        let mut b = good.clone();
        b[count_at] = bad_count;
        assert_eq!(Inbound::decode(&b), None, "count {bad_count}");
    }
    let mut nan = good.clone();
    nan[count_at + 1..count_at + 5].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(Inbound::decode(&nan), None, "a non-finite used ray");
    let mut padded = good.clone();
    padded[count_at + 1 + 24..count_at + 1 + 28].copy_from_slice(&1.0f32.to_le_bytes());
    assert_eq!(Inbound::decode(&padded), None, "a non-zero unused slot");
    assert_eq!(Inbound::decode(&good[..good.len() - 1]), None, "short");
}

#[test]
fn winch_packets_decode_strictly() {
    let winch = |vehicle: (u32, u8), heli: Option<(u32, u8)>| {
        Inbound::VehicleWinch {
            event_id: 2,
            vehicle,
            heli,
        }
        .encode()
    };
    let mut unnamed = winch((7, 0), None);
    unnamed[5..9].copy_from_slice(&NO_VEHICLE.to_le_bytes());
    assert_eq!(Inbound::decode(&unnamed), None, "the carried vehicle is always named");
    let mut epoch_without_heli = winch((7, 0), None);
    let last = epoch_without_heli.len() - 1;
    epoch_without_heli[last] = 3;
    assert_eq!(
        Inbound::decode(&epoch_without_heli),
        None,
        "an absent helicopter has no life"
    );
    assert!(matches!(
        Inbound::decode(&winch((7, 1), None)),
        Some(Inbound::VehicleWinch { heli: None, .. })
    ));
    let free = Outbound::VehicleLift {
        event_id: 1,
        vehicle_id: 7,
        heli: None,
    }
    .encode();
    assert!(matches!(
        Outbound::decode(&free),
        Some(Outbound::VehicleLift { heli: None, .. })
    ));
    assert_eq!(Outbound::decode(&free[..free.len() - 1]), None, "short");
}

#[test]
fn vehicle_tuning_decodes_strictly() {
    let tuning = Outbound::VehicleTuning {
        event_id: 1,
        vehicle_id: 7,
        components: tuned_components(),
        paintjob: 0,
        plate: *b"AB12 C3D",
        dirt: 15,
        flags: 0,
        nitro: MAX_VEHICLE_NITRO,
    }
    .encode();
    assert!(Outbound::decode(&tuning).is_some());
    assert_eq!(Outbound::decode(&tuning[..tuning.len() - 1]), None, "short");
    // The fields start after id + event_id + vehicle_id; the plate, dirt, flags and nitro follow the paintjob.
    let comp = 9;
    let paintjob = comp + VEHICLE_COMPONENT_SLOTS * 2;
    let (plate, dirt, flags, nitro) = (
        paintjob + 1,
        paintjob + 1 + VEHICLE_PLATE_LEN,
        paintjob + 2 + VEHICLE_PLATE_LEN,
        paintjob + 3 + VEHICLE_PLATE_LEN,
    );
    let broken = |at: usize, byte: u8| {
        let mut b = tuning.clone();
        b[at] = byte;
        Outbound::decode(&b)
    };
    assert_eq!(broken(comp, 0xE7), None, "a part id below the range (999)");
    assert_eq!(
        broken(paintjob, MAX_VEHICLE_PAINTJOBS),
        None,
        "a paintjob past the most a model has"
    );
    assert_eq!(broken(plate, b'a'), None, "a lowercase plate character");
    assert_eq!(broken(plate, 0), None, "a plate half unset");
    assert_eq!(broken(dirt, MAX_VEHICLE_DIRT + 1), None, "dirt past the levels");
    assert_eq!(broken(flags, 0x02), None, "an unknown flag");
    assert_eq!(
        broken(nitro, MAX_VEHICLE_NITRO + 1),
        None,
        "nitro past the most charges"
    );
    assert!(broken(paintjob, TUNING_UNSET).is_some());
    assert!(broken(dirt, TUNING_UNSET).is_some());
}

#[test]
fn server_message_segments_decode_strictly() {
    let text = chat("héllo");
    let packet = |count: u8, seg: &[ChatSegment]| {
        let mut segments = [ChatSegment::default(); CHAT_SEGMENTS];
        segments[..seg.len()].copy_from_slice(seg);
        Outbound::ServerMessage {
            event_id: 3,
            text: Box::new(text),
            segment_count: count,
            segments,
        }
    };
    let seg = |end, color| ChatSegment { end, color };
    let good = packet(2, &[seg(3, 0xFF0000), seg(6, CHAT_COLOR_DEFAULT)]);
    assert_eq!(Outbound::decode(&good.encode()), Some(good));
    let plain = packet(0, &[]);
    assert_eq!(Outbound::decode(&plain.encode()), Some(plain.clone()));
    for (why, bad) in [
        ("inside a char", packet(2, &[seg(2, 0), seg(6, 0)])),
        ("not reaching the end", packet(1, &[seg(3, 0)])),
        ("past the end", packet(1, &[seg(7, 0)])),
        ("not rising", packet(2, &[seg(6, 0), seg(6, 0)])),
        ("bad color", packet(1, &[seg(6, 0x0200_0000)])),
    ] {
        assert_eq!(Outbound::decode(&bad.encode()), None, "{why}");
    }
    let mut too_many = plain.encode();
    too_many[1 + 4 + CHAT_LEN] = CHAT_SEGMENTS as u8 + 1;
    assert_eq!(Outbound::decode(&too_many), None, "too many segments");
}

#[test]
fn action_packets_decode_strictly() {
    let press = |flag: u8| {
        let mut b = vec![PKT_ACTION_INPUT];
        b.extend_from_slice(&[0; 8]);
        b.push(flag);
        b
    };
    assert!(Inbound::decode(&press(1)).is_some());
    assert!(Inbound::decode(&press(2)).is_none(), "a pressed flag is 0 or 1");
    assert!(Inbound::decode(&press(1)[..9]).is_none(), "short");

    let mut keys = vec![PKT_PLATFORM_KEYS];
    keys.extend_from_slice(&[0; 4]);
    keys.extend_from_slice(&[b'K', 0, b'G']);
    assert!(Outbound::decode(&keys).is_some());
    keys[5] = 0x1B; // Esc is nobody's to bind
    assert!(Outbound::decode(&keys).is_none());
}

#[test]
fn ui_theme_decodes_strictly() {
    let good = Outbound::UiTheme {
        event_id: 3,
        theme: UiTheme::default(),
    };
    let bytes = good.encode();
    assert_eq!(bytes.len(), 118);
    assert_eq!(Outbound::decode(&bytes), Some(good));
    assert_eq!(Outbound::decode(&bytes[..117]), None, "short");
    // id, event_id @1, widgets @5, game_hud @7, game_hud_core @9, font @11, size @12, rows @13, styles @14..=17,
    // unit @18, voice place @19, width @20, opacity @24, glow @28, eleven colors @32, eleven places @76, eleven scales @87, the radar's shape @98, frame @99, gradient @100, frame colors @101,
    // the money's face @109, when the HUD shows @110, its arrangement @111, the radar's zoom @112, zoom out @113,
    // rotation @114, text lengths from @115.
    let broken = |at: usize, b: &[u8]| {
        let mut v = bytes.clone();
        v[at..at + b.len()].copy_from_slice(b);
        Outbound::decode(&v)
    };
    assert_eq!(broken(7, &0x0800u16.to_le_bytes()), None, "unknown game HUD component");
    assert_eq!(broken(9, &0x0800u16.to_le_bytes()), None, "unknown built-in component");
    assert_eq!(broken(98, &[4]), None, "unknown radar shape");
    assert_eq!(broken(110, &[2]), None, "unknown HUD show");
    assert_eq!(broken(111, &[2]), None, "unknown HUD arrangement");
    assert_eq!(broken(112, &[49]), None, "radar zoom too close");
    assert_eq!(broken(112, &[201]), None, "radar zoom too far");
    assert_eq!(broken(113, &[2]), None, "radar zoom out not a flag");
    assert_eq!(broken(114, &[2]), None, "unknown radar rotation");
    assert_eq!(broken(99, &[9]), None, "radar frame too wide");
    assert_eq!(broken(100, &[5]), None, "unknown radar gradient");
    assert_eq!(broken(105, &0x0100_0000u32.to_le_bytes()), None, "bad frame color");
    assert_eq!(broken(109, &[5]), None, "unknown money face");
    assert_eq!(broken(17, &[3]), None, "unknown game HUD style");
    assert_eq!(broken(76, &[6]), None, "unknown game HUD place");
    assert_eq!(broken(87, &[74]), None, "game HUD component too small");
    assert_eq!(broken(97, &[151]), None, "game HUD component too big");
    assert_eq!(broken(72, &0x0100_0000u32.to_le_bytes()), None, "bad money color");
    assert_eq!(broken(11, &[2]), None, "unknown font");
    assert_eq!(broken(12, &[9]), None, "font too small");
    assert_eq!(broken(12, &[49]), None, "font too big");
    assert_eq!(broken(13, &[0]), None, "no chat rows");
    assert_eq!(broken(13, &[41]), None, "too many chat rows");
    assert_eq!(
        broken(60, &0x0100_0000u32.to_le_bytes()),
        None,
        "health color out of range"
    );
    assert_eq!(broken(14, &[3]), None, "unknown feed style");
    assert_eq!(broken(15, &[3]), None, "unknown status style");
    assert_eq!(broken(16, &[3]), None, "unknown countdown style");
    assert_eq!(broken(18, &[2]), None, "unknown speed unit");
    assert_eq!(broken(19, &[4]), None, "unknown voice place");
    assert_eq!(broken(20, &0.05f32.to_le_bytes()), None, "too narrow");
    assert_eq!(broken(20, &f32::NAN.to_le_bytes()), None, "NaN width");
    assert_eq!(broken(24, &(-0.1f32).to_le_bytes()), None, "negative opacity");
    assert_eq!(broken(28, &f32::NAN.to_le_bytes()), None, "NaN glow");
    assert_eq!(broken(32, &0x0100_0000u32.to_le_bytes()), None, "bad color");
    assert_eq!(broken(44, &0x0100_0000u32.to_le_bytes()), None, "bad line color");
    assert_eq!(broken(56, &0x0100_0000u32.to_le_bytes()), None, "bad icon color");
}

#[test]
fn the_labels_of_a_theme_take_their_length_and_decode_strictly() {
    let theme = UiTheme {
        label: fixed_label("Vic"),
        label_accent: fixed_label("City"),
        label_note: fixed_label("Сервер"),
        ..UiTheme::default()
    };
    let good = Outbound::UiTheme { event_id: 1, theme };
    let bytes = good.encode();
    assert_eq!(Outbound::decode(&bytes), Some(good));
    assert_eq!(bytes.len(), 118 + 3 + 4 + "Сервер".len());

    // The first text's length is at 115, after the fixed part and the id.
    let with = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut v = bytes.clone();
        edit(&mut v);
        Outbound::decode(&v)
    };
    assert_eq!(with(&|v| v.truncate(v.len() - 1)), None, "a text cut short");
    assert_eq!(with(&|v| v.truncate(115)), None, "no texts");
    assert_eq!(with(&|v| v.push(0)), None, "bytes past the texts");
    assert_eq!(
        with(&|v| v[115] = UI_LABEL_LEN as u8),
        None,
        "a length with no room for the NUL"
    );
    assert_eq!(with(&|v| v[116] = b'\n'), None, "a line break");
    assert_eq!(with(&|v| v[116] = 0), None, "a NUL inside the text");
    assert_eq!(with(&|v| v[116] = 0xFF), None, "not UTF-8");
}

fn fixed_label(text: &str) -> [u8; UI_LABEL_LEN] {
    let mut field = [0; UI_LABEL_LEN];
    field[..text.len()].copy_from_slice(text.as_bytes());
    field
}

#[test]
fn game_hud_decodes_strictly() {
    let good = Outbound::GameHud {
        event_id: 9,
        hidden: GAME_HUD_ALL,
    };
    let bytes = good.encode();
    assert_eq!(bytes.len(), 7);
    assert_eq!(Outbound::decode(&bytes), Some(good));
    assert_eq!(Outbound::decode(&bytes[..6]), None, "short");
    let mut unknown = bytes.clone();
    unknown[6] |= 0x08; // bit 11: no such component
    assert_eq!(Outbound::decode(&unknown), None);
}

#[test]
fn the_new_widget_packets_decode_strictly() {
    let broken = |bytes: &[u8], at: usize, b: &[u8]| {
        let mut v = bytes.to_vec();
        v[at..at + b.len()].copy_from_slice(b);
        Outbound::decode(&v)
    };
    let mut word = [0u8; DIALOG_BUTTON_LEN];
    word[0] = b'Y';
    let mut text = [0u8; OFFER_TEXT_LEN];
    text[0] = b'T';
    let offer = Outbound::OfferShow {
        event_id: 1,
        offer_id: 2,
        remaining_ms: 1000,
        title: [0; DIALOG_TITLE_LEN],
        text: Box::new(text),
        accept: word,
        decline: word,
    }
    .encode();
    assert!(Outbound::decode(&offer).is_some());
    assert_eq!(broken(&offer, 9, &0u32.to_le_bytes()), None, "no time");
    assert_eq!(broken(&offer, 9, &300_001u32.to_le_bytes()), None, "too long");
    assert_eq!(broken(&offer, 13 + DIALOG_TITLE_LEN, &[0]), None, "no text");
    assert_eq!(
        broken(&offer, 13 + DIALOG_TITLE_LEN + OFFER_TEXT_LEN, &[0]),
        None,
        "no accept"
    );
    assert_eq!(Outbound::decode(&offer[..offer.len() - 1]), None, "short");

    let marker = Outbound::ObjectiveMarker {
        event_id: 1,
        marker_id: 2,
        active: true,
        icon: 0,
        color: HUD_COLOR_THEME,
        pos: [0.0; 3],
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        text: [0; MARKER_TEXT_LEN],
    }
    .encode();
    assert!(Outbound::decode(&marker).is_some());
    assert_eq!(broken(&marker, 9, &[2]), None, "active not 0 or 1");
    assert_eq!(broken(&marker, 10, &[UI_ICONS.len() as u8]), None, "no such icon");
    assert_eq!(broken(&marker, 11, &0x0100_0000u32.to_le_bytes()), None, "bad color");
    assert_eq!(broken(&marker, 15, &f32::NAN.to_le_bytes()), None, "NaN position");
    assert_eq!(broken(&marker, 27, &[3]), None, "bad attach kind");

    let gauge = Outbound::HudGauge {
        event_id: 1,
        slot: 0,
        active: true,
        icon: UI_ICON_NONE,
        value: HUD_PROGRESS_FULL,
        color: HUD_COLOR_THEME,
        label: [0; HUD_GAUGE_LABEL_LEN],
    }
    .encode();
    assert!(Outbound::decode(&gauge).is_some());
    assert_eq!(broken(&gauge, 5, &[HUD_GAUGE_SLOTS as u8]), None, "no such slot");
    assert_eq!(broken(&gauge, 7, &[UI_ICONS.len() as u8]), None, "no such icon");
    assert_eq!(
        broken(&gauge, 8, &1001u16.to_le_bytes()),
        None,
        "value over the full gauge"
    );
    assert_eq!(broken(&gauge, 10, &0x0100_0000u32.to_le_bytes()), None, "bad color");

    let speedometer = Outbound::HudSpeedometer {
        event_id: 1,
        fuel: HUD_SPEEDOMETER_NO_FUEL,
        lock: HUD_SPEEDOMETER_NO_LOCK,
    }
    .encode();
    assert!(Outbound::decode(&speedometer).is_some());
    assert_eq!(
        broken(&speedometer, 5, &1001u16.to_le_bytes()),
        None,
        "fuel over the full gauge"
    );
    assert_eq!(broken(&speedometer, 7, &[3]), None, "no such lock state");
}

#[test]
fn hud_packets_decode_strictly() {
    let broken = |bytes: &[u8], at: usize, b: &[u8]| {
        let mut v = bytes.to_vec();
        v[at..at + b.len()].copy_from_slice(b);
        Outbound::decode(&v)
    };
    let mut title = [0u8; HUD_ANNOUNCEMENT_TITLE_LEN];
    title[0] = b'T';
    let announcement = Outbound::HudAnnouncement {
        event_id: 1,
        active: true,
        remaining_ms: 5000,
        color: HUD_COLOR_THEME,
        title,
        subtitle: [0; HUD_ANNOUNCEMENT_SUBTITLE_LEN],
    };
    let bytes = announcement.encode();
    assert_eq!(bytes.len(), 206);
    assert_eq!(Outbound::decode(&bytes), Some(announcement));
    assert_eq!(Outbound::decode(&bytes[..205]), None, "short");
    assert_eq!(broken(&bytes, 5, &[2]), None, "active out of range");
    assert_eq!(broken(&bytes, 6, &0u32.to_le_bytes()), None, "no time");
    assert_eq!(broken(&bytes, 10, &0x0100_0000u32.to_le_bytes()), None, "bad color");
    assert_eq!(broken(&bytes, 14, &[0]), None, "empty title");

    let countdown = Outbound::HudCountdown {
        event_id: 1,
        active: true,
        remaining_ms: 5000,
        total_ms: 5000,
        label: [0; HUD_COUNTDOWN_LABEL_LEN],
    };
    let bytes = countdown.encode();
    assert_eq!(bytes.len(), 78);
    assert_eq!(Outbound::decode(&bytes), Some(countdown));
    assert_eq!(broken(&bytes, 6, &0u32.to_le_bytes()), None, "no time");
    assert_eq!(
        broken(&bytes, 6, &5001u32.to_le_bytes()),
        None,
        "more left than the total"
    );
    let hidden = Outbound::HudCountdown {
        event_id: 1,
        active: false,
        remaining_ms: 0,
        total_ms: 0,
        label: [0; HUD_COUNTDOWN_LABEL_LEN],
    };
    assert_eq!(Outbound::decode(&hidden.encode()), Some(hidden));

    let mut text = [0u8; HUD_STATUS_TEXT_LEN];
    text[0] = b'3';
    let line = Outbound::HudStatusLine {
        event_id: 1,
        slot: 7,
        active: true,
        color: 0xFF0000,
        label: [0; HUD_STATUS_LABEL_LEN],
        text,
    };
    let bytes = line.encode();
    assert_eq!(bytes.len(), 107);
    assert_eq!(Outbound::decode(&bytes), Some(line));
    assert_eq!(broken(&bytes, 5, &[8]), None, "no such slot");
    assert_eq!(broken(&bytes, 43, &[0]), None, "empty text");

    let mut victim = [0u8; NAME_LEN];
    victim[0] = b'V';
    let row = Outbound::HudKillFeedAdd {
        event_id: 1,
        age_ms: 10,
        killer: [0; NAME_LEN],
        victim,
        cause: 255,
        killer_color: PLAYER_COLOR_DEFAULT,
        victim_color: 0xFF8000,
    };
    let bytes = row.encode();
    assert_eq!(bytes.len(), 146);
    assert_eq!(
        Outbound::decode(&bytes),
        Some(row),
        "no killer and an unknown cause pass"
    );
    assert_eq!(broken(&bytes, 73, &[0]), None, "no victim");
    assert_eq!(
        broken(&bytes, 138, &[0, 0, 0, 2]),
        None,
        "killer color off the contract"
    );
    assert_eq!(
        broken(&bytes, 142, &[0, 0, 0, 2]),
        None,
        "victim color off the contract"
    );

    let mut text = [0u8; ACTION_PROMPT_TEXT_LEN];
    text[0] = b'G';
    let prompt = Outbound::ActionPrompt {
        event_id: 1,
        active: true,
        action_id: 9,
        text,
    };
    let bytes = prompt.encode();
    assert_eq!(bytes.len(), 74);
    assert_eq!(Outbound::decode(&bytes), Some(prompt));
    assert_eq!(broken(&bytes, 5, &[2]), None, "active out of range");
    assert_eq!(broken(&bytes, 6, &[0, 0, 0, 0]), None, "no action");
    assert_eq!(broken(&bytes, 10, &[0]), None, "empty text");
    let hidden = Outbound::ActionPrompt {
        event_id: 1,
        active: false,
        action_id: 0,
        text: [0; ACTION_PROMPT_TEXT_LEN],
    };
    assert_eq!(Outbound::decode(&hidden.encode()), Some(hidden));

    let mut label = [0u8; HUD_PROGRESS_LABEL_LEN];
    label[0] = b'B';
    let progress = Outbound::HudProgress {
        event_id: 1,
        active: true,
        from: 250,
        to: 1000,
        remaining_ms: 3000,
        color: HUD_COLOR_THEME,
        label,
    };
    let bytes = progress.encode();
    assert_eq!(bytes.len(), 82);
    assert_eq!(Outbound::decode(&bytes), Some(progress));
    assert_eq!(broken(&bytes, 5, &[2]), None, "active out of range");
    assert_eq!(broken(&bytes, 6, &1001u16.to_le_bytes()), None, "from past full");
    assert_eq!(broken(&bytes, 8, &1001u16.to_le_bytes()), None, "to past full");
    assert_eq!(broken(&bytes, 10, &[0, 0, 0, 0]), None, "moves in no time");
    assert_eq!(
        broken(&bytes, 10, &(HUD_PROGRESS_MAX_MS + 1).to_le_bytes()),
        None,
        "too long"
    );
    assert_eq!(broken(&bytes, 14, &0x0100_0000u32.to_le_bytes()), None, "bad color");
    let standing = Outbound::HudProgress {
        event_id: 1,
        active: true,
        from: 400,
        to: 400,
        remaining_ms: 0,
        color: 0xFF8000,
        label: [0; HUD_PROGRESS_LABEL_LEN],
    };
    assert_eq!(Outbound::decode(&standing.encode()), Some(standing));
    let hidden = Outbound::HudProgress {
        event_id: 1,
        active: false,
        from: 0,
        to: 0,
        remaining_ms: 0,
        color: 0,
        label: [0; HUD_PROGRESS_LABEL_LEN],
    };
    assert_eq!(Outbound::decode(&hidden.encode()), Some(hidden));

    let mut text = [0u8; HUD_NOTIFICATION_TEXT_LEN];
    text[0] = b'B';
    let notification = Outbound::HudNotificationAdd {
        event_id: 1,
        age_ms: 100,
        duration_ms: 5000,
        color: HUD_COLOR_THEME,
        text,
    };
    let bytes = notification.encode();
    assert_eq!(bytes.len(), 113);
    assert_eq!(Outbound::decode(&bytes), Some(notification));
    assert_eq!(broken(&bytes, 5, &5000u32.to_le_bytes()), None, "already over");
    assert_eq!(broken(&bytes, 9, &[0, 0, 0, 0]), None, "no duration");
    assert_eq!(
        broken(&bytes, 9, &(HUD_NOTIFICATION_MAX_MS + 1).to_le_bytes()),
        None,
        "too long"
    );
    assert_eq!(broken(&bytes, 13, &0x0100_0000u32.to_le_bytes()), None, "bad color");
    assert_eq!(broken(&bytes, 17, &[0]), None, "empty text");
    let clear = Outbound::HudNotificationClear { event_id: 1 };
    assert_eq!(clear.encode().len(), 5);
    assert_eq!(Outbound::decode(&clear.encode()), Some(clear));

    let clear = Outbound::HudKillFeedClear { event_id: 1 };
    assert_eq!(clear.encode().len(), 5);
    assert_eq!(Outbound::decode(&clear.encode()), Some(clear));
}

#[test]
fn a_chat_line_with_a_color_off_the_contract_is_refused() {
    let line = Outbound::ChatMessage {
        id: 1,
        event_id: 1,
        name: [0; NAME_LEN],
        color: PLAYER_COLOR_DEFAULT,
        text: Box::new([0; CHAT_LEN]),
    };
    let bytes = line.encode();
    assert_eq!(bytes.len(), 1101);
    assert_eq!(Outbound::decode(&bytes), Some(line));
    let mut bad = bytes.clone();
    bad[73..77].copy_from_slice(&0x0200_0000u32.to_le_bytes());
    assert_eq!(Outbound::decode(&bad), None);
}

#[test]
fn weapon_properties_decode_strictly() {
    let mut values = [0.0f32; WEAPON_PROPERTIES];
    values[WEAPON_PROPERTY_DAMAGE] = 60.0;
    values[4] = 0.2;
    values[5] = 0.6;
    values[12] = 1.0;
    let mask = 1 | 1 << 4 | 1 << 5 | 1 << 12;
    let pkt = Outbound::WeaponProperties {
        event_id: 3,
        weapon: 24,
        skill: WEAPON_SKILL_PRO,
        mask,
        values,
        rev: 0,
        following: 0,
    };
    let bytes = pkt.encode();
    assert_eq!(bytes.len(), 68);
    assert_eq!(Outbound::decode(&bytes), Some(pkt));
    assert_eq!(Outbound::decode(&bytes[..bytes.len() - 1]), None, "short");
    // id, event_id @1, weapon @5, skill @6, mask @7, values @9.
    let value = |i: usize| 9 + i * 4;
    let broken = |at: usize, b: &[u8]| {
        let mut v = bytes.clone();
        v[at..at + b.len()].copy_from_slice(b);
        Outbound::decode(&v)
    };
    assert_eq!(broken(5, &[16]), None, "a weapon without properties");
    assert_eq!(broken(5, &[33]), None, "a pro tier of a weapon without tiers");
    assert_eq!(broken(6, &[3]), None, "an unknown tier");
    assert_eq!(
        broken(7, &(mask | 1u16 << WEAPON_PROPERTIES).to_le_bytes()),
        None,
        "an unknown property"
    );
    assert_eq!(
        broken(value(12), &0.5f32.to_le_bytes()),
        None,
        "a flag other than 0 / 1"
    );
    assert_eq!(
        broken(7, &(mask | 1u16 << WEAPON_PROPERTY_HEAVY).to_le_bytes()),
        None,
        "heavy at the pro tier"
    );
    assert_eq!(broken(value(0), &60.5f32.to_le_bytes()), None, "fractional damage");
    assert_eq!(broken(value(0), &f32::NAN.to_le_bytes()), None, "NaN damage");
    assert_eq!(
        broken(value(5), &0.1f32.to_le_bytes()),
        None,
        "a loop ending before it starts"
    );
    assert_eq!(
        broken(value(1), &35.0f32.to_le_bytes()),
        None,
        "a value of a property not set"
    );
    assert!(
        weapon_property_value_ok(WEAPON_PROPERTY_CLIP, 1.0) && !weapon_property_value_ok(WEAPON_PROPERTY_CLIP, 0.0)
    );
    assert!(
        !weapon_property_value_ok(2, 0.0),
        "zero accuracy divides by zero in the game"
    );
    let following = bytes.len() - 1;
    assert!(broken(following, &[WEAPON_PROPERTY_ENTRIES - 1]).is_some());
    assert_eq!(
        broken(following, &[WEAPON_PROPERTY_ENTRIES]),
        None,
        "more entries to follow than there are"
    );
}

#[test]
fn weapon_property_entries_count_every_weapon_and_tier_with_properties() {
    let entries = (0..=u8::MAX)
        .flat_map(|weapon| (0..=WEAPON_SKILL_PRO).map(move |skill| (weapon, skill)))
        .filter(|&(weapon, skill)| weapon_has_properties(u32::from(weapon), skill))
        .count();
    assert_eq!(entries, usize::from(WEAPON_PROPERTY_ENTRIES));
}

#[test]
fn vehicle_handling_decodes_strictly() {
    let (mask, values) = tuned_handling();
    let handling = Outbound::VehicleHandling {
        event_id: 1,
        vehicle_id: 7,
        mask,
        values,
    }
    .encode();
    assert!(Outbound::decode(&handling).is_some());
    assert_eq!(Outbound::decode(&handling[..handling.len() - 1]), None, "short");
    // The mask follows id + event_id + vehicle_id, the values the mask.
    let value = |i: usize| 13 + i * 4;
    let broken = |at: usize, bytes: &[u8]| {
        let mut b = handling.clone();
        b[at..at + bytes.len()].copy_from_slice(bytes);
        Outbound::decode(&b)
    };
    assert_eq!(
        broken(9, &(1u32 << HANDLING_PROPERTIES).to_le_bytes()),
        None,
        "an unknown property"
    );
    assert_eq!(broken(value(0), &0.5f32.to_le_bytes()), None, "a mass below the range");
    assert_eq!(broken(value(0), &f32::NAN.to_le_bytes()), None, "a NaN mass");
    assert_eq!(
        broken(value(HANDLING_GEARS), &2.5f32.to_le_bytes()),
        None,
        "half a gear"
    );
    assert_eq!(broken(value(HANDLING_ABS), &0.5f32.to_le_bytes()), None, "ABS half on");
    assert_eq!(
        broken(value(1), &5.0f32.to_le_bytes()),
        None,
        "a value of a property not set"
    );
    assert!(handling_value_ok(17, 0.1) && !handling_value_ok(17, 0.0) && !handling_value_ok(HANDLING_PROPERTIES, 1.0));
}

#[test]
fn tow_packets_decode_strictly() {
    let tow = |trailer: (u32, u8), tractor: Option<(u32, u8)>| {
        Inbound::VehicleTow {
            event_id: 2,
            trailer,
            tractor,
        }
        .encode()
    };
    let mut no_trailer = tow((7, 0), None);
    no_trailer[5..9].copy_from_slice(&NO_VEHICLE.to_le_bytes());
    assert_eq!(Inbound::decode(&no_trailer), None, "a trailer is always named");
    let mut epoch_without_tractor = tow((7, 0), None);
    let last = epoch_without_tractor.len() - 1;
    epoch_without_tractor[last] = 3;
    assert_eq!(
        Inbound::decode(&epoch_without_tractor),
        None,
        "an absent tractor has no life"
    );
    let unhitch = tow((7, 1), None);
    assert!(matches!(
        Inbound::decode(&unhitch),
        Some(Inbound::VehicleTow { tractor: None, .. })
    ));

    let link = |tractor: Option<u32>, place: bool| {
        Outbound::VehicleTrailer {
            event_id: 1,
            trailer_id: 7,
            tractor,
            place,
        }
        .encode()
    };
    assert_eq!(Outbound::decode(&link(None, true)), None, "only a hitch is placed");
    let mut bad_place = link(Some(9), true);
    let last = bad_place.len() - 1;
    bad_place[last] = 2;
    assert_eq!(Outbound::decode(&bad_place), None);
    let free = link(None, false);
    assert_eq!(Outbound::decode(&free[..free.len() - 1]), None, "short");
}

#[test]
fn outbound_decode_rejects_short() {
    assert_eq!(Outbound::decode(&[0x02]), None); // ServerHello missing payload
    assert_eq!(Outbound::decode(&[0x04, 0, 0, 0, 0]), None); // RemoteSync too short
    assert_eq!(Outbound::decode(&[0x06, 0, 0, 0, 0]), None); // PlayerLeave missing player_token
    assert_eq!(Outbound::decode(&[]), None);
}

#[test]
fn a_shot_rewind_of_unknown_kind_or_not_finite_drops_the_relay() {
    let shot = Outbound::RemoteWeaponShot {
        id: 1,
        player_token: 2,
        order: 3,
        weapon: 24,
        start: [0.0; 3],
        end: [1.0; 3],
        props_rev: 0,
        relation: Relation::default(),
        rewind: Some(ShotRewind::Vehicle {
            id: 4,
            epoch: 1,
            pos: [1.0, 2.0, 3.0],
            rot: [0.0, 0.0, 0.0, 1.0],
        }),
    }
    .encode();
    let volley = Outbound::RemoteVehicleShot {
        id: 1,
        player_token: 2,
        order: 3,
        vehicle_id: 5,
        count: 1,
        rays: [([0.0; 3], [1.0; 3]), ([0.0; 3], [0.0; 3])],
        props_rev: 0,
        relation: Relation::default(),
        rewind: Some(ShotRewind::Body([1.0, 2.0, 3.0])),
    }
    .encode();
    for packet in [shot, volley] {
        assert!(Outbound::decode(&packet).is_some());
        // The rewind block: kind, pos, vehicle id, epoch, rot.
        let block = packet.len() - (1 + 12 + 4 + 1 + 16);
        let mut unknown = packet.clone();
        unknown[block] = 3;
        assert_eq!(Outbound::decode(&unknown), None);
        let mut nan = packet.clone();
        nan[block + 18..block + 22].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(Outbound::decode(&nan), None);
        let mut inf = packet.clone();
        inf[block + 1..block + 5].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert_eq!(Outbound::decode(&inf), None);
    }
}

#[test]
fn the_auth_sites_of_an_ordinary_view_are_none_and_a_bent_field_is_refused() {
    assert_eq!(view_origins(&[0u8; VIEW_ORIGINS_LEN]), Some(Vec::new()));
    let mut field = [0u8; VIEW_ORIGINS_LEN];
    field[1..25].copy_from_slice(b"https://auth.example.com");
    assert_eq!(view_origins(&field), None, "text after a leading NUL");
    field[0] = b'\n';
    assert_eq!(view_origins(&field), None, "an empty origin");
}

#[test]
fn a_sound_decodes_only_when_a_client_plays_it_and_its_point_is_in_the_world() {
    let packet = Outbound::PlaySound {
        event_id: 1,
        sound: 1057,
        pos: Some([10.0, 20.0, 30.0]),
    }
    .encode();
    assert!(Outbound::decode(&packet).is_some());
    for sound in [0u16, 1000, 1019, 1051, 1191] {
        let mut other = packet.clone();
        other[5..7].copy_from_slice(&sound.to_le_bytes());
        assert_eq!(Outbound::decode(&other), None, "sound {sound}");
    }
    let mut nan = packet.clone();
    nan[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(Outbound::decode(&nan), None);
    let mut far = packet.clone();
    far[8..12].copy_from_slice(&1.0e6f32.to_le_bytes());
    assert_eq!(Outbound::decode(&far), None);
    // Without a point the field is zeros.
    let mut stray = packet.clone();
    stray[7] = 0;
    assert_eq!(Outbound::decode(&stray), None);
    assert!(
        SOUNDS.windows(2).all(|w| w[0] < w[1]),
        "sound_ok searches a sorted list"
    );
}

#[test]
fn an_audio_stream_address_names_a_public_host_over_http() {
    for url in [
        "http://radio.example.com/live",
        "https://radio.example.com",
        "https://a-b.example.co.uk:8000/stream.mp3?x=1&y=%20",
        "http://93.184.216.34:8000/;stream.mp3",
        "http://example.com?x=1",
    ] {
        assert!(audio_stream_url_str_ok(url), "{url}");
    }
    for url in [
        "",
        "radio.example.com/live",
        "ftp://radio.example.com/live",
        "file:///C:/Windows/media/tada.wav",
        "\\\\host\\share\\a.mp3",
        "http://",
        "http://localhost/a.mp3",
        "http://radio/a.mp3",
        "http://radio.localhost/a.mp3",
        "http://Radio.Example.com/a.mp3",
        "http://user:pass@radio.example.com/a.mp3",
        "http://radio.example.com:0/a.mp3",
        "http://radio.example.com:65536/a.mp3",
        "http://radio.example.com:/a.mp3",
        "http://radio.example.com/a b.mp3",
        "http://radio.example.com/\u{e9}.mp3",
        "http://[::1]/a.mp3",
        "http://127.0.0.1/a.mp3",
        "http://10.0.0.1/a.mp3",
        "http://172.16.0.1/a.mp3",
        "http://192.168.1.1/a.mp3",
        "http://169.254.169.254/latest",
        "http://100.64.0.1/a.mp3",
        "http://192.0.0.8/a.mp3",
        "http://192.0.2.1/a.mp3",
        "http://192.88.99.1/a.mp3",
        "http://198.18.0.1/a.mp3",
        "http://198.19.255.1/a.mp3",
        "http://198.51.100.1/a.mp3",
        "http://203.0.113.7/a.mp3",
        "http://0.0.0.0/a.mp3",
        "http://224.0.0.1/a.mp3",
        "http://255.255.255.255/a.mp3",
        "http://1.2.3/a.mp3",
        "http://1.2.3.4.5/a.mp3",
        "http://010.1.1.1/a.mp3",
        "http://1.2.3.256/a.mp3",
        "http://2130706433/a.mp3",
        "http://+1.2.3.4/a.mp3",
    ] {
        assert!(!audio_stream_url_str_ok(url), "{url}");
    }
    let longest = format!("http://example.com/{}", "a".repeat(MAX_AUDIO_STREAM_URL_LEN - 19));
    assert!(audio_stream_url_str_ok(&longest));
    assert!(!audio_stream_url_str_ok(&format!("{longest}a")));
}

#[test]
fn an_audio_stream_decodes_only_within_its_limits() {
    let mut url = Box::new([0u8; AUDIO_STREAM_URL_LEN]);
    url[..24].copy_from_slice(b"http://example.com/a.mp3");
    let at_a_point = Outbound::AudioStreamPlay {
        event_id: 1,
        volume: 0.5,
        at: Some(([10.0, 20.0, 30.0], 50.0)),
        url: url.clone(),
    }
    .encode();
    let everywhere = Outbound::AudioStreamPlay {
        event_id: 1,
        volume: 1.0,
        at: None,
        url,
    }
    .encode();
    assert!(Outbound::decode(&at_a_point).is_some());
    assert!(Outbound::decode(&everywhere).is_some());
    // volume at 5, positional at 9, pos at 10, distance at 22, url at 26.
    for volume in [-0.1f32, 1.1, f32::NAN] {
        let mut p = at_a_point.clone();
        p[5..9].copy_from_slice(&volume.to_le_bytes());
        assert_eq!(Outbound::decode(&p), None, "volume {volume}");
    }
    for distance in [0.0f32, -1.0, 500.5, f32::NAN, f32::INFINITY] {
        let mut p = at_a_point.clone();
        p[22..26].copy_from_slice(&distance.to_le_bytes());
        assert_eq!(Outbound::decode(&p), None, "distance {distance}");
    }
    let mut stray = everywhere.clone();
    stray[22..26].copy_from_slice(&50.0f32.to_le_bytes());
    assert_eq!(Outbound::decode(&stray), None, "a distance without a point");
    let mut file = everywhere.clone();
    file[26..30].copy_from_slice(b"file");
    assert_eq!(Outbound::decode(&file), None);
    let mut unterminated = everywhere.clone();
    unterminated[26..].fill(b'a');
    assert_eq!(Outbound::decode(&unterminated), None);
}

#[test]
fn the_steer_bound_has_the_bits_the_client_checks_against() {
    // The client pins the same bits: a frame at the bound passes on both sides.
    assert_eq!(super::super::VEHICLE_MAX_STEER_ANGLE.to_bits(), 0x3FC9_0FDB);
}

#[test]
fn a_studio_setting_takes_its_own_kind_of_value() {
    let setting = |key: &str, value: StudioValue| Inbound::StudioAction {
        event_id: 1,
        action: STUDIO_SETTING,
        rev: 0,
        target: StudioText::new("").unwrap(),
        key: StudioText::new(key).unwrap(),
        value,
        models: StudioModels::default(),
        pos: [0.0; 3],
        rot: [0.0; 3],
    };
    for ok in [
        setting("play_spawn", StudioValue::Toggle(true)),
        setting("grid", StudioValue::Number(0.5)),
        setting("interior", StudioValue::Number(3.0)),
    ] {
        assert_eq!(Inbound::decode(&ok.encode()), Some(ok));
    }
    for bad in [
        setting("play_spawn", StudioValue::Number(1.0)),
        setting("grid", StudioValue::Toggle(true)),
        setting("interior", StudioValue::Number(2.5)),
        setting("speed", StudioValue::Number(1.0)),
    ] {
        assert_eq!(Inbound::decode(&bad.encode()), None);
    }
}
