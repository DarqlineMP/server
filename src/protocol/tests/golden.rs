use super::*;

// The Rust codec is canonical: `gen_golden_fixtures` writes the committed .bin files, and every other codec (the
// client's, the launcher's) checks itself against the same files. `golden_fixtures_match` then locks the wire format:
// any encoder drift fails until the fixtures are consciously re-blessed.

const FIX_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/fixtures/protocol");

fn audio_url(url: &str) -> Box<[u8; AUDIO_STREAM_URL_LEN]> {
    let mut field = Box::new([0u8; AUDIO_STREAM_URL_LEN]);
    field[..url.len()].copy_from_slice(url.as_bytes());
    field
}

// The single canonical frame baked into the sync fixtures (other codecs' tests build the same value).
fn canon_frame() -> Frame {
    Frame {
        pos: [1.5, -2.5, 3.5],
        yaw: 90.0,
        keys: 0x0155,
        ducked: true,
        cam: [0.1, 0.2, 0.3],
        vel: [1.0, 2.0, 2.0],
        shift: [0.7, 0.8],
        move_state: 6,
        on_ground: true,
        hp: 75.0,
        armor: 50.0,
        alive: true,
        death_epoch: 0,
        weapon: 30,
        state: 0,
        clip: 24,
        total: 287,
        cam_yaw: 0.75,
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
        aim_target: 0x0102,
        physics_rev: 0x0403,
        vital_rev: 0x0605,
        damage_seq: 0x0A09_0807,
    }
}

// The canonical vehicle state baked into the vehicle-frame fixtures (other codecs' tests build the same value).
fn canon_vehicle_state() -> VehicleState {
    VehicleState {
        pos: [2452.0, -1676.0, 13.5],
        rot: [0.0, 0.0, 0.5, 0.75],
        move_speed: [0.25, -0.5, 0.125],
        turn_speed: [0.0, 0.0, 0.0625],
        raw_steer: -0.5,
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
                },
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
            "entity_edit",
            Inbound::EntityEdit {
                event_id: 7,
                action: EDIT_COMMIT,
                kind: EDIT_KIND_VEHICLE,
                id: 9,
                rev: 3,
                pos: [1.0, 2.0, 3.0],
                rot: [10.0, 20.0, 30.0],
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
                    put_resource_model_entry(&mut body, 1194, 3095, 2);
                    put_resource_model_entry(&mut body, 15065, 1271, 300);
                    let mut f = [0u8; RESOURCE_MODELS_BODY_LEN];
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
                frame: canon_frame(),
                skin: 9,
                variant: 7,
                walk_style: 127, // blindman
                fight_style: 6,  // kung fu
                headless: true,
                damage_group: 7,
                relation: Relation { rev: 9, teammate: true },
                gravity: 0.004,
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
                part: 0x09C4,
                siren_rev: 0x0C0D,
                pose_rev: 0x0F10,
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
                state: canon_vehicle_state(),
                relation: Relation { rev: 9, teammate: true },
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
                params: VEHICLE_PARAM_ENGINE | VEHICLE_PARAM_LIGHTS | VEHICLE_PARAM_ALARM | VEHICLE_PARAM_HAS_SIREN,
                doors: 0b00_0011,
                doors_set: 0b00_0010,
                siren_rev: 0x0E0F,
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
            "teleport_player",
            Outbound::TeleportPlayer {
                event_id: 42,
                pos: [1.5, -2.5, 3.5],
                heading: 1.25,
                area: 18,
                ground: true,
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
                dirt: 12,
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
            },
        ),
        (
            "play_sound_interface",
            Outbound::PlaySound {
                event_id: 42,
                sound: 1185,
                pos: None,
            },
        ),
        (
            "audio_stream_play",
            Outbound::AudioStreamPlay {
                event_id: 42,
                volume: 0.5,
                at: Some(([1.5, -2.25, 3.0], 40.0)),
                url: audio_url("https://radio.example.com:8443/live.mp3?bitrate=128"),
            },
        ),
        (
            "audio_stream_play_everywhere",
            Outbound::AudioStreamPlay {
                event_id: 42,
                volume: 1.0,
                at: None,
                url: audio_url("http://93.184.216.34/stream"),
            },
        ),
        ("audio_stream_stop", Outbound::AudioStreamStop { event_id: 42 }),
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
            // Pro deagle: damage 60, the fire loop 0.2 .. 0.6 s, move speed 1.5 and moving while firing.
            "weapon_properties",
            Outbound::WeaponProperties {
                event_id: 42,
                weapon: 24,
                skill: WEAPON_SKILL_PRO,
                mask: 1 | 1 << 4 | 1 << 5 | 1 << 10 | 1 << 12,
                values: [60.0, 0.0, 0.0, 0.0, 0.2, 0.6, 0.0, 0.0, 0.0, 0.0, 1.5, 0.0, 1.0, 0.0],
                rev: 5,
                following: 2,
            },
        ),
        (
            "platform_keys",
            Outbound::PlatformKeys {
                event_id: 5,
                keys: [b'K', 0, b'G'],
            },
        ),
        (
            "voice_policy",
            Outbound::VoicePolicy {
                event_id: 5,
                may_transmit: true,
            },
        ),
        (
            "voice_channels",
            Outbound::VoiceChannels {
                event_id: 5,
                channels: vec![
                    crate::protocol::VoiceChannel {
                        id: 1,
                        name: "Team".into(),
                    },
                    crate::protocol::VoiceChannel {
                        id: 4,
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
            "colshape_shape",
            Outbound::ColshapeShape {
                event_id: 5,
                colshape_id: 9,
                active: true,
                form: COLSHAPE_CYLINDER,
                a: [10.0, -20.0, 3.0],
                b: [4.0, 6.0, 0.0],
                rev: 3,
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
        scale: 1.0,
        pose_rev: 1,
        materials: Vec::new(),
    };
    let decodes = |p: Outbound| Outbound::decode(&p.encode()).is_some();
    assert!(decodes(state(ATTACH_PLAYER, MAX_OBJECT_BONE)));
    assert!(!decodes(state(ATTACH_PLAYER, MAX_OBJECT_BONE + 1)));
    assert!(!decodes(state(ATTACH_VEHICLE, 1)));
    assert!(!decodes(state(ATTACH_NONE, 1)));
    // `broken` is a bool on the wire, before the scale, the pose revision and the material count.
    let mut bytes = state(ATTACH_NONE, 0).encode();
    let broken_at = bytes.len() - 10;
    bytes[broken_at] = 2;
    assert!(Outbound::decode(&bytes).is_none());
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
    // The `Frame` booleans, at the frame's offset 13 in `remote_player_sync` and 5 in `player_sync`.
    const FRAME_BOOLS: [isize; 6] = [31, 65, 74, 90, 91, 96];
    let mut cases: Vec<(&str, isize)> = Vec::new();
    for at in FRAME_BOOLS {
        cases.push(("player_sync", at - 8));
        cases.push(("remote_player_sync", at));
    }
    cases.extend([
        ("vehicle_control", 10),
        ("remote_player_sync", -14), // headless
        ("remote_player_sync", -5),  // the relation's teammate
        ("set_headless", 5),
        ("set_frozen", 5),
        ("set_on_fire", 5),
        ("player_list_entry", 9),
        ("player_nametag", 13),
        ("vehicle_syncer", 9),
        ("vehicle_sync", 9),
        ("give_weapon", 13),
        ("pickup_sync", 30),
    ]);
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
            OfferResponse,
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
            RemotePlayerSync,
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
            ConnectReject,
            AuthAccepted,
            KickNotify,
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
            Blip,
            GangZone,
            BuildingRemoval,
            WaterLevel,
            ColshapeShape,
            ResourceFiles,
            ResourceModels,
            ResourceRemove,
            ViewOpen,
            ViewClose,
            ViewData,
            SetWaypoint,
            ObjectState,
            ActorState,
            EffectState,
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
            GarageDoors,
            VehicleTuning,
            VehicleHandling,
            VehicleTransform,
            VehicleColors,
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
            SetHeadless,
            PlayerNametag,
            PlayerChatBubble,
            PlayerListEntry,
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
            CreateExplosion,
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
