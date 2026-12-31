use super::*;

// The Rust codec is canonical: `gen_golden_fixtures` writes the committed .bin files, and every other codec (the
// client's, the launcher's) checks itself against the same files. `golden_fixtures_match` then locks the wire format:
// any encoder drift fails until the fixtures are consciously re-blessed.

const FIX_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/fixtures/protocol");

fn audio_url(url: &str) -> AudioSource {
    AudioSource::url(url).unwrap()
}

// The single canonical frame baked into the sync fixtures (other codecs' tests build the same value). Every value sits on
// its fixed-point step, so the fixtures decode back to it.
fn canon_frame() -> Frame {
    Frame {
        pos: [1.5, -2.5, 3.5],
        yaw: 90.0,
        keys: 0x0002_0155,
        ducked: true,
        cam: [0.5, -0.25, 0.75],
        vel: [1.0, 2.0, 2.0],
        move_state: 6,
        on_ground: true,
        hp: 75.0,
        armor: 50.0,
        alive: true,
        weapon: 30,
        state: 0,
        clip: 24,
        total: 287,
        cam_yaw: std::f32::consts::FRAC_PI_4,
        weapon_rev: 3,
        parachute_stage: 2,
        paused: true,
        on_fire: true,
        special_action: SPECIAL_ACTION_JETPACK,
        special_rev: 0x0201,
        jet_thrust: 1,
        jet_stop: false,
        jet_strafe: 0.25,
        jet_angle: -0.5,
        special_uses: 3,
        aim_target: 0x0102,
        physics_rev: 0x0403,
        carrier: Some(Carrier {
            kind: CarrierKind::Vehicle { carriage: 2 },
            id: 0x0E0D_0C0B,
            offset: [-0.5, 7.25, 3.125],
        }),
        vital_rev: 0x0605,
        damage_seq: 0x0A09_0807,
    }
}

// The canonical frame as a relay carries it: the owner's echoes are not on the wire, and of the keys only the replayed
// ones.
fn canon_relayed_frame() -> Frame {
    Frame {
        keys: canon_frame().keys & REPLAYED_KEYS,
        weapon_rev: 0,
        special_rev: 0,
        aim_target: NO_AIM_TARGET,
        physics_rev: 0,
        vital_rev: 0,
        damage_seq: 0,
        ..canon_frame()
    }
}

// The canonical vehicle state baked into the vehicle-frame fixtures (other codecs' tests build the same value). Every
// block travels, and every value sits on its fixed-point step.
fn canon_vehicle_state() -> VehicleState {
    VehicleState {
        pos: [2452.0, -1676.0, 13.5],
        rot: [0.0, 0.0, 0.5, 0.75],
        move_speed: [0.25, -0.5, 0.125],
        turn_speed: [0.0, 0.0, 0.0625],
        raw_steer: -1.0,
        steer: 0.25,
        gas: 1.0,
        brake: 0.0,
        flags: VEHICLE_FLAG_HANDBRAKE,
        health: 650.5,
        epoch: 2,
        doors: [0, 255, 128, 0, 64, 0],
        lean: -0.75,
        lean_angle: 0.375,
        pedal: 5.25,
        hop: 12.5,
        yaw: -0.25,
        pitch: 0.5,
        roll: -1.0,
        throttle: 0.75,
        rotor: 0.21875,
        part: 3000,
        gear: 200,
        health_rev: 0x0109,
        turret_yaw: -1.25,
        turret_pitch: 0.125,
        rail: 1234.5,
        rail_speed: -0.375,
        track: 2,
        rope: 0.4375,
        siren_rev: 0x0A0B,
        nitro: -0.5,
        hydraulics: 502,
        hydraulic_axes: [-128, 128],
        pose_rev: 0x0D0E,
        gear_rev: 0x1011,
        turret_rev: 0x1213,
        part_rev: 0x1415,
        wheels: 0x8B,
    }
}

// The canonical vehicle state as a relay carries it: the controller's echoes are not on the wire.
fn canon_relayed_vehicle_state() -> VehicleState {
    VehicleState {
        health_rev: 0,
        siren_rev: 0,
        pose_rev: 0,
        gear_rev: 0,
        turret_rev: 0,
        part_rev: 0,
        wheels: 0,
        ..canon_vehicle_state()
    }
}

// The canonical damage status baked into the damage fixtures (other codecs' tests build the same value).
fn canon_damage() -> VehicleDamageStatus {
    VehicleDamageStatus {
        panels: 0x0300_2010,
        doors: [0, 1, 2, 3, 4, 0],
        lights: 0x0000_0005,
        wheels: [0, 1, 2, 0],
    }
}

// The connection binding the proofs of `client_hello` cover, and the server key they are made for: Ed25519 is
// deterministic, so the client's and the launcher's tests make the same bytes from these values.
const GOLDEN_BINDING: [u8; 32] = [0x5A; 32];
const GOLDEN_SEED: [u8; 32] = [0x42; 32];
// The seed of the player's credential key in `client_hello`: the launcher's test signs the same proof
// (launcher/src-tauri/src/credential.rs).
const GOLDEN_CREDENTIAL_SEED: [u8; 32] = [0x33; 32];

fn golden_credential() -> crate::protocol::HelloCredential {
    use ed25519_dalek::{Signer, SigningKey};
    let signer = SigningKey::from_bytes(&GOLDEN_CREDENTIAL_SEED);
    let server = crate::identity::Identity::from_seed(GOLDEN_SEED).public_key();
    crate::protocol::HelloCredential {
        key: signer.verifying_key().to_bytes(),
        proof: signer
            .sign(&crate::protocol::credential_message(&server, &GOLDEN_BINDING))
            .to_bytes(),
    }
}

fn golden_server_hello() -> Outbound {
    Outbound::ServerHello {
        version: PROTOCOL_VERSION,
        id: 7,
        token: 0x1122_3344_5566_7788,
        player_token: 0x11223344,
        time_hours: 12,
        time_minutes: 0,
        weather: 1,
        driveby_intervals: [0; DRIVEBY_WEAPON_COUNT],
        garage_doors: (1 << 7) | (1 << 49),
        client_files_port: 23278,
        control_port: 23279,
        auth_pending: true,
        voice: true,
    }
}

fn golden_connect_reject() -> Outbound {
    Outbound::ConnectReject {
        reason: ConnectRefusal::Banned,
        text: padded(b"Cheating"),
        ban_seconds: 0x0102_0304,
    }
}

fn inbound_fixtures() -> Vec<(&'static str, Inbound)> {
    vec![
        (
            "client_hello",
            Inbound::ClientHello {
                version: PROTOCOL_VERSION,
                name: name("darkstussy"),
                // The proof of the password below for the key of GOLDEN_SEED and GOLDEN_BINDING: a client makes the
                // same bytes from these values.
                password_proof: password_proof(
                    &password_key(
                        "пароль".as_bytes(),
                        &crate::identity::Identity::from_seed(GOLDEN_SEED).public_key(),
                    ),
                    &crate::identity::Identity::from_seed(GOLDEN_SEED).public_key(),
                    &GOLDEN_BINDING,
                ),
                credential: golden_credential(),
            },
        ),
        (
            "player_sync",
            Inbound::PlayerSync {
                seq: 42,
                frame: canon_frame(),
            },
        ),
        (
            "client_chat",
            Inbound::ClientChat {
                event_id: 42,
                text: chat("gg wp"),
            },
        ),
        ("client_ack", Inbound::ClientAck { ack: 42 }),
        (
            "weapon_shot",
            Inbound::WeaponShot {
                order: 42,
                weapon: 24,
                start: [1.5, -2.5, 3.5],
                end: [10.0, -20.0, 5.0],
                props_rev: 7,
                hit: ShotHit::Vehicle { id: 9, epoch: 2 },
            },
        ),
        (
            "weapon_shot_object",
            Inbound::WeaponShot {
                order: 42,
                weapon: 24,
                start: [1.5, -2.5, 3.5],
                end: [10.0, -20.0, 5.0],
                props_rev: 7,
                hit: ShotHit::Object { id: 11 },
            },
        ),
        (
            "vehicle_shot",
            Inbound::VehicleShot {
                order: 42,
                vehicle_id: 9,
                count: 1,
                rays: [([1.5, -2.5, 3.5], [10.0, -20.0, 5.0]), ([0.0; 3], [0.0; 3])],
                props_rev: 7,
            },
        ),
        (
            "projectile_create",
            Inbound::ProjectileCreate {
                event_id: 7,
                seen_event: 5,
                weapon: 19,
                origin: [1.5, -2.5, 3.5],
                velocity: [0.87, -0.12, 0.34],
                forward: [0.6, -0.8, 0.0],
                from_vehicle: true,
                target: Some((12, 3)),
            },
        ),
        ("satchel_detonate", Inbound::SatchelDetonate { event_id: 8 }),
        (
            "stealth_kill_request",
            Inbound::StealthKillRequest {
                event_id: 9,
                target_id: 3,
                target_token: 0x55667788,
            },
        ),
        (
            "damage_report",
            Inbound::DamageReport(DamageReportBody {
                damage_seq: 7,
                attacker_id: 3,
                attacker_token: 0x55667788,
                shot_order: 42,
                weapon: 24,
                body_part: 3,
                requested_damage: 23.1,
                applied_hp_delta: -23.1,
                applied_armor_delta: -10.0,
                hp_after: 76.9,
                armor_after: 40.0,
                vital_rev: 0x0102,
                attacker_kind: 0,
            }),
        ),
        (
            "lethal_damage_report",
            Inbound::LethalDamageReport {
                event_id: 9,
                report: DamageReportBody {
                    damage_seq: 8,
                    attacker_id: 3,
                    attacker_token: 0x55667788,
                    shot_order: 0,
                    weapon: 51,
                    body_part: 3,
                    requested_damage: 82.5,
                    applied_hp_delta: -76.9,
                    applied_armor_delta: 0.0,
                    hp_after: 0.0,
                    armor_after: 0.0,
                    vital_rev: 0x0304,
                    attacker_kind: 0,
                },
            },
        ),
        (
            "damage_report_actor",
            Inbound::DamageReport(DamageReportBody {
                damage_seq: 11,
                attacker_id: 9,
                attacker_token: 0,
                shot_order: 0,
                weapon: 24,
                body_part: 3,
                requested_damage: 140.0,
                applied_hp_delta: -46.2,
                applied_armor_delta: 0.0,
                hp_after: 53.8,
                armor_after: 0.0,
                vital_rev: 0x0102,
                attacker_kind: DAMAGE_ATTACKER_ACTOR,
            }),
        ),
        (
            "actor_damage",
            Inbound::ActorDamage {
                actor_id: 9,
                shot_order: 42,
                weapon: 24,
                body_part: 3,
                amount: 46.2,
            },
        ),
        ("respawn_request", Inbound::RespawnRequest),
        ("request_spawn", Inbound::RequestSpawn),
        (
            "pickup_touch",
            Inbound::PickupTouch {
                event_id: 42,
                pickup_id: 7,
            },
        ),
        (
            "vehicle_enter",
            Inbound::VehicleEnter {
                event_id: 42,
                vehicle_id: 7,
                seat: 2,
            },
        ),
        (
            "vehicle_exit",
            Inbound::VehicleExit {
                event_id: 42,
                vehicle_id: 7,
            },
        ),
        (
            "vehicle_explode",
            Inbound::VehicleExplode {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                cause: VEHICLE_DEATH_EXPLODED,
                attacker: Some((3, 0x55667788)),
            },
        ),
        (
            "vehicle_damage",
            Inbound::VehicleDamage {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                status: canon_damage(),
                damage_rev: 0x020B,
            },
        ),
        (
            "action_input",
            Inbound::ActionInput {
                event_id: 42,
                action_id: 7,
                pressed: true,
            },
        ),
        (
            "dialog_response",
            Inbound::DialogResponse {
                event_id: 42,
                dialog_id: 7,
                rev: 2,
                button: 1,
                item: 3,
                text: {
                    let mut f = [0u8; DIALOG_INPUT_LEN];
                    f[..5].copy_from_slice(b"hello");
                    f
                },
            },
        ),
        (
            "offer_response",
            Inbound::OfferResponse {
                event_id: 42,
                offer_id: 9,
                accept: 1,
            },
        ),
        (
            "redirect_response",
            Inbound::RedirectResponse {
                event_id: 42,
                redirect_id: 3,
                accept: 1,
            },
        ),
        (
            "entity_edit",
            Inbound::EntityEdit {
                event_id: 7,
                action: EDIT_COMMIT,
                kind: EDIT_KIND_VEHICLE,
                id: 9,
                rev: 3,
                pos: [1.0, 2.0, 3.0],
                rot: [10.0, 20.0, 30.0],
                points: EditPoints::default(),
            },
        ),
        (
            "entity_edit_polygon",
            Inbound::EntityEdit {
                event_id: 8,
                action: EDIT_COMMIT,
                kind: EDIT_KIND_COLSHAPE,
                id: 9,
                rev: 3,
                pos: [0.0, 0.0, 5.0],
                rot: [0.0, 0.0, 15.0],
                points: EditPoints::new(130, 128, &[[10.0, -20.0], [30.0, -20.5]]).expect("a last part"),
            },
        ),
        (
            "studio_action",
            Inbound::StudioAction {
                event_id: 7,
                action: STUDIO_SET_FIELD,
                rev: 4,
                target: StudioText::new("o12").unwrap(),
                key: StudioText::new("x").unwrap(),
                value: StudioValue::Number(1.5),
                models: StudioModels::default(),
                entities: StudioEntities::default(),
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
        ),
        (
            "edit_camera",
            Inbound::EditCamera {
                seq: 7,
                pos: [1.0, 2.0, 3.0],
                front: [0.0, 1.0, 0.0],
            },
        ),
        (
            "menu_input",
            Inbound::MenuInput {
                event_id: 42,
                menu_id: 9,
                action: MENU_INPUT_SELECT,
                item: 3,
            },
        ),
        (
            "dialog_form_response",
            Inbound::DialogFormResponse {
                event_id: 42,
                dialog_id: 7,
                button: 0,
                count: 2,
                values: {
                    let mut f = [0u8; DIALOG_FORM_VALUES_LEN];
                    f[..4].copy_from_slice(&[FORM_FIELD_CHECKBOX, 1, FORM_FIELD_SELECT, 1]);
                    f
                },
            },
        ),
        (
            "vehicle_control",
            Inbound::VehicleControl {
                event_id: 42,
                vehicle_id: 7,
                control: VEHICLE_CONTROL_LIGHTS,
                value: true,
            },
        ),
        (
            "vehicle_remote_exit",
            Inbound::VehicleRemoteExit {
                event_id: 42,
                vehicle_id: 7,
            },
        ),
        (
            "vehicle_remote_enter",
            Inbound::VehicleRemoteEnter {
                event_id: 42,
                vehicle_id: 7,
            },
        ),
        (
            "vehicle_tow",
            Inbound::VehicleTow {
                event_id: 42,
                trailer: (7, 2),
                tractor: Some((9, 1)),
            },
        ),
        (
            "vehicle_winch",
            Inbound::VehicleWinch {
                event_id: 42,
                vehicle: (7, 2),
                heli: Some((9, 1)),
            },
        ),
        (
            "vehicle_frame",
            Inbound::VehicleFrame {
                seq: 9,
                vehicle_id: 7,
                state: canon_vehicle_state(),
            },
        ),
        (
            "client_command",
            Inbound::ClientCommand {
                event_id: 42,
                text: chat("where"),
            },
        ),
        (
            "death_report",
            Inbound::DeathReport {
                event_id: 42,
                weapon: 24,
                anim_group: 0,
                anim: 24,
            },
        ),
        (
            "player_waypoint",
            Inbound::PlayerWaypoint {
                event_id: 42,
                active: 1,
                pos: [1234.5, -1750.25],
            },
        ),
        ("player_list_shown", Inbound::PlayerListShown { event_id: 42, rows: 23 }),
        (
            "water_applied",
            Inbound::WaterApplied {
                event_id: 42,
                level_event: 7,
            },
        ),
        (
            "view_status",
            Inbound::ViewStatus {
                event_id: 42,
                view_id: 9,
                status: VIEW_STATUS_INTEGRITY,
            },
        ),
        (
            "auth_assertion",
            Inbound::AuthAssertion {
                event_id: 42,
                len: 11,
                jwt: {
                    let mut f = [0u8; AUTH_ASSERTION_LEN];
                    f[..11].copy_from_slice(b"eyJh.eyJi.c");
                    f
                },
            },
        ),
        (
            "view_action",
            Inbound::ViewAction {
                event_id: 42,
                view_id: 9,
                revision: 3,
                action: {
                    let mut f = [0u8; VIEW_NAME_LEN];
                    f[..4].copy_from_slice(b"move");
                    f
                },
                count: 3,
                fields: {
                    let mut f = [0u8; VIEW_FIELDS_LEN];
                    // id = 7 (number), on = true (boolean), name = "ab" (string).
                    let mut body = vec![2, b'i', b'd', VIEW_FIELD_NUMBER];
                    body.extend_from_slice(&7.0f64.to_le_bytes());
                    body.extend_from_slice(&[2, b'o', b'n', VIEW_FIELD_BOOLEAN, 1]);
                    body.extend_from_slice(&[4, b'n', b'a', b'm', b'e', VIEW_FIELD_STRING, 2, b'a', b'b']);
                    f[..body.len()].copy_from_slice(&body);
                    f
                },
            },
        ),
        ("client_pong", Inbound::ClientPong { nonce: 0xA1B2_C3D4 }),
    ]
}

fn view_resource_name() -> [u8; RESOURCE_NAME_LEN] {
    let mut f = [0u8; RESOURCE_NAME_LEN];
    f[..6].copy_from_slice(b"ui_map");
    f
}

fn outbound_fixtures() -> Vec<(&'static str, Outbound)> {
    vec![
        (
            "resource_files",
            Outbound::ResourceFiles {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                files: 9,
                size: 9 * CLIENT_FILE_ENTRY_LEN as u32,
                sha256: [0xAB; CLIENT_FILE_HASH_LEN],
            },
        ),
        (
            "resource_models",
            Outbound::ResourceModels {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                total: 130,
                first: 128,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_resource_model_entry(&mut body, 1194, 3095, 2, 1308);
                    put_resource_model_entry(&mut body, 15065, 1271, 300, 0);
                    let mut f = [0u8; RESOURCE_MODELS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "resource_textures",
            Outbound::ResourceTextures {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                total: 30,
                first: 26,
                count: 4,
                entries: {
                    let mut body = Vec::new();
                    put_resource_texture_entry(&mut body, 1225, 4, "redallu");
                    put_resource_texture_entry(&mut body, 492, 5, "sabre92interior128");
                    put_resource_texture_entry(&mut body, 2700, TEXTURE_SCREEN | 1, "cj_tv_screen");
                    put_resource_texture_entry(&mut body, 0, 6, "road?_*");
                    let mut f = [0u8; RESOURCE_TEXTURES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "resource_looks",
            Outbound::ResourceLooks {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                models: {
                    let mut bits = [0u8; RESOURCE_LOOKS_BITS_LEN];
                    bits[0] = 0b0000_0101;
                    bits[16] = 0b1000_0000;
                    Box::new(bits)
                },
                textures: {
                    let mut bits = [0u8; RESOURCE_LOOKS_BITS_LEN];
                    bits[3] = 0b0000_0010;
                    Box::new(bits)
                },
                effects: {
                    let mut bits = [0u8; RESOURCE_LOOKS_EFFECT_BITS_LEN];
                    bits[1] = 0b0001_0000;
                    Box::new(bits)
                },
            },
        ),
        (
            "resource_effects",
            Outbound::ResourceEffects {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                total: 5,
                first: 2,
                count: 3,
                entries: {
                    let mut body = Vec::new();
                    put_resource_effect_entry(
                        &mut body,
                        &ResourceEffectEntry {
                            effect: 12,
                            model: 0,
                            texture: "*".into(),
                            properties: EFFECT_TINT,
                            values: EffectValues {
                                tint: [0.5, 0.5, 0.75, 1.0],
                                ..EffectValues::default()
                            },
                            overlay: None,
                        },
                    );
                    put_resource_effect_entry(
                        &mut body,
                        &ResourceEffectEntry {
                            effect: 11,
                            model: 1225,
                            texture: "redallu".into(),
                            properties: EFFECT_TINT | EFFECT_GLOW | EFFECT_OVERLAY,
                            values: EffectValues {
                                tint: [1.0, 0.25, 0.25, 1.0],
                                glow: [1.0, 0.5, 0.0],
                                glow_strength: 4.0,
                                ..EffectValues::default()
                            },
                            overlay: Some(EffectOverlay {
                                image: 7,
                                rect: [0.25, 0.125, 0.5, 0.75],
                                tint: [0.5, 0.75, 1.0],
                            }),
                        },
                    );
                    put_resource_effect_entry(
                        &mut body,
                        &ResourceEffectEntry {
                            effect: 65535,
                            model: 0,
                            texture: String::new(),
                            properties: EFFECT_SCROLL | EFFECT_UV_SCALE,
                            values: EffectValues {
                                scroll: [0.0, -0.5],
                                uv_scale: 2.0,
                                ..EffectValues::default()
                            },
                            overlay: None,
                        },
                    );
                    let mut f = [0u8; RESOURCE_EFFECTS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "effect_values",
            Outbound::EffectValues {
                event_id: 9,
                effect: 11,
                from: EffectValues {
                    tint: [0.75, 0.375, 0.625, 1.0],
                    glow: [1.0, 0.5, 0.0],
                    glow_strength: 2.0,
                    ..EffectValues::default()
                },
                to: EffectValues {
                    tint: [0.5, 0.5, 1.0, 1.0],
                    glow: [1.0, 0.5, 0.0],
                    glow_strength: 0.0,
                    ..EffectValues::default()
                },
                duration_ms: [1500, 0, 1500, 0, 0, 0, 0],
                moves: [3, 0, 3, 0, 0, 0, 0],
            },
        ),
        (
            "resource_clothes",
            Outbound::ResourceClothes {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                total: 2,
                first: 0,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_resource_clothing_entry(&mut body, 1024, 0, 6);
                    put_resource_clothing_entry(&mut body, 1025, 16, 7);
                    let mut f = [0u8; RESOURCE_CLOTHES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "resource_images",
            Outbound::ResourceImages {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                total: 258,
                first: 256,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_resource_image_entry(&mut body, 7, 8);
                    put_resource_image_entry(&mut body, 65535, 2047);
                    let mut f = [0u8; RESOURCE_IMAGES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "resource_screens",
            Outbound::ResourceScreens {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
                total: 12,
                first: 10,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_resource_screen_entry(&mut body, 9, 512, 256, Some("screens/board.html"));
                    put_resource_screen_entry(&mut body, 65534, 1024, 1024, None);
                    let mut f = [0u8; RESOURCE_SCREENS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "screen_camera",
            Outbound::ScreenCamera {
                event_id: 10,
                screen: 65534,
                active: true,
                pos: [1544.5, -1675.25, 13.5],
                look_at: [1560.0, -1675.25, 10.0],
                fov: 60.0,
            },
        ),
        (
            "screen_data",
            Outbound::ScreenData {
                event_id: 9,
                screen: 9,
                topic: {
                    let mut t = [0u8; VIEW_NAME_LEN];
                    t[..6].copy_from_slice(b"scores");
                    t
                },
                part: 0,
                parts: 1,
                len: 16,
                data: {
                    let mut d = [0u8; VIEW_DATA_LEN];
                    d[..16].copy_from_slice(br#"{"leader":"Ann"}"#);
                    Box::new(d)
                },
            },
        ),
        (
            "resource_hud",
            Outbound::ResourceHud {
                event_id: 11,
                name: view_resource_name(),
                generation: 3,
                page: {
                    let mut p = [0u8; CLIENT_PATH_LEN];
                    p[..11].copy_from_slice(b"ui/hud.html");
                    p
                },
                flags: HUD_FLAG_CHAT,
            },
        ),
        (
            "hud_data",
            Outbound::HudData {
                event_id: 12,
                name: view_resource_name(),
                topic: {
                    let mut t = [0u8; VIEW_NAME_LEN];
                    t[..5].copy_from_slice(b"money");
                    t
                },
                part: 0,
                parts: 1,
                len: 15,
                data: {
                    let mut d = [0u8; VIEW_DATA_LEN];
                    d[..15].copy_from_slice(br#"{"money":12500}"#);
                    Box::new(d)
                },
            },
        ),
        (
            "entity_textures",
            Outbound::EntityTextures {
                event_id: 6,
                kind: ENTITY_VEHICLE,
                id: 24,
                player_token: 0,
                count: 3,
                entries: {
                    let mut body = Vec::new();
                    put_entity_texture_entry(&mut body, 7, TEXTURE_TARGET_PAINTJOB, "");
                    put_entity_texture_entry(&mut body, 8, TEXTURE_TARGET_NAME, "sabre92interior128");
                    put_entity_texture_entry(&mut body, 9, TEXTURE_TARGET_MATERIAL, "Seats");
                    let mut f = [0u8; ENTITY_TEXTURES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "entity_textures_object",
            Outbound::EntityTextures {
                event_id: 6,
                kind: ENTITY_OBJECT,
                id: 77,
                player_token: 0,
                count: 1,
                entries: {
                    let mut body = Vec::new();
                    put_entity_texture_entry(&mut body, 9, TEXTURE_TARGET_NAME, "cj_tv_screen");
                    let mut f = [0u8; ENTITY_TEXTURES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "entity_effects",
            Outbound::EntityEffects {
                event_id: 6,
                kind: ENTITY_ACTOR,
                id: 3,
                player_token: 0,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_entity_texture_entry(&mut body, 11, TEXTURE_TARGET_NAME, "bfori_clothes");
                    put_entity_texture_entry(&mut body, 12, TEXTURE_TARGET_MATERIAL, "Glass");
                    let mut f = [0u8; ENTITY_TEXTURES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "resource_animations",
            Outbound::ResourceAnimations {
                event_id: 7,
                name: view_resource_name(),
                generation: 3,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_resource_animation_entry(&mut body, 1, 4, "dances");
                    put_resource_animation_entry(&mut body, 65535, 2047, "walk_styles");
                    let mut f = [0u8; RESOURCE_ANIMATIONS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "animation_replacements",
            Outbound::AnimationReplacements {
                event_id: 8,
                kind: ENTITY_PLAYER,
                id: 3,
                player_token: 9,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_animation_replacement_entry(&mut body, "ped", "walk_civi", 1, 0);
                    put_animation_replacement_entry(&mut body, "ped", "IDLE_stance", 65535, 255);
                    let mut f = [0u8; ANIMATION_REPLACEMENTS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "model_draw_distances",
            Outbound::ModelDrawDistances {
                event_id: 6,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_model_draw_distance_entry(&mut body, 3095, 600.0);
                    put_model_draw_distance_entry(&mut body, 18_001, GAME_DRAW_DISTANCE);
                    let mut f = [0u8; MODEL_DRAW_DISTANCES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "model_hours",
            Outbound::ModelHours {
                event_id: 6,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    put_model_hours_entry(&mut body, 5465, 0, 24);
                    put_model_hours_entry(&mut body, 18_001, GAME_MODEL_HOURS, GAME_MODEL_HOURS);
                    let mut f = [0u8; MODEL_HOURS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "model_physics",
            Outbound::ModelPhysics {
                event_id: 6,
                count: 2,
                entries: {
                    let mut body = Vec::new();
                    let mut barrel = ModelPhysics::default();
                    barrel.values[MODEL_PHYSICS_MASS] = Some(20.0);
                    barrel.values[4] = Some(80.0);
                    put_model_physics_entry(&mut body, 1225, &barrel);
                    let lamp = ModelPhysics {
                        fixed: true,
                        ..ModelPhysics::default()
                    };
                    put_model_physics_entry(&mut body, 1226, &lamp);
                    let mut f = [0u8; MODEL_PHYSICS_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "surface_properties",
            Outbound::SurfaceProperties {
                event_id: 7,
                count: 3,
                entries: {
                    let mut body = Vec::new();
                    // Icy tarmac, wood that bullets pass without a mark, a fence that holds them.
                    let ice = SurfaceProperties {
                        wet_grip: Some(-100),
                        adhesion: Some(5),
                        skidmarks: Some(0),
                        ..SurfaceProperties::default()
                    };
                    put_surface_properties_entry(&mut body, 1, &ice);
                    let ghost = SurfaceProperties {
                        bullet_effect: Some(0),
                        switches: [Some(true), Some(true), None, Some(false)],
                        ..SurfaceProperties::default()
                    };
                    put_surface_properties_entry(&mut body, 43, &ghost);
                    let fence = SurfaceProperties {
                        switches: [Some(false), None, None, None],
                        ..SurfaceProperties::default()
                    };
                    put_surface_properties_entry(&mut body, 55, &fence);
                    let mut f = [0u8; SURFACE_PROPERTIES_BODY_LEN];
                    f[..body.len()].copy_from_slice(&body);
                    Box::new(f)
                },
            },
        ),
        (
            "resource_remove",
            Outbound::ResourceRemove {
                event_id: 5,
                name: view_resource_name(),
                generation: 3,
            },
        ),
        (
            "view_open",
            Outbound::ViewOpen {
                event_id: 5,
                view_id: 9,
                name: view_resource_name(),
                generation: 3,
                entry: {
                    let mut f = [0u8; CLIENT_PATH_LEN];
                    f[..10].copy_from_slice(b"index.html");
                    f
                },
                input: VIEW_INPUT_REGIONS,
                flags: 0,
                origins: {
                    let mut f = [0u8; VIEW_ORIGINS_LEN];
                    let text = b"https://auth.example.com\nhttp://127.0.0.1:8080";
                    f[..text.len()].copy_from_slice(text);
                    Box::new(f)
                },
            },
        ),
        (
            "view_close",
            Outbound::ViewClose {
                event_id: 5,
                view_id: 9,
            },
        ),
        (
            "set_waypoint",
            Outbound::SetWaypoint {
                event_id: 5,
                active: true,
                pos: [1234.5, -1750.25],
            },
        ),
        (
            "view_data",
            Outbound::ViewData {
                event_id: 5,
                view_id: 9,
                revision: 3,
                topic: {
                    let mut f = [0u8; VIEW_NAME_LEN];
                    f[..4].copy_from_slice(b"tree");
                    f
                },
                part: 1,
                parts: 2,
                len: 7,
                data: {
                    let mut f = [0u8; VIEW_DATA_LEN];
                    f[..7].copy_from_slice(b"{\"a\":1}");
                    Box::new(f)
                },
            },
        ),
        (
            "server_keepalive",
            Outbound::ServerKeepalive {
                nonce: 0xA1B2_C3D4,
                rtt_ms: 87,
            },
        ),
        ("server_hello", golden_server_hello()),
        ("join_queued", Outbound::JoinQueued { ahead: 0x0123 }),
        (
            "spawn_player",
            Outbound::SpawnPlayer {
                spawn: [2498.6, -1668.4, 13.3],
                heading: 0.0,
                area: 4,
                skin: 9,
                variant: 7,
            },
        ),
        (
            "remote_player_sync",
            Outbound::RemotePlayerSync {
                id: 7,
                player_token: 0x11223344,
                seq: 42,
                frame: canon_relayed_frame(),
            },
        ),
        (
            "player_traits",
            Outbound::PlayerTraits {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                traits: PlayerTraits {
                    skin: 9,
                    variant: 7,
                    walk_style: 127, // blindman
                    fight_style: 6,  // kung fu
                    headless: true,
                    damage_group: 7,
                    gravity: 0.004,
                    damage_proof: 1, // from players
                    ghost: 5,
                },
                relation: Relation { rev: 9, teammate: true },
            },
        ),
        (
            "player_leave",
            Outbound::PlayerLeave {
                id: 7,
                player_token: 0x11223344,
            },
        ),
        (
            "player_stream_out",
            Outbound::PlayerStreamOut {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                last_seq: 0x01020304,
                last_shot_order: 0x05060708,
            },
        ),
        (
            "chat_message",
            Outbound::ChatMessage {
                id: 7,
                event_id: 42,
                name: name("darkstussy"),
                color: 0xFF8000,
                text: Box::new(chat("gg wp")),
            },
        ),
        ("server_ack", Outbound::ServerAck { ack: 42 }),
        (
            "remote_weapon_shot",
            Outbound::RemoteWeaponShot {
                id: 7,
                player_token: 0x11223344,
                order: 42,
                weapon: 24,
                start: [1.5, -2.5, 3.5],
                end: [10.0, -20.0, 5.0],
                props_rev: 7,
                relation: Relation::default(),
                rewind: Some(ShotRewind::Body([1.25, -2.25, 3.25])),
            },
        ),
        (
            "remote_vehicle_shot",
            Outbound::RemoteVehicleShot {
                id: 7,
                player_token: 0x11223344,
                order: 42,
                vehicle_id: 9,
                count: 2,
                rays: [
                    ([1.5, -2.5, 3.5], [10.0, -20.0, 5.0]),
                    ([2.5, -2.5, 3.5], [11.0, -20.0, 5.0]),
                ],
                props_rev: 7,
                relation: Relation::default(),
                rewind: Some(ShotRewind::Vehicle {
                    id: 3,
                    epoch: 2,
                    pos: [2452.0, -1676.0, 13.5],
                    rot: [0.0, 0.0, 0.6, 0.8],
                }),
            },
        ),
        (
            "remote_projectile_create",
            Outbound::RemoteProjectileCreate {
                id: 7,
                player_token: 0x11223344,
                event_id: 9,
                weapon: 19,
                origin: [1.5, -2.5, 3.5],
                velocity: [0.87, -0.12, 0.34],
                forward: [0.6, -0.8, 0.0],
                launcher: Some((4, 2)),
                target: Some((12, 3)),
                relation: Relation { rev: 9, teammate: true },
            },
        ),
        (
            "remote_satchel_detonate",
            Outbound::RemoteSatchelDetonate {
                id: 7,
                player_token: 0x11223344,
                event_id: 10,
                relation: Relation { rev: 9, teammate: true },
            },
        ),
        (
            "remote_stealth_kill",
            Outbound::RemoteStealthKill {
                attacker_id: 2,
                attacker_token: 0x11223344,
                victim_id: 7,
                victim_token: 0x55667788,
                event_id: 11,
            },
        ),
        (
            "respawn_player",
            Outbound::RespawnPlayer {
                spawn: [1.5, -2.5, 3.5],
                heading: 1.25,
                area: 18,
                life: 3,
            },
        ),
        (
            "player_skills",
            Outbound::PlayerSkills {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                skills: [200, 210, 220, 230, 240, 250, 260, 270, 280, 290, 999],
            },
        ),
        ("set_wanted", Outbound::SetWanted { event_id: 42, level: 4 }),
        (
            "pickup_sync",
            Outbound::PickupSync {
                event_id: 42,
                pickup_id: 7,
                active: true,
                model: 1212,
                pos: [1.5, -2.5, 3.5],
                scale: 0.5,
                highlight: false,
                rev: 9,
            },
        ),
        (
            "vehicle_sync",
            Outbound::VehicleSync {
                event_id: 42,
                vehicle_id: 7,
                active: true,
                model: 411,
                pos: [1.5, -2.5, 3.5],
                moved: true,
                heading: 90.0,
                colors: [3, 126],
                health: 650.5,
                wrecked: true,
                drowned: true,
                epoch: 2,
                damage: canon_damage(),
                params: VEHICLE_PARAM_ENGINE | VEHICLE_PARAM_LOCKED | VEHICLE_PARAM_HAS_SIREN,
                doors: 0b10_0001,
                relay_seq: 0x55667788,
                health_rev: 0x0109,
                damage_rev: 0x020B,
                tractor: Some(9),
                lifter: Some(11),
                train_clockwise: false,
                train_derailed: false,
                train_derailable: false,
                part: 0x09C4,
                gear: VEHICLE_GEAR_UP | 0x30,
                turret: [-1.25, 0.125],
                siren_rev: 0x0C0D,
                pose_rev: 0x0F10,
                gear_rev: 0x1112,
                turret_rev: 0x1314,
                part_rev: 0x1516,
                variant: [Some(2), None],
                dirt: 9,
            },
        ),
        (
            "vehicle_occupancy",
            Outbound::VehicleOccupancy {
                event_id: 42,
                vehicle_id: 7,
                player_id: 3,
                player_token: 0x55667788,
                seat: 1,
                kind: OCCUPANCY_ENTER,
            },
        ),
        (
            "remote_vehicle_frame",
            Outbound::RemoteVehicleFrame {
                source_id: 3,
                source_token: 0x55667788,
                seq: 9,
                vehicle_id: 7,
                state: canon_relayed_vehicle_state(),
            },
        ),
        (
            "vehicle_syncer",
            Outbound::VehicleSyncer {
                event_id: 42,
                vehicle_id: 7,
                active: true,
            },
        ),
        (
            "vehicle_death",
            Outbound::VehicleDeath {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                cause: VEHICLE_DEATH_EXPLODED,
                killer: Some((3, 0x55667788)),
            },
        ),
        (
            "remote_vehicle_damage",
            Outbound::RemoteVehicleDamage {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                status: canon_damage(),
                damage_rev: 0x020B,
            },
        ),
        (
            "vehicle_health",
            Outbound::VehicleHealth {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                health: 650.5,
                health_rev: 0x0109,
            },
        ),
        (
            "vehicle_trailer",
            Outbound::VehicleTrailer {
                event_id: 42,
                trailer_id: 7,
                tractor: Some(9),
                place: true,
            },
        ),
        (
            "vehicle_lift",
            Outbound::VehicleLift {
                event_id: 42,
                vehicle_id: 7,
                heli: Some(9),
            },
        ),
        (
            "train_state",
            Outbound::TrainState {
                event_id: 42,
                vehicle_id: 7,
                clockwise: true,
                derailed: false,
                derailable: false,
                speed: Some(0.625),
            },
        ),
        (
            "vehicle_remote",
            Outbound::VehicleRemote {
                event_id: 42,
                vehicle_id: Some(7),
                detonation: true,
            },
        ),
        (
            "vehicle_params",
            Outbound::VehicleParams {
                event_id: 42,
                vehicle_id: 7,
                params: VEHICLE_PARAM_ENGINE
                    | VEHICLE_PARAM_LIGHTS
                    | VEHICLE_PARAM_ALARM
                    | VEHICLE_PARAM_HAS_SIREN
                    | VEHICLE_PARAM_DAMAGE_PROOF,
                doors: 0b00_0011,
                doors_set: 0b00_0010,
                siren_rev: 0x0E0F,
            },
        ),
        (
            "vehicle_moving_parts",
            Outbound::VehicleMovingParts {
                event_id: 42,
                vehicle_id: 7,
                relay_seq: 0x0102_0304,
                gear: VEHICLE_GEAR_UP | 0x30,
                turret: [-1.25, 0.125],
                part: 0x09C4,
                gear_rev: 0x1112,
                turret_rev: 0x1314,
                part_rev: 0x1516,
            },
        ),
        ("connect_reject", golden_connect_reject()),
        ("auth_accepted", Outbound::AuthAccepted { event_id: 42 }),
        (
            "kick_notify",
            Outbound::KickNotify {
                reason: reason("kicked by operator"),
            },
        ),
        (
            "redirect_offer",
            Outbound::RedirectOffer {
                event_id: 42,
                redirect_id: 3,
                host: Box::new(fixed("play.example.net")),
                port: 7778,
                password: fixed("hunter2"),
            },
        ),
        (
            "teleport_player",
            Outbound::TeleportPlayer {
                event_id: 42,
                pos: [1.5, -2.5, 3.5],
                heading: 1.25,
                area: 18,
                ground: true,
                camera_behind: false,
            },
        ),
        (
            "teleport_player_entrance",
            Outbound::TeleportPlayer {
                event_id: 43,
                pos: [1.5, -2.5, 3.5],
                heading: 90.0,
                area: 18,
                ground: false,
                camera_behind: true,
            },
        ),
        (
            "give_weapon",
            Outbound::GiveWeapon {
                event_id: 42,
                weapon_type: 24,
                ammo: 200,
                set_as_current: true,
                rev: 9,
            },
        ),
        (
            "give_health",
            Outbound::GiveHealth {
                event_id: 42,
                amount: 50.0,
                max: 100.0,
                rev: 0x0102,
            },
        ),
        (
            "give_armor",
            Outbound::GiveArmor {
                event_id: 42,
                amount: 25.0,
                max: 100.0,
                rev: 0x0102,
            },
        ),
        (
            "server_message",
            Outbound::ServerMessage {
                event_id: 42,
                text: Box::new(chat("pos: 1.5, -2.5, 3.5")),
                segment_count: 2,
                segments: {
                    let mut s = [ChatSegment::default(); CHAT_SEGMENTS];
                    s[0] = ChatSegment {
                        end: 5,
                        color: 0x60A0FF,
                    };
                    s[1] = ChatSegment {
                        end: 19,
                        color: CHAT_COLOR_DEFAULT,
                    };
                    s
                },
            },
        ),
        (
            "player_wasted",
            Outbound::PlayerWasted {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                weapon: 24,
                anim_group: 0,
                anim: 24,
            },
        ),
        (
            "player_spawned",
            Outbound::PlayerSpawned {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                spawn: [1.5, -2.5, 3.5],
                heading: 1.25,
                sync_seq: 0x0102_0304,
            },
        ),
        (
            "set_health",
            Outbound::SetHealth {
                event_id: 42,
                value: 50.0,
                rev: 0x0304,
            },
        ),
        (
            "set_armor",
            Outbound::SetArmor {
                event_id: 42,
                value: 0.0,
                rev: 0x0304,
            },
        ),
        (
            "set_skin",
            Outbound::SetSkin {
                event_id: 42,
                model: 9,
                variant: 7,
            },
        ),
        (
            "set_time",
            Outbound::SetTime {
                event_id: 42,
                hours: 23,
                minutes: 59,
            },
        ),
        (
            "set_weather",
            Outbound::SetWeather {
                event_id: 42,
                weather: 8,
            },
        ),
        (
            "run_clock",
            Outbound::RunClock {
                event_id: 42,
                hours: 6,
                minutes: 30,
                minute_ms: 1000,
            },
        ),
        (
            "driveby_intervals",
            Outbound::DriveByIntervals {
                event_id: 42,
                intervals: [30, 0, 794, 0, 0, 0, 0, 0, 0, 120, 0, 5000],
            },
        ),
        (
            "damage_multipliers",
            Outbound::DamageMultipliers {
                event_id: 42,
                multipliers: [
                    1.0, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0,
                    10.0, 0.25,
                ],
            },
        ),
        (
            "garage_doors",
            Outbound::GarageDoors {
                event_id: 42,
                open: (1 << 3) | (1 << 33),
            },
        ),
        (
            "vehicle_tuning",
            Outbound::VehicleTuning {
                event_id: 42,
                vehicle_id: 7,
                components: tuned_components(),
                paintjob: 1,
                plate: *b"GROVE 4L",
                flags: VEHICLE_TUNING_TAXI_LIGHT,
                nitro: 10,
            },
        ),
        (
            "vehicle_handling",
            Outbound::VehicleHandling {
                event_id: 42,
                vehicle_id: 7,
                mask: tuned_handling().0,
                values: tuned_handling().1,
            },
        ),
        (
            "vehicle_transform",
            Outbound::VehicleTransform {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                relay_seq: 0x55667788,
                pose_rev: 0x0F10,
                flags: VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT | VEHICLE_TRANSFORM_FROZEN,
                pos: [1.5, -2.5, 3.5],
                rot: [0.0, 0.0, 0.5, 0.75],
                move_speed: [0.0; 3],
                turn_speed: [0.0; 3],
                rail: 0.0,
                track: 0,
                interior: 0,
            },
        ),
        (
            "vehicle_transform_rail",
            Outbound::VehicleTransform {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                relay_seq: 0x55667788,
                pose_rev: 0x0F10,
                flags: VEHICLE_TRANSFORM_RAIL,
                pos: [0.0; 3],
                rot: [0.0; 4],
                move_speed: [0.0; 3],
                turn_speed: [0.0; 3],
                rail: 1234.5,
                track: 2,
                interior: 0,
            },
        ),
        (
            "vehicle_transform_interior",
            Outbound::VehicleTransform {
                event_id: 42,
                vehicle_id: 7,
                epoch: 2,
                relay_seq: 0x55667788,
                pose_rev: 0x0F10,
                flags: VEHICLE_TRANSFORM_POS
                    | VEHICLE_TRANSFORM_ROT
                    | VEHICLE_TRANSFORM_FROZEN
                    | VEHICLE_TRANSFORM_INTERIOR,
                pos: [1.5, -2.5, 3.5],
                rot: [0.0, 0.0, 0.5, 0.75],
                move_speed: [0.0; 3],
                turn_speed: [0.0; 3],
                rail: 0.0,
                track: 0,
                interior: 3,
            },
        ),
        (
            "vehicle_colors",
            Outbound::VehicleColors {
                event_id: 42,
                vehicle_id: 7,
                colors: [3, 126],
            },
        ),
        (
            "vehicle_ghost",
            Outbound::VehicleGhost {
                event_id: 42,
                vehicle_id: 7,
                ghost: Some(5),
            },
        ),
        (
            "vehicle_dirt",
            Outbound::VehicleDirt {
                event_id: 42,
                vehicle_id: 7,
                dirt: 12,
            },
        ),
        (
            "vehicle_gravity",
            Outbound::VehicleGravity {
                event_id: 42,
                vehicle_id: 7,
                gravity: Some([0.0, 0.008, 0.0]),
            },
        ),
        (
            "vehicle_gravity_world",
            Outbound::VehicleGravity {
                event_id: 42,
                vehicle_id: 7,
                gravity: None,
            },
        ),
        (
            "take_weapon",
            Outbound::TakeWeapon {
                event_id: 42,
                weapon_type: 24,
                rev: 9,
            },
        ),
        (
            "set_weapon_ammo",
            Outbound::SetWeaponAmmo {
                event_id: 42,
                weapon_type: 24,
                ammo: 500,
                clip: 7, // an explicit ammo-in-clip (AMMO_CLIP_UNSET when unspecified)
                rev: 9,
            },
        ),
        ("clear_weapons", Outbound::ClearWeapons { event_id: 42, rev: 9 }),
        (
            "weapon_glitches",
            Outbound::WeaponGlitches {
                event_id: 42,
                allowed: GLITCH_QUICK_RELOAD,
            },
        ),
        (
            "reload_weapon",
            Outbound::ReloadWeapon {
                event_id: 42,
                weapon_type: 24,
            },
        ),
        (
            "set_armed_weapon",
            Outbound::SetArmedWeapon {
                event_id: 42,
                weapon_type: 24,
                rev: 9,
            },
        ),
        (
            "set_money",
            Outbound::SetMoney {
                event_id: 42,
                amount: 1_337_000,
            },
        ),
        (
            "apply_animation",
            Outbound::ApplyAnimation {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                lib: padded(b"DANCING"),
                name: padded(b"DAN_Down_A"),
                delta: 4.1,
                flags: 0b11_0001, // loop + dont_interrupt + retain_state
                time: 0,
                speed: 1.5,
                elapsed_ms: 2500, // a late-join replay stamp (0 on a fresh apply)
            },
        ),
        (
            "clear_animations",
            Outbound::ClearAnimations {
                id: 7,
                player_token: 0x11223344,
                event_id: 43,
            },
        ),
        (
            "set_animation_progress",
            Outbound::SetAnimationProgress {
                id: 7,
                player_token: 0x11223344,
                event_id: 44,
                progress: 0.75,
            },
        ),
        (
            "set_animation_speed",
            Outbound::SetAnimationSpeed {
                id: 7,
                player_token: 0x11223344,
                event_id: 45,
                speed: 0.5,
            },
        ),
        (
            "set_walking_style",
            Outbound::SetWalkingStyle {
                event_id: 42,
                style: 127, // blindman
            },
        ),
        (
            "set_fighting_style",
            Outbound::SetFightingStyle {
                event_id: 42,
                style: 6, // kung fu
            },
        ),
        (
            "set_headless",
            Outbound::SetHeadless {
                event_id: 42,
                headless: true,
            },
        ),
        ("set_ghost", Outbound::SetGhost { event_id: 42, ghost: 5 }),
        (
            "set_damage_proof",
            Outbound::SetDamageProof {
                event_id: 42,
                classes: 3, // players and environment
            },
        ),
        (
            "set_disabled_controls",
            Outbound::SetDisabledControls {
                event_id: 42,
                controls: CONTROL_FIRE | CONTROL_AIM | CONTROL_ENTER_EXIT,
            },
        ),
        (
            "player_nametag",
            Outbound::PlayerNametag {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                shown: true,
                distance: 45.5,
                text: {
                    let mut f = [0u8; NAMETAG_TEXT_LEN];
                    f[..3].copy_from_slice(b"Nyx");
                    f
                },
                color: 0x112233,
                name: name("Иван_Иванов"),
            },
        ),
        (
            "player_chat_bubble",
            Outbound::PlayerChatBubble {
                id: 7,
                player_token: 0x11223344,
                event_id: 42,
                time_ms: 5000,
                distance: 45.5,
                color: 0x112233,
                text: {
                    let mut f = [0u8; CHAT_BUBBLE_TEXT_LEN];
                    f[..3].copy_from_slice(b"Nyx");
                    Box::new(f)
                },
            },
        ),
        (
            "player_list_entry",
            Outbound::PlayerListEntry {
                id: 7,
                event_id: 42,
                listed: true,
                name: {
                    let mut f = [0u8; NAME_LEN];
                    f[..3].copy_from_slice(b"Nyx");
                    f
                },
                color: 0x112233,
            },
        ),
        (
            "player_list_ping",
            Outbound::PlayerListPing {
                rows: vec![(7, 42), (12, KEEPALIVE_NO_RTT)],
            },
        ),
        (
            "set_frozen",
            Outbound::SetFrozen {
                event_id: 42,
                frozen: true,
            },
        ),
        (
            "set_camera",
            Outbound::SetCamera {
                event_id: 42,
                mode: 1,
                pos: [1.0, 2.0, 3.0],
                look_at: [4.0, 5.0, 6.0],
                transition_ms: 1500,
                target: Some((7, 8)),
                prev_action: 9,
                next_action: 10,
            },
        ),
        (
            "set_on_fire",
            Outbound::SetOnFire {
                event_id: 42,
                on_fire: true,
            },
        ),
        (
            "set_special_action",
            Outbound::SetSpecialAction {
                event_id: 42,
                action: SPECIAL_ACTION_JETPACK,
                rev: 7,
            },
        ),
        (
            "set_velocity",
            Outbound::SetVelocity {
                event_id: 42,
                vel: [0.25, -0.5, 1.0],
                life: 3,
                rev: 7,
            },
        ),
        (
            "set_gravity",
            Outbound::SetGravity {
                event_id: 42,
                gravity: -0.004,
                rev: 8,
            },
        ),
        (
            "set_drunk_level",
            Outbound::SetDrunkLevel {
                event_id: 42,
                level: 200,
            },
        ),
        (
            "set_player_stats",
            Outbound::SetPlayerStats {
                event_id: 42,
                stamina: 250,
                lung_capacity: 1000,
            },
        ),
        (
            "set_world_bounds",
            Outbound::SetWorldBounds {
                event_id: 42,
                bounds: Some(([-100.5, 200.0], [300.0, 400.25])),
            },
        ),
        (
            "set_world_bounds_off",
            Outbound::SetWorldBounds {
                event_id: 42,
                bounds: None,
            },
        ),
        (
            "play_sound",
            Outbound::PlaySound {
                event_id: 42,
                sound: 1057,
                pos: Some([1.5, -2.25, 3.0]),
                attach_kind: 0,
                attach_id: 0,
            },
        ),
        (
            "play_sound_interface",
            Outbound::PlaySound {
                event_id: 42,
                sound: 1185,
                pos: None,
                attach_kind: 0,
                attach_id: 0,
            },
        ),
        (
            "play_sound_on_vehicle",
            Outbound::PlaySound {
                event_id: 42,
                sound: 1130,
                pos: None,
                attach_kind: 2,
                attach_id: 7,
            },
        ),
        (
            "audio_stream_play",
            Outbound::AudioStreamPlay {
                event_id: 42,
                volume: 0.5,
                at: Some(([1.5, -2.25, 3.0], 40.0)),
                source: audio_url("https://radio.example.com:8443/live.mp3?bitrate=128"),
            },
        ),
        (
            "audio_stream_play_file",
            Outbound::AudioStreamPlay {
                event_id: 42,
                volume: 0.75,
                at: None,
                source: AudioSource::file("menu", 3, "music/theme.mp3").unwrap(),
            },
        ),
        (
            "audio_stream_play_everywhere",
            Outbound::AudioStreamPlay {
                event_id: 42,
                volume: 1.0,
                at: None,
                source: audio_url("http://93.184.216.34/stream"),
            },
        ),
        ("audio_stream_stop", Outbound::AudioStreamStop { event_id: 42 }),
        (
            "sound_state",
            Outbound::SoundState {
                event_id: 42,
                sound_id: 9,
                active: true,
                volume: 0.5,
                pos: [0.0, 0.5, 1.0],
                distance: 40.0,
                attach_kind: 2,
                attach_id: 7,
                source: audio_url("https://radio.example.com/live.mp3"),
            },
        ),
        (
            "sound_state_hide",
            Outbound::SoundState {
                event_id: 42,
                sound_id: 9,
                active: false,
                volume: 0.0,
                pos: [0.0; 3],
                distance: 0.0,
                attach_kind: 0,
                attach_id: 0,
                source: AudioSource::none(),
            },
        ),
        (
            "create_explosion",
            Outbound::CreateExplosion {
                event_id: 42,
                pos: [1.5, -2.25, 3.0],
                kind: 2,
                creator: Some((7, 0xDEAD_BEEF)),
                relation: Relation { rev: 9, teammate: true },
            },
        ),
        (
            "create_projectile",
            Outbound::CreateProjectile {
                event_id: 42,
                weapon: 20,
                origin: [1.5, -2.25, 30.0],
                velocity: [0.0, 0.2, 0.0],
                forward: [0.0, 1.0, 0.0],
                creator: Some((7, 0xDEAD_BEEF)),
                target: Some((12, 3)),
                relation: Relation { rev: 9, teammate: true },
            },
        ),
        (
            "detonate_satchels",
            Outbound::DetonateSatchels {
                event_id: 42,
                through_event: 17,
            },
        ),
        (
            "destroy_satchels",
            Outbound::DestroySatchels {
                event_id: 42,
                from_event: 5,
                through_event: 17,
            },
        ),
        ("scope_changed", Outbound::ScopeChanged { event_id: 42 }),
        (
            "create_fire",
            Outbound::CreateFire {
                event_id: 42,
                pos: [1.5, -2.25, 3.0],
                size: 1.75,
                creator: Some((7, 0xDEAD_BEEF)),
                relation: Relation { rev: 9, teammate: true },
            },
        ),
        (
            "extinguish_fire",
            Outbound::ExtinguishFire {
                event_id: 42,
                pos: [1.5, -2.25, 3.0],
                radius: 4.5,
            },
        ),
        (
            // Pro deagle: damage 60, the fire loop 0.2 .. 0.6 s, move speed 1.5, anim breakout time 0.5 s and moving
            // while firing.
            "weapon_properties",
            Outbound::WeaponProperties {
                event_id: 42,
                weapon: 24,
                skill: WEAPON_SKILL_PRO,
                mask: 1 | 1 << 4 | 1 << 5 | 1 << 10 | 1 << 11 | 1 << 13,
                values: [
                    60.0, 0.0, 0.0, 0.0, 0.2, 0.6, 0.0, 0.0, 0.0, 0.0, 1.5, 0.5, 0.0, 1.0, 0.0,
                ],
                rev: 5,
                following: 2,
            },
        ),
        (
            "platform_keys",
            Outbound::PlatformKeys {
                event_id: 5,
                keys: [b'K', 0, b'G', 0, 0x09, b'J'],
            },
        ),
        (
            "voice_policy",
            Outbound::VoicePolicy {
                event_id: 5,
                may_transmit: true,
                occlusion: 80,
            },
        ),
        (
            "voice_channels",
            Outbound::VoiceChannels {
                event_id: 5,
                channels: vec![
                    crate::protocol::VoiceChannel {
                        id: 1,
                        sound: dlmp_voice::wire::ChannelSound::Normal,
                        name: "Team".into(),
                    },
                    crate::protocol::VoiceChannel {
                        id: 4,
                        sound: dlmp_voice::wire::ChannelSound::Radio,
                        name: "Radio".into(),
                    },
                ],
            },
        ),
        (
            "action_declare",
            Outbound::ActionDeclare {
                event_id: 5,
                action_id: 9,
                default_key: b'U',
                default_mods: 1,
                name: {
                    let mut f = [0u8; ACTION_NAME_LEN];
                    f[..4].copy_from_slice(b"wave");
                    f
                },
                description: {
                    let mut f = [0u8; ACTION_DESCRIPTION_LEN];
                    f[..5].copy_from_slice(b"Hello");
                    f
                },
            },
        ),
        (
            "action_remove",
            Outbound::ActionRemove {
                event_id: 5,
                action_id: 9,
            },
        ),
        (
            "label_3d",
            Outbound::Label3D {
                event_id: 5,
                label_id: 9,
                active: true,
                color: 0x112233,
                pos: [1.0, 2.0, 3.0],
                draw_distance: 20.0,
                attach_kind: ATTACH_PLAYER,
                attach_id: 4,
                text: {
                    let mut f = [0u8; LABEL_TEXT_LEN];
                    f[..5].copy_from_slice(b"label");
                    Box::new(f)
                },
            },
        ),
        (
            "checkpoint",
            Outbound::Checkpoint {
                event_id: 5,
                checkpoint_id: 9,
                active: true,
                kind: CHECKPOINT_RACE,
                pos: [1.0, 2.0, 3.0],
                next: [4.0, 5.0, 6.0],
                radius: 2.5,
                color: 0x112233,
            },
        ),
        (
            "world_marker",
            Outbound::WorldMarker {
                event_id: 5,
                marker_id: 9,
                active: true,
                kind: WORLD_MARKER_RING,
                pos: [1.0, 2.0, 3.0],
                size: 2.5,
                color: 0x112233,
                alpha: 0x80,
                target: [4.0, 5.0, 6.0],
            },
        ),
        (
            "blip",
            Outbound::Blip {
                event_id: 5,
                blip_id: 9,
                active: true,
                sprite: 7,
                color: 0x112233,
                pos: [1.0, 2.0, 3.0],
                attach_kind: ATTACH_NONE,
                attach_id: 0,
                size: 0.5,
                flags: BLIP_PULSE | BLIP_SHORT_RANGE,
            },
        ),
        (
            "object_state",
            Outbound::ObjectState {
                event_id: 5,
                object_id: 9,
                active: true,
                model: 3095,
                pos: [1.0, 2.0, 3.0],
                rot: [10.0, 20.0, 30.0],
                interior: 3,
                attach_kind: ATTACH_OBJECT,
                attach_id: 12,
                // An attached object does not move: the client's decoder takes this packet too.
                move_ms: 0,
                to: [4.0, 5.0, 6.0],
                rot_to: [40.0, 50.0, 60.0],
                rev: 7,
                bone: 0,
                broken: true,
                collision: false,
                scale: 2.5,
                pose_rev: 0x0102_0304,
                materials: vec![
                    ObjectMaterial {
                        slot: 0,
                        color: Some(0x112233),
                        source: None,
                    },
                    ObjectMaterial {
                        slot: 2,
                        color: Some(0xFF0000),
                        source: Some((1225, 1)),
                    },
                    ObjectMaterial {
                        slot: 15,
                        color: None,
                        source: Some((19_999, 15)),
                    },
                ],
            },
        ),
        (
            "actor_state",
            Outbound::ActorState {
                event_id: 5,
                actor_id: 9,
                active: true,
                model: 28,
                variant: 4,
                pos: [1.0, 2.0, 3.0],
                heading: 90.0,
                rev: 7,
                anim_rev: 2,
                lib: padded(b"DEALER"),
                name: padded(b"DEALER_IDLE"),
                delta: 4.0,
                flags: 0b1, // loop
                time: 0,
                elapsed_ms: 1500,
                weapon: 31,
                aim: ACTOR_AIM_POINT,
                aim_pos: [4.0, 5.0, 6.0],
                aim_player: NO_PLAYER,
                aim_player_token: 77,
                vehicle_id: 24,
                seat: 1,
                on_ground: true,
                clothes: {
                    let mut items = [0u16; CLOTHING_SLOTS];
                    items[0] = 2; // vestblack
                    items[2] = 1024;
                    items[16] = 281; // cowboy
                    items
                },
                combat: ACTOR_VULNERABLE | ACTOR_FIRING,
            },
        ),
        (
            "player_clothes",
            Outbound::PlayerClothes {
                id: 3,
                player_token: 41,
                event_id: 12,
                items: {
                    let mut items = [0u16; CLOTHING_SLOTS];
                    items[0] = 3; // vest
                    items[1] = 69; // player_face
                    items[3] = 1025;
                    items
                },
            },
        ),
        (
            "effect_state",
            Outbound::EffectState {
                event_id: 5,
                effect_id: 9,
                active: true,
                effect: 3,
                pos: [0.25, -0.5, 1.5],
                attach_kind: ATTACH_VEHICLE,
                attach_id: 12,
                remaining_ms: 4500,
            },
        ),
        (
            "world_weapon_state",
            Outbound::WorldWeaponState {
                event_id: 5,
                weapon_id: 9,
                active: true,
                weapon: 38,
                pos: [2490.0, -1690.0, 18.5],
                rot: [0.0, 0.0, 90.0],
                interior: 3,
                rev: 4,
                aim: WorldWeaponAim::Player {
                    id: 3,
                    token: 0xDEAD_BEEF,
                },
                firing: true,
                shots: 2,
                interval_ms: 18,
            },
        ),
        (
            "edit_state",
            Outbound::EditState {
                event_id: 5,
                active: true,
                grid: 0.5,
                angle: 15.0,
                pick: true,
                selected_kind: EDIT_KIND_VEHICLE,
                selected: 9,
                camera: Some(([2490.0, -1690.0, 25.0], [0.0, 1.0, 0.0])),
            },
        ),
        (
            "studio_state",
            Outbound::StudioState {
                event_id: 5,
                state: Box::new(StudioState {
                    flags: STUDIO_OPEN | STUDIO_UNSAVED,
                    rev: 4,
                    title: "tdm_docks".into(),
                    undo: 3,
                    redo: 1,
                    interior: 0,
                    selected: "o12".into(),
                    hint: "Drag a handle to move it".into(),
                    sources: STUDIO_SOURCE_GAME | STUDIO_SOURCE_LOGIC,
                    groups: vec![
                        StudioGroup {
                            key: "object".into(),
                            label: "Objects".into(),
                            kind: 1,
                            count: 12,
                        },
                        StudioGroup {
                            key: "rule".into(),
                            label: "Rules".into(),
                            kind: 15,
                            count: 2,
                        },
                    ],
                }),
            },
        ),
        (
            "studio_rows",
            Outbound::StudioRows {
                event_id: 5,
                rows: Box::new(StudioRowsPart {
                    serial: 2,
                    part: 0,
                    parts: 1,
                    head: StudioRowsHead {
                        search: false,
                        group: "object".into(),
                        text: String::new(),
                        page: 0,
                        total: 2,
                        around: "o12".into(),
                    },
                    rows: vec![
                        StudioRow {
                            id: "o11".into(),
                            group: 0,
                            kind: 0,
                            catalog: STUDIO_CATALOG_GAME,
                            model: 1337,
                            name: String::new(),
                            depth: 0,
                            off: false,
                            broken: true,
                        },
                        StudioRow {
                            id: "o12".into(),
                            group: 0,
                            kind: 1,
                            catalog: STUDIO_CATALOG_GAME,
                            model: 3437,
                            name: "Lamp".into(),
                            depth: 1,
                            off: true,
                            broken: false,
                        },
                    ],
                }),
            },
        ),
        (
            "studio_form",
            Outbound::StudioForm {
                event_id: 5,
                form: Box::new(StudioFormPart {
                    serial: 3,
                    part: 0,
                    parts: 1,
                    head: StudioFormHead {
                        rev: 4,
                        id: "p1".into(),
                        title: "spawn".into(),
                        catalog: STUDIO_CATALOG_NONE,
                        model: 0,
                        kind: 4,
                        parent: String::new(),
                        flags: STUDIO_FORM_ATTRS | STUDIO_FORM_DELETE,
                    },
                    items: vec![
                        StudioItem::Field {
                            group: "Position".into(),
                            key: "x".into(),
                            label: "X".into(),
                            value: StudioFieldValue::Number {
                                value: 1.5,
                                min: -6000.0,
                                max: 6000.0,
                                whole: false,
                                axis: 1,
                            },
                        },
                        StudioItem::Field {
                            group: "Point".into(),
                            key: "locked".into(),
                            label: "Locked".into(),
                            value: StudioFieldValue::Toggle(true),
                        },
                        StudioItem::Field {
                            group: "Point".into(),
                            key: "plate".into(),
                            label: "Plate".into(),
                            value: StudioFieldValue::Text {
                                max_len: 8,
                                value: "DLMP".into(),
                            },
                        },
                        StudioItem::Field {
                            group: "Point".into(),
                            key: "color".into(),
                            label: "Color".into(),
                            value: StudioFieldValue::Color {
                                allow_none: true,
                                value: None,
                            },
                        },
                        StudioItem::Field {
                            group: "Point".into(),
                            key: "kind".into(),
                            label: "Kind".into(),
                            value: StudioFieldValue::Choice {
                                options: vec!["normal".into(), "race".into()],
                                value: 1,
                            },
                        },
                        StudioItem::Attribute {
                            key: "team".into(),
                            value: "2".into(),
                        },
                        StudioItem::Block {
                            group: "Do".into(),
                            key: "d1".into(),
                            title: "Teleport to a point".into(),
                            flags: STUDIO_BLOCK_REMOVE | STUDIO_BLOCK_DOWN,
                        },
                        StudioItem::Field {
                            group: "Do".into(),
                            key: "d1_entity".into(),
                            label: "Point".into(),
                            value: StudioFieldValue::Reference {
                                kind: 4,
                                value: "p_start".into(),
                                shown: "Start".into(),
                                empty: String::new(),
                                flags: 0,
                            },
                        },
                        StudioItem::Field {
                            group: "Do".into(),
                            key: "add_do".into(),
                            label: "Add an action".into(),
                            value: StudioFieldValue::Add {
                                options: vec!["Spawn".into(), "Fail".into()],
                            },
                        },
                        StudioItem::Note {
                            group: "Do".into(),
                            warning: true,
                            text: "Off: it names a colshape that was deleted".into(),
                        },
                        StudioItem::Link {
                            kind: 9,
                            flags: STUDIO_LINK_FROM,
                            pos: [372.0, -2030.0, 7.75],
                            name: "Yard trigger".into(),
                        },
                        StudioItem::Link {
                            kind: 2,
                            flags: STUDIO_LINK_ON_DEMAND,
                            pos: [378.0, -2040.0, 7.75],
                            name: String::new(),
                        },
                    ],
                }),
            },
        ),
        (
            "studio_answer",
            Outbound::StudioAnswer {
                event_id: 5,
                key: "x".into(),
                ok: false,
                text: "from -6000 to 6000".into(),
            },
        ),
        (
            "gang_zone",
            Outbound::GangZone {
                event_id: 5,
                zone_id: 9,
                active: true,
                flashing: true,
                color: 0x112233,
                alpha: 0x80,
                flash_color: 0x445566,
                min: [-10.0, -20.0],
                max: [30.0, 40.0],
                rev: 3,
            },
        ),
        (
            "building_removal",
            Outbound::BuildingRemoval {
                event_id: 5,
                removal_id: 9,
                active: true,
                model: 17697,
                pos: [2494.3, -1696.2, 17.1],
                radius: 2.5,
            },
        ),
        (
            "water_level",
            Outbound::WaterLevel {
                event_id: 5,
                sea: Some(12.5),
            },
        ),
        (
            "world_gravity",
            Outbound::WorldGravity {
                event_id: 5,
                gravity: 0.002,
            },
        ),
        (
            "world_properties",
            Outbound::WorldProperties {
                event_id: 5,
                properties: WORLD_PROPERTY_FLYING_CARS | WORLD_PROPERTY_HIGH_JUMP,
            },
        ),
        (
            "world_ceilings",
            Outbound::WorldCeilings {
                event_id: 5,
                ceilings: Ceilings {
                    jetpack: Some(40.0),
                    aircraft: Some(250.5),
                },
            },
        ),
        (
            "world_ceilings_aircraft",
            Outbound::WorldCeilings {
                event_id: 6,
                ceilings: Ceilings {
                    jetpack: None,
                    aircraft: Some(300.0),
                },
            },
        ),
        (
            "world_game_speed",
            Outbound::WorldGameSpeed {
                event_id: 5,
                speed: 0.5,
            },
        ),
        (
            "traffic_lights",
            Outbound::TrafficLights {
                event_id: 5,
                lights: TrafficLights::Cycle,
                phase_ms: 12_345,
            },
        ),
        (
            "traffic_lights_fixed",
            Outbound::TrafficLights {
                event_id: 6,
                lights: TrafficLights::Fixed {
                    north_south: TrafficLight::BlinkingYellow,
                    east_west: TrafficLight::Red,
                    pedestrians: PedestrianLight::Off,
                },
                phase_ms: 32_767,
            },
        ),
        (
            "colshape_shape",
            Outbound::ColshapeShape {
                event_id: 5,
                colshape_id: 9,
                active: true,
                form: COLSHAPE_CYLINDER,
                a: [10.0, -20.0, 3.0],
                b: [4.0, 6.0, 0.0],
                rev: 3,
                points: 0,
                first: 0,
                part: Vec::new(),
            },
        ),
        (
            "colshape_shape_polygon",
            Outbound::ColshapeShape {
                event_id: 6,
                colshape_id: 9,
                active: true,
                form: COLSHAPE_POLYGON,
                a: [0.0, 0.0, 5.0],
                b: [0.0, 0.0, 15.0],
                rev: 4,
                points: 3,
                first: 0,
                part: vec![[10.0, -20.0], [30.0, -20.0], [20.0, 0.5]],
            },
        ),
        (
            "dialog_show",
            Outbound::DialogShow {
                event_id: 5,
                dialog_id: 9,
                kind: DIALOG_LIST,
                title: {
                    let mut f = [0u8; DIALOG_TITLE_LEN];
                    f[..5].copy_from_slice(b"title");
                    f
                },
                button1: {
                    let mut f = [0u8; DIALOG_BUTTON_LEN];
                    f[..2].copy_from_slice(b"OK");
                    f
                },
                button2: [0u8; DIALOG_BUTTON_LEN],
                body: {
                    let mut f = [0u8; DIALOG_BODY_LEN];
                    f[..3].copy_from_slice(b"a\nb");
                    Box::new(f)
                },
            },
        ),
        (
            "dialog_form",
            Outbound::DialogForm {
                event_id: 5,
                dialog_id: 9,
                count: 2,
                title: {
                    let mut f = [0u8; DIALOG_TITLE_LEN];
                    f[..5].copy_from_slice(b"title");
                    f
                },
                button1: {
                    let mut f = [0u8; DIALOG_BUTTON_LEN];
                    f[..2].copy_from_slice(b"OK");
                    f
                },
                button2: [0u8; DIALOG_BUTTON_LEN],
                body: {
                    let mut f = [0u8; DIALOG_BODY_LEN];
                    // A checkbox "On", checked, and a select "Team" of two options, on the second.
                    let field: &[u8] = &[
                        FORM_FIELD_CHECKBOX,
                        2,
                        b'O',
                        b'n',
                        1,
                        FORM_FIELD_SELECT,
                        4,
                        b'T',
                        b'e',
                        b'a',
                        b'm',
                        2,
                        1,
                        1,
                        b'a',
                        1,
                        b'b',
                    ];
                    f[..field.len()].copy_from_slice(field);
                    Box::new(f)
                },
            },
        ),
        (
            "dialog_hide",
            Outbound::DialogHide {
                event_id: 5,
                dialog_id: 9,
            },
        ),
        (
            "menu_items",
            Outbound::MenuItems {
                event_id: 5,
                menu_id: 9,
                first_item: 3,
                item_count: 2,
                body: {
                    let mut items = Vec::new();
                    put_menu_item(&mut items, MENU_ITEM_SUBMENU, "Cars", "", "Fast ones");
                    put_menu_item(&mut items, MENU_ITEM_DISABLED, "Hotring", "$900", "");
                    let mut f = [0u8; TABLE_ROWS_BODY_LEN];
                    f[..items.len()].copy_from_slice(&items);
                    Box::new(f)
                },
            },
        ),
        (
            "menu_show",
            Outbound::MenuShow {
                event_id: 6,
                menu_id: 9,
                items: 5,
                selected: 3,
                nested: true,
                title: {
                    let mut f = [0u8; DIALOG_TITLE_LEN];
                    f[..8].copy_from_slice(b"Vehicles");
                    f
                },
            },
        ),
        (
            "offer_show",
            Outbound::OfferShow {
                event_id: 7,
                offer_id: 9,
                remaining_ms: 15000,
                title: fixed("Duel"),
                text: Box::new(fixed("CJ calls you out")),
                accept: fixed("Fight"),
                decline: fixed("Run"),
            },
        ),
        (
            "offer_hide",
            Outbound::OfferHide {
                event_id: 7,
                offer_id: 9,
            },
        ),
        (
            "objective_marker",
            Outbound::ObjectiveMarker {
                event_id: 5,
                marker_id: 9,
                active: true,
                icon: 2,
                color: 0x112233,
                pos: [1.0, 2.0, 3.0],
                attach_kind: ATTACH_PLAYER,
                attach_id: 4,
                text: fixed("Base"),
            },
        ),
        (
            "hud_gauge",
            Outbound::HudGauge {
                event_id: 5,
                slot: 1,
                active: true,
                icon: 14,
                value: 500,
                color: 0x112233,
                label: fixed("Fuel"),
            },
        ),
        (
            "hud_speedometer",
            Outbound::HudSpeedometer {
                event_id: 5,
                fuel: 500,
                lock: HUD_SPEEDOMETER_LOCKED,
            },
        ),
        (
            "game_hud",
            Outbound::GameHud {
                event_id: 5,
                hidden: GAME_HUD_MONEY | GAME_HUD_WANTED,
            },
        ),
        (
            "menu_hide",
            Outbound::MenuHide {
                event_id: 7,
                menu_id: 9,
            },
        ),
        (
            "dialog_table_rows",
            Outbound::DialogTableRows {
                event_id: 5,
                dialog_id: 9,
                rev: 2,
                first_row: 3,
                row_count: 2,
                columns: 2,
                body: {
                    let mut cells = Vec::new();
                    put_table_cell(&mut cells, "Nyx", Some(0x40FF80));
                    put_table_cell(&mut cells, "12", None);
                    put_table_cell(&mut cells, "", None);
                    put_table_cell(&mut cells, "7", None);
                    let mut f = [0u8; TABLE_ROWS_BODY_LEN];
                    f[..cells.len()].copy_from_slice(&cells);
                    Box::new(f)
                },
            },
        ),
        (
            "dialog_table",
            Outbound::DialogTable {
                event_id: 6,
                dialog_id: 9,
                rev: 2,
                passive: false,
                columns: 2,
                rows: 5,
                title: {
                    let mut f = [0u8; DIALOG_TITLE_LEN];
                    f[..5].copy_from_slice(b"title");
                    f
                },
                button1: {
                    let mut f = [0u8; DIALOG_BUTTON_LEN];
                    f[..2].copy_from_slice(b"OK");
                    f
                },
                button2: [0u8; DIALOG_BUTTON_LEN],
                align: [TABLE_ALIGN_LEFT, TABLE_ALIGN_RIGHT, 0, 0, 0, 0, 0, 0],
                column_titles: {
                    let mut f = [[0u8; TABLE_COLUMN_TITLE_LEN]; MAX_TABLE_COLUMNS];
                    f[0][..4].copy_from_slice(b"Name");
                    f[1][..5].copy_from_slice(b"Score");
                    Box::new(f)
                },
            },
        ),
        (
            "ui_theme",
            Outbound::UiTheme {
                event_id: 42,
                theme: UiTheme {
                    widgets: UI_WIDGET_CHAT | UI_WIDGET_PLAYER_LIST | UI_WIDGET_SPEEDOMETER,
                    game_hud: GAME_HUD_RADAR | GAME_HUD_HEALTH | GAME_HUD_CLOCK,
                    game_hud_core: GAME_HUD_HEALTH,
                    game_hud_place: [2, 4, 4, 2, 2, 2, 2, 5, 5, 0, 1],
                    game_hud_scale: [150, 125, 125, 100, 100, 100, 100, 100, 100, 75, 110],
                    radar_shape: RADAR_SHAPE_RECT_ROUND,
                    radar_frame: 6,
                    radar_frame_gradient: RADAR_GRADIENT_AROUND,
                    color_radar_frame: 0x08090A,
                    color_radar_frame_end: 0x090A0B,
                    font_money: MONEY_FONT_TEKO,
                    hud_show: HUD_SHOW_CONTEXT,
                    hud_arrangement: HUD_ARRANGEMENT_COLUMN,
                    radar_zoom: 150,
                    radar_zoom_out: 0,
                    radar_rotation: RADAR_ROTATION_NORTH,
                    player_list_ping: 0,
                    font: UI_FONT_MONO,
                    font_size: 24,
                    chat_rows: 8,
                    style_kill_feed: HUD_STYLE_CHIP,
                    style_status: HUD_STYLE_BOARD,
                    style_countdown: HUD_STYLE_RAIL,
                    style_game_hud: HUD_STYLE_BOARD,
                    speed_unit: SPEED_UNIT_MPH,
                    voice_place: VOICE_PLACE_TOP,
                    chat_width: 0.75,
                    opacity: 0.5,
                    glow: 0.25,
                    color_text: 0x112233,
                    color_name: 0x445566,
                    color_time: 0x778899,
                    color_line: 0x0A0B0C,
                    color_accent: 0xAABBCC,
                    color_panel: 0xDDEEFF,
                    color_icon: 0x010203,
                    color_health: 0x040506,
                    color_armor: 0x050607,
                    color_breath: 0x060708,
                    color_money: 0x070809,
                    label: fixed("Vice"),
                    label_accent: fixed("City"),
                    label_note: fixed("RP"),
                },
            },
        ),
        (
            "hud_announcement",
            Outbound::HudAnnouncement {
                event_id: 7,
                active: true,
                remaining_ms: 5000,
                color: 0x112233,
                title: {
                    let mut f = [0u8; HUD_ANNOUNCEMENT_TITLE_LEN];
                    f[..5].copy_from_slice(b"title");
                    f
                },
                subtitle: {
                    let mut f = [0u8; HUD_ANNOUNCEMENT_SUBTITLE_LEN];
                    f[..3].copy_from_slice(b"sub");
                    f
                },
            },
        ),
        (
            "hud_countdown",
            Outbound::HudCountdown {
                event_id: 7,
                active: true,
                remaining_ms: 4000,
                total_ms: 60000,
                label: {
                    let mut f = [0u8; HUD_COUNTDOWN_LABEL_LEN];
                    f[..5].copy_from_slice(b"round");
                    f
                },
            },
        ),
        (
            "hud_status_line",
            Outbound::HudStatusLine {
                event_id: 7,
                slot: 3,
                active: true,
                color: HUD_COLOR_THEME,
                label: {
                    let mut f = [0u8; HUD_STATUS_LABEL_LEN];
                    f[..5].copy_from_slice(b"score");
                    f
                },
                text: {
                    let mut f = [0u8; HUD_STATUS_TEXT_LEN];
                    f[..3].copy_from_slice(b"3:2");
                    f
                },
            },
        ),
        (
            "hud_kill_feed_add",
            Outbound::HudKillFeedAdd {
                event_id: 7,
                age_ms: 1200,
                killer: name("killer"),
                victim: name("victim"),
                cause: 24,
                killer_color: 0xFF8000,
                victim_color: PLAYER_COLOR_DEFAULT,
            },
        ),
        ("hud_kill_feed_clear", Outbound::HudKillFeedClear { event_id: 7 }),
        (
            "hud_progress",
            Outbound::HudProgress {
                event_id: 7,
                active: true,
                from: 250,
                to: 1000,
                remaining_ms: 3000,
                color: 0xFF8000,
                label: {
                    let mut f = [0u8; HUD_PROGRESS_LABEL_LEN];
                    f[..7].copy_from_slice(b"Point B");
                    f
                },
            },
        ),
        (
            "hud_notification_add",
            Outbound::HudNotificationAdd {
                event_id: 7,
                age_ms: 1200,
                duration_ms: 5000,
                color: HUD_COLOR_THEME,
                text: {
                    let mut f = [0u8; HUD_NOTIFICATION_TEXT_LEN];
                    f[..7].copy_from_slice(b"B taken");
                    f
                },
            },
        ),
        ("hud_notification_clear", Outbound::HudNotificationClear { event_id: 7 }),
        (
            "action_prompt",
            Outbound::ActionPrompt {
                event_id: 7,
                active: true,
                action_id: 9,
                text: {
                    let mut f = [0u8; ACTION_PROMPT_TEXT_LEN];
                    f[..3].copy_from_slice(b"Sit");
                    f
                },
            },
        ),
    ]
}

// Two reliable packets of the stream position 7, in one `ReliableBundle`.
fn bundle_fixture() -> Vec<Outbound> {
    vec![
        Outbound::ScopeChanged { event_id: 7 },
        Outbound::ActionRemove {
            event_id: 7,
            action_id: 9,
        },
    ]
}

fn encode_bundle_fixture() -> Vec<u8> {
    let packets: Vec<Vec<u8>> = bundle_fixture().iter().map(Outbound::encode).collect();
    Outbound::encode_bundle(7, &packets)
}

#[test]
#[ignore] // run `cargo test gen_golden_fixtures -- --ignored` to (re)write the committed fixtures
fn gen_golden_fixtures() {
    std::fs::create_dir_all(FIX_DIR).unwrap();
    for (n, p) in inbound_fixtures() {
        std::fs::write(format!("{FIX_DIR}/{n}.bin"), p.encode()).unwrap();
    }
    for (n, p) in outbound_fixtures() {
        std::fs::write(format!("{FIX_DIR}/{n}.bin"), p.encode()).unwrap();
    }
    std::fs::write(format!("{FIX_DIR}/reliable_bundle.bin"), encode_bundle_fixture()).unwrap();
}

#[test]
fn an_object_bone_decodes_only_in_range_and_on_a_player() {
    let state = |attach_kind: u8, bone: u8| Outbound::ObjectState {
        event_id: 1,
        object_id: 2,
        active: true,
        model: 2052,
        pos: [0.1, 0.0, 0.0],
        rot: [0.0, 90.0, 0.0],
        interior: 0,
        attach_kind,
        attach_id: 3,
        move_ms: 0,
        to: [0.0; 3],
        rot_to: [0.0; 3],
        rev: 1,
        bone,
        broken: false,
        collision: true,
        scale: 1.0,
        pose_rev: 1,
        materials: Vec::new(),
    };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    assert!(decodes(state(ATTACH_PLAYER, MAX_OBJECT_BONE)));
    assert!(!decodes(state(ATTACH_PLAYER, MAX_OBJECT_BONE + 1)));
    assert!(!decodes(state(ATTACH_VEHICLE, 1)));
    assert!(!decodes(state(ATTACH_NONE, 1)));
    // `broken` and `collision` are bools on the wire, before the scale, the pose revision and the material count.
    for from_end in [11, 10] {
        let mut bytes = state(ATTACH_NONE, 0).encode();
        let at = bytes.len() - from_end;
        bytes[at] = 2;
        assert!(Outbound::decode(&bytes).is_none(), "{from_end}");
    }
    let satchel = |attach_kind: u8| {
        let mut p = state(attach_kind, 0);
        if let Outbound::ObjectState { model, .. } = &mut p {
            *model = SATCHEL_OBJECT_MODEL;
        }
        p
    };
    assert!(!decodes(satchel(ATTACH_OBJECT)), "the satchel hangs on no object");
    assert!(decodes(satchel(ATTACH_VEHICLE)));
}

#[test]
fn an_effect_decodes_only_with_a_known_preset_a_place_and_a_duration_in_range() {
    let state = |effect: u8, pos: [f32; 3], attach_kind: u8, remaining_ms: u32| Outbound::EffectState {
        event_id: 1,
        effect_id: 2,
        active: true,
        effect,
        pos,
        attach_kind,
        attach_id: 3,
        remaining_ms,
    };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    let world = [2000.0, -1500.0, 13.0];
    assert!(decodes(state(1, world, ATTACH_NONE, 0)));
    assert!(decodes(state(MAX_EFFECT, world, ATTACH_NONE, MAX_EFFECT_DURATION_MS)));
    assert!(!decodes(state(0, world, ATTACH_NONE, 0)));
    assert!(!decodes(state(MAX_EFFECT + 1, world, ATTACH_NONE, 0)));
    assert!(!decodes(state(1, world, ATTACH_NONE, MAX_EFFECT_DURATION_MS + 1)));
    assert!(!decodes(state(1, [7000.0, 0.0, 0.0], ATTACH_NONE, 0)));
    assert!(!decodes(state(1, [f32::NAN, 0.0, 0.0], ATTACH_NONE, 0)));
    // On an entity the position is an offset in range.
    assert!(decodes(state(1, [0.0, 0.0, MAX_EFFECT_OFFSET], ATTACH_PLAYER, 0)));
    assert!(!decodes(state(1, world, ATTACH_VEHICLE, 0)));
    assert!(!decodes(state(1, [0.0; 3], ATTACH_OBJECT, 0)));
    // A hide carries only its id.
    let hide = Outbound::EffectState {
        event_id: 1,
        effect_id: 2,
        active: false,
        effect: 0,
        pos: [0.0; 3],
        attach_kind: 0,
        attach_id: 0,
        remaining_ms: 0,
    };
    assert!(decodes(hide));
}

#[test]
fn a_projectile_decodes_only_as_the_gamemode_launches_it() {
    let launch =
        |weapon: u8, velocity: [f32; 3], forward: [f32; 3], target: Option<(u32, u8)>| Outbound::CreateProjectile {
            event_id: 1,
            weapon,
            origin: [2000.0, -1500.0, 13.0],
            velocity,
            forward,
            creator: None,
            target,
            relation: Relation::default(),
        };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    let up = [0.0, 0.0, 1.0];
    for weapon in [16, 17, 18, 21, 58] {
        assert!(decodes(launch(weapon, [0.0; 3], [0.0; 3], None)), "{weapon}");
    }
    assert!(decodes(launch(19, [0.0, 0.0, 0.4], up, None)));
    assert!(decodes(launch(20, [0.0, 0.0, 0.2], up, Some((4, 1)))));
    assert!(
        !decodes(launch(39, [0.0; 3], [0.0; 3], None)),
        "a satchel is the thrower's"
    );
    assert!(
        !decodes(launch(22, [0.0; 3], [0.0; 3], None)),
        "a bullet is no projectile"
    );
    assert!(!decodes(launch(16, [0.0; 3], up, None)), "only a rocket is oriented");
    assert!(
        !decodes(launch(19, [0.0; 3], [0.0, 0.0, 2.0], None)),
        "an orientation is of unit length"
    );
    assert!(!decodes(launch(19, [0.0, 0.0, MAX_PROJECTILE_SPEED + 0.1], up, None)));
    assert!(!decodes(launch(19, [f32::NAN, 0.0, 0.0], up, None)));
    assert!(
        !decodes(launch(19, [0.0; 3], up, Some((4, 1)))),
        "only a heat-seeking rocket homes"
    );
}

#[test]
fn a_world_weapon_decodes_only_with_a_hitscan_weapon_a_place_and_a_known_aim() {
    let state = |weapon: u8, pos: [f32; 3], aim: WorldWeaponAim, interval_ms: u16| Outbound::WorldWeaponState {
        event_id: 1,
        weapon_id: 2,
        active: true,
        weapon,
        pos,
        rot: [0.0, 0.0, 45.0],
        interior: 0,
        rev: 1,
        aim,
        firing: true,
        shots: 0,
        interval_ms,
    };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    let world = [2000.0, -1500.0, 13.0];
    let none = WorldWeaponAim::None;
    assert!(decodes(state(31, world, none, 100)));
    assert!(decodes(state(
        38,
        world,
        WorldWeaponAim::Point(world),
        MIN_WORLD_WEAPON_INTERVAL_MS
    )));
    assert!(decodes(state(
        24,
        world,
        WorldWeaponAim::Vehicle { id: 3, epoch: 255 },
        MAX_WORLD_WEAPON_INTERVAL_MS
    )));
    assert!(
        !decodes(state(35, world, none, 100)),
        "a launcher fires no hitscan shot"
    );
    assert!(!decodes(state(31, [7000.0, 0.0, 0.0], none, 100)));
    assert!(!decodes(state(
        31,
        world,
        WorldWeaponAim::Point([7000.0, 0.0, 0.0]),
        100
    )));
    assert!(!decodes(state(31, world, none, MIN_WORLD_WEAPON_INTERVAL_MS - 1)));
    // A hide carries only its id.
    let hide = Outbound::WorldWeaponState {
        event_id: 1,
        weapon_id: 2,
        active: false,
        weapon: 0,
        pos: [0.0; 3],
        rot: [0.0; 3],
        interior: 0,
        rev: 0,
        aim: none,
        firing: false,
        shots: 0,
        interval_ms: 0,
    };
    assert!(decodes(hide));
}

#[test]
fn an_object_scale_decodes_only_in_range() {
    let state = |scale: f32| Outbound::ObjectState {
        event_id: 1,
        object_id: 2,
        active: true,
        model: 3095,
        pos: [0.0; 3],
        rot: [0.0; 3],
        interior: 0,
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        move_ms: 0,
        to: [0.0; 3],
        rot_to: [0.0; 3],
        rev: 1,
        bone: 0,
        broken: false,
        collision: true,
        scale,
        pose_rev: 1,
        materials: Vec::new(),
    };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    assert!(decodes(state(MIN_OBJECT_SCALE)));
    assert!(decodes(state(MAX_OBJECT_SCALE)));
    assert!(!decodes(state(MIN_OBJECT_SCALE * 0.99)));
    assert!(!decodes(state(MAX_OBJECT_SCALE * 1.01)));
    assert!(!decodes(state(0.0)));
    assert!(!decodes(state(-1.0)));
    assert!(!decodes(state(f32::NAN)));
    assert!(!decodes(state(f32::INFINITY)));
}

#[test]
fn disabled_controls_decode_only_with_known_controls() {
    let decodes =
        |controls: u16| Outbound::decode(&Outbound::SetDisabledControls { event_id: 1, controls }.encode()).is_some();
    assert!(decodes(0));
    assert!(decodes(CONTROLS_ALL));
    assert!(!decodes(CONTROLS_ALL + 1));
    assert!(!decodes(0x8000));
}

#[test]
fn object_materials_decode_only_valid_by_ascending_slot() {
    let state = |active: bool, materials: Vec<ObjectMaterial>| Outbound::ObjectState {
        event_id: 1,
        object_id: 2,
        active,
        model: if active { 3095 } else { 0 },
        pos: [0.0; 3],
        rot: [0.0; 3],
        interior: 0,
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        move_ms: 0,
        to: [0.0; 3],
        rot_to: [0.0; 3],
        rev: 1,
        bone: 0,
        broken: false,
        collision: active,
        scale: 1.0,
        pose_rev: 1,
        materials,
    };
    let look = |slot: u8, color: Option<u32>, source: Option<(u16, u8)>| ObjectMaterial { slot, color, source };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    let full: Vec<ObjectMaterial> = (0..=MAX_OBJECT_MATERIAL_SLOT)
        .map(|s| look(s, Some(0xFF_FFFF), None))
        .collect();
    assert_eq!(full.len(), MAX_OBJECT_MATERIALS);
    assert!(decodes(state(true, full)));
    assert!(decodes(state(
        true,
        vec![look(3, None, Some((MAX_OBJECT_MODEL, MAX_OBJECT_MATERIAL_SLOT)))]
    )));
    assert!(!decodes(state(
        true,
        vec![look(MAX_OBJECT_MATERIAL_SLOT + 1, Some(1), None)]
    )));
    assert!(!decodes(state(true, vec![look(0, None, None)])), "a look with nothing");
    assert!(!decodes(state(true, vec![look(0, Some(0x100_0000), None)])));
    assert!(!decodes(state(true, vec![look(0, None, Some((0, 0)))])));
    assert!(!decodes(state(
        true,
        vec![look(0, None, Some((MAX_OBJECT_MODEL + 1, 0)))]
    )));
    assert!(!decodes(state(
        true,
        vec![look(0, None, Some((1225, MAX_OBJECT_MATERIAL_SLOT + 1)))]
    )));
    assert!(
        !decodes(state(true, vec![look(2, Some(1), None), look(1, Some(1), None)])),
        "out of order"
    );
    assert!(
        !decodes(state(true, vec![look(1, Some(1), None), look(1, Some(2), None)])),
        "a slot twice"
    );
    assert!(
        !decodes(state(false, vec![look(1, Some(1), None)])),
        "a hide carries no look"
    );
    // The count, then 9 bytes a slot: slot, flags, color, model, model slot. Absent parts are zero.
    let bytes = state(true, vec![look(1, Some(0x123456), None)]).encode();
    let at = bytes.len() - 9;
    assert_eq!(bytes[at - 1], 1, "count");
    let mut stray_model = bytes.clone();
    stray_model[at + 6] = 1;
    assert!(Outbound::decode(&stray_model).is_none(), "a model without its flag");
    let mut stray_flag = bytes.clone();
    stray_flag[at + 1] = 4;
    assert!(Outbound::decode(&stray_flag).is_none(), "an unknown flag");
    let mut stray_color = state(true, vec![look(1, None, Some((1225, 0)))]).encode();
    stray_color[at + 2] = 1;
    assert!(Outbound::decode(&stray_color).is_none(), "a color without its flag");
    let mut too_many = state(true, Vec::new()).encode();
    *too_many.last_mut().expect("count") = (MAX_OBJECT_MATERIALS + 1) as u8;
    too_many.extend(std::iter::repeat_n(0, 9 * (MAX_OBJECT_MATERIALS + 1)));
    assert!(Outbound::decode(&too_many).is_none());
}

#[test]
fn model_draw_distances_decode_only_models_of_the_table_at_a_distance_in_range() {
    let packet = |entries: &[(u16, f32)], count: u8| {
        let mut body = Vec::new();
        for &(model, meters) in entries {
            put_model_draw_distance_entry(&mut body, model, meters);
        }
        let mut f = [0u8; MODEL_DRAW_DISTANCES_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::ModelDrawDistances {
            event_id: 1,
            count,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    assert!(decodes(packet(
        &[(1, MIN_MODEL_DRAW_DISTANCE), (19_999, MAX_MODEL_DRAW_DISTANCE)],
        2
    )));
    assert!(decodes(packet(&[(3095, GAME_DRAW_DISTANCE)], 1)));
    for (model, meters) in [
        (0, 100.0),
        (20_000, 100.0),
        (3095, 0.5),
        (3095, 750.5),
        (3095, -0.0),
        (3095, f32::NAN),
    ] {
        assert!(!decodes(packet(&[(model, meters)], 1)), "{model} at {meters}");
    }
    // No entries, more than a part holds, and an entry past `count`.
    assert!(!decodes(packet(&[], 0)));
    assert!(!decodes(packet(
        &[(3095, 10.0)],
        MODEL_DRAW_DISTANCES_PER_PACKET as u8 + 1
    )));
    assert!(!decodes(packet(&[(3095, 10.0), (1225, 10.0)], 1)));
}

#[test]
fn model_hours_decode_only_models_of_the_table_with_hours_in_range() {
    let packet = |entries: &[(u16, u8, u8)], count: u8| {
        let mut body = Vec::new();
        for &(model, on, off) in entries {
            put_model_hours_entry(&mut body, model, on, off);
        }
        let mut f = [0u8; MODEL_HOURS_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::ModelHours {
            event_id: 1,
            count,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    assert!(decodes(packet(
        &[(1, 0, MAX_MODEL_HOUR_OFF), (19_999, MAX_MODEL_HOUR_ON, 0)],
        2
    )));
    assert!(decodes(packet(&[(5465, GAME_MODEL_HOURS, GAME_MODEL_HOURS)], 1)));
    for (model, on, off) in [
        (0, 22, 7),
        (20_000, 22, 7),
        (5465, 7, 7),
        (5465, 24, 7),
        (5465, 22, 25),
        (5465, GAME_MODEL_HOURS, 7),
        (5465, 22, GAME_MODEL_HOURS),
    ] {
        assert!(!decodes(packet(&[(model, on, off)], 1)), "{model} {on}-{off}");
    }
    // No entries, more than a part holds, and an entry past `count`.
    assert!(!decodes(packet(&[], 0)));
    assert!(!decodes(packet(&[(5465, 22, 7)], MODEL_HOURS_PER_PACKET as u8 + 1)));
    assert!(!decodes(packet(&[(5465, 22, 7), (7943, 20, 5)], 1)));
}

#[test]
fn model_physics_decode_only_models_of_the_table_with_properties_in_range() {
    let packet = |entries: &[(u16, ModelPhysics)], count: u8| {
        let mut body = Vec::new();
        for (model, physics) in entries {
            put_model_physics_entry(&mut body, *model, physics);
        }
        let mut f = [0u8; MODEL_PHYSICS_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::ModelPhysics {
            event_id: 1,
            count,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    let with = |index: usize, value: f32| {
        let mut physics = ModelPhysics::default();
        physics.values[index] = Some(value);
        physics
    };
    let fixed = ModelPhysics {
        fixed: true,
        ..ModelPhysics::default()
    };
    // Every property at the ends of its range, and the game's.
    for (index, (_, range)) in MODEL_PHYSICS_PROPERTIES.iter().enumerate() {
        assert!(decodes(packet(
            &[(1, with(index, *range.start())), (19_999, with(index, *range.end()))],
            2
        )));
        assert!(!decodes(packet(&[(1226, with(index, f32::NAN))], 1)));
    }
    assert!(decodes(packet(&[(1226, ModelPhysics::default()), (1225, fixed)], 2)));
    for (model, physics) in [
        (0, fixed),
        (20_000, fixed),
        (1226, with(MODEL_PHYSICS_MASS, 0.5)),
        (1226, with(2, 1.5)),
        (1226, with(6, 101.0)),
        (
            1226,
            ModelPhysics {
                fixed: true,
                ..with(MODEL_PHYSICS_MASS, 100.0)
            },
        ),
    ] {
        assert!(!decodes(packet(&[(model, physics)], 1)), "{model} {physics:?}");
    }
    // A value of a property left out.
    let mut bytes = packet(&[(1226, fixed)], 1);
    bytes[1 + 4 + 1 + 3] = 1;
    assert!(!decodes(bytes));
    // No entries, more than a part holds, and an entry past `count`.
    assert!(!decodes(packet(&[], 0)));
    assert!(!decodes(packet(&[(1226, fixed)], MODEL_PHYSICS_PER_PACKET as u8 + 1)));
    assert!(!decodes(packet(&[(1226, fixed), (1225, fixed)], 1)));
}

#[test]
fn surface_properties_decode_only_surfaces_of_the_game_with_values_it_takes() {
    let packet = |entries: &[(u8, SurfaceProperties)], count: u8| {
        let mut body = Vec::new();
        for (surface, properties) in entries {
            put_surface_properties_entry(&mut body, *surface, properties);
        }
        let mut f = [0u8; SURFACE_PROPERTIES_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::SurfaceProperties {
            event_id: 1,
            count,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    let game = SurfaceProperties::default();
    let top = SurfaceProperties {
        wet_grip: Some(MAX_SURFACE_WET_GRIP),
        adhesion: Some(SURFACE_ADHESIONS.len() as u8 - 1),
        skidmarks: Some(SURFACE_SKIDMARKS.len() as u8 - 1),
        bullet_effect: Some(SURFACE_BULLET_EFFECTS.len() as u8 - 1),
        switches: [Some(true); SURFACE_SWITCH_COUNT],
    };
    let bottom = SurfaceProperties {
        wet_grip: Some(-MAX_SURFACE_WET_GRIP),
        adhesion: Some(0),
        skidmarks: Some(0),
        bullet_effect: Some(0),
        switches: [Some(false); SURFACE_SWITCH_COUNT],
    };
    assert!(decodes(packet(&[(0, top), (178, bottom), (43, game)], 3)));
    for (surface, properties) in [
        (179, game),
        (255, top),
        (
            1,
            SurfaceProperties {
                wet_grip: Some(-MAX_SURFACE_WET_GRIP - 1),
                ..game
            },
        ),
        (
            1,
            SurfaceProperties {
                adhesion: Some(SURFACE_ADHESIONS.len() as u8),
                ..game
            },
        ),
        (
            1,
            SurfaceProperties {
                skidmarks: Some(SURFACE_SKIDMARKS.len() as u8),
                ..game
            },
        ),
        (
            1,
            SurfaceProperties {
                bullet_effect: Some(SURFACE_BULLET_EFFECTS.len() as u8),
                ..game
            },
        ),
    ] {
        assert!(
            !decodes(packet(&[(surface, properties)], 1)),
            "{surface} {properties:?}"
        );
    }
    // A value of a property left out, a switch left out but on, a bit past the switches.
    for (offset, byte) in [(2, 7), (6, 0x01), (6, 0x10)] {
        let mut bytes = packet(&[(1, game)], 1);
        bytes[1 + 4 + 1 + offset] = byte;
        assert!(!decodes(bytes), "{offset} {byte:#x}");
    }
    // No entries, more than a part holds, and an entry past `count`.
    assert!(!decodes(packet(&[], 0)));
    assert!(!decodes(packet(&[(1, game)], SURFACE_PROPERTIES_PER_PACKET as u8 + 1)));
    assert!(!decodes(packet(&[(1, game), (2, game)], 1)));
}

#[test]
fn clothes_decode_only_items_of_their_slot_and_resource_item_numbers() {
    let packet = |items: [u16; CLOTHING_SLOTS]| {
        Outbound::PlayerClothes {
            id: 1,
            player_token: 2,
            event_id: 3,
            items,
        }
        .encode()
    };
    let decodes = |items| Outbound::decode(&packet(items)).is_some();
    let mut items = [0u16; CLOTHING_SLOTS];
    assert!(decodes(items), "every slot empty");
    items[0] = 3; // vest
    items[16] = FIRST_RESOURCE_ITEM + MAX_RESOURCE_ITEMS as u16 - 1;
    assert!(decodes(items));
    for (slot, bad) in [
        (1, 3),                                               // vest on the hair
        (0, 9999),                                            // no such game item
        (0, FIRST_RESOURCE_ITEM - 1),                         // past the catalog, below the resource items
        (0, FIRST_RESOURCE_ITEM + MAX_RESOURCE_ITEMS as u16), // past the resource items
    ] {
        let mut items = [0u16; CLOTHING_SLOTS];
        items[slot] = bad;
        assert!(!decodes(items), "{bad} in slot {slot}");
    }
}

#[test]
fn entity_textures_decode_only_known_targets_once_each_of_an_entity_kind() {
    // An entry as it goes on the wire, its reserved byte given.
    let packet = |kind: u8, token: u32, entries: &[(u16, u8, u8, &str)]| {
        let mut body = Vec::new();
        for &(image, target, reserved, name) in entries {
            put_entity_texture_entry(&mut body, image, target, name);
            let at = body.len() - ENTITY_TEXTURE_ENTRY_LEN + 3;
            body[at] = reserved;
        }
        let mut f = [0u8; ENTITY_TEXTURES_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::EntityTextures {
            event_id: 1,
            kind,
            id: 3,
            player_token: token,
            count: entries.len() as u8,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    assert!(decodes(packet(
        ENTITY_PLAYER,
        9,
        &[(1, TEXTURE_TARGET_NAME, 0, "bfori_clothes")]
    )));
    assert!(
        decodes(packet(ENTITY_ACTOR, 0, &[])),
        "an empty set clears the entity's textures"
    );
    assert!(decodes(packet(
        ENTITY_ACTOR,
        0,
        &[(1, TEXTURE_TARGET_MATERIAL, 0, "Leather seats")]
    )));
    assert!(decodes(packet(
        ENTITY_OBJECT,
        0,
        &[(1, TEXTURE_TARGET_NAME, 0, "cj_tv_screen")]
    )));
    for (kind, token, entries) in [
        (ENTITY_OBJECT + 1, 0, vec![(1, TEXTURE_TARGET_NAME, 0, "a")]),
        (ENTITY_OBJECT, 5, vec![(1, TEXTURE_TARGET_NAME, 0, "a")]),
        (ENTITY_OBJECT, 0, vec![(1, TEXTURE_TARGET_PAINTJOB, 0, "")]),
        (ENTITY_VEHICLE, 5, vec![(1, TEXTURE_TARGET_NAME, 0, "a")]),
        (ENTITY_PLAYER, 0, vec![(1, TEXTURE_TARGET_PAINTJOB, 0, "")]),
        (ENTITY_VEHICLE, 0, vec![(0, TEXTURE_TARGET_NAME, 0, "a")]),
        (ENTITY_VEHICLE, 0, vec![(1, TEXTURE_TARGET_NAME, 0, "Bad")]),
        (ENTITY_VEHICLE, 0, vec![(1, TEXTURE_TARGET_NAME, 1, "a")]),
        (ENTITY_VEHICLE, 0, vec![(1, TEXTURE_TARGET_MATERIAL, 1, "Seats")]),
        (ENTITY_VEHICLE, 0, vec![(1, TEXTURE_TARGET_MATERIAL, 0, "")]),
        (ENTITY_VEHICLE, 0, vec![(1, TEXTURE_TARGET_MATERIAL, 0, "tab\there")]),
        (ENTITY_VEHICLE, 0, vec![(1, TEXTURE_TARGET_PAINTJOB + 1, 0, "")]),
        (
            ENTITY_VEHICLE,
            0,
            vec![(1, TEXTURE_TARGET_PAINTJOB, 0, ""), (2, TEXTURE_TARGET_PAINTJOB, 0, "")],
        ),
    ] {
        assert!(!decodes(packet(kind, token, &entries)), "{kind} {token} {entries:?}");
    }
}

#[test]
fn animation_replacements_decode_only_game_clips_once_each_of_a_player_or_actor() {
    let packet = |kind: u8, token: u32, entries: &[(&str, &str, u16, u16)]| {
        let mut body = Vec::new();
        for &(lib, name, block, clip) in entries {
            put_animation_replacement_entry(&mut body, lib, name, block, clip);
        }
        let mut f = [0u8; ANIMATION_REPLACEMENTS_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::AnimationReplacements {
            event_id: 1,
            kind,
            id: 3,
            player_token: token,
            count: entries.len() as u8,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    assert!(decodes(packet(ENTITY_PLAYER, 9, &[("ped", "walk_civi", 1, 0)])));
    assert!(
        decodes(packet(ENTITY_ACTOR, 0, &[])),
        "an empty set gives every clip back"
    );
    let full: Vec<String> = (0..MAX_ANIMATION_REPLACEMENTS).map(|i| format!("clip{i}")).collect();
    let full: Vec<(&str, &str, u16, u16)> = full.iter().map(|n| ("ped", n.as_str(), 1, 0)).collect();
    assert!(decodes(packet(ENTITY_ACTOR, 0, &full)));
    for (kind, token, entries) in [
        (ENTITY_VEHICLE, 0, vec![("ped", "walk_civi", 1, 0)]),
        (ENTITY_ACTOR + 1, 0, vec![("ped", "walk_civi", 1, 0)]),
        (ENTITY_ACTOR, 5, vec![("ped", "walk_civi", 1, 0)]),
        (ENTITY_ACTOR, 0, vec![("res.block", "walk_civi", 1, 0)]),
        (ENTITY_ACTOR, 0, vec![("ped", "walk civi", 1, 0)]),
        (ENTITY_ACTOR, 0, vec![("", "walk_civi", 1, 0)]),
        (ENTITY_ACTOR, 0, vec![("ped", "walk_civi", 0, 0)]),
        (ENTITY_ACTOR, 0, vec![("ped", "walk_civi", 1, 256)]),
        (
            ENTITY_ACTOR,
            0,
            vec![("ped", "walk_civi", 1, 0), ("PED", "WALK_civi", 2, 1)],
        ),
    ] {
        assert!(!decodes(packet(kind, token, &entries)), "{kind} {token} {entries:?}");
    }
}

#[test]
fn resource_animations_decode_only_numbered_blocks_with_names_that_fit_a_library() {
    let packet = |name: &str, entries: &[(u16, u16, &str)]| {
        let mut body = Vec::new();
        for &(block, file, block_name) in entries {
            put_resource_animation_entry(&mut body, block, file, block_name);
        }
        let mut f = [0u8; RESOURCE_ANIMATIONS_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        let mut field = [0u8; RESOURCE_NAME_LEN];
        field[..name.len()].copy_from_slice(name.as_bytes());
        Outbound::ResourceAnimations {
            event_id: 1,
            name: field,
            generation: 2,
            count: entries.len() as u8,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    assert!(decodes(packet("gm", &[(1, 0, "dances"), (2, 1, "walks")])));
    // `<resource>.<block>` fills 31 bytes of a library field at most.
    assert!(decodes(packet("gm", &[(1, 0, &"b".repeat(28))])));
    for entries in [
        vec![],
        vec![(0, 0, "dances")],
        vec![(1, MAX_CLIENT_FILES as u16, "dances")],
        vec![(1, 0, "Dances")],
        vec![(1, 0, "")],
        vec![(1, 0, &"b".repeat(29)[..])],
        vec![(1, 0, "dances"), (1, 1, "walks")],
        vec![(1, 0, "dances"), (2, 1, "dances")],
    ] {
        assert!(!decodes(packet("gm", &entries)), "{entries:?}");
    }
}

#[test]
fn resource_clothes_decode_only_resource_item_numbers_slots_and_files_in_range() {
    let packet = |entries: &[(u16, u8, u16)], count: u8| {
        let mut body = Vec::new();
        for &(item, slot, file) in entries {
            put_resource_clothing_entry(&mut body, item, slot, file);
        }
        let mut f = [0u8; RESOURCE_CLOTHES_BODY_LEN];
        f[..body.len()].copy_from_slice(&body);
        Outbound::ResourceClothes {
            event_id: 1,
            name: view_resource_name(),
            generation: 1,
            total: entries.len().max(1) as u16,
            first: 0,
            count,
            entries: Box::new(f),
        }
        .encode()
    };
    let decodes = |bytes: Vec<u8>| Outbound::decode(&bytes).is_some();
    assert!(decodes(packet(&[(FIRST_RESOURCE_ITEM, 16, 2047)], 1)));
    for (item, slot, file) in [
        (FIRST_RESOURCE_ITEM - 1, 0, 0),
        (FIRST_RESOURCE_ITEM, CLOTHING_SLOTS as u8, 0),
        (FIRST_RESOURCE_ITEM, 0, MAX_CLIENT_FILES as u16),
    ] {
        assert!(!decodes(packet(&[(item, slot, file)], 1)), "{item} {slot} {file}");
    }
    assert!(!decodes(packet(&[(FIRST_RESOURCE_ITEM, 0, 0)], 0)));
}

#[test]
fn golden_fixtures_match() {
    for (n, p) in inbound_fixtures() {
        let bytes = std::fs::read(format!("{FIX_DIR}/{n}.bin"))
            .unwrap_or_else(|_| panic!("fixture {n}.bin missing — run gen_golden_fixtures --ignored"));
        assert_eq!(bytes, p.encode(), "encode drift for {n}");
        assert_eq!(Inbound::decode(&bytes), Some(p), "decode mismatch for {n}");
    }
    for (n, p) in outbound_fixtures() {
        let bytes = std::fs::read(format!("{FIX_DIR}/{n}.bin"))
            .unwrap_or_else(|_| panic!("fixture {n}.bin missing — run gen_golden_fixtures --ignored"));
        assert_eq!(bytes, p.encode(), "encode drift for {n}");
        assert_eq!(Outbound::decode(&bytes), Some(p), "decode mismatch for {n}");
    }
    let bytes = std::fs::read(format!("{FIX_DIR}/reliable_bundle.bin"))
        .unwrap_or_else(|_| panic!("fixture reliable_bundle.bin missing — run gen_golden_fixtures --ignored"));
    assert_eq!(bytes, encode_bundle_fixture(), "encode drift for reliable_bundle");
    assert_eq!(Outbound::decode_datagram(&bytes), Some(bundle_fixture()));
}

#[test]
fn a_datagram_of_one_packet_decodes_to_it() {
    let packet = Outbound::ScopeChanged { event_id: 3 };
    assert_eq!(Outbound::decode_datagram(&packet.encode()), Some(vec![packet]));
    assert_eq!(Outbound::decode_datagram(&[]), None);
}

#[test]
fn a_bundle_with_broken_framing_is_dropped_whole() {
    let good = encode_bundle_fixture();
    let one = Outbound::ScopeChanged { event_id: 7 }.encode();
    // A bundle of one packet.
    let mut single = good[..5].to_vec();
    single.push(1);
    single.extend_from_slice(&(one.len() as u16).to_le_bytes());
    single.extend_from_slice(&one);
    assert_eq!(Outbound::decode_datagram(&single), None);
    // A trailing byte, a cut packet, an empty packet.
    let mut trailing = good.clone();
    trailing.push(0);
    assert_eq!(Outbound::decode_datagram(&trailing), None);
    assert_eq!(Outbound::decode_datagram(&good[..good.len() - 1]), None);
    let empty = Outbound::encode_bundle(7, &[one.clone(), Vec::new()]);
    assert_eq!(Outbound::decode_datagram(&empty), None);
    // A bundle inside a bundle.
    let nested = Outbound::encode_bundle(7, &[one.clone(), good.clone()]);
    assert_eq!(Outbound::decode_datagram(&nested), None);
}

#[test]
fn a_bundled_packet_off_the_bundles_position_is_left_out() {
    let packets = [
        Outbound::ScopeChanged { event_id: 7 }.encode(),
        Outbound::ScopeChanged { event_id: 8 }.encode(),
        Outbound::ServerAck { ack: 7 }.encode(),
        vec![0xFE, 1, 2],
    ];
    assert_eq!(
        Outbound::decode_datagram(&Outbound::encode_bundle(7, &packets)),
        Some(vec![
            Outbound::ScopeChanged { event_id: 7 },
            Outbound::ServerAck { ack: 7 }
        ])
    );
}

// A boolean byte other than 0 or 1 drops the whole packet on decode. Each case is a fixture and the offset of one of its
// boolean bytes (negative: from the end); flipping that byte between 0 and 1 must decode to another packet, which pins
// the offset to a field.
#[test]
fn a_boolean_byte_other_than_0_or_1_drops_the_packet() {
    // The jetpack block's `jet_stop`, past the frame's motion at offset 13 in `remote_player_sync` and 5 in `player_sync`.
    let jet_stop = 1 + Frame::MOTION_SIZE as isize;
    let relayed_jet_stop = 1 + Frame::RELAY_MOTION_SIZE as isize;
    let cases = [
        ("player_sync", 5 + jet_stop),
        ("remote_player_sync", 13 + relayed_jet_stop),
        ("vehicle_control", 10),
        ("player_traits", -19), // headless
        ("player_traits", -1),  // the relation's teammate
        ("set_headless", 5),
        ("set_frozen", 5),
        ("set_on_fire", 5),
        ("player_list_entry", 9),
        ("player_nametag", 13),
        ("vehicle_syncer", 9),
        ("vehicle_sync", 9),
        ("give_weapon", 13),
        ("pickup_sync", 30),
    ];
    for (name, at) in cases {
        let bytes = std::fs::read(format!("{FIX_DIR}/{name}.bin")).expect("fixture");
        let at = if at < 0 {
            bytes.len() - at.unsigned_abs()
        } else {
            at as usize
        };
        let decode = |b: &[u8]| match Inbound::decode(b) {
            Some(p) => Some(format!("{p:?}")),
            None => Outbound::decode(b).map(|p| format!("{p:?}")),
        };
        let original = decode(&bytes).unwrap_or_else(|| panic!("{name} decodes"));
        assert!(bytes[at] <= 1, "{name}@{at} is not a boolean byte");
        let mut flipped = bytes.clone();
        flipped[at] ^= 1;
        let flipped = decode(&flipped).unwrap_or_else(|| panic!("{name}@{at} flipped decodes"));
        assert_ne!(original, flipped, "{name}@{at} is a field");
        let mut bad = bytes.clone();
        bad[at] = 2;
        assert_eq!(decode(&bad), None, "{name}@{at} = 2 is dropped");
    }
}

// The codec dispatches to one function per specification page, each with a wildcard arm, so the compiler no longer
// sees whether every packet is encoded. The match below has no wildcard: a new packet fails to build here until it is
// listed, and the test then asks for its golden fixture, which only passes once the page encodes and decodes it.
macro_rules! packet_names {
    ($ty:ident, [$($v:ident),* $(,)?]) => {
        (|p: &$ty| match p { $($ty::$v { .. } => stringify!($v)),* }, [$(stringify!($v)),*])
    };
}

fn assert_every_packet_has_a_fixture_and_its_own_id(
    direction: &str,
    fixtures: impl Iterator<Item = (&'static str, u8)>,
    all: &[&str],
) {
    let mut by_id = std::collections::HashMap::new();
    for (name, id) in fixtures {
        let other = *by_id.entry(id).or_insert(name);
        assert_eq!(other, name, "{direction} packets {other} and {name} share id {id:#04x}");
    }
    let missing: Vec<_> = all.iter().filter(|n| !by_id.values().any(|v| v == *n)).collect();
    assert!(
        missing.is_empty(),
        "{direction} packets without a golden fixture: {missing:?}"
    );
}

#[test]
fn every_packet_has_a_golden_fixture_and_an_id_of_its_own() {
    let (name, all) = packet_names!(
        Inbound,
        [
            ClientHello,
            PlayerSync,
            ClientChat,
            ClientAck,
            WeaponShot,
            VehicleShot,
            DamageReport,
            LethalDamageReport,
            ActorDamage,
            ProjectileCreate,
            SatchelDetonate,
            StealthKillRequest,
            RespawnRequest,
            RequestSpawn,
            PickupTouch,
            VehicleEnter,
            VehicleExit,
            VehicleFrame,
            VehicleExplode,
            VehicleDamage,
            VehicleControl,
            VehicleTow,
            VehicleWinch,
            VehicleRemoteExit,
            VehicleRemoteEnter,
            ClientCommand,
            ActionInput,
            DialogResponse,
            DialogFormResponse,
            EntityEdit,
            StudioAction,
            EditCamera,
            MenuInput,
            PlayerListShown,
            OfferResponse,
            RedirectResponse,
            DeathReport,
            ViewStatus,
            ViewAction,
            AuthAssertion,
            PlayerWaypoint,
            WaterApplied,
            ClientPong
        ]
    );
    assert_every_packet_has_a_fixture_and_its_own_id(
        "inbound",
        inbound_fixtures().iter().map(|(_, p)| (name(p), p.encode()[0])),
        &all,
    );
    let (name, all) = packet_names!(
        Outbound,
        [
            ServerKeepalive,
            ServerHello,
            JoinQueued,
            RemotePlayerSync,
            PlayerTraits,
            PlayerLeave,
            PlayerStreamOut,
            ChatMessage,
            ServerAck,
            RemoteWeaponShot,
            RemoteVehicleShot,
            RemoteProjectileCreate,
            RemoteSatchelDetonate,
            RemoteStealthKill,
            RespawnPlayer,
            SpawnPlayer,
            PlayerSkills,
            SetWanted,
            PickupSync,
            VehicleSync,
            VehicleOccupancy,
            RemoteVehicleFrame,
            VehicleSyncer,
            VehicleDeath,
            RemoteVehicleDamage,
            VehicleHealth,
            VehicleTrailer,
            VehicleLift,
            TrainState,
            VehicleRemote,
            VehicleParams,
            VehicleMovingParts,
            ConnectReject,
            AuthAccepted,
            KickNotify,
            RedirectOffer,
            TeleportPlayer,
            GiveWeapon,
            GiveHealth,
            GiveArmor,
            ServerMessage,
            UiTheme,
            PlatformKeys,
            VoicePolicy,
            VoiceChannels,
            ActionDeclare,
            ActionRemove,
            Label3D,
            Checkpoint,
            WorldMarker,
            Blip,
            GangZone,
            BuildingRemoval,
            WaterLevel,
            WorldGravity,
            WorldProperties,
            WorldCeilings,
            WorldGameSpeed,
            TrafficLights,
            ModelDrawDistances,
            ModelHours,
            ModelPhysics,
            SurfaceProperties,
            ColshapeShape,
            ResourceFiles,
            ResourceModels,
            ResourceTextures,
            ResourceLooks,
            ResourceEffects,
            EffectValues,
            EntityEffects,
            ResourceClothes,
            ResourceImages,
            ResourceScreens,
            ScreenData,
            ScreenCamera,
            ResourceHud,
            HudData,
            EntityTextures,
            ResourceAnimations,
            AnimationReplacements,
            ResourceRemove,
            ViewOpen,
            ViewClose,
            ViewData,
            SetWaypoint,
            ObjectState,
            ActorState,
            EffectState,
            WorldWeaponState,
            EditState,
            StudioState,
            StudioRows,
            StudioForm,
            StudioAnswer,
            MenuItems,
            MenuShow,
            MenuHide,
            OfferShow,
            OfferHide,
            ObjectiveMarker,
            HudGauge,
            HudSpeedometer,
            GameHud,
            DialogShow,
            DialogForm,
            DialogHide,
            DialogTableRows,
            DialogTable,
            HudAnnouncement,
            HudCountdown,
            HudStatusLine,
            HudKillFeedAdd,
            HudKillFeedClear,
            HudProgress,
            HudNotificationAdd,
            HudNotificationClear,
            ActionPrompt,
            PlayerWasted,
            PlayerSpawned,
            SetHealth,
            SetArmor,
            SetSkin,
            SetTime,
            SetWeather,
            RunClock,
            DriveByIntervals,
            DamageMultipliers,
            WeaponGlitches,
            ReloadWeapon,
            GarageDoors,
            VehicleTuning,
            VehicleHandling,
            VehicleTransform,
            VehicleColors,
            VehicleDirt,
            VehicleGravity,
            VehicleGhost,
            TakeWeapon,
            SetWeaponAmmo,
            ClearWeapons,
            SetArmedWeapon,
            SetMoney,
            ApplyAnimation,
            ClearAnimations,
            SetAnimationProgress,
            SetAnimationSpeed,
            SetWalkingStyle,
            SetFightingStyle,
            PlayerClothes,
            SetHeadless,
            SetDamageProof,
            SetGhost,
            SetDisabledControls,
            PlayerNametag,
            PlayerChatBubble,
            PlayerListEntry,
            PlayerListPing,
            SetFrozen,
            SetCamera,
            SetOnFire,
            SetSpecialAction,
            SetVelocity,
            SetGravity,
            SetDrunkLevel,
            SetPlayerStats,
            SetWorldBounds,
            PlaySound,
            AudioStreamPlay,
            AudioStreamStop,
            SoundState,
            CreateExplosion,
            CreateProjectile,
            DetonateSatchels,
            DestroySatchels,
            ScopeChanged,
            CreateFire,
            ExtinguishFire,
            WeaponProperties
        ]
    );
    assert_every_packet_has_a_fixture_and_its_own_id(
        "outbound",
        outbound_fixtures().iter().map(|(_, p)| (name(p), p.encode()[0])),
        &all,
    );
}

#[test]
fn a_view_open_with_an_unknown_flag_a_layer_without_a_hud_page_or_a_hud_page_with_auth_sites_is_rejected() {
    let open = outbound_fixtures()
        .into_iter()
        .find(|(n, _)| *n == "view_open")
        .map(|(_, p)| p)
        .expect("the fixture");
    let Outbound::ViewOpen { origins, .. } = &open else {
        unreachable!()
    };
    assert!(origins.iter().any(|&b| b != 0), "the fixture has auth sites");
    let with = |flags: u8, origins: Option<[u8; VIEW_ORIGINS_LEN]>| {
        let mut p = open.clone();
        if let Outbound::ViewOpen {
            flags: f, origins: o, ..
        } = &mut p
        {
            *f = flags;
            if let Some(origins) = origins {
                **o = origins;
            }
        }
        Outbound::decode(&p.encode()).is_some()
    };
    assert!(with(VIEW_FLAG_HUD, Some([0; VIEW_ORIGINS_LEN])));
    assert!(!with(VIEW_FLAG_HUD, None));
    assert!(with(VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER, Some([0; VIEW_ORIGINS_LEN])));
    assert!(!with(VIEW_FLAG_VIEW_LAYER, Some([0; VIEW_ORIGINS_LEN])));
    assert!(!with(0x04, Some([0; VIEW_ORIGINS_LEN])));
}
