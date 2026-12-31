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

// The motion and the owner's echoes of a frame.
fn frame_bytes(f: &Frame) -> Vec<u8> {
    let mut w = Writer::default();
    f.encode_motion(&mut w, FrameKeys::Owner);
    f.encode_echo(&mut w);
    w.finish()
}

fn frame_decoded(b: &[u8]) -> Option<Frame> {
    let mut r = Reader::new(b);
    let f = Frame::read_motion(&mut r, FrameKeys::Owner)?.read_echo(&mut r)?;
    r.finish(f)
}

#[test]
fn frame_roundtrips_and_rejects_short() {
    let f = frame();
    let b = frame_bytes(&f);
    assert_eq!(b.len(), Frame::MOTION_SIZE + Frame::JETPACK_SIZE + Frame::ECHO_SIZE);
    assert_eq!(frame_decoded(&b), Some(f));
    assert_eq!(frame_decoded(&b[..b.len() - 1]), None); // too short
}

#[test]
fn a_frame_without_jetpack_controls_carries_no_jetpack_block() {
    let f = Frame {
        special_action: SPECIAL_ACTION_NONE,
        jet_thrust: 0,
        jet_stop: false,
        jet_strafe: 0.0,
        jet_angle: 0.0,
        ..frame()
    };
    let b = frame_bytes(&f);
    assert_eq!(b.len(), Frame::MOTION_SIZE + Frame::ECHO_SIZE);
    assert_eq!(frame_decoded(&b), Some(f));
}

#[test]
fn a_frame_flag_without_its_block_drops_the_frame() {
    let b = frame_bytes(&frame());
    let flags_at = 9 + 2 + 4;
    for bit in [0x40, 0x80] {
        let mut bad = b.clone();
        bad[flags_at] |= bit;
        assert_eq!(frame_decoded(&bad), None, "bit {bit:#x}");
    }
}

fn carried(kind: CarrierKind) -> Frame {
    Frame {
        carrier: Some(Carrier {
            kind,
            id: 0x0102_0304,
            offset: [-0.5, 7.25, 3.125],
        }),
        ..frame()
    }
}

#[test]
fn a_carrier_travels_after_the_motion_in_both_directions() {
    for kind in [
        CarrierKind::Vehicle { carriage: 0 },
        CarrierKind::Vehicle { carriage: MAX_CARRIAGE },
        CarrierKind::Object,
    ] {
        let f = carried(kind);
        let b = frame_bytes(&f);
        assert_eq!(
            b.len(),
            Frame::MOTION_SIZE + Frame::JETPACK_SIZE + Carrier::SIZE + Frame::ECHO_SIZE
        );
        assert_eq!(frame_decoded(&b), Some(f), "{kind:?}");
        let mut w = Writer::default();
        f.encode_motion(&mut w, FrameKeys::Relay);
        let relayed = w.finish();
        let mut r = Reader::new(&relayed);
        let back = Frame::read_motion(&mut r, FrameKeys::Relay).and_then(|m| r.finish(m));
        assert_eq!(back.and_then(|m| m.carrier), f.carrier, "relay {kind:?}");
    }
}

#[test]
fn a_carrier_of_an_unknown_kind_or_a_carriage_past_the_train_drops_the_frame() {
    let b = frame_bytes(&carried(CarrierKind::Vehicle { carriage: 1 }));
    let carrier_at = Frame::MOTION_SIZE + Frame::JETPACK_SIZE;
    let (kind_at, carriage_at) = (carrier_at, carrier_at + 5);
    for (at, value) in [(kind_at, 0), (kind_at, 3), (carriage_at, MAX_CARRIAGE + 1)] {
        let mut bad = b.clone();
        bad[at] = value;
        assert_eq!(frame_decoded(&bad), None, "byte {at} = {value}");
    }
    let mut object_with_carriage = b.clone();
    object_with_carriage[kind_at] = 2;
    assert_eq!(frame_decoded(&object_with_carriage), None);
}

#[test]
fn frame_fields_travel_in_their_fixed_point_steps() {
    let f = Frame {
        pos: [6650.1234, -200.0003, 3999.999],
        yaw: 123.0,
        cam: [0.1, -1.0, 1.0],
        vel: [0.123, -9.0, 9.0],
        hp: 0.001,
        armor: 2000.0,
        cam_yaw: -3.0,
        jet_strafe: 3.0,
        jet_angle: -1.5,
        ..frame()
    };
    let d = frame_decoded(&frame_bytes(&f)).expect("decodes");
    let near = |a: f32, b: f32, step: f32| (a - b).abs() <= step / 2.0;
    for i in 0..3 {
        assert!(near(d.pos[i], f.pos[i], 1.0 / POSITION_SCALE), "pos {i}: {}", d.pos[i]);
    }
    assert!(near(d.yaw, 123.0, TURN_DEGREES / 65536.0));
    assert!(near(d.cam[0], 0.1, 1.0 / UNIT_SCALE));
    assert_eq!(d.cam[1], -1.0);
    assert_eq!(d.cam[2], 32767.0 / UNIT_SCALE, "saturates below 1");
    assert!(near(d.vel[0], 0.123, 1.0 / VELOCITY_SCALE));
    assert_eq!([d.vel[1], d.vel[2]], [-8.0, 32767.0 / VELOCITY_SCALE], "saturates");
    assert_eq!(d.hp, 1.0 / VITAL_SCALE, "a sliver of health stays above 0");
    assert_eq!(d.armor, 65535.0 / VITAL_SCALE, "saturates");
    assert!(near(d.cam_yaw, -3.0, TURN_RADIANS / 65536.0));
    assert_eq!([d.jet_strafe, d.jet_angle], [3.0, -1.5]);
    assert_eq!(
        frame_bytes(&d),
        frame_bytes(&f),
        "a decoded frame encodes to the same bytes"
    );
}

#[test]
fn frame_headings_wrap_into_their_bounds() {
    let f = Frame {
        yaw: 180.0,
        cam_yaw: std::f32::consts::PI,
        ..frame()
    };
    let d = frame_decoded(&frame_bytes(&f)).expect("decodes");
    assert_eq!(d.yaw, -180.0, "a half turn is -180");
    assert_eq!(d.cam_yaw, -std::f32::consts::PI);
    for (yaw, wrapped) in [(540.0, -180.0), (-190.0, 170.0), (f32::NAN, 0.0), (f32::INFINITY, 0.0)] {
        let d = frame_decoded(&frame_bytes(&Frame { yaw, ..frame() })).expect("decodes");
        assert!((d.yaw - wrapped).abs() < 0.01, "yaw {yaw} -> {}", d.yaw);
    }
}

#[test]
fn a_frame_with_nan_travels_as_zero() {
    let f = Frame {
        pos: [f32::NAN, 1.0, 2.0],
        vel: [f32::INFINITY, f32::NEG_INFINITY, f32::NAN],
        hp: f32::NAN,
        ..frame()
    };
    let d = frame_decoded(&frame_bytes(&f)).expect("decodes");
    assert_eq!(d.pos, [0.0, 1.0, 2.0]);
    assert_eq!(d.vel, [32767.0 / VELOCITY_SCALE, -8.0, 0.0]);
    assert_eq!(d.hp, 0.0);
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
                life: 1,
            },
            Outbound::TeleportPlayer {
                event_id: 1,
                pos: [1.0, 2.0, 3.0],
                heading: 0.0,
                area,
                ground: false,
                camera_behind: false,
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
fn world_properties_reject_an_unknown_bit() {
    let all = Outbound::WorldProperties {
        event_id: 1,
        properties: WORLD_PROPERTIES,
    };
    let mut bytes = all.encode();
    assert_eq!(Outbound::decode(&bytes), Some(all));
    bytes[5] = WORLD_PROPERTIES + 1;
    assert_eq!(Outbound::decode(&bytes), None);
}

#[test]
fn world_ceilings_reject_a_height_out_of_range_and_an_unknown_bit() {
    let pkt = |jetpack, aircraft| Outbound::WorldCeilings {
        event_id: 1,
        ceilings: Ceilings { jetpack, aircraft },
    };
    for ok in [pkt(None, None), pkt(Some(0.0), None), pkt(None, Some(MAX_CEILING))] {
        assert_eq!(Outbound::decode(&ok.encode()), Some(ok));
    }
    for bad in [-1.0, MAX_CEILING + 1.0, f32::NAN] {
        assert_eq!(Outbound::decode(&pkt(Some(bad), None).encode()), None);
        assert_eq!(Outbound::decode(&pkt(None, Some(bad)).encode()), None);
    }
    let mut bytes = pkt(None, None).encode();
    bytes[5] = 1 << 2;
    assert_eq!(Outbound::decode(&bytes), None);
}

#[test]
fn a_world_game_speed_out_of_range_is_rejected() {
    let pkt = |speed| Outbound::WorldGameSpeed { event_id: 1, speed };
    for ok in [MIN_GAME_SPEED, 1.0, MAX_GAME_SPEED] {
        assert_eq!(Outbound::decode(&pkt(ok).encode()), Some(pkt(ok)));
    }
    for bad in [
        0.0,
        -1.0,
        MIN_GAME_SPEED - 0.01,
        MAX_GAME_SPEED + 0.01,
        f32::NAN,
        f32::INFINITY,
    ] {
        assert_eq!(Outbound::decode(&pkt(bad).encode()), None, "{bad}");
    }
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
            attacker_kind: 0,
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
            occlusion: 0,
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
            frame: Frame {
                weapon_rev: 0,
                special_rev: 0,
                aim_target: NO_AIM_TARGET,
                physics_rev: 0,
                vital_rev: 0,
                damage_seq: 0,
                ..frame()
            },
        },
        Outbound::PlayerTraits {
            id: 1,
            player_token: 0x99,
            event_id: 5,
            traits: PlayerTraits {
                skin: 9,
                variant: 4321,
                walk_style: 127,
                fight_style: 6,
                headless: true,
                damage_group: 7,
                gravity: 0.004,
                damage_proof: 3,
                ghost: 5,
            },
            relation: Relation { rev: 9, teammate: true },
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
            life: 0xFFFE,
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
            flags: VEHICLE_TUNING_TAXI_LIGHT | VEHICLE_TUNING_NITRO_HOLD,
            nitro: 9,
        },
        Outbound::VehicleTuning {
            event_id: 14,
            vehicle_id: 4,
            components: [0; VEHICLE_COMPONENT_SLOTS],
            paintjob: TUNING_UNSET,
            plate: [0; VEHICLE_PLATE_LEN],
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
        Outbound::SetGhost {
            event_id: 13,
            ghost: GHOST_EVERYONE,
        },
        Outbound::VehicleGhost {
            event_id: 13,
            vehicle_id: 7,
            ghost: None,
        },
        Outbound::SetDamageProof {
            event_id: 13,
            classes: 3,
        },
        Outbound::SetDisabledControls {
            event_id: 13,
            controls: CONTROLS_ALL,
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
    let f = Frame {
        jet_thrust: 0,
        jet_stop: false,
        jet_strafe: 0.0,
        jet_angle: 0.0,
        ..frame()
    };
    let bytes = Outbound::RemotePlayerSync {
        id: 2,
        player_token: 0x77,
        seq: 8,
        frame: f,
    }
    .encode();
    assert_eq!(bytes[0], PKT_REMOTE_PLAYER_SYNC);
    assert_eq!(u32::from_le_bytes(bytes[1..5].try_into().unwrap()), 2); // id
    assert_eq!(u32::from_le_bytes(bytes[5..9].try_into().unwrap()), 0x77); // player_token
    assert_eq!(u32::from_le_bytes(bytes[9..13].try_into().unwrap()), 8); // seq
    assert_eq!(
        bytes.len(),
        13 + Frame::RELAY_MOTION_SIZE,
        "no echoes, no jetpack block"
    );
    assert_eq!(bytes.len(), 52);
    let decoded = Outbound::decode(&bytes);
    let relayed = Frame {
        keys: f.keys & REPLAYED_KEYS,
        weapon_rev: 0,
        special_rev: 0,
        aim_target: NO_AIM_TARGET,
        physics_rev: 0,
        vital_rev: 0,
        damage_seq: 0,
        ..f
    };
    assert_eq!(
        decoded,
        Some(Outbound::RemotePlayerSync {
            id: 2,
            player_token: 0x77,
            seq: 8,
            frame: relayed
        }),
        "the echoes stay at their defaults"
    );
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
        flags: 0,
        nitro: MAX_VEHICLE_NITRO,
    }
    .encode();
    assert!(Outbound::decode(&tuning).is_some());
    assert_eq!(Outbound::decode(&tuning[..tuning.len() - 1]), None, "short");
    // The fields start after id + event_id + vehicle_id; the plate, flags and nitro follow the paintjob.
    let comp = 9;
    let paintjob = comp + VEHICLE_COMPONENT_SLOTS * 2;
    let (plate, flags, nitro) = (
        paintjob + 1,
        paintjob + 1 + VEHICLE_PLATE_LEN,
        paintjob + 2 + VEHICLE_PLATE_LEN,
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
    assert_eq!(broken(flags, 0x04), None, "an unknown flag");
    assert!(broken(flags, VEHICLE_TUNING_TAXI_LIGHT | VEHICLE_TUNING_NITRO_HOLD).is_some());
    assert_eq!(
        broken(nitro, MAX_VEHICLE_NITRO + 1),
        None,
        "nitro past the most charges"
    );
    assert!(broken(paintjob, TUNING_UNSET).is_some());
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
    keys.extend_from_slice(&[b'K', 0, b'G', 0, 0x09, b'J']);
    assert!(Outbound::decode(&keys).is_some());
    assert!(Outbound::decode(&keys[..10]).is_none(), "short");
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
    assert_eq!(bytes.len(), 119);
    assert_eq!(Outbound::decode(&bytes), Some(good));
    assert_eq!(Outbound::decode(&bytes[..118]), None, "short");
    // id, event_id @1, widgets @5, game_hud @7, game_hud_core @9, font @11, size @12, rows @13, styles @14..=17,
    // unit @18, voice place @19, width @20, opacity @24, glow @28, eleven colors @32, eleven places @76, eleven scales @87, the radar's shape @98, frame @99, gradient @100, frame colors @101,
    // the money's face @109, when the HUD shows @110, its arrangement @111, the radar's zoom @112, zoom out @113,
    // rotation @114, the ping column @115, text lengths from @116.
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
    assert_eq!(broken(115, &[2]), None, "ping column not a flag");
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
fn player_list_ping_carries_one_datagram_of_rows_and_decodes_strictly() {
    let full = Outbound::PlayerListPing {
        rows: (0..PLAYER_LIST_PING_MAX_ROWS as u32)
            .map(|id| (id, KEEPALIVE_NO_RTT))
            .collect(),
    };
    let bytes = full.encode();
    assert!(bytes.len() <= RELIABLE_BUNDLE_MAX_LEN, "one game datagram");
    assert_eq!(bytes.len(), 2 + 6 * PLAYER_LIST_PING_MAX_ROWS);
    assert_eq!(full.event_id(), None, "unreliable");
    assert_eq!(Outbound::decode(&bytes), Some(full));

    let one = Outbound::PlayerListPing { rows: vec![(7, 42)] }.encode();
    assert_eq!(one, [0xBE, 1, 7, 0, 0, 0, 42, 0]);
    let with = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut v = one.clone();
        edit(&mut v);
        Outbound::decode(&v)
    };
    assert_eq!(with(&|v| v[1] = 0), None, "no rows");
    assert_eq!(with(&|v| v[1] = 2), None, "fewer rows than the count");
    assert_eq!(with(&|v| v.push(0)), None, "bytes past the rows");
    let mut over = vec![0xBE, PLAYER_LIST_PING_MAX_ROWS as u8 + 1];
    over.resize(2 + 6 * (PLAYER_LIST_PING_MAX_ROWS + 1), 0);
    assert_eq!(Outbound::decode(&over), None, "more rows than a datagram holds");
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
    assert_eq!(bytes.len(), 119 + 3 + 4 + "Сервер".len());

    // The first text's length is at 116, after the fixed part and the id.
    let with = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut v = bytes.clone();
        edit(&mut v);
        Outbound::decode(&v)
    };
    assert_eq!(with(&|v| v.truncate(v.len() - 1)), None, "a text cut short");
    assert_eq!(with(&|v| v.truncate(116)), None, "no texts");
    assert_eq!(with(&|v| v.push(0)), None, "bytes past the texts");
    assert_eq!(
        with(&|v| v[116] = UI_LABEL_LEN as u8),
        None,
        "a length with no room for the NUL"
    );
    assert_eq!(with(&|v| v[117] = b'\n'), None, "a line break");
    assert_eq!(with(&|v| v[117] = 0), None, "a NUL inside the text");
    assert_eq!(with(&|v| v[117] = 0xFF), None, "not UTF-8");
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
    values[11] = 0.5;
    values[13] = 1.0;
    let mask = 1 | 1 << 4 | 1 << 5 | 1 << 11 | 1 << 13;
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
    assert_eq!(bytes.len(), 72);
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
        broken(value(13), &0.5f32.to_le_bytes()),
        None,
        "a flag other than 0 / 1"
    );
    assert_eq!(
        broken(value(11), &5.5f32.to_le_bytes()),
        None,
        "an anim breakout time past 5 s"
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
    assert_eq!(
        broken(value(HANDLING_DRIVE_TYPE), &3.0f32.to_le_bytes()),
        None,
        "a drive type past all wheels"
    );
    assert_eq!(
        broken(value(HANDLING_STEER_REAR_WHEELS), &0.5f32.to_le_bytes()),
        None,
        "half a steering flag"
    );
    assert_eq!(
        broken(value(HANDLING_SUSPENSION_LOWER), &0.295f32.to_le_bytes()),
        None,
        "limits closer than 0.01"
    );
    let mask = |m: u32| m.to_le_bytes();
    let (tuned, _) = tuned_handling();
    let with_force = {
        let mut b = handling.clone();
        b[9..13].copy_from_slice(&mask(tuned | 1 << HANDLING_SUSPENSION_FORCE));
        b[value(HANDLING_SUSPENSION_FORCE)..value(HANDLING_SUSPENSION_FORCE) + 4]
            .copy_from_slice(&0.005f32.to_le_bytes());
        b
    };
    assert_eq!(
        Outbound::decode(&with_force),
        None,
        "a suspension force below 0.01 with a limit"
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
        attach_kind: 0,
        attach_id: 0,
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
fn only_a_world_sound_follows_an_entity_of_a_known_kind() {
    let on = |sound: u16, attach_kind: u8| {
        Outbound::PlaySound {
            event_id: 1,
            sound,
            pos: None,
            attach_kind,
            attach_id: 7,
        }
        .encode()
    };
    for kind in [ATTACH_PLAYER, ATTACH_VEHICLE, ATTACH_OBJECT, ATTACH_ACTOR] {
        assert!(Outbound::decode(&on(1130, kind)).is_some(), "kind {kind}");
    }
    assert_eq!(Outbound::decode(&on(1130, 5)), None, "an unknown kind");
    assert_eq!(Outbound::decode(&on(1057, ATTACH_VEHICLE)), None, "an interface sound");
    assert_eq!(Outbound::decode(&on(1185, ATTACH_VEHICLE)), None, "a music track");
    // pos at 8, attach_kind at 20, attach_id at 21.
    let mut with_point = on(1130, ATTACH_VEHICLE);
    with_point[7] = 1;
    with_point[8..12].copy_from_slice(&10.0f32.to_le_bytes());
    assert_eq!(Outbound::decode(&with_point), None, "a point and an entity");
    let mut stray_id = on(1130, ATTACH_NONE);
    stray_id[21..25].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(Outbound::decode(&stray_id), None, "an id without an entity");
    assert!(WORLD_SOUNDS.windows(2).all(|w| w[0] < w[1]));
    assert!(WORLD_SOUNDS.iter().all(|&s| sound_ok(s)));
}

#[test]
fn a_placed_sound_decodes_only_within_its_limits() {
    let url = AudioSource::url("http://example.com/a.mp3").unwrap();
    let shown = |pos: [f32; 3], attach_kind: u8| {
        Outbound::SoundState {
            event_id: 1,
            sound_id: 3,
            active: true,
            volume: 0.5,
            pos,
            distance: 50.0,
            attach_kind,
            attach_id: if attach_kind == ATTACH_NONE { 0 } else { 7 },
            source: url.clone(),
        }
        .encode()
    };
    assert!(Outbound::decode(&shown([10.0, 20.0, 30.0], ATTACH_NONE)).is_some());
    assert!(Outbound::decode(&shown([0.0, 0.0, 1.0], ATTACH_ACTOR)).is_some());
    assert_eq!(
        Outbound::decode(&shown([1.0e6, 0.0, 0.0], ATTACH_NONE)),
        None,
        "outside the world"
    );
    assert_eq!(
        Outbound::decode(&shown([60.0, 0.0, 0.0], ATTACH_VEHICLE)),
        None,
        "an offset too far"
    );
    assert_eq!(Outbound::decode(&shown([0.0; 3], 5)), None, "an unknown kind");
    // volume at 10, distance at 26, source at 35, its location at 72.
    let packet = shown([10.0, 20.0, 30.0], ATTACH_NONE);
    for volume in [-0.1f32, 1.1, f32::NAN] {
        let mut p = packet.clone();
        p[10..14].copy_from_slice(&volume.to_le_bytes());
        assert_eq!(Outbound::decode(&p), None, "volume {volume}");
    }
    for distance in [0.0f32, 500.5, f32::NAN] {
        let mut p = packet.clone();
        p[26..30].copy_from_slice(&distance.to_le_bytes());
        assert_eq!(Outbound::decode(&p), None, "distance {distance}");
    }
    let mut bad_url = packet.clone();
    bad_url[72..76].copy_from_slice(b"file");
    assert_eq!(Outbound::decode(&bad_url), None);
    let mut file = packet.clone();
    file[35] = AUDIO_SOURCE_FILE;
    assert_eq!(Outbound::decode(&file), None, "a URL is no file path");
    let hidden = Outbound::SoundState {
        event_id: 1,
        sound_id: 3,
        active: false,
        volume: 0.0,
        pos: [0.0; 3],
        distance: 0.0,
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        source: AudioSource::none(),
    };
    assert_eq!(Outbound::decode(&hidden.encode()), Some(hidden));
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
    let url = AudioSource::url("http://example.com/a.mp3").unwrap();
    let at_a_point = Outbound::AudioStreamPlay {
        event_id: 1,
        volume: 0.5,
        at: Some(([10.0, 20.0, 30.0], 50.0)),
        source: url.clone(),
    }
    .encode();
    let everywhere = Outbound::AudioStreamPlay {
        event_id: 1,
        volume: 1.0,
        at: None,
        source: url,
    }
    .encode();
    assert!(Outbound::decode(&at_a_point).is_some());
    assert!(Outbound::decode(&everywhere).is_some());
    // volume at 5, positional at 9, pos at 10, distance at 22, source at 26, name at 27, generation at 59, location at
    // 63.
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
    let mut bad_url = everywhere.clone();
    bad_url[63..67].copy_from_slice(b"file");
    assert_eq!(Outbound::decode(&bad_url), None);
    let mut unterminated = everywhere.clone();
    unterminated[63..].fill(b'a');
    assert_eq!(Outbound::decode(&unterminated), None);
    let mut unknown = everywhere.clone();
    unknown[26] = 2;
    assert_eq!(Outbound::decode(&unknown), None, "an unknown source");
    let mut named_url = everywhere.clone();
    named_url[27] = b'a';
    assert_eq!(Outbound::decode(&named_url), None, "a URL with a resource");

    let file = |path: &str| {
        let mut name = [0u8; RESOURCE_NAME_LEN];
        name[..4].copy_from_slice(b"menu");
        let mut field = [0u8; CLIENT_PATH_LEN];
        field[..path.len()].copy_from_slice(path.as_bytes());
        Outbound::AudioStreamPlay {
            event_id: 1,
            volume: 1.0,
            at: None,
            source: AudioSource::File {
                name,
                generation: 7,
                path: field,
            },
        }
    };
    let ok = file("music/theme.mp3");
    assert_eq!(Outbound::decode(&ok.encode()), Some(ok));
    for path in ["ui/index.html", "theme.ogg", "../theme.mp3", "Theme.mp3"] {
        assert_eq!(Outbound::decode(&file(path).encode()), None, "{path}");
    }
    let mut no_name = file("theme.mp3").encode();
    no_name[27..59].fill(0);
    assert_eq!(Outbound::decode(&no_name), None, "a file of no resource");
    let mut past_the_path = file("theme.mp3").encode();
    past_the_path[63 + CLIENT_PATH_LEN] = b'a';
    assert_eq!(Outbound::decode(&past_the_path), None, "a path past its 96 bytes");
}

#[test]
fn the_steer_bound_has_the_bits_the_client_checks_against() {
    // The client pins the same bits: a frame at the bound passes on both sides.
    assert_eq!(super::super::VEHICLE_MAX_STEER_ANGLE.to_bits(), 0x3FC9_0FDB);
}

#[test]
fn a_studio_reload_of_models_names_a_resource_and_nothing_else() {
    let reload = |target: &str, key: &str, value: StudioValue, rev: u32| Inbound::StudioAction {
        event_id: 1,
        action: STUDIO_RELOAD_MODELS,
        rev,
        target: StudioText::new(target).unwrap(),
        key: StudioText::new(key).unwrap(),
        value,
        models: StudioModels::default(),
        entities: StudioEntities::default(),
        pos: [0.0; 3],
        rot: [0.0; 3],
    };
    let ok = reload("", "model_showcase", StudioValue::None, 0);
    assert_eq!(Inbound::decode(&ok.encode()), Some(ok));
    for bad in [
        reload("", "", StudioValue::None, 0),
        reload("", "Props", StudioValue::None, 0),
        reload("", "a.b", StudioValue::None, 0),
        reload("", &"x".repeat(32), StudioValue::None, 0),
        reload("o1", "props", StudioValue::None, 0),
        reload("", "props", StudioValue::Toggle(true), 0),
        reload("", "props", StudioValue::None, 3),
    ] {
        assert_eq!(Inbound::decode(&bad.encode()), None);
    }
}

#[test]
fn a_studio_area_is_a_rectangle_on_the_ground_within_the_world() {
    let area = |key: &str, pos: [f32; 3], rot: [f32; 3]| Inbound::StudioAction {
        event_id: 1,
        action: STUDIO_PLACE_AREA,
        rev: 0,
        target: StudioText::new("").unwrap(),
        key: StudioText::new(key).unwrap(),
        value: StudioValue::None,
        models: StudioModels::default(),
        entities: StudioEntities::default(),
        pos,
        rot,
    };
    let ok = area("logic:gang_zone", [100.0, -200.0, 0.0], [150.0, -100.0, 0.0]);
    assert_eq!(Inbound::decode(&ok.encode()), Some(ok));
    for bad in [
        area("gang_zone", [100.0, -200.0, 0.0], [150.0, -100.0, 0.0]),
        area("logic:gang_zone", [150.0, -200.0, 0.0], [150.0, -100.0, 0.0]),
        area("logic:gang_zone", [100.0, -100.0, 0.0], [150.0, -200.0, 0.0]),
        area("logic:gang_zone", [100.0, -200.0, 5.0], [150.0, -100.0, 0.0]),
        area("logic:gang_zone", [100.0, -200.0, 0.0], [150.0, -100.0, 5.0]),
        area("logic:gang_zone", [-7000.0, -200.0, 0.0], [150.0, -100.0, 0.0]),
        area("logic:gang_zone", [100.0, -200.0, 0.0], [f32::NAN, -100.0, 0.0]),
    ] {
        assert_eq!(Inbound::decode(&bad.encode()), None);
    }
}

#[test]
fn a_studio_group_selects_distinct_zones_and_nothing_else() {
    let group = |key: &str, value: StudioValue, kind: u8, ids: &[u32]| Inbound::StudioAction {
        event_id: 1,
        action: STUDIO_SELECT_GROUP,
        rev: 0,
        target: StudioText::new("").unwrap(),
        key: StudioText::new(key).unwrap(),
        value,
        models: StudioModels::default(),
        entities: StudioEntities::new(kind, ids).unwrap(),
        pos: [0.0; 3],
        rot: [0.0; 3],
    };
    let all: Vec<u32> = (1..=MAX_STUDIO_GROUP as u32).collect();
    for ok in [
        group("", StudioValue::None, EDIT_KIND_GANG_ZONE, &[3, 7]),
        group("", StudioValue::None, EDIT_KIND_GANG_ZONE, &all),
    ] {
        let bytes = ok.encode();
        assert!(bytes.len() <= RELIABLE_BUNDLE_MAX_LEN, "fits a datagram");
        assert_eq!(Inbound::decode(&bytes), Some(ok));
    }
    for bad in [
        group("", StudioValue::None, EDIT_KIND_GANG_ZONE, &[]),
        group("", StudioValue::None, EDIT_KIND_OBJECT, &[3]),
        group("color", StudioValue::None, EDIT_KIND_GANG_ZONE, &[3]),
        group("", StudioValue::Number(1.0), EDIT_KIND_GANG_ZONE, &[3]),
    ] {
        assert_eq!(Inbound::decode(&bad.encode()), None);
    }
    assert!(
        StudioEntities::new(EDIT_KIND_GANG_ZONE, &[3, 3]).is_none(),
        "an id repeats"
    );
    assert!(
        StudioEntities::new(EDIT_KIND_GANG_ZONE, &[0]).is_none(),
        "no entity has id 0"
    );
    let too_many: Vec<u32> = (1..=MAX_STUDIO_GROUP as u32 + 1).collect();
    assert!(StudioEntities::new(EDIT_KIND_GANG_ZONE, &too_many).is_none());
    // Entities on any other action.
    let mut undo = group("", StudioValue::None, EDIT_KIND_GANG_ZONE, &[3]);
    if let Inbound::StudioAction { action, .. } = &mut undo {
        *action = 0; // undo
    }
    assert_eq!(Inbound::decode(&undo.encode()), None);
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
        entities: StudioEntities::default(),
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

#[test]
fn resource_texture_entries_take_names_of_their_own_length_and_nothing_after_them() {
    let longest = format!("newall4-1_{}", "x".repeat(53));
    let mut body = Vec::new();
    put_resource_texture_entry(&mut body, 1225, 4, "redallu");
    put_resource_texture_entry(&mut body, 6908, 5, &longest);
    let field = |bytes: &[u8]| {
        let mut f = [0u8; RESOURCE_TEXTURES_BODY_LEN];
        f[..bytes.len()].copy_from_slice(bytes);
        f
    };
    assert_eq!(
        resource_texture_entries(2, &field(&body)),
        Some(vec![(1225, 4, "redallu".to_string()), (6908, 5, longest.clone())])
    );
    // One entry fewer leaves the second as bytes after the last.
    assert_eq!(resource_texture_entries(1, &field(&body)), None);
    let mut junk = field(&body);
    junk[body.len()] = 1;
    assert_eq!(resource_texture_entries(2, &junk), None);
    let mut upper = body.clone();
    upper[5] = b'R';
    assert_eq!(resource_texture_entries(2, &field(&upper)), None);
    let mut empty = Vec::new();
    put_resource_texture_entry(&mut empty, 1225, 4, "");
    assert_eq!(resource_texture_entries(1, &field(&empty)), None);
    let mut long = Vec::new();
    put_resource_texture_entry(&mut long, 1225, 4, &"x".repeat(TEXTURE_NAME_LEN));
    assert_eq!(resource_texture_entries(1, &field(&long)), None);
    // An entry whose name would run past the body.
    assert_eq!(resource_texture_entries(1, &[0xC9, 0x04, 0, 0, 9, b'a']), None);
    // A pattern, of one model or of every model of the game.
    let mut patterns = Vec::new();
    put_resource_texture_entry(&mut patterns, 1225, 4, "red*");
    put_resource_texture_entry(&mut patterns, 0, 5, "road?_*");
    assert_eq!(
        resource_texture_entries(2, &field(&patterns)),
        Some(vec![(1225, 4, "red*".to_string()), (0, 5, "road?_*".to_string())])
    );
    let mut bracket = Vec::new();
    put_resource_texture_entry(&mut bracket, 0, 5, "road[1]");
    assert_eq!(resource_texture_entries(1, &field(&bracket)), None);
}

#[test]
fn a_resource_effect_entry_of_every_model_names_a_pattern_and_one_of_no_model_names_nothing() {
    let entry = |model: u16, texture: &str| ResourceEffectEntry {
        effect: 3,
        model,
        texture: texture.to_string(),
        properties: EFFECT_TINT,
        values: EffectValues::default(),
        overlay: None,
    };
    let parse = |e: &ResourceEffectEntry| {
        let mut body = Vec::new();
        put_resource_effect_entry(&mut body, e);
        let mut f = [0u8; RESOURCE_EFFECTS_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        resource_effect_entries(1, &f)
    };
    for ok in [entry(0, ""), entry(0, "*"), entry(0, "road?_*"), entry(1225, "red*")] {
        assert_eq!(parse(&ok), Some(vec![ok.clone()]), "{ok:?}");
    }
    for bad in [entry(1225, ""), entry(0, "Road*"), entry(0, "road[1]")] {
        assert_eq!(parse(&bad), None, "{bad:?}");
    }
}

#[test]
fn a_resource_effect_entry_carries_its_overlay_and_an_overlay_out_of_range_or_without_its_bit_is_rejected() {
    let sticker = |overlay: Option<EffectOverlay>| ResourceEffectEntry {
        effect: 4,
        model: 955,
        texture: "cj_sprunk_dirty".to_string(),
        properties: EFFECT_TINT | if overlay.is_some() { EFFECT_OVERLAY } else { 0 },
        values: EffectValues::default(),
        overlay,
    };
    let body = |entries: &[ResourceEffectEntry]| {
        let mut body = Vec::new();
        for e in entries {
            put_resource_effect_entry(&mut body, e);
        }
        let mut f = [0u8; RESOURCE_EFFECTS_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        f
    };
    let overlay = EffectOverlay {
        image: 9,
        rect: [0.3, 0.3, 0.4, 0.4],
        tint: [0.6, 0.6, 0.6],
    };
    let mut after = sticker(None);
    after.effect = 5;
    let ok = [sticker(Some(overlay)), after];
    assert_eq!(
        resource_effect_entry_len("cj_sprunk_dirty", true),
        resource_effect_entry_len("cj_sprunk_dirty", false) + EFFECT_OVERLAY_LEN
    );
    // The entry after an overlay starts where the overlay's entry ends.
    assert_eq!(resource_effect_entries(2, &body(&ok)), Some(ok.to_vec()));
    for bad in [
        EffectOverlay { image: 0, ..overlay },
        EffectOverlay {
            rect: [-0.1, 0.0, 0.5, 0.5],
            ..overlay
        },
        EffectOverlay {
            rect: [0.0, 0.0, 0.0, 0.5],
            ..overlay
        },
        EffectOverlay {
            rect: [0.0, 0.0, 0.5, 1.5],
            ..overlay
        },
        EffectOverlay {
            tint: [1.5, 0.0, 0.0],
            ..overlay
        },
        EffectOverlay {
            tint: [f32::NAN, 0.0, 0.0],
            ..overlay
        },
    ] {
        assert_eq!(
            resource_effect_entries(1, &body(&[sticker(Some(bad))])),
            None,
            "{bad:?}"
        );
    }
    // An overlay without its property bit reads as the name length and the name, which then do not parse.
    let mut unmarked = sticker(Some(overlay));
    unmarked.properties = EFFECT_TINT;
    assert_eq!(resource_effect_entries(1, &body(&[unmarked])), None);
}

// A car on the road: every block field at its default.
fn car_state() -> VehicleState {
    VehicleState {
        pos: [2452.0, -1676.0, 13.5],
        rot: [0.0, 0.0, 0.5, 0.75],
        move_speed: [0.25, -0.5, 0.125],
        turn_speed: [0.0, 0.0, 0.0625],
        raw_steer: 1.0,
        steer: 0.25,
        gas: -1.0,
        brake: 1.0,
        flags: 0,
        health: 650.5,
        epoch: 2,
        doors: [0; 6],
        lean: 0.0,
        lean_angle: 0.0,
        pedal: 0.0,
        hop: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        throttle: 0.0,
        rotor: 0.0,
        part: 0,
        gear: 0,
        health_rev: 3,
        turret_yaw: 0.0,
        turret_pitch: 0.0,
        rail: 0.0,
        rail_speed: 0.0,
        track: 0,
        rope: 0.0,
        siren_rev: 4,
        nitro: 1.0,
        hydraulics: 0,
        hydraulic_axes: [0; 2],
        pose_rev: 5,
        gear_rev: 6,
        turret_rev: 7,
        part_rev: 8,
        wheels: 0x8F,
    }
}

fn relayed_state_bytes(state: VehicleState) -> Vec<u8> {
    Outbound::RemoteVehicleFrame {
        source_id: 1,
        source_token: 2,
        seq: 3,
        vehicle_id: 4,
        state,
    }
    .encode()
}

#[test]
fn a_car_frame_carries_the_core_alone() {
    let state = car_state();
    let relay = relayed_state_bytes(state);
    assert_eq!(relay.len(), 17 + VehicleState::CORE_SIZE);
    assert_eq!(relay.len(), 59);
    let relayed = VehicleState {
        health_rev: 0,
        siren_rev: 0,
        pose_rev: 0,
        gear_rev: 0,
        turret_rev: 0,
        part_rev: 0,
        wheels: 0,
        ..state
    };
    assert!(
        matches!(Outbound::decode(&relay), Some(Outbound::RemoteVehicleFrame { state, .. }) if state == relayed),
        "the controller's echoes are not relayed"
    );
    let own = Inbound::VehicleFrame {
        seq: 1,
        vehicle_id: 4,
        state,
    }
    .encode();
    assert_eq!(own.len(), 9 + VehicleState::CORE_SIZE + VehicleState::ECHO_SIZE);
    assert_eq!(
        Inbound::decode(&own),
        Some(Inbound::VehicleFrame {
            seq: 1,
            vehicle_id: 4,
            state
        })
    );
}

#[test]
fn each_vehicle_block_travels_only_with_a_field_off_its_default() {
    let core = relayed_state_bytes(car_state()).len();
    let cases: [(&str, VehicleState, usize); 10] = [
        (
            "doors",
            VehicleState {
                doors: [0, 0, 255, 0, 0, 0],
                ..car_state()
            },
            6,
        ),
        (
            "bike",
            VehicleState {
                lean_angle: 0.5,
                ..car_state()
            },
            4,
        ),
        (
            "pedal",
            VehicleState {
                hop: 12.5,
                ..car_state()
            },
            4,
        ),
        (
            "flight",
            VehicleState {
                gear: 255,
                ..car_state()
            },
            11,
        ),
        (
            "part",
            VehicleState {
                part: 5000,
                ..car_state()
            },
            2,
        ),
        (
            "turret",
            VehicleState {
                turret_yaw: -1.25,
                ..car_state()
            },
            4,
        ),
        (
            "train",
            VehicleState {
                track: 3,
                ..car_state()
            },
            7,
        ),
        (
            "rope",
            VehicleState {
                rope: 0.5,
                ..car_state()
            },
            2,
        ),
        (
            "nitro",
            VehicleState {
                nitro: -0.5,
                ..car_state()
            },
            2,
        ),
        (
            "hydraulics",
            VehicleState {
                hydraulic_axes: [0, -128],
                ..car_state()
            },
            6,
        ),
    ];
    for (name, state, size) in cases {
        let bytes = relayed_state_bytes(state);
        assert_eq!(bytes.len(), core + size, "{name}");
        let Some(Outbound::RemoteVehicleFrame { state: decoded, .. }) = Outbound::decode(&bytes) else {
            panic!("{name} decodes");
        };
        let echoes = VehicleState {
            health_rev: 0,
            siren_rev: 0,
            pose_rev: 0,
            gear_rev: 0,
            turret_rev: 0,
            part_rev: 0,
            wheels: 0,
            ..state
        };
        assert_eq!(decoded, echoes, "{name}");
    }
}

#[test]
fn a_vehicle_block_bit_outside_the_defined_ones_drops_the_frame() {
    let bytes = relayed_state_bytes(car_state());
    let blocks_at = bytes.len() - 2;
    for bit in 10..16 {
        let mut bad = bytes.clone();
        bad[blocks_at..].copy_from_slice(&(1u16 << bit).to_le_bytes());
        assert_eq!(Outbound::decode(&bad), None, "bit {bit}");
    }
}

#[test]
fn vehicle_fields_travel_in_their_fixed_point_steps() {
    let state = VehicleState {
        pos: [-6650.0, 6649.999, -199.9],
        rot: [0.3, -0.3, 0.6, 1.0],
        move_speed: [5.0, -0.001, 9.0],
        raw_steer: 0.3,
        gas: -2.0,
        brake: 0.5,
        ..car_state()
    };
    let Some(Outbound::RemoteVehicleFrame { state: d, .. }) = Outbound::decode(&relayed_state_bytes(state)) else {
        panic!("decodes");
    };
    let near = |a: f32, b: f32, step: f32| (a - b).abs() <= step / 2.0 + f32::EPSILON;
    for i in 0..3 {
        assert!(near(d.pos[i], state.pos[i], 1.0 / POSITION_SCALE), "pos {i}");
    }
    assert!(near(d.rot[0], 0.3, 1.0 / UNIT_SCALE));
    assert_eq!(d.rot[3], 32767.0 / UNIT_SCALE, "saturates below 1");
    assert_eq!(d.move_speed[2], 32767.0 / VELOCITY_SCALE, "saturates");
    assert!(near(d.raw_steer, 0.3, 1.0 / INPUT_SCALE));
    assert_eq!(d.gas, -128.0 / INPUT_SCALE, "saturates");
    assert!(near(d.brake, 0.5, 1.0 / BRAKE_SCALE));
    let nan_rail = VehicleState {
        rail: f32::NAN,
        ..car_state()
    };
    assert_eq!(
        Outbound::decode(&relayed_state_bytes(nan_rail)),
        None,
        "a non-finite rail drops the frame"
    );
    let mut nan_health = relayed_state_bytes(car_state());
    nan_health[17 + 9 + 8 + 6 + 6 + 1 + 2 + 1 + 1 + 1..][..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(
        Outbound::decode(&nan_health),
        None,
        "a non-finite health drops the frame"
    );
}

fn relayed_state(state: VehicleState) -> VehicleState {
    let Some(Outbound::RemoteVehicleFrame { state, .. }) = Outbound::decode(&relayed_state_bytes(state)) else {
        panic!("decodes");
    };
    state
}

#[test]
fn a_state_at_its_bounds_passes_after_rounding() {
    use std::f32::consts::FRAC_PI_2;
    // The first component rounds up to 5, which puts the length past 5 on the wire.
    let move_speed = [4.99992, 0.0281, 0.0];
    let len = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    assert!(len(move_speed) <= VEHICLE_MAX_MOVE_SPEED);
    let state = VehicleState {
        move_speed,
        steer: FRAC_PI_2,
        lean_angle: -FRAC_PI_2,
        turret_pitch: FRAC_PI_2,
        ..car_state()
    };
    assert!(vehicle_state_ok(&state));
    let d = relayed_state(state);
    assert!(d.steer > FRAC_PI_2 && d.lean_angle < -FRAC_PI_2 && d.turret_pitch > FRAC_PI_2);
    assert!(len(d.move_speed) > VEHICLE_MAX_MOVE_SPEED);
    assert!(vehicle_state_ok(&d), "a state within the bounds passes after the trip");
    let past = VehicleState {
        steer: FRAC_PI_2 + 1.0 / RADIAN_SCALE,
        ..car_state()
    };
    assert!(!vehicle_state_ok(&relayed_state(past)), "a step past the bound fails");
}

#[test]
fn a_nitro_charge_lit_this_step_still_burns_on_the_wire() {
    // The game lights a charge at -0.000001, under half a step.
    let lit = relayed_state(VehicleState {
        nitro: -0.000001,
        ..car_state()
    });
    assert_eq!(lit.nitro, -1.0 / UNIT_SCALE);
    let refilling = relayed_state(VehicleState {
        nitro: 0.000001,
        ..car_state()
    });
    assert_eq!(refilling.nitro, 0.0);
}

#[test]
fn a_screen_camera_decodes_only_when_placed_within_its_limits_or_taken_back_whole() {
    let camera = |screen: u16, pos: [f32; 3], look_at: [f32; 3], fov: f32| Outbound::ScreenCamera {
        event_id: 1,
        screen,
        active: true,
        pos,
        look_at,
        fov,
    };
    let taken = |pos: [f32; 3], fov: f32| Outbound::ScreenCamera {
        event_id: 1,
        screen: 7,
        active: false,
        pos,
        look_at: [0.0; 3],
        fov,
    };
    let (at, ahead) = ([1.0, 2.0, 3.0], [1.0, 3.0, 3.0]);
    for ok in [
        camera(7, at, ahead, MIN_SCREEN_CAMERA_FOV),
        camera(65535, at, ahead, MAX_SCREEN_CAMERA_FOV),
        camera(7, [MAX_CAMERA_COORD; 3], [-MAX_CAMERA_COORD; 3], 70.0),
        taken([0.0; 3], 0.0),
    ] {
        assert_eq!(Outbound::decode(&ok.encode()), Some(ok.clone()));
    }
    for bad in [
        camera(0, at, ahead, 70.0),
        camera(7, at, ahead, MIN_SCREEN_CAMERA_FOV - 0.01),
        camera(7, at, ahead, MAX_SCREEN_CAMERA_FOV + 0.01),
        camera(7, at, ahead, f32::NAN),
        camera(7, at, at, 70.0),
        camera(7, [f32::INFINITY, 0.0, 0.0], ahead, 70.0),
        camera(7, at, [0.0, MAX_CAMERA_COORD * 2.0, 0.0], 70.0),
        taken(at, 0.0),
        taken([0.0; 3], 70.0),
        taken([-0.0, 0.0, 0.0], 0.0),
    ] {
        assert_eq!(Outbound::decode(&bad.encode()), None, "{bad:?}");
    }
}

#[test]
fn a_shown_extra_is_one_of_six_or_none() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/fixtures/protocol/vehicle_sync.bin");
    let mut bytes = std::fs::read(fixture).expect("fixture");
    let last = bytes.len() - 2;
    for (extra, shown) in [
        (VEHICLE_MAX_EXTRA, Some(Some(VEHICLE_MAX_EXTRA))),
        (VEHICLE_NO_EXTRA, Some(None)),
    ] {
        bytes[last] = extra;
        let variant = match Outbound::decode(&bytes) {
            Some(Outbound::VehicleSync { variant, .. }) => Some(variant[1]),
            _ => None,
        };
        assert_eq!(variant, shown, "extra {extra}");
    }
    bytes[last] = VEHICLE_MAX_EXTRA + 1;
    assert_eq!(Outbound::decode(&bytes), None);
}

#[test]
fn a_vehicle_gravity_past_the_strongest_or_beside_the_worlds_drops_the_packet() {
    let packet = |set: u8, gravity: [f32; 3]| {
        let mut bytes = Outbound::VehicleGravity {
            event_id: 42,
            vehicle_id: 7,
            gravity: Some(gravity),
        }
        .encode();
        bytes[9] = set;
        Outbound::decode(&bytes)
    };
    assert!(packet(1, [0.0, 0.0, MAX_GRAVITY]).is_some());
    assert!(packet(1, [MAX_GRAVITY / 3f32.sqrt(); 3]).is_some());
    assert_eq!(packet(1, [0.08, 0.0, 0.08]), None);
    assert_eq!(packet(1, [0.100005, 0.0, 0.0]), None);
    assert_eq!(packet(1, [f32::NAN, 0.0, 0.0]), None);
    assert!(packet(0, [0.0; 3]).is_some());
    assert_eq!(packet(0, [0.0, 0.008, 0.0]), None);
    assert_eq!(packet(2, [0.0, 0.008, 0.0]), None);
}

#[test]
fn a_dirt_level_past_the_dirtiest_drops_the_packet() {
    for name in ["vehicle_sync", "vehicle_dirt"] {
        let fixture = format!("{}/docs/fixtures/protocol/{name}.bin", env!("CARGO_MANIFEST_DIR"));
        let mut bytes = std::fs::read(fixture).expect("fixture");
        let last = bytes.len() - 1;
        bytes[last] = MAX_VEHICLE_DIRT;
        assert!(Outbound::decode(&bytes).is_some(), "{name}");
        bytes[last] = MAX_VEHICLE_DIRT + 1;
        assert_eq!(Outbound::decode(&bytes), None, "{name}");
        assert_eq!(Outbound::decode(&bytes[..last]), None, "{name} short");
    }
}

#[test]
fn voice_policy_occlusion_past_full_strength_is_malformed() {
    let policy = |occlusion| {
        Outbound::VoicePolicy {
            event_id: 9,
            may_transmit: true,
            occlusion,
        }
        .encode()
    };
    assert!(Outbound::decode(&policy(MAX_VOICE_OCCLUSION)).is_some());
    let mut past = policy(MAX_VOICE_OCCLUSION);
    past[6] = MAX_VOICE_OCCLUSION + 1; // id + event_id + may_transmit, then the occlusion
    assert_eq!(Outbound::decode(&past), None);
}

#[test]
fn a_redirect_offer_decodes_only_a_host_a_port_and_a_password_the_server_could_send() {
    let offer = |host: &str, port: u16, password: &[u8]| {
        let mut host_field = Box::new([0u8; REDIRECT_HOST_LEN]);
        host_field[..host.len()].copy_from_slice(host.as_bytes());
        let mut password_field = [0u8; MAX_PASSWORD_BYTES];
        password_field[..password.len()].copy_from_slice(password);
        Outbound::RedirectOffer {
            event_id: 1,
            redirect_id: 2,
            host: host_field,
            port,
            password: password_field,
        }
        .encode()
    };
    for (host, password) in [
        ("", &b""[..]),
        ("203.0.113.7", b"pw"),
        ("hub.example.net", "пароль".as_bytes()),
    ] {
        assert!(Outbound::decode(&offer(host, 7777, password)).is_some(), "{host}");
    }
    assert_eq!(
        Outbound::decode(&offer(&"a".repeat(64), 7777, b"")),
        None,
        "a label over 63 bytes"
    );
    for host in ["a..b", "-a.net", "a-.net", "a b", "a_b", "[::1]", "a/b"] {
        assert_eq!(Outbound::decode(&offer(host, 7777, b"")), None, "{host}");
    }
    assert_eq!(Outbound::decode(&offer("a", 0, b"")), None, "port 0");
    assert_eq!(Outbound::decode(&offer("a", 1, b"a\tb")), None, "a control character");
    assert_eq!(Outbound::decode(&offer("a", 1, &[0xFF])), None, "not UTF-8");
    let mut tail = offer("a", 1, b"");
    tail[9 + 5] = b'b';
    assert_eq!(Outbound::decode(&tail), None, "a host byte after the padding");
    let mut tail = offer("a", 1, b"p");
    tail[9 + REDIRECT_HOST_LEN + 2 + 3] = b'q';
    assert_eq!(Outbound::decode(&tail), None, "a password byte after the padding");
    let bytes = offer("a", 1, b"");
    assert_eq!(bytes.len(), 9 + REDIRECT_HOST_LEN + 2 + MAX_PASSWORD_BYTES);
    assert_eq!(Outbound::decode(&bytes[..bytes.len() - 1]), None, "short");
}

#[test]
fn an_entity_edit_carries_points_only_in_a_part_that_fits_their_list() {
    let edit = |points| Inbound::EntityEdit {
        event_id: 7,
        action: EDIT_COMMIT,
        kind: EDIT_KIND_COLSHAPE,
        id: 9,
        rev: 3,
        pos: [0.0, 0.0, 5.0],
        rot: [0.0, 0.0, 9.0],
        points,
    };
    let part = [[1.0, 2.0]; COLSHAPE_PART_POINTS];
    let good = edit(EditPoints::new(256, 128, &part).expect("the last part of the most points"));
    assert_eq!(Inbound::decode(&good.encode()), Some(good));
    for (name, points, first, count) in [
        ("a first without points", 0, 1, 0),
        ("a part without points", 0, 0, 1),
        ("two points", 2, 0, 2),
        ("past the most points", 257, 0, 1),
        ("an empty part", 3, 0, 0),
        ("past the list", 3, 1, 3),
        ("a part over the limit", 256, 0, 129),
    ] {
        assert_eq!(EditPoints::new(points, first, &vec![[0.0; 2]; count]), None, "{name}");
        // The same on the wire: the bytes of a valid edit with the three fields and the part replaced.
        let mut bytes = edit(EditPoints::default()).encode();
        bytes.truncate(bytes.len() - 5);
        bytes.extend_from_slice(&points.to_le_bytes());
        bytes.extend_from_slice(&first.to_le_bytes());
        bytes.push(count as u8);
        bytes.extend(std::iter::repeat_n(0u8, count * 8));
        assert_eq!(Inbound::decode(&bytes), None, "{name} on the wire");
    }
    let mut short = good.encode();
    short.pop();
    assert_eq!(Inbound::decode(&short), None, "a point cut short");
    let points = EditPoints::new(3, 0, &[[1.0, 2.0]; 3]).expect("a whole polygon");
    for (name, action, kind) in [
        ("a selection", EDIT_SELECT, EDIT_KIND_COLSHAPE),
        ("a pick", EDIT_PICK, EDIT_KIND_COLSHAPE),
        ("an object's commit", EDIT_COMMIT, EDIT_KIND_OBJECT),
    ] {
        let other = Inbound::EntityEdit {
            event_id: 7,
            action,
            kind,
            id: 9,
            rev: 3,
            pos: [0.0, 0.0, 5.0],
            rot: [0.0, 0.0, 9.0],
            points,
        };
        assert_eq!(Inbound::decode(&other.encode()), None, "points on {name}");
    }
}

#[test]
fn a_colshape_shape_carries_a_polygons_points_in_parts_and_nothing_else_does() {
    let shape =
        |form, a: [f32; 3], b: [f32; 3], points: u16, first: u16, part: Vec<[f32; 2]>| Outbound::ColshapeShape {
            event_id: 5,
            colshape_id: 9,
            active: true,
            form,
            a,
            b,
            rev: 3,
            points,
            first,
            part,
        };
    let (floor, roof) = ([0.0, 0.0, 5.0], [0.0, 0.0, 9.0]);
    let good = shape(COLSHAPE_POLYGON, floor, roof, 130, 128, vec![[1.0, 2.0], [3.0, 2.0]]);
    assert_eq!(Outbound::decode(&good.encode()), Some(good));
    let refused = [
        (
            "points on a sphere",
            shape(COLSHAPE_SPHERE, [1.0; 3], [2.0, 0.0, 0.0], 3, 0, vec![[0.0; 2]; 3]),
        ),
        (
            "a polygon without points",
            shape(COLSHAPE_POLYGON, floor, roof, 0, 0, Vec::new()),
        ),
        (
            "a roof under the floor",
            shape(COLSHAPE_POLYGON, roof, floor, 3, 0, vec![[0.0; 2]; 3]),
        ),
        (
            "a floor off its axis",
            shape(COLSHAPE_POLYGON, [1.0, 0.0, 5.0], roof, 3, 0, vec![[0.0; 2]; 3]),
        ),
        (
            "past the list",
            shape(COLSHAPE_POLYGON, floor, roof, 3, 2, vec![[0.0; 2]; 2]),
        ),
        (
            "past the most points",
            shape(COLSHAPE_POLYGON, floor, roof, 257, 0, vec![[0.0; 2]; 3]),
        ),
        (
            "a part over the limit",
            shape(COLSHAPE_POLYGON, floor, roof, 256, 0, vec![[0.0; 2]; 129]),
        ),
        (
            "a point outside the world",
            shape(COLSHAPE_POLYGON, floor, roof, 3, 0, vec![[7000.0, 0.0]; 3]),
        ),
        (
            "a NaN point",
            shape(COLSHAPE_POLYGON, floor, roof, 3, 0, vec![[f32::NAN, 0.0]; 3]),
        ),
    ];
    for (name, packet) in refused {
        assert_eq!(Outbound::decode(&packet.encode()), None, "{name}");
    }
    let mut short = shape(COLSHAPE_POLYGON, floor, roof, 3, 0, vec![[0.0; 2]; 3]).encode();
    short.pop();
    assert_eq!(Outbound::decode(&short), None, "a point cut short");
}

#[test]
fn traffic_lights_reject_unknown_codes_half_a_cycle_and_a_phase_past_the_cycle() {
    let good = Outbound::TrafficLights {
        event_id: 1,
        lights: TrafficLights::Cycle,
        phase_ms: TRAFFIC_CYCLE_MS - 1,
    }
    .encode();
    assert!(Outbound::decode(&good).is_some());
    let with = |at: usize, value: &[u8]| {
        let mut bytes = good.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        Outbound::decode(&bytes)
    };
    assert!(with(5, &[2, 2, 2]).is_some());
    assert_eq!(with(5, &[6, 6, 6]), None, "an unknown code");
    assert_eq!(with(5, &[2, 2, 1]), None, "no pedestrian light is yellow");
    assert_eq!(with(5, &[2]), None, "one way fixed, the other on the cycle");
    assert_eq!(with(5, &[2, 2]), None, "the ways fixed, the pedestrians on the cycle");
    assert_eq!(with(8, &TRAFFIC_CYCLE_MS.to_le_bytes()), None);
}
