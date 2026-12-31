//! Player packets: sync, spawn, state, vitals, appearance and movement (docs/protocol/player.md).

use super::*;

/// `SetCamera.mode`: the player's own camera, a fixed shot, following another player, flown by the player in an edit
/// session, following a vehicle.
pub const CAMERA_OWN: u8 = 0;

pub const CAMERA_FIXED: u8 = 1;

pub const CAMERA_SPECTATE: u8 = 2;

pub const CAMERA_FREE: u8 = 3;

pub const CAMERA_SPECTATE_VEHICLE: u8 = 4;

const PKT_PLAYER_SYNC: u8 = 0x03;

pub(super) const PKT_REMOTE_PLAYER_SYNC: u8 = 0x04;

const PKT_RESPAWN_REQUEST: u8 = 0x0C;

const PKT_RESPAWN_PLAYER: u8 = 0x0D;

const PKT_PLAYER_SKILLS: u8 = 0x10;

const PKT_SET_WANTED: u8 = 0x11;

const PKT_TELEPORT_PLAYER: u8 = 0x15;

const PKT_DEATH_REPORT: u8 = 0x1B;

const PKT_PLAYER_WASTED: u8 = 0x1C;

const PKT_PLAYER_SPAWNED: u8 = 0x1D;

const PKT_SET_SKIN: u8 = 0x20;

const PKT_SET_MONEY: u8 = 0x28;

const PKT_REQUEST_SPAWN: u8 = 0x29;

const PKT_SPAWN_PLAYER: u8 = 0x2A;

const PKT_APPLY_ANIMATION: u8 = 0x2B;

const PKT_CLEAR_ANIMATIONS: u8 = 0x2C;

const PKT_SET_WALKING_STYLE: u8 = 0x2D;

const PKT_SET_ANIMATION_PROGRESS: u8 = 0x2E;

const PKT_SET_ANIMATION_SPEED: u8 = 0x2F;

const PKT_PLAYER_STREAM_OUT: u8 = 0x45;

const PKT_SET_FIGHTING_STYLE: u8 = 0x56;

const PKT_SET_HEADLESS: u8 = 0x57;

const PKT_SET_DAMAGE_PROOF: u8 = 0xD7;

const PKT_SET_DISABLED_CONTROLS: u8 = 0xD8;

const PKT_SET_GHOST: u8 = 0xD9;

const PKT_SET_FROZEN: u8 = 0x72;

const PKT_SET_CAMERA: u8 = 0x73;

const PKT_SET_VELOCITY: u8 = 0x90;

const PKT_SET_GRAVITY: u8 = 0x91;

const PKT_SET_DRUNK_LEVEL: u8 = 0x92;

const PKT_SET_PLAYER_STATS: u8 = 0x93;

const PKT_SET_WORLD_BOUNDS: u8 = 0x94;

const PKT_PLAY_SOUND: u8 = 0xA4;

const PKT_AUDIO_STREAM_PLAY: u8 = 0xA5;

const PKT_AUDIO_STREAM_STOP: u8 = 0xA6;

const PKT_SOUND_STATE: u8 = 0xC0;

const PKT_SET_ON_FIRE: u8 = 0x58;

const PKT_SET_SPECIAL_ACTION: u8 = 0x59;

const PKT_SCOPE_CHANGED: u8 = 0x5D;

const PKT_PLAYER_CLOTHES: u8 = 0xB7;

/// S->C reliable: the server-set traits of a player shown to the recipient and its relation to the recipient.
const PKT_PLAYER_TRAITS: u8 = 0xC7;

/// Body slots of the player character's clothing (ADR 0086).
pub const CLOTHING_SLOTS: usize = 17;

/// The first number the registry gives a resource clothing item; the game's items are numbered below it.
pub const FIRST_RESOURCE_ITEM: u16 = 1024;

/// Resource clothing items running at a time: their numbers are `FIRST_RESOURCE_ITEM..FIRST_RESOURCE_ITEM + this`.
pub const MAX_RESOURCE_ITEMS: usize = 1024;

/// Whether `item` is a number a resource clothing item takes.
pub fn resource_item_number_ok(item: u16) -> bool {
    (FIRST_RESOURCE_ITEM..FIRST_RESOURCE_ITEM + MAX_RESOURCE_ITEMS as u16).contains(&item)
}

/// Whether every slot holds nothing, a game item of that slot or a resource item number.
pub fn outfit_ok(items: &[u16; CLOTHING_SLOTS]) -> bool {
    items.iter().enumerate().all(|(slot, &item)| {
        item == 0
            || resource_item_number_ok(item)
            || crate::clothing::game_item_entry(item).is_some_and(|(_, s)| usize::from(s) == slot)
    })
}

/// The game sounds a `PlaySound` may name, ascending: interface sounds, world sounds and the starts and stops of the
/// music tracks. Mirrored by the C++ codec. See docs/protocol/player.md §PlaySound.
pub const SOUNDS: [u16; 53] = [
    1002, 1009, 1027, 1039, 1052, 1053, 1054, 1055, 1056, 1057, 1058, 1062, 1063, 1068, 1069, 1076, 1077, 1083, 1084,
    1085, 1095, 1097, 1098, 1100, 1101, 1130, 1131, 1132, 1133, 1134, 1135, 1136, 1137, 1138, 1139, 1140, 1141, 1142,
    1143, 1145, 1147, 1148, 1149, 1150, 1181, 1182, 1183, 1184, 1185, 1186, 1187, 1188, 1190,
];

pub fn sound_ok(sound: u16) -> bool {
    SOUNDS.binary_search(&sound).is_ok()
}

/// The sounds of `SOUNDS` that play at a place in the world, ascending: only these may follow an entity.
pub const WORLD_SOUNDS: [u16; 18] = [
    1002, 1009, 1027, 1039, 1095, 1100, 1101, 1130, 1131, 1132, 1135, 1136, 1140, 1141, 1145, 1147, 1148, 1190,
];

pub fn world_sound_ok(sound: u16) -> bool {
    WORLD_SOUNDS.binary_search(&sound).is_ok()
}

/// Whether a `PlaySound` names a place it can play at: a point, an entity of a kind a sound follows, or neither for an
/// interface sound; only a world sound follows an entity.
pub fn play_sound_place_ok(sound: u16, positional: bool, attach_kind: u8, attach_id: u32) -> bool {
    match attach_kind {
        ATTACH_NONE => attach_id == 0,
        ATTACH_PLAYER | ATTACH_VEHICLE | ATTACH_OBJECT | ATTACH_ACTOR => !positional && world_sound_ok(sound),
        _ => false,
    }
}

/// `AudioStreamPlay.url`: the field, and the longest URL it holds.
pub const AUDIO_STREAM_URL_LEN: usize = 256;

pub const MAX_AUDIO_STREAM_URL_LEN: usize = AUDIO_STREAM_URL_LEN - 1;

/// `AudioStreamPlay.distance`: how far a stream at a point is heard, meters.
pub const MAX_AUDIO_STREAM_DISTANCE: f32 = 500.0;

pub const DEFAULT_AUDIO_STREAM_DISTANCE: f32 = 50.0;

pub fn audio_stream_volume_ok(volume: f32) -> bool {
    (0.0..=1.0).contains(&volume)
}

pub fn audio_stream_distance_ok(distance: f32) -> bool {
    distance > 0.0 && distance <= MAX_AUDIO_STREAM_DISTANCE
}

/// `SoundState`: how far from its entity an attached sound may stand on each axis, m.
pub const MAX_SOUND_OFFSET: f32 = 50.0;

/// Whether a shown `SoundState` is playable: a volume and distance in range, a known attach kind, and a position within
/// the world, or an offset in range when attached.
pub fn sound_state_ok(volume: f32, pos: [f32; 3], distance: f32, attach_kind: u8) -> bool {
    audio_stream_volume_ok(volume)
        && audio_stream_distance_ok(distance)
        && pos.iter().all(|v| v.is_finite())
        && match attach_kind {
            ATTACH_NONE => pos_in_world(pos),
            ATTACH_PLAYER | ATTACH_VEHICLE | ATTACH_OBJECT | ATTACH_ACTOR => {
                pos.iter().all(|v| v.abs() <= MAX_SOUND_OFFSET)
            }
            _ => false,
        }
}

/// An audio stream's address: `http://` or `https://`, a host, an optional port and an optional path and query of
/// visible ASCII, at most `MAX_AUDIO_STREAM_URL_LEN` bytes. The host is a lowercase DNS name under a top-level domain
/// or a public IPv4 address: no credentials, no single-label or `.localhost` name and no private, loopback or
/// link-local address, so nothing that names the player's own network.
pub fn audio_stream_url_str_ok(url: &str) -> bool {
    if url.len() > MAX_AUDIO_STREAM_URL_LEN {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return false;
    };
    let (authority, tail) = match rest.find(['/', '?']) {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let port_ok = port.is_none_or(|p| {
        !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0)
    });
    port_ok && audio_stream_host_ok(host) && tail.bytes().all(|b| b.is_ascii_graphic())
}

fn audio_stream_host_ok(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let tld = labels.last().copied().unwrap_or_default();
    if tld.bytes().all(|b| b.is_ascii_digit()) {
        // Dotted decimal only: four numbers with no leading zero, which a resolver could read as octal.
        let octets: Vec<u8> = labels
            .iter()
            .filter(|l| l.bytes().all(|b| b.is_ascii_digit()) && (l.len() == 1 || !l.starts_with('0')))
            .filter_map(|l| l.parse().ok())
            .collect();
        return labels.len() == 4 && octets.len() == 4 && public_ipv4([octets[0], octets[1], octets[2], octets[3]]);
    }
    labels.len() >= 2
        && tld != "localhost"
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

// Not this network, private, shared, loopback, link-local, IETF protocol assignments, documentation, benchmarking,
// the old 6to4 relay, multicast or reserved.
fn public_ipv4(ip: [u8; 4]) -> bool {
    !matches!(
        ip,
        [0 | 10 | 127, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18..=19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
            | [224..=255, ..]
    )
}

pub fn audio_stream_url_ok(field: &[u8; AUDIO_STREAM_URL_LEN]) -> bool {
    padded_text(field).is_some_and(audio_stream_url_str_ok)
}

/// `AudioStreamPlay.source` / `SoundState.source`: a URL the client fetches itself, or an audio client file of a
/// resource start, which the client has from the server.
pub const AUDIO_SOURCE_URL: u8 = 0;

pub const AUDIO_SOURCE_FILE: u8 = 1;

/// Where the bytes of an audio stream come from: a URL (`audio_stream_url_ok`), or the audio client file `path`
/// (`client_audio_path_str_ok`) of the start `generation` of resource `name`.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioSource {
    Url(Box<[u8; AUDIO_STREAM_URL_LEN]>),
    File {
        name: [u8; RESOURCE_NAME_LEN],
        generation: u32,
        path: [u8; CLIENT_PATH_LEN],
    },
}

impl AudioSource {
    /// What a hidden `SoundState` carries: no source.
    pub fn none() -> Self {
        AudioSource::Url(Box::new([0; AUDIO_STREAM_URL_LEN]))
    }

    pub fn url(url: &str) -> Option<Self> {
        if !audio_stream_url_str_ok(url) {
            return None;
        }
        let mut field = Box::new([0u8; AUDIO_STREAM_URL_LEN]);
        field[..url.len()].copy_from_slice(url.as_bytes());
        Some(AudioSource::Url(field))
    }

    pub fn file(name: &str, generation: u32, path: &str) -> Option<Self> {
        if !resource_name_str_ok(name) || !client_audio_path_str_ok(path) {
            return None;
        }
        let mut name_field = [0u8; RESOURCE_NAME_LEN];
        name_field[..name.len()].copy_from_slice(name.as_bytes());
        let mut path_field = [0u8; CLIENT_PATH_LEN];
        path_field[..path.len()].copy_from_slice(path.as_bytes());
        Some(AudioSource::File {
            name: name_field,
            generation,
            path: path_field,
        })
    }

    /// Whether a client may play it: a URL or a file by their rules.
    pub fn ok(&self) -> bool {
        match self {
            AudioSource::Url(url) => audio_stream_url_ok(url),
            AudioSource::File { name, path, .. } => {
                resource_name_ok(name) && padded_text(path).is_some_and(client_audio_path_str_ok)
            }
        }
    }

    // `[u8 source] [u8 name[32]] [u32 generation] [u8 location[256]]`: the name and generation are zeros for a URL.
    fn put(&self, b: &mut Writer) {
        match self {
            AudioSource::Url(url) => {
                b.u8(AUDIO_SOURCE_URL);
                b.bytes(&[0; RESOURCE_NAME_LEN]);
                b.put(0u32);
                b.bytes(&url[..]);
            }
            AudioSource::File { name, generation, path } => {
                b.u8(AUDIO_SOURCE_FILE);
                b.bytes(name);
                b.put(*generation);
                let mut location = [0u8; AUDIO_STREAM_URL_LEN];
                location[..CLIENT_PATH_LEN].copy_from_slice(path);
                b.bytes(&location);
            }
        }
    }

    // A source of an unknown kind, a URL with a name or generation and a path past its field fail; the rules of each
    // kind are `ok`'s.
    fn read(r: &mut Reader) -> Option<Self> {
        let kind = r.u8()?;
        let name: [u8; RESOURCE_NAME_LEN] = r.array()?;
        let generation = r.u32()?;
        let location: [u8; AUDIO_STREAM_URL_LEN] = r.array()?;
        match kind {
            AUDIO_SOURCE_URL if name == [0; RESOURCE_NAME_LEN] && generation == 0 => {
                Some(AudioSource::Url(Box::new(location)))
            }
            AUDIO_SOURCE_FILE if location[CLIENT_PATH_LEN..].iter().all(|&b| b == 0) => Some(AudioSource::File {
                name,
                generation,
                path: location[..CLIENT_PATH_LEN].try_into().ok()?,
            }),
            _ => None,
        }
    }
}

/// Special actions (`Frame.special_action`, `SetSpecialAction`): none, wearing a jetpack, hands up, on the phone, one of
/// four dances (`SPECIAL_ACTION_DANCE1 + style - 1`), carrying, holding a beer, a cigarette, a wine bottle or a Sprunk
/// can, cuffed, or urinating.
pub const SPECIAL_ACTION_NONE: u8 = 0;

pub const SPECIAL_ACTION_JETPACK: u8 = 1;

pub const SPECIAL_ACTION_HANDS_UP: u8 = 2;

pub const SPECIAL_ACTION_PHONE: u8 = 3;

pub const SPECIAL_ACTION_DANCE1: u8 = 4;

pub const SPECIAL_ACTION_DANCE2: u8 = 5;

pub const SPECIAL_ACTION_DANCE3: u8 = 6;

pub const SPECIAL_ACTION_DANCE4: u8 = 7;

pub const SPECIAL_ACTION_CARRY: u8 = 8;

pub const SPECIAL_ACTION_BEER: u8 = 9;

pub const SPECIAL_ACTION_SMOKE: u8 = 10;

pub const SPECIAL_ACTION_WINE: u8 = 11;

pub const SPECIAL_ACTION_SPRUNK: u8 = 12;

pub const SPECIAL_ACTION_CUFFED: u8 = 13;

pub const SPECIAL_ACTION_URINATE: u8 = 14;

pub const MAX_SPECIAL_ACTION: u8 = SPECIAL_ACTION_URINATE;

/// Whether the special action puts an item in the hand that the player uses with the attack key (`Frame.special_uses`).
pub const fn special_action_holds_item(action: u8) -> bool {
    matches!(
        action,
        SPECIAL_ACTION_BEER | SPECIAL_ACTION_SMOKE | SPECIAL_ACTION_WINE | SPECIAL_ACTION_SPRUNK
    )
}

/// How far from the origin a camera position or look-at point can be on any axis; the client drops a shot past it.
pub const MAX_CAMERA_COORD: f32 = 100_000.0;
/// The longest transition to a fixed camera; the client caps a longer one.
pub const MAX_CAMERA_TRANSITION_MS: u32 = 60_000;
/// The shortest distance between a fixed camera and its look-at point.
pub const MIN_CAMERA_LOOK_DISTANCE: f32 = 0.01;

/// Whether a camera position or look-at point is finite and within `MAX_CAMERA_COORD` on every axis.
pub(crate) fn camera_point_ok(point: [f32; 3]) -> bool {
    point.iter().all(|v| v.is_finite() && v.abs() <= MAX_CAMERA_COORD)
}

/// The highest parachute stage a frame carries (3 = canopy); a frame above it is dropped.
pub const MAX_PARACHUTE_STAGE: u8 = 3;

/// The highest `Frame::state`, the game's weapon state: ready, firing, reloading, out of ammo, a melee hit landing.
pub const MAX_WEAPON_STATE: u8 = 4;

/// Bounds of the jetpack controls in a frame: strafe and thrust angle (radians) as the game keeps them.
pub const JET_STRAFE_MAX: f32 = 3.0;

pub const JET_ANGLE_MAX: f32 = 1.5;

/// Highest interior (the game's area code) a spawn or teleport may carry; clients drop a packet above it.
pub const MAX_AREA: i32 = 255;

/// Highest valid wanted level: SA DE uses 0..6 stars. The server clamps/rejects out of range before relay.
pub const MAX_WANTED_LEVEL: u8 = 6;

/// Fighting style of a fresh connection: grab-kick, the game's own player default.
pub const DEFAULT_FIGHTING_STYLE: u8 = 15;

/// Player fighting styles: 4 normal, 5 boxing, 6 kung fu, 7 knee-head, 15 grab-kick, 16 elbow. 8..=14 are the melee
/// weapons' own combo sets, not player styles.
pub const fn is_fighting_style(style: u8) -> bool {
    matches!(style, 4..=7 | 15 | 16)
}

/// `SetVelocity` bound, units per step (100 m/s).
pub const MAX_SET_VELOCITY: f32 = 2.0;

/// A player's gravity, units per step squared: the game's own, and how far either way it may go.
pub const DEFAULT_GRAVITY: f32 = 0.008;

pub const MAX_GRAVITY: f32 = 0.1;

/// `SetPlayerStats` bound and default: a full bar.
pub const MAX_PLAYER_STAT: u16 = 1000;

/// `SetWorldBounds` corners stay within the world a frame may report.
pub const MAX_WORLD_BOUND: f32 = 6650.0;

/// Whether a `SetVelocity` speed, units per step, is one the client writes.
pub fn set_velocity_ok(vel: [f32; 3]) -> bool {
    vel.iter().all(|v| v.is_finite()) && vel.iter().map(|v| v * v).sum::<f32>() <= MAX_SET_VELOCITY * MAX_SET_VELOCITY
}

/// A ghost mode (ADR 0135): the player collides with everyone.
pub const GHOST_NONE: u32 = 0;
/// A ghost mode: the player passes through every player. Any other value is a group whose members pass through each other.
pub const GHOST_EVERYONE: u32 = u32::MAX;

/// Damage protection classes (ADR 0133): damage another player deals.
pub const DAMAGE_PROOF_PLAYERS: u8 = 0x01;
/// Damage protection classes: everything else (the world, the player's own weapons, actors and world weapons).
pub const DAMAGE_PROOF_ENVIRONMENT: u8 = 0x02;
/// Every damage protection class.
pub const DAMAGE_PROOF_ALL: u8 = DAMAGE_PROOF_PLAYERS | DAMAGE_PROOF_ENVIRONMENT;

/// Whether a set of damage protection classes names only known classes.
pub fn damage_proof_ok(classes: u8) -> bool {
    classes & !DAMAGE_PROOF_ALL == 0
}

/// Player controls a gamemode can disable (`SetDisabledControls`): attacking with the player's own weapons.
pub const CONTROL_FIRE: u16 = 0x0001;
/// Player controls: aiming.
pub const CONTROL_AIM: u16 = 0x0002;
/// Player controls: switching weapons.
pub const CONTROL_WEAPON_SWITCH: u16 = 0x0004;
/// Player controls: getting into and out of vehicles.
pub const CONTROL_ENTER_EXIT: u16 = 0x0008;
/// Player controls: sprinting.
pub const CONTROL_SPRINT: u16 = 0x0010;
/// Player controls: jumping.
pub const CONTROL_JUMP: u16 = 0x0020;
/// Player controls: crouching.
pub const CONTROL_CROUCH: u16 = 0x0040;
/// Player controls: firing the weapons of a vehicle.
pub const CONTROL_VEHICLE_FIRE: u16 = 0x0080;
/// Every player control.
pub const CONTROLS_ALL: u16 = 0x00FF;

/// Whether a set of player controls names only known controls.
pub fn controls_ok(controls: u16) -> bool {
    controls & !CONTROLS_ALL == 0
}

/// The bits of `Frame.keys` that report the actions of `controls`; switching weapons has none.
pub fn control_keys(controls: u16) -> u32 {
    const KEYS: [(u16, u32); 7] = [
        (CONTROL_FIRE, 1 << 7),
        (CONTROL_AIM, 1 << 8),
        (CONTROL_ENTER_EXIT, 1 << 10),
        (CONTROL_SPRINT, 1 << 4),
        (CONTROL_JUMP, 1 << 5),
        (CONTROL_CROUCH, 1 << 9),
        (CONTROL_VEHICLE_FIRE, 1 << 16),
    ];
    KEYS.iter()
        .filter(|(control, _)| controls & control != 0)
        .fold(0, |keys, (_, key)| keys | key)
}

/// Whether a player's gravity is one the client applies.
pub fn gravity_ok(gravity: f32) -> bool {
    gravity.is_finite() && gravity.abs() <= MAX_GRAVITY
}

/// Whether a vehicle's gravity vector is one the client applies: no longer than `MAX_GRAVITY`, but for the rounding of its
/// length.
pub fn gravity_vector_ok(gravity: [f32; 3]) -> bool {
    gravity.iter().all(|v| v.is_finite()) && gravity.iter().map(|v| v * v).sum::<f32>().sqrt() <= MAX_GRAVITY * 1.000001
}

/// Whether world bounds are a rectangle with an area inside the world.
pub fn world_bounds_ok(min: [f32; 2], max: [f32; 2]) -> bool {
    min.iter()
        .chain(max.iter())
        .all(|v| v.is_finite() && v.abs() <= MAX_WORLD_BOUND)
        && min[0] < max[0]
        && min[1] < max[1]
}

/// The text of a NUL-padded name field: non-empty, NUL-terminated inside the field, zeros after.
pub fn padded_text(field: &[u8]) -> Option<&str> {
    let end = field.iter().position(|&b| b == 0)?;
    if end == 0 || field[end..].iter().any(|&b| b != 0) {
        return None;
    }
    std::str::from_utf8(&field[..end]).ok()
}

/// Animation speed sanity bound for `SetAnimationSpeed` / `ApplyAnimation.speed`: a PRODUCT bound
/// (the engine's association rate takes any float; 0 = paused), mirrored by the C++ codec's strict decode.
pub const MAX_ANIM_SPEED: f32 = 10.0;

/// `ApplyAnimation.flags` bits (mirrored by the C++ codec). DONT_INTERRUPT: the animation refuses interruption and
/// movement does not cancel it. RETAIN_STATE: re-duck at the end if ducked at apply.
pub const ANIM_FLAG_LOOP: u8 = 0x01;

pub const ANIM_FLAG_LOCK_X: u8 = 0x02;

pub const ANIM_FLAG_LOCK_Y: u8 = 0x04;

pub const ANIM_FLAG_FREEZE: u8 = 0x08;

pub const ANIM_FLAG_DONT_INTERRUPT: u8 = 0x10;

pub const ANIM_FLAG_RETAIN_STATE: u8 = 0x20;

/// `Frame::aim_target` of a player aiming at no other player.
pub const NO_AIM_TARGET: u16 = 0xFFFF;

/// `Frame::keys` bits with a meaning (forward .. nitro, docs/protocol/player.md §The keys bitmask); the rest are noise
/// from a hostile client.
pub const FRAME_KEYS: u32 = 0x0003_FFFF;

/// `Frame::keys` bits a receiver replays on its copy (forward .. aim); the relay carries only these.
pub const REPLAYED_KEYS: u32 = 0x0000_01FF;

/// `Frame` flags byte: the booleans and whether the jetpack block, the item-use count and the carrier block follow.
const FRAME_DUCKED: u8 = 0x01;
const FRAME_ON_GROUND: u8 = 0x02;
const FRAME_ALIVE: u8 = 0x04;
const FRAME_PAUSED: u8 = 0x08;
const FRAME_ON_FIRE: u8 = 0x10;
const FRAME_JETPACK: u8 = 0x20;
const FRAME_USES: u8 = 0x40;
const FRAME_CARRIER: u8 = 0x80;

/// The most carriages behind a train's locomotive, the highest `CarrierKind::Vehicle` carriage.
pub const MAX_CARRIAGE: u8 = 3;
/// The longest offset a carrier may give, m: past the largest object's reach. The wire holds more.
pub const MAX_CARRIER_OFFSET: f32 = 1000.0;
const CARRIER_VEHICLE: u8 = 1;
const CARRIER_OBJECT: u8 = 2;

/// What a standing player stands on: a server vehicle, `carriage` n > 0 for the n-th carriage of its train, or a server
/// object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarrierKind {
    Vehicle { carriage: u8 },
    Object,
}

/// The carrier a frame names and the body's position in the carrier's axes (right, forward, up), m. The owner claims it,
/// the relay carries the one the server accepted (docs/protocol/player.md §PlayerSync).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carrier {
    pub kind: CarrierKind,
    pub id: u32,
    pub offset: [f32; 3],
}

impl Carrier {
    /// Wire size of the carrier block.
    pub const SIZE: usize = 1 + 4 + 1 + 9;

    fn encode(&self, b: &mut Writer) {
        let (kind, carriage) = match self.kind {
            CarrierKind::Vehicle { carriage } => (CARRIER_VEHICLE, carriage),
            CarrierKind::Object => (CARRIER_OBJECT, 0),
        };
        b.u8(kind);
        b.put(self.id);
        b.u8(carriage);
        b.position(&self.offset);
    }

    // `None` for a kind other than a vehicle or an object, a carriage past `MAX_CARRIAGE` or an object with a carriage.
    fn read(r: &mut Reader) -> Option<Carrier> {
        let kind = r.u8()?;
        let id = r.u32()?;
        let carriage = r.u8()?;
        let offset = r.position()?;
        let kind = match (kind, carriage) {
            (CARRIER_VEHICLE, c) if c <= MAX_CARRIAGE => CarrierKind::Vehicle { carriage: c },
            (CARRIER_OBJECT, 0) => CarrierKind::Object,
            _ => return None,
        };
        Some(Carrier { kind, id, offset })
    }

    /// Whether the offset is one a carrier may give: finite and no longer than `MAX_CARRIER_OFFSET`.
    pub fn offset_valid(&self) -> bool {
        let len = self.offset.iter().map(|c| c * c).sum::<f32>().sqrt();
        len.is_finite() && len <= MAX_CARRIER_OFFSET
    }
}

/// Per-tick motion + input of a player: `PlayerSync` carries it with the owner's echoes, `RemotePlayerSync` without them
/// (`encode_motion`, `encode_echo`). The wire is fixed point (`fixed`): the position in mm-steps, the angles in 1/65536 of
/// a turn, the vectors in i16, health and armor in 1/64; the jetpack block travels only while a control is not 0, the
/// item-use count only while it is not 0.
/// Server-set traits of the player ride `PlayerTraits`. The server reads `hp`/`armor` (never relays a lethal hp while it
/// holds the sender alive, ADR 0017), `alive` (life state; death actuation itself rides the reliable events) and the
/// weapon fields (inventory observation). Field semantics: docs/protocol/player.md.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub keys: u32,
    pub ducked: bool,
    pub cam: [f32; 3],
    pub vel: [f32; 3],
    pub move_state: u8,
    pub on_ground: bool,
    pub hp: f32,
    pub armor: f32,
    pub alive: bool,
    pub weapon: u8,
    pub state: u8,
    pub clip: u16,
    pub total: u16,
    pub cam_yaw: f32,
    // Last APPLIED inventory revision echoed by the client: weapon/ammo observations count only when it equals the
    // current rev, so a frame racing an in-flight mutation can't drag the store down. u16 so a mutation burst can't wrap
    // within one frame's flight. Not relayed.
    pub weapon_rev: u16,
    // The sender's parachute stage (0 none, 1 skydive, 2 open, 3 canopy), relayed verbatim.
    pub parachute_stage: u8,
    // The sender's game is paused (menu open): its body is frozen and its input neutral. The server keeps the edge as the
    // player's pause state.
    pub paused: bool,
    // The sender is burning (an observation of its own copy, relayed verbatim); `SetOnFire` only commands the owner.
    pub on_fire: bool,
    // The sender's special action as its own ped shows it (`SPECIAL_ACTION_*`). The server relays its own value: the
    // frame can only end the action the server set.
    pub special_action: u8,
    // Last APPLIED `SetSpecialAction` revision echoed by the client: the observation counts only when it equals the
    // current rev, so a frame from before the set can't end it. Not relayed.
    pub special_rev: u16,
    // The sender's jetpack controls after its input step, 0 without a jetpack: thrust (-1 down, 0, 1 up), stop, strafe
    // (-3..=3) and thrust angle (radians). Every receiver flies the sender's copy with them.
    pub jet_thrust: i8,
    pub jet_stop: bool,
    pub jet_strafe: f32,
    pub jet_angle: f32,
    // How many times the sender used the item of its special action (`special_action_holds_item`): a sip or a puff,
    // counted from 0 at each `SetSpecialAction` and wrapping. Every receiver plays a use on the sender's copy when it
    // changes; the server relays the count it accepted.
    pub special_uses: u8,
    // The player the sender aims at (`NO_AIM_TARGET`: none), a claim the server checks. Not relayed.
    pub aim_target: u16,
    // Last APPLIED `SetVelocity` / `SetGravity` revision echoed by the client: the movement check takes what those
    // commands allow up to it. Not relayed.
    pub physics_rev: u16,
    // What the sender stands on, while it stands on a server vehicle or object: the owner's claim, and in the relay the
    // carrier the server accepted (ADR 0128).
    pub carrier: Option<Carrier>,
    // Last health / armor command revision the client took, applied or dropped: the vitals count against the server's
    // only when it is the current one. Not relayed.
    pub vital_rev: u16,
    // The seq of the last `DamageReport` the client sent when it took these vitals: the server takes the report first.
    // Not relayed.
    pub damage_seq: u32,
}

/// Hand-rolled so the zero/keepalive frame is GROUNDED, matching the C++ default; a derived `Default` would make it
/// airborne. The echoes are what a decoded `RemotePlayerSync` carries.
impl Default for Frame {
    fn default() -> Self {
        Frame {
            pos: [0.0; 3],
            yaw: 0.0,
            keys: 0,
            ducked: false,
            cam: [0.0; 3],
            vel: [0.0; 3],
            move_state: 0,
            on_ground: true,
            hp: 0.0,
            armor: 0.0,
            alive: true, // a fresh/keepalive frame is a connected, living player (death is latched false)
            weapon: 0,   // WEAPON_UNARMED
            state: 0,    // WEAPONSTATE_READY
            clip: 0,
            total: 0,
            cam_yaw: 0.0,
            weapon_rev: 0,
            parachute_stage: 0,
            paused: false,
            on_fire: false,
            special_action: SPECIAL_ACTION_NONE,
            special_rev: 0,
            jet_thrust: 0,
            jet_stop: false,
            jet_strafe: 0.0,
            jet_angle: 0.0,
            special_uses: 0,
            aim_target: NO_AIM_TARGET,
            physics_rev: 0,
            carrier: None,
            vital_rev: 0,
            damage_seq: 0,
        }
    }
}

/// Width of `keys` in a frame's motion: the owner sends every key (u32), the relay only the replayed ones (u16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FrameKeys {
    Owner,
    Relay,
}

impl Frame {
    /// Wire size of the owner's motion without the jetpack block.
    pub const MOTION_SIZE: usize = 9 + 2 + 4 + 1 + 6 + 6 + 1 + 2 + 2 + 1 + 2 + 2 + 2 + 1;
    /// Wire size of the relayed motion without the jetpack block: `keys` is a u16.
    pub const RELAY_MOTION_SIZE: usize = Self::MOTION_SIZE - 2;
    /// Wire size of the jetpack block.
    pub const JETPACK_SIZE: usize = 1 + 1 + 2 + 2;
    /// Wire size of the item-use count.
    pub const USES_SIZE: usize = 1;
    /// Wire size of the owner's echoes.
    pub const ECHO_SIZE: usize = 2 + 2 + 2 + 2 + 2 + 4;

    /// Whether the jetpack block travels: a control is not 0.
    fn has_jetpack_block(&self) -> bool {
        self.jet_thrust != 0 || self.jet_stop || self.jet_strafe != 0.0 || self.jet_angle != 0.0
    }

    /// Appends the motion, the part both directions carry (field order = wire order). The relay keeps only the replayed
    /// keys.
    pub(super) fn encode_motion(&self, b: &mut Writer, keys: FrameKeys) {
        let jetpack = self.has_jetpack_block();
        b.position(&self.pos);
        b.turn(self.yaw, TURN_DEGREES);
        match keys {
            FrameKeys::Owner => b.put(self.keys),
            FrameKeys::Relay => b.put((self.keys & REPLAYED_KEYS) as u16),
        }
        let flags = [
            (self.ducked, FRAME_DUCKED),
            (self.on_ground, FRAME_ON_GROUND),
            (self.alive, FRAME_ALIVE),
            (self.paused, FRAME_PAUSED),
            (self.on_fire, FRAME_ON_FIRE),
            (jetpack, FRAME_JETPACK),
            (self.special_uses != 0, FRAME_USES),
            (self.carrier.is_some(), FRAME_CARRIER),
        ]
        .into_iter()
        .fold(0, |acc, (set, bit)| if set { acc | bit } else { acc });
        b.u8(flags);
        for v in self.cam {
            b.fixed_i16(v, UNIT_SCALE);
        }
        for v in self.vel {
            b.fixed_i16(v, VELOCITY_SCALE);
        }
        b.u8((self.move_state & 0x07) | (self.state & 0x07) << 3 | (self.parachute_stage & 0x03) << 6);
        b.put(fixed::vital_steps(self.hp));
        b.put(fixed::vital_steps(self.armor));
        b.u8(self.weapon);
        b.put(self.clip);
        b.put(self.total);
        b.turn(self.cam_yaw, TURN_RADIANS);
        b.u8(self.special_action);
        if jetpack {
            b.put(self.jet_thrust);
            b.u8(self.jet_stop as u8);
            b.fixed_i16(self.jet_strafe, WIDE_SCALE);
            b.fixed_i16(self.jet_angle, WIDE_SCALE);
        }
        if self.special_uses != 0 {
            b.u8(self.special_uses);
        }
        if let Some(carrier) = &self.carrier {
            carrier.encode(b);
        }
    }

    /// Appends the owner's echoes, which only `PlayerSync` carries.
    pub(super) fn encode_echo(&self, b: &mut Writer) {
        b.put(self.weapon_rev);
        b.put(self.special_rev);
        b.put(self.aim_target);
        b.put(self.physics_rev);
        b.put(self.vital_rev);
        b.put(self.damage_seq);
    }

    /// Reads the motion; the echoes keep their defaults. `None` for a malformed carrier block.
    pub(super) fn read_motion(r: &mut Reader, keys: FrameKeys) -> Option<Frame> {
        let pos = r.position()?;
        let yaw = r.turn(TURN_DEGREES)?;
        let keys = match keys {
            FrameKeys::Owner => r.u32()?,
            FrameKeys::Relay => u32::from(r.u16()?),
        };
        let flags = r.u8()?;
        let cam = [
            r.fixed_i16(UNIT_SCALE)?,
            r.fixed_i16(UNIT_SCALE)?,
            r.fixed_i16(UNIT_SCALE)?,
        ];
        let vel = [
            r.fixed_i16(VELOCITY_SCALE)?,
            r.fixed_i16(VELOCITY_SCALE)?,
            r.fixed_i16(VELOCITY_SCALE)?,
        ];
        let pose = r.u8()?;
        let mut frame = Frame {
            pos,
            yaw,
            keys,
            ducked: flags & FRAME_DUCKED != 0,
            cam,
            vel,
            move_state: pose & 0x07,
            on_ground: flags & FRAME_ON_GROUND != 0,
            hp: r.fixed_u16(VITAL_SCALE)?,
            armor: r.fixed_u16(VITAL_SCALE)?,
            alive: flags & FRAME_ALIVE != 0,
            weapon: r.u8()?,
            state: pose >> 3 & 0x07,
            clip: r.u16()?,
            total: r.u16()?,
            cam_yaw: r.turn(TURN_RADIANS)?,
            parachute_stage: pose >> 6,
            paused: flags & FRAME_PAUSED != 0,
            on_fire: flags & FRAME_ON_FIRE != 0,
            special_action: r.u8()?,
            ..Frame::default()
        };
        if flags & FRAME_JETPACK != 0 {
            frame.jet_thrust = r.i8()?;
            frame.jet_stop = r.bool()?;
            frame.jet_strafe = r.fixed_i16(WIDE_SCALE)?;
            frame.jet_angle = r.fixed_i16(WIDE_SCALE)?;
        }
        if flags & FRAME_USES != 0 {
            frame.special_uses = r.u8()?;
        }
        if flags & FRAME_CARRIER != 0 {
            frame.carrier = Some(Carrier::read(r)?);
        }
        Some(frame)
    }

    /// Reads the owner's echoes into the frame.
    pub(super) fn read_echo(mut self, r: &mut Reader) -> Option<Frame> {
        self.weapon_rev = r.u16()?;
        self.special_rev = r.u16()?;
        self.aim_target = r.u16()?;
        self.physics_rev = r.u16()?;
        self.vital_rev = r.u16()?;
        self.damage_seq = r.u32()?;
        Some(self)
    }
}

/// What the server sets of a player and its observers show on its copy, apart from the frame: model, appearance,
/// styles, head, damage group, body gravity, damage protection and ghost mode. `PlayerTraits` carries them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerTraits {
    pub skin: u32,
    pub variant: u16,
    pub walk_style: u8,
    pub fight_style: u8,
    pub headless: bool,
    pub damage_group: u32,
    pub gravity: f32,
    /// The classes of damage the player is protected from (`DAMAGE_PROOF_*`).
    pub damage_proof: u8,
    /// Whom the player passes through (`GHOST_*` or a group).
    pub ghost: u32,
}

impl PlayerTraits {
    fn encode_into(&self, b: &mut Writer) {
        b.put(self.skin);
        b.put(self.variant);
        b.u8(self.walk_style);
        b.u8(self.fight_style);
        b.u8(self.headless as u8);
        b.put(self.damage_group);
        b.put(self.gravity);
        b.u8(self.damage_proof);
        b.put(self.ghost);
    }

    fn read(r: &mut Reader) -> Option<PlayerTraits> {
        Some(PlayerTraits {
            skin: r.u32()?,
            variant: r.u16()?,
            walk_style: r.u8()?,
            fight_style: r.u8()?,
            headless: r.bool()?,
            damage_group: r.u32()?,
            gravity: r.f32().filter(|&g| gravity_ok(g))?,
            damage_proof: r.u8().filter(|&c| damage_proof_ok(c))?,
            ghost: r.u32()?,
        })
    }
}

impl Inbound {
    pub(super) fn decode_player(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_PLAYER_SYNC => {
                let mut r = Reader::new(payload);
                let seq = r.u32()?;
                let frame = Frame::read_motion(&mut r, FrameKeys::Owner)?.read_echo(&mut r)?;
                let packet = Inbound::PlayerSync { seq, frame };
                r.finish(packet)
            }
            PKT_RESPAWN_REQUEST => Reader::new(payload).finish(Inbound::RespawnRequest),
            PKT_REQUEST_SPAWN => Reader::new(payload).finish(Inbound::RequestSpawn),
            PKT_DEATH_REPORT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::DeathReport {
                    event_id: r.u32()?,
                    weapon: r.u8()?,
                    anim_group: u16::from_le_bytes([r.u8()?, r.u8()?]),
                    anim: u16::from_le_bytes([r.u8()?, r.u8()?]),
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_player(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::PlayerSync { seq, frame } => {
                let mut b = Writer::new(PKT_PLAYER_SYNC);
                b.put(seq);
                frame.encode_motion(&mut b, FrameKeys::Owner);
                frame.encode_echo(&mut b);
                b.finish()
            }
            Inbound::RespawnRequest => Writer::new(PKT_RESPAWN_REQUEST).finish(),
            Inbound::RequestSpawn => Writer::new(PKT_REQUEST_SPAWN).finish(),
            Inbound::DeathReport {
                event_id,
                weapon,
                anim_group,
                anim,
            } => {
                let mut b = Writer::new(PKT_DEATH_REPORT);
                b.put(event_id);
                b.u8(weapon);
                b.put(anim_group);
                b.put(anim);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_player(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::RemotePlayerSync {
                id,
                player_token,
                seq,
                frame,
            } => {
                let mut b = Writer::new(PKT_REMOTE_PLAYER_SYNC);
                b.put(id);
                b.put(player_token);
                b.put(seq);
                frame.encode_motion(&mut b, FrameKeys::Relay);
                b.finish()
            }
            Outbound::PlayerTraits {
                id,
                player_token,
                event_id,
                traits,
                relation,
            } => {
                let mut b = Writer::new(PKT_PLAYER_TRAITS);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                traits.encode_into(&mut b);
                wr_relation(&mut b, &relation);
                b.finish()
            }
            Outbound::PlayerStreamOut {
                id,
                player_token,
                event_id,
                last_seq,
                last_shot_order,
            } => {
                let mut b = Writer::new(PKT_PLAYER_STREAM_OUT);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.put(last_seq);
                b.put(last_shot_order);
                b.finish()
            }
            Outbound::RespawnPlayer {
                spawn,
                heading,
                area,
                life,
            } => {
                let mut b = Writer::new(PKT_RESPAWN_PLAYER);
                b.vec3(&spawn);
                b.put(heading);
                b.put(area);
                b.put(life);
                b.finish()
            }
            Outbound::SpawnPlayer {
                spawn,
                heading,
                area,
                skin,
                variant,
            } => {
                let mut b = Writer::new(PKT_SPAWN_PLAYER);
                b.vec3(&spawn);
                b.put(heading);
                b.put(area);
                b.put(skin);
                b.put(variant);
                b.finish()
            }
            Outbound::PlayerSkills {
                id,
                player_token,
                event_id,
                skills,
            } => {
                let mut b = Writer::new(PKT_PLAYER_SKILLS);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                for s in skills {
                    b.put(s);
                }
                b.finish()
            }
            Outbound::SetWanted { event_id, level } => {
                let mut b = Writer::new(PKT_SET_WANTED);
                b.put(event_id);
                b.u8(level);
                b.finish()
            }
            Outbound::TeleportPlayer {
                event_id,
                pos,
                heading,
                area,
                ground,
                camera_behind,
            } => {
                let mut b = Writer::new(PKT_TELEPORT_PLAYER);
                b.put(event_id);
                b.vec3(&pos);
                b.put(heading);
                b.put(area);
                b.u8(u8::from(ground));
                b.u8(u8::from(camera_behind));
                b.finish()
            }
            Outbound::PlayerWasted {
                id,
                player_token,
                event_id,
                weapon,
                anim_group,
                anim,
            } => {
                let mut b = Writer::new(PKT_PLAYER_WASTED);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.u8(weapon);
                b.put(anim_group);
                b.put(anim);
                b.finish()
            }
            Outbound::PlayerSpawned {
                id,
                player_token,
                event_id,
                spawn,
                heading,
                sync_seq,
            } => {
                let mut b = Writer::new(PKT_PLAYER_SPAWNED);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.vec3(&spawn);
                b.put(heading);
                b.put(sync_seq);
                b.finish()
            }
            Outbound::SetSkin {
                event_id,
                model,
                variant,
            } => {
                let mut b = Writer::new(PKT_SET_SKIN);
                b.put(event_id);
                b.put(model);
                b.put(variant);
                b.finish()
            }
            Outbound::SetMoney { event_id, amount } => {
                let mut b = Writer::new(PKT_SET_MONEY);
                b.put(event_id);
                b.put(amount);
                b.finish()
            }
            Outbound::ApplyAnimation {
                id,
                player_token,
                event_id,
                lib,
                name,
                delta,
                flags,
                time,
                speed,
                elapsed_ms,
            } => {
                let mut b = Writer::new(PKT_APPLY_ANIMATION);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.bytes(&lib);
                b.bytes(&name);
                b.put(delta);
                b.u8(flags);
                b.put(time);
                b.put(speed);
                b.put(elapsed_ms);
                b.finish()
            }
            Outbound::ClearAnimations {
                id,
                player_token,
                event_id,
            } => {
                let mut b = Writer::new(PKT_CLEAR_ANIMATIONS);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.finish()
            }
            Outbound::SetAnimationProgress {
                id,
                player_token,
                event_id,
                progress,
            } => {
                let mut b = Writer::new(PKT_SET_ANIMATION_PROGRESS);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.put(progress);
                b.finish()
            }
            Outbound::SetAnimationSpeed {
                id,
                player_token,
                event_id,
                speed,
            } => {
                let mut b = Writer::new(PKT_SET_ANIMATION_SPEED);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.put(speed);
                b.finish()
            }
            Outbound::SetWalkingStyle { event_id, style } => {
                let mut b = Writer::new(PKT_SET_WALKING_STYLE);
                b.put(event_id);
                b.u8(style);
                b.finish()
            }
            Outbound::PlayerClothes {
                id,
                player_token,
                event_id,
                items,
            } => {
                let mut b = Writer::new(PKT_PLAYER_CLOTHES);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                for item in items {
                    b.put(item);
                }
                b.finish()
            }
            Outbound::SetFightingStyle { event_id, style } => {
                let mut b = Writer::new(PKT_SET_FIGHTING_STYLE);
                b.put(event_id);
                b.u8(style);
                b.finish()
            }
            Outbound::SetHeadless { event_id, headless } => {
                let mut b = Writer::new(PKT_SET_HEADLESS);
                b.put(event_id);
                b.u8(headless as u8);
                b.finish()
            }
            Outbound::SetGhost { event_id, ghost } => {
                let mut b = Writer::new(PKT_SET_GHOST);
                b.put(event_id);
                b.put(ghost);
                b.finish()
            }
            Outbound::SetDamageProof { event_id, classes } => {
                let mut b = Writer::new(PKT_SET_DAMAGE_PROOF);
                b.put(event_id);
                b.u8(classes);
                b.finish()
            }
            Outbound::SetDisabledControls { event_id, controls } => {
                let mut b = Writer::new(PKT_SET_DISABLED_CONTROLS);
                b.put(event_id);
                b.put(controls);
                b.finish()
            }
            Outbound::SetFrozen { event_id, frozen } => {
                let mut b = Writer::new(PKT_SET_FROZEN);
                b.put(event_id);
                b.u8(frozen as u8);
                b.finish()
            }
            Outbound::SetCamera {
                event_id,
                mode,
                pos,
                look_at,
                transition_ms,
                target,
                prev_action,
                next_action,
            } => {
                let mut b = Writer::new(PKT_SET_CAMERA);
                b.put(event_id);
                b.u8(mode);
                for v in pos.iter().chain(look_at.iter()) {
                    b.put(v);
                }
                b.put(transition_ms);
                put_player_ref(&mut b, target);
                b.put(prev_action);
                b.put(next_action);
                b.finish()
            }
            Outbound::SetOnFire { event_id, on_fire } => {
                let mut b = Writer::new(PKT_SET_ON_FIRE);
                b.put(event_id);
                b.u8(on_fire as u8);
                b.finish()
            }
            Outbound::SetSpecialAction { event_id, action, rev } => {
                let mut b = Writer::new(PKT_SET_SPECIAL_ACTION);
                b.put(event_id);
                b.u8(action);
                b.put(rev);
                b.finish()
            }
            Outbound::SetVelocity {
                event_id,
                vel,
                life,
                rev,
            } => {
                let mut b = Writer::new(PKT_SET_VELOCITY);
                b.put(event_id);
                for v in vel {
                    b.put(v);
                }
                b.put(life);
                b.put(rev);
                b.finish()
            }
            Outbound::SetGravity { event_id, gravity, rev } => {
                let mut b = Writer::new(PKT_SET_GRAVITY);
                b.put(event_id);
                b.put(gravity);
                b.put(rev);
                b.finish()
            }
            Outbound::SetDrunkLevel { event_id, level } => {
                let mut b = Writer::new(PKT_SET_DRUNK_LEVEL);
                b.put(event_id);
                b.u8(level);
                b.finish()
            }
            Outbound::SetPlayerStats {
                event_id,
                stamina,
                lung_capacity,
            } => {
                let mut b = Writer::new(PKT_SET_PLAYER_STATS);
                b.put(event_id);
                b.put(stamina);
                b.put(lung_capacity);
                b.finish()
            }
            Outbound::SetWorldBounds { event_id, bounds } => {
                let mut b = Writer::new(PKT_SET_WORLD_BOUNDS);
                b.put(event_id);
                b.u8(bounds.is_some() as u8);
                let (min, max) = bounds.unwrap_or(([0.0; 2], [0.0; 2]));
                for v in min.into_iter().chain(max) {
                    b.put(v);
                }
                b.finish()
            }
            Outbound::PlaySound {
                event_id,
                sound,
                pos,
                attach_kind,
                attach_id,
            } => {
                let mut b = Writer::new(PKT_PLAY_SOUND);
                b.put(event_id);
                b.put(sound);
                b.u8(pos.is_some() as u8);
                b.vec3(&pos.unwrap_or_default());
                b.u8(attach_kind);
                b.put(attach_id);
                b.finish()
            }
            Outbound::AudioStreamPlay {
                event_id,
                volume,
                at,
                ref source,
            } => {
                let mut b = Writer::new(PKT_AUDIO_STREAM_PLAY);
                b.put(event_id);
                b.put(volume);
                b.u8(at.is_some() as u8);
                let (pos, distance) = at.unwrap_or_default();
                b.vec3(&pos);
                b.put(distance);
                source.put(&mut b);
                b.finish()
            }
            Outbound::AudioStreamStop { event_id } => {
                let mut b = Writer::new(PKT_AUDIO_STREAM_STOP);
                b.put(event_id);
                b.finish()
            }
            Outbound::SoundState {
                event_id,
                sound_id,
                active,
                volume,
                pos,
                distance,
                attach_kind,
                attach_id,
                ref source,
            } => {
                let mut b = Writer::new(PKT_SOUND_STATE);
                b.put(event_id);
                b.put(sound_id);
                b.u8(u8::from(active));
                b.put(volume);
                b.vec3(&pos);
                b.put(distance);
                b.u8(attach_kind);
                b.put(attach_id);
                source.put(&mut b);
                b.finish()
            }
            Outbound::ScopeChanged { event_id } => {
                let mut b = Writer::new(PKT_SCOPE_CHANGED);
                b.put(event_id);
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_player(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_PLAYER_STREAM_OUT => {
                let mut r = Reader::new(payload);
                let packet = Outbound::PlayerStreamOut {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    event_id: r.u32()?,
                    last_seq: r.u32()?,
                    last_shot_order: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_REMOTE_PLAYER_SYNC => {
                let mut r = Reader::new(payload);
                let packet = Outbound::RemotePlayerSync {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    seq: r.u32()?,
                    frame: Frame::read_motion(&mut r, FrameKeys::Relay)?,
                };
                r.finish(packet)
            }
            PKT_PLAYER_TRAITS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::PlayerTraits {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    event_id: r.u32()?,
                    traits: PlayerTraits::read(&mut r)?,
                    relation: r.relation()?,
                };
                r.finish(packet)
            }
            PKT_RESPAWN_PLAYER => {
                let mut r = Reader::new(payload);
                let spawn = r.vec3()?;
                let heading = r.f32()?;
                let area = r.i32()?;
                let life = r.u16()?;
                if !spawn.iter().all(|v| v.is_finite()) || !heading.is_finite() || !(0..=MAX_AREA).contains(&area) {
                    return None; // reject NaN/Inf spawn point / heading and an area out of range
                }
                let packet = Outbound::RespawnPlayer {
                    spawn,
                    heading,
                    area,
                    life,
                };
                r.finish(packet)
            }
            PKT_SPAWN_PLAYER => {
                let mut r = Reader::new(payload);
                let spawn = r.vec3()?;
                let heading = r.f32()?;
                let area = r.i32()?;
                if !spawn.iter().all(|v| v.is_finite()) || !heading.is_finite() || !(0..=MAX_AREA).contains(&area) {
                    return None; // reject NaN/Inf spawn point / heading and an area out of range
                }
                let packet = Outbound::SpawnPlayer {
                    spawn,
                    heading,
                    area,
                    skin: r.u32()?,
                    variant: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_PLAYER_SKILLS => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let event_id = r.u32()?;
                let mut skills = [0u16; WEAPON_SKILL_COUNT];
                for s in &mut skills {
                    *s = r.u16()?;
                }
                let packet = Outbound::PlayerSkills {
                    id,
                    player_token,
                    event_id,
                    skills,
                };
                r.finish(packet)
            }
            PKT_SET_WANTED => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let level = r.u8()?;
                let packet = Outbound::SetWanted { event_id, level };
                r.finish(packet)
            }
            PKT_TELEPORT_PLAYER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let pos = r.vec3()?;
                let heading = r.f32()?;
                let area = r.i32()?;
                let ground = r.flag()?;
                let camera_behind = r.flag()?;
                if !pos.iter().all(|v| v.is_finite()) || !heading.is_finite() || !(0..=MAX_AREA).contains(&area) {
                    return None; // reject NaN/Inf teleport point / heading and an area out of range
                }
                let packet = Outbound::TeleportPlayer {
                    event_id,
                    pos,
                    heading,
                    area,
                    ground,
                    camera_behind,
                };
                r.finish(packet)
            }
            PKT_PLAYER_WASTED => {
                let mut r = Reader::new(payload);
                let packet = Outbound::PlayerWasted {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    event_id: r.u32()?,
                    weapon: r.u8()?,
                    anim_group: u16::from_le_bytes([r.u8()?, r.u8()?]),
                    anim: u16::from_le_bytes([r.u8()?, r.u8()?]),
                };
                r.finish(packet)
            }
            PKT_PLAYER_SPAWNED => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let event_id = r.u32()?;
                let spawn = [r.f32()?, r.f32()?, r.f32()?];
                let heading = r.f32()?;
                let sync_seq = r.u32()?;
                if !spawn.iter().all(|v| v.is_finite()) || !heading.is_finite() {
                    return None; // reject NaN/Inf spawn point / heading
                }
                let packet = Outbound::PlayerSpawned {
                    id,
                    player_token,
                    event_id,
                    spawn,
                    heading,
                    sync_seq,
                };
                r.finish(packet)
            }
            PKT_SET_SKIN => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetSkin {
                    event_id: r.u32()?,
                    model: r.u32()?,
                    variant: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_SET_MONEY => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetMoney {
                    event_id: r.u32()?,
                    amount: r.i32()?,
                };
                r.finish(packet)
            }
            PKT_APPLY_ANIMATION => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let event_id = r.u32()?;
                let lib = r.anim_name()?;
                let name = r.anim_name()?;
                let delta = r.f32()?;
                let flags = r.u8()?;
                let time = r.u32()?;
                let speed = r.f32()?;
                let elapsed_ms = r.u32()?;
                if !delta.is_finite() {
                    return None;
                }
                if !speed.is_finite() || !(0.0..=MAX_ANIM_SPEED).contains(&speed) {
                    return None;
                }
                let packet = Outbound::ApplyAnimation {
                    id,
                    player_token,
                    event_id,
                    lib,
                    name,
                    delta,
                    flags,
                    time,
                    speed,
                    elapsed_ms,
                };
                r.finish(packet)
            }
            PKT_CLEAR_ANIMATIONS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ClearAnimations {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    event_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_SET_ANIMATION_PROGRESS => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let event_id = r.u32()?;
                let progress = r.f32()?;
                if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
                    return None;
                }
                let packet = Outbound::SetAnimationProgress {
                    id,
                    player_token,
                    event_id,
                    progress,
                };
                r.finish(packet)
            }
            PKT_SET_ANIMATION_SPEED => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let event_id = r.u32()?;
                let speed = r.f32()?;
                if !speed.is_finite() || !(0.0..=MAX_ANIM_SPEED).contains(&speed) {
                    return None;
                }
                let packet = Outbound::SetAnimationSpeed {
                    id,
                    player_token,
                    event_id,
                    speed,
                };
                r.finish(packet)
            }
            PKT_SET_WALKING_STYLE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetWalkingStyle {
                    event_id: r.u32()?,
                    style: r.u8()?,
                };
                r.finish(packet)
            }
            PKT_PLAYER_CLOTHES => {
                let mut r = Reader::new(payload);
                let (id, player_token, event_id) = (r.u32()?, r.u32()?, r.u32()?);
                let mut items = [0u16; CLOTHING_SLOTS];
                for item in &mut items {
                    *item = r.u16()?;
                }
                if !outfit_ok(&items) {
                    return None;
                }
                r.finish(Outbound::PlayerClothes {
                    id,
                    player_token,
                    event_id,
                    items,
                })
            }
            PKT_SET_FIGHTING_STYLE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetFightingStyle {
                    event_id: r.u32()?,
                    style: r.u8()?,
                };
                r.finish(packet)
            }
            PKT_SET_HEADLESS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetHeadless {
                    event_id: r.u32()?,
                    headless: r.bool()?,
                };
                r.finish(packet)
            }
            PKT_SET_GHOST => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetGhost {
                    event_id: r.u32()?,
                    ghost: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_SET_DAMAGE_PROOF => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetDamageProof {
                    event_id: r.u32()?,
                    classes: r.u8().filter(|&c| damage_proof_ok(c))?,
                };
                r.finish(packet)
            }
            PKT_SET_DISABLED_CONTROLS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetDisabledControls {
                    event_id: r.u32()?,
                    controls: r.u16().filter(|&c| controls_ok(c))?,
                };
                r.finish(packet)
            }
            PKT_SET_FROZEN => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetFrozen {
                    event_id: r.u32()?,
                    frozen: r.bool()?,
                };
                r.finish(packet)
            }
            PKT_SET_CAMERA => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let mode = r.u8()?;
                let pos = [r.f32()?, r.f32()?, r.f32()?];
                let look_at = [r.f32()?, r.f32()?, r.f32()?];
                let transition_ms = r.u32()?;
                let target = r.player_ref()?;
                let prev_action = r.u32()?;
                let next_action = r.u32()?;
                let packet = Outbound::SetCamera {
                    event_id,
                    mode,
                    pos,
                    look_at,
                    transition_ms,
                    target,
                    prev_action,
                    next_action,
                };
                r.finish(packet)
            }
            PKT_SET_ON_FIRE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetOnFire {
                    event_id: r.u32()?,
                    on_fire: r.bool()?,
                };
                r.finish(packet)
            }
            PKT_SET_SPECIAL_ACTION => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetSpecialAction {
                    event_id: r.u32()?,
                    action: r.u8().filter(|&a| a <= MAX_SPECIAL_ACTION)?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_SET_VELOCITY => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetVelocity {
                    event_id: r.u32()?,
                    vel: r.vec3().filter(|&v| set_velocity_ok(v))?,
                    life: r.u16()?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_SET_GRAVITY => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetGravity {
                    event_id: r.u32()?,
                    gravity: r.f32().filter(|&g| gravity_ok(g))?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_SET_DRUNK_LEVEL => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetDrunkLevel {
                    event_id: r.u32()?,
                    level: r.u8()?,
                };
                r.finish(packet)
            }
            PKT_SET_PLAYER_STATS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetPlayerStats {
                    event_id: r.u32()?,
                    stamina: r.u16().filter(|&s| s <= MAX_PLAYER_STAT)?,
                    lung_capacity: r.u16().filter(|&s| s <= MAX_PLAYER_STAT)?,
                };
                r.finish(packet)
            }
            PKT_SET_WORLD_BOUNDS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let bounded = r.flag()?;
                let (min, max) = ([r.f32()?, r.f32()?], [r.f32()?, r.f32()?]);
                let bounds = if bounded {
                    if !world_bounds_ok(min, max) {
                        return None;
                    }
                    Some((min, max))
                } else {
                    if min.iter().chain(max.iter()).any(|&v| v != 0.0) {
                        return None;
                    }
                    None
                };
                r.finish(Outbound::SetWorldBounds { event_id, bounds })
            }
            PKT_PLAY_SOUND => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let sound = r.u16().filter(|&s| sound_ok(s))?;
                let positional = r.flag()?;
                let pos = r.point(positional)?;
                let (attach_kind, attach_id) = (r.u8()?, r.u32()?);
                if !play_sound_place_ok(sound, positional, attach_kind, attach_id) {
                    return None;
                }
                r.finish(Outbound::PlaySound {
                    event_id,
                    sound,
                    pos,
                    attach_kind,
                    attach_id,
                })
            }
            PKT_AUDIO_STREAM_PLAY => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let volume = r.f32().filter(|&v| audio_stream_volume_ok(v))?;
                let positional = r.flag()?;
                let pos = r.point(positional)?;
                let distance = r.f32()?;
                let at = match pos {
                    Some(pos) if audio_stream_distance_ok(distance) => Some((pos, distance)),
                    None if distance == 0.0 => None,
                    _ => return None,
                };
                let source = AudioSource::read(&mut r).filter(AudioSource::ok)?;
                let packet = Outbound::AudioStreamPlay {
                    event_id,
                    volume,
                    at,
                    source,
                };
                r.finish(packet)
            }
            PKT_AUDIO_STREAM_STOP => {
                let mut r = Reader::new(payload);
                let packet = Outbound::AudioStreamStop { event_id: r.u32()? };
                r.finish(packet)
            }
            PKT_SOUND_STATE => {
                let mut r = Reader::new(payload);
                let (event_id, sound_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let volume = r.f32()?;
                let pos = r.vec3()?;
                let distance = r.f32()?;
                let (attach_kind, attach_id) = (r.u8()?, r.u32()?);
                let source = AudioSource::read(&mut r)?;
                if active && !(sound_state_ok(volume, pos, distance, attach_kind) && source.ok()) {
                    return None;
                }
                let packet = Outbound::SoundState {
                    event_id,
                    sound_id,
                    active,
                    volume,
                    pos,
                    distance,
                    attach_kind,
                    attach_id,
                    source,
                };
                r.finish(packet)
            }
            PKT_SCOPE_CHANGED => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ScopeChanged { event_id: r.u32()? };
                r.finish(packet)
            }
            _ => None,
        }
    }
}
