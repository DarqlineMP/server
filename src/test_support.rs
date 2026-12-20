//! Shared test setup: the session, a session with a resource host, peer addresses and names, and players at a lifecycle
//! stage. Time moves only through `Session::advance` (ADR 0046).

use std::net::SocketAddr;
use std::time::Instant;

use crate::event::GameEvent;
use crate::event::ServerEvent;
use crate::ids::PlayerId;
use crate::protocol::{Frame, Inbound, NAME_LEN, NO_AIM_TARGET, Outbound, PROTOCOL_VERSION, SPECIAL_ACTION_NONE};
use crate::resource::ResourceHost;
use crate::roster::{skin_for, variant_for};
use crate::send::Send;
use crate::session::Session;

/// The calendar a test session starts at, in unix seconds: 2026-01-01 00:00:00 UTC.
pub(crate) const UNIX_START: u64 = 1_767_225_600;

/// A session whose step time starts now and whose calendar starts at `UNIX_START`.
pub(crate) fn session() -> Session {
    let now = Instant::now();
    let mut session = Session::new(now);
    session.set_wall_clock(now, UNIX_START);
    session
}

/// A session and a resource host, which a step of the server loop drives together.
pub(crate) struct Harness {
    pub session: Session,
    pub host: ResourceHost,
}

impl Harness {
    /// A test `session()` with no resource started.
    pub(crate) fn new() -> Harness {
        Harness {
            session: session(),
            host: ResourceHost::new(),
        }
    }

    /// Runs `f` on the host inside a dispatch of the current step, as the server loop runs the resources: `f` acts
    /// through the facade, and its changes stream once it returns. Returns what `f` returned and what it sent.
    pub(crate) fn run_in_dispatch<R>(&mut self, f: impl FnOnce(&mut ResourceHost) -> R) -> (R, Vec<Send>) {
        let mut api = self.session.api();
        self.host.with_api(&mut api, f)
    }

    /// Moves the step time on to `now` (never back) and fires the resource timers due by then, so the callbacks run in
    /// the step that fires them; returns what they sent.
    pub(crate) fn tick_timers(&mut self, now: Instant) -> Vec<Send> {
        if let Some(by) = now.checked_duration_since(self.session.now()) {
            self.session.advance(by);
        }
        let now = self.session.now();
        self.run_in_dispatch(|host| host.tick_timers(now)).1
    }
}

/// Peer `n` on loopback, which the limits per IP leave alone.
pub(crate) fn addr(n: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], n))
}

/// `protocol::password_key`, derived once per password and server key across the tests: it is slow on purpose.
pub(crate) fn password_key(password: &str, server_key: &[u8; 32]) -> [u8; 32] {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    type Keys = BTreeMap<(String, [u8; 32]), [u8; 32]>;
    static KEYS: Mutex<Keys> = Mutex::new(BTreeMap::new());
    let id = (password.to_owned(), *server_key);
    if let Some(key) = KEYS.lock().unwrap().get(&id) {
        return *key;
    }
    let key = crate::protocol::password_key(password.as_bytes(), server_key);
    KEYS.lock().unwrap().insert(id, key);
    key
}

/// The wire name field of `name`.
pub(crate) fn name_field(name: &str) -> [u8; NAME_LEN] {
    let mut field = [0; NAME_LEN];
    field[..name.len()].copy_from_slice(name.as_bytes());
    field
}

/// A name unique to the address: the server refuses a second player with a name already in play.
pub(crate) fn nm_at(a: SocketAddr) -> [u8; NAME_LEN] {
    name_field(&format!("p{a}"))
}

/// A connected player as the server issued it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Peer {
    pub id: PlayerId,
    pub token: u64,
}

/// Takes the stream in order through its last departure, as the server loop delivers every step's events before the next
/// packet: until then a departed player keeps its id (ADR 0048). What came after the departure stays.
pub(crate) fn deliver_departures(s: &mut Session) {
    let is_departure = |e: &GameEvent| matches!(e, GameEvent::Lifecycle(ServerEvent::PlayerDisconnected { .. }));
    let mut left = s.waiting_events().filter(|e| is_departure(e)).count();
    while left > 0 {
        match s.next_event() {
            Some((_, e)) if is_departure(&e) => left -= 1,
            Some(_) => {}
            None => return,
        }
    }
}

/// The binding of every test connection: the transport derives it from the connection's handshake.
pub(crate) const TEST_BINDING: [u8; crate::protocol::BINDING_LEN] = [0x5B; crate::protocol::BINDING_LEN];

/// The hello of a guest client named `name` on a test connection.
pub(crate) fn hello_of(name: [u8; NAME_LEN]) -> crate::session::Hello {
    crate::session::Hello {
        version: PROTOCOL_VERSION,
        name,
        binding: TEST_BINDING,
        password_proof: [0; 32],
        credential: crate::protocol::HelloCredential::NONE,
    }
}

/// The hello of `name` on a test connection, proving the device key of `seed` for the server of `s`.
pub(crate) fn hello_proving(s: &Session, name: [u8; NAME_LEN], seed: u8) -> crate::session::Hello {
    use ed25519_dalek::{Signer, SigningKey};
    let signer = SigningKey::from_bytes(&[seed; 32]);
    let message = crate::protocol::credential_message(&s.identity().public_key(), &TEST_BINDING);
    crate::session::Hello {
        credential: crate::protocol::HelloCredential {
            key: signer.verifying_key().to_bytes(),
            proof: signer.sign(&message).to_bytes(),
        },
        ..hello_of(name)
    }
}

/// A player through the handshake under `name`, still in PreSpawn; the departures before it were delivered.
pub(crate) fn connect_as(s: &mut Session, a: SocketAddr, name: [u8; NAME_LEN]) -> Peer {
    deliver_departures(s);
    let sends = s.client_hello(&hello_of(name), a);
    // The server loop hands the step's sends to the wire before the next step.
    s.seal_reliable();
    match sends.first().map(|send| &send.packet) {
        Some(Outbound::ServerHello { id, token, .. }) => Peer {
            id: PlayerId(*id),
            token: *token,
        },
        other => panic!("expected ServerHello, got {other:?}"),
    }
}

/// A player through the handshake, still in PreSpawn.
pub(crate) fn connect(s: &mut Session, a: SocketAddr) -> Peer {
    connect_as(s, a, nm_at(a))
}

/// A player spawned at the spawn point: the gamemode armed its spawn and its `RequestSpawn` pulled the grant, so its
/// `PlayerSync` is taken.
pub(crate) fn join(s: &mut Session, a: SocketAddr) -> Peer {
    let peer = connect(s, a);
    let sp = s.api().spawn_point();
    let slot = peer.id.0 as usize;
    s.api()
        .spawn_player(peer.id, sp, skin_for(slot), variant_for(slot))
        .expect("arm connect spawn");
    s.handle(Inbound::RequestSpawn, a);
    s.seal_reliable();
    peer
}

/// A `PlayerSync` frame of a living player on foot.
pub(crate) fn test_frame() -> Frame {
    Frame {
        pos: [1.0, 2.0, 3.0],
        yaw: 90.0,
        keys: 0x0011,
        ducked: true,
        cam: [0.0, 0.6, 0.8],
        vel: [0.4, 0.5, 0.6],
        move_state: 7,
        on_ground: true,
        hp: 75.0,
        armor: 50.0,
        alive: true,
        weapon: 30,
        state: 0,
        clip: 24,
        total: 287,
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

/// A player in the world: joined, and its first `PlayerSync` confirmed the spawn.
pub(crate) fn join_on_foot(s: &mut Session, a: SocketAddr) -> Peer {
    let peer = join(s, a);
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        a,
    );
    s.seal_reliable();
    peer
}

/// The events of one `GameEvent` kind waiting in the stream, oldest first, taken as `event_dispatch` would take them; the other
/// kinds stay in order.
macro_rules! drain {
    ($s:expr, $kind:ident) => {
        $s.take_events(|e| match e {
            $crate::event::GameEvent::$kind(x) => Ok(x),
            e => Err(e),
        })
    };
}
pub(crate) use drain;

/// A fresh directory under the system temp directory, removed with everything in it when dropped.
pub(crate) struct TempDir(pub std::path::PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dlmp-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
