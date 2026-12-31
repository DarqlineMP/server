//! Performance counters of the server loop: step time, the resources' Lua time, reliable lane delivery and depth,
//! traffic, and a census of connections, entities and resources. A report covers the time since the previous report (the `perf` console command
//! or the periodic log line) and starts a new window. Recording is cheap and always on; only the periodic log line is
//! optional.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

// Log-linear buckets: values below EXACT have one bucket each; above, every power of two splits into SUB buckets, so a
// percentile is at most 1/SUB (6.25 %) above the true value.
const SUB_BITS: u32 = 4;
const SUB: usize = 1 << SUB_BITS;
const EXACT: u64 = 2 * SUB as u64;
const BUCKETS: usize = EXACT as usize + (64 - (SUB_BITS as usize + 1)) * SUB;

// Addresses whose sent traffic one window tracks: every connection that came and went in the window has one, so without
// a bound a flood of short connections would grow the map until the next report.
const MAX_TRACKED_PEERS: usize = 4096;

/// A distribution of `u64` samples in fixed memory. Percentiles are reported as their bucket's upper bound, capped at the
/// largest sample.
#[derive(Clone)]
pub struct Histogram {
    counts: Box<[u64]>,
    count: u64,
    max: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: vec![0; BUCKETS].into_boxed_slice(),
            count: 0,
            max: 0,
        }
    }
}

fn bucket_of(value: u64) -> usize {
    if value < EXACT {
        return value as usize;
    }
    let exponent = 63 - value.leading_zeros(); // >= SUB_BITS + 1
    let sub = (value >> (exponent - SUB_BITS)) as usize & (SUB - 1);
    EXACT as usize + (exponent - SUB_BITS - 1) as usize * SUB + sub
}

fn bucket_high(index: usize) -> u64 {
    if index < EXACT as usize {
        return index as u64;
    }
    let rest = index - EXACT as usize;
    let shift = (rest / SUB) as u32 + 1; // exponent - SUB_BITS
    let low = ((SUB + rest % SUB) as u64) << shift;
    low + ((1u64 << shift) - 1)
}

impl Histogram {
    pub fn record(&mut self, value: u64) {
        self.counts[bucket_of(value)] += 1;
        self.count += 1;
        self.max = self.max.max(value);
    }

    /// Adds the samples of `other`.
    pub fn merge(&mut self, other: &Histogram) {
        for (mine, theirs) in self.counts.iter_mut().zip(other.counts.iter()) {
            *mine += theirs;
        }
        self.count += other.count;
        self.max = self.max.max(other.max);
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// The largest sample; 0 when empty.
    pub fn max(&self) -> u64 {
        self.max
    }

    /// The value at or below which `percent` of the samples fall; 0 when empty.
    pub fn percentile(&self, percent: f64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let rank = ((percent / 100.0 * self.count as f64).ceil() as u64).clamp(1, self.count);
        let mut seen = 0;
        for (index, &n) in self.counts.iter().enumerate() {
            seen += n;
            if seen >= rank {
                return bucket_high(index).min(self.max);
            }
        }
        self.max
    }
}

/// What a step of the server loop was woken by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepKind {
    /// A game packet.
    Packet,
    /// A server list query.
    Query,
    /// The one-second tick: timeouts, keepalives, the lifecycle pass.
    Tick,
    /// The 100 ms reliable tick: resends and deadlines.
    Reliable,
    /// A voice pass: every 100 ms, and when the relay holds frames of a speaker without listeners.
    Voice,
    /// Resource timers.
    Timer,
    /// Resource storage answers.
    Storage,
    /// Answers to resources' HTTP requests.
    Http,
    /// A console command other than `resource`.
    Console,
    /// `resource start | stop | reload`.
    Resource,
    /// A frame of the secure control channel.
    Control,
    /// The frames waiting for their connections, sent every 10 ms (ADR 0112).
    Frames,
}

impl StepKind {
    pub const ALL: [StepKind; 12] = [
        StepKind::Packet,
        StepKind::Query,
        StepKind::Tick,
        StepKind::Reliable,
        StepKind::Voice,
        StepKind::Timer,
        StepKind::Storage,
        StepKind::Http,
        StepKind::Console,
        StepKind::Resource,
        StepKind::Control,
        StepKind::Frames,
    ];

    pub fn name(self) -> &'static str {
        match self {
            StepKind::Packet => "packet",
            StepKind::Query => "query",
            StepKind::Tick => "tick",
            StepKind::Reliable => "reliable",
            StepKind::Voice => "voice",
            StepKind::Timer => "timer",
            StepKind::Storage => "storage",
            StepKind::Http => "http",
            StepKind::Console => "console",
            StepKind::Resource => "resource",
            StepKind::Control => "control",
            StepKind::Frames => "frames",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The reliable lanes of every connection over a window: delivery time (enqueue to ack, microseconds), queue depth (the
/// peak of each connection with unacked events per reliable tick), retransmission timeout (each such connection's per
/// reliable tick, microseconds) and resends.
#[derive(Clone, Default)]
pub struct LaneStats {
    pub delivery_us: Histogram,
    pub depth: Histogram,
    pub rto_us: Histogram,
    pub resends: u64,
}

/// Live counts at report time: what a leak would grow.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Census {
    /// Players past the auth gate.
    pub players: usize,
    /// Connections waiting for the auth resource.
    pub pending: usize,
    pub vehicles: usize,
    pub objects: usize,
    pub pickups: usize,
    pub labels: usize,
    pub blips: usize,
    pub markers: usize,
    pub world_markers: usize,
    pub gang_zones: usize,
    pub building_removals: usize,
    pub sea_levels: usize,
    pub world_gravities: usize,
    pub world_properties: usize,
    pub world_ceilings: usize,
    pub world_game_speeds: usize,
    pub traffic_lights: usize,
    pub checkpoints: usize,
    pub colshapes: usize,
    pub teams: usize,
    pub resources: ResourceCensus,
}

/// Running resources, their active timers and the memory their Lua states hold, garbage not collected yet included.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct ResourceCensus {
    pub running: usize,
    pub timers: usize,
    pub lua_bytes: usize,
}

/// The `perf memory` line: the live memory of the resources' Lua states and the full collection that measured it.
pub fn memory_line(live_bytes: usize, gc: Duration) -> String {
    format!(
        "perf memory lua_live_kib={} lua_gc_ms={}",
        live_bytes / 1024,
        ms(micros(gc))
    )
}

/// The resources' Lua time over a window. A call's time is its own: the exports it called count for their resources.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct LuaTimes {
    /// The resources that ran Lua in the window, most time first.
    pub resources: Vec<ResourceLuaTime>,
    /// The window's slowest calls, slowest first.
    pub slowest: Vec<LuaCall>,
}

/// One resource's calls over a window; a reloaded resource adds to the same entry.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ResourceLuaTime {
    pub resource: String,
    pub calls: u64,
    pub total: Duration,
    pub max: Duration,
    /// Calls longer than the slow call threshold (`[metrics] slow_lua_call_ms`).
    pub slow: u64,
}

/// One call into a resource's Lua.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LuaCall {
    pub took: Duration,
    pub resource: String,
    /// `load`, `event`, `command`, `console`, `timer`, `callback`, `task` or `export`.
    pub kind: &'static str,
    /// The event, command, export or console command, the kind of a callback, what a task waited for or the file a load
    /// ran; empty for a timer.
    pub name: String,
    /// Where the function the call ran is defined, `file.lua:line`; None for a load or a function of the server.
    pub at: Option<String>,
}

/// Counters the server loop feeds between two reports.
pub struct PerfCounters {
    window_start: Instant,
    steps: [Histogram; StepKind::ALL.len()],
    // Of each step: the time spent handing datagrams to the senders and their number.
    step_sends: [Histogram; StepKind::ALL.len()],
    step_datagrams: [Histogram; StepKind::ALL.len()],
    // Handed over since the last `step`: what the step being timed has handed to the senders so far.
    sending: Duration,
    datagrams: u64,
    in_packets: u64,
    in_bytes: u64,
    out_packets: u64,
    out_bytes: u64,
    out_by_peer: HashMap<SocketAddr, PeerOut>,
}

#[derive(Clone, Copy, Default)]
struct PeerOut {
    bytes: u64,
    packets: u64,
}

impl PerfCounters {
    pub fn new(now: Instant) -> Self {
        Self {
            window_start: now,
            steps: Default::default(),
            step_sends: Default::default(),
            step_datagrams: Default::default(),
            sending: Duration::ZERO,
            datagrams: 0,
            in_packets: 0,
            in_bytes: 0,
            out_packets: 0,
            out_bytes: 0,
            out_by_peer: HashMap::new(),
        }
    }

    /// Ends a step of `kind` that took `took`, the sends since the previous step included.
    pub fn step(&mut self, kind: StepKind, took: Duration) {
        let i = kind.index();
        self.steps[i].record(micros(took));
        self.step_sends[i].record(micros(std::mem::take(&mut self.sending)));
        self.step_datagrams[i].record(std::mem::take(&mut self.datagrams));
    }

    /// A batch of `datagrams` handed to the senders in `took`, one per recipient, within the current step.
    pub fn wrote(&mut self, datagrams: u64, took: Duration) {
        self.sending += took;
        self.datagrams += datagrams;
    }

    /// `packets` game packets of `bytes` in all, handled in one step.
    pub fn received(&mut self, packets: u64, bytes: usize) {
        self.in_packets += packets;
        self.in_bytes += bytes as u64;
    }

    /// A server list answer: counted in the totals, not per address, so the per-connection figures stay the players'.
    pub fn answered_query(&mut self, bytes: usize) {
        self.out_packets += 1;
        self.out_bytes += bytes as u64;
    }

    /// Game packets that left for connections that are gone, `packets` of `bytes` in all: counted in the totals only.
    pub fn sent_to_gone(&mut self, bytes: u64, packets: u64) {
        self.out_packets += packets;
        self.out_bytes += bytes;
    }

    /// Datagrams to `to` that left and carried `packets` game packets in `bytes`.
    pub fn sent(&mut self, to: SocketAddr, bytes: u64, packets: u64) {
        self.out_packets += packets;
        self.out_bytes += bytes;
        let tracked = self.out_by_peer.len();
        let peer = match self.out_by_peer.get_mut(&to) {
            Some(peer) => peer,
            None if tracked < MAX_TRACKED_PEERS => self.out_by_peer.entry(to).or_default(),
            None => return,
        };
        peer.bytes += bytes;
        peer.packets += packets;
    }

    /// Closes the window at `now` and starts the next one. The per-connection figures cover the addresses for which
    /// `connected` holds at report time.
    pub fn report(
        &mut self,
        now: Instant,
        lanes: LaneStats,
        lua: LuaTimes,
        census: Census,
        connected: impl Fn(&SocketAddr) -> bool,
    ) -> PerfReport {
        let window = now.saturating_duration_since(self.window_start);
        let next = PerfCounters::new(now);
        let done = std::mem::replace(self, next);
        let peers: Vec<PeerOut> = done
            .out_by_peer
            .iter()
            .filter(|(addr, _)| connected(addr))
            .map(|(_, peer)| *peer)
            .collect();
        let count = peers.len() as u64;
        let total = peers.iter().fold(PeerOut::default(), |sum, p| PeerOut {
            bytes: sum.bytes + p.bytes,
            packets: sum.packets + p.packets,
        });
        PerfReport {
            window,
            steps: done.steps,
            step_sends: done.step_sends,
            step_datagrams: done.step_datagrams,
            in_packets: done.in_packets,
            in_bytes: done.in_bytes,
            out_packets: done.out_packets,
            out_bytes: done.out_bytes,
            out_peer_avg_bytes: total.bytes.checked_div(count).unwrap_or(0),
            out_peer_max_bytes: peers.iter().map(|p| p.bytes).max().unwrap_or(0),
            out_peer_avg_packets: total.packets.checked_div(count).unwrap_or(0),
            out_peer_max_packets: peers.iter().map(|p| p.packets).max().unwrap_or(0),
            lanes,
            lua,
            census,
        }
    }
}

/// One closed window.
pub struct PerfReport {
    pub window: Duration,
    pub steps: [Histogram; StepKind::ALL.len()],
    pub step_sends: [Histogram; StepKind::ALL.len()],
    pub step_datagrams: [Histogram; StepKind::ALL.len()],
    pub in_packets: u64,
    pub in_bytes: u64,
    pub out_packets: u64,
    pub out_bytes: u64,
    /// Sent to one connection: the average over the connections that got anything, and the largest. Server list
    /// answers are not counted.
    pub out_peer_avg_bytes: u64,
    pub out_peer_max_bytes: u64,
    pub out_peer_avg_packets: u64,
    pub out_peer_max_packets: u64,
    pub lanes: LaneStats,
    pub lua: LuaTimes,
    pub census: Census,
}

fn micros(d: Duration) -> u64 {
    d.as_micros().try_into().unwrap_or(u64::MAX)
}

fn ms(us: u64) -> String {
    format!("{:.3}", us as f64 / 1000.0)
}

// A text value of a report line: quoted when it would not read as one `key=value` field, `-` when empty.
fn text(value: &str) -> String {
    if value.is_empty() {
        "-".to_string()
    } else if value
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '='))
    {
        format!("{value:?}")
    } else {
        value.to_string()
    }
}

impl PerfReport {
    /// Log lines, each `perf <section> key=value ...`; rates are per second of the window, bytes are the game packets
    /// handed to the connections (the `wire` line has what the port sent).
    pub fn lines(&self) -> Vec<String> {
        let secs = self.window.as_secs_f64().max(0.001);
        let rate = |n: u64| (n as f64 / secs).round() as u64;
        let mut lines = Vec::new();
        let c = &self.census;
        lines.push(format!(
            "perf window window_s={:.1} players={} pending={} resources={} timers={} lua_kib={}",
            secs,
            c.players,
            c.pending,
            c.resources.running,
            c.resources.timers,
            c.resources.lua_bytes / 1024
        ));
        lines.push(format!(
            "perf traffic in_bps={} in_pps={} out_bps={} out_pps={} out_peer_avg_bps={} out_peer_max_bps={} \
             out_peer_avg_pps={} out_peer_max_pps={}",
            rate(self.in_bytes),
            rate(self.in_packets),
            rate(self.out_bytes),
            rate(self.out_packets),
            rate(self.out_peer_avg_bytes),
            rate(self.out_peer_max_bytes),
            rate(self.out_peer_avg_packets),
            rate(self.out_peer_max_packets)
        ));
        for kind in StepKind::ALL {
            let h = &self.steps[kind.index()];
            let send = &self.step_sends[kind.index()];
            let datagrams = &self.step_datagrams[kind.index()];
            lines.push(format!(
                "perf step kind={} n={} p50_ms={} p95_ms={} p99_ms={} max_ms={} send_p95_ms={} send_max_ms={} \
                 datagrams_p95={} datagrams_max={}",
                kind.name(),
                h.count(),
                ms(h.percentile(50.0)),
                ms(h.percentile(95.0)),
                ms(h.percentile(99.0)),
                ms(h.max()),
                ms(send.percentile(95.0)),
                ms(send.max()),
                datagrams.percentile(95.0),
                datagrams.max()
            ));
        }
        for r in &self.lua.resources {
            lines.push(format!(
                "perf lua resource={} calls={} total_ms={} max_ms={} slow={}",
                text(&r.resource),
                r.calls,
                ms(micros(r.total)),
                ms(micros(r.max)),
                r.slow
            ));
        }
        for call in &self.lua.slowest {
            lines.push(format!(
                "perf lua_call took_ms={} resource={} kind={} name={} at={}",
                ms(micros(call.took)),
                text(&call.resource),
                call.kind,
                text(&call.name),
                text(call.at.as_deref().unwrap_or_default())
            ));
        }
        let l = &self.lanes;
        lines.push(format!(
            "perf reliable delivered={} delivery_p50_ms={} delivery_p99_ms={} delivery_max_ms={} depth_p99={} depth_max={} \
             resends={} rto_p50_ms={} rto_max_ms={}",
            l.delivery_us.count(),
            ms(l.delivery_us.percentile(50.0)),
            ms(l.delivery_us.percentile(99.0)),
            ms(l.delivery_us.max()),
            l.depth.percentile(99.0),
            l.depth.max(),
            l.resends,
            ms(l.rto_us.percentile(50.0)),
            ms(l.rto_us.max())
        ));
        let mut entities = String::from("perf entities");
        for (name, n) in [
            ("vehicles", c.vehicles),
            ("objects", c.objects),
            ("pickups", c.pickups),
            ("labels", c.labels),
            ("blips", c.blips),
            ("markers", c.markers),
            ("world_markers", c.world_markers),
            ("gang_zones", c.gang_zones),
            ("building_removals", c.building_removals),
            ("sea_levels", c.sea_levels),
            ("world_gravities", c.world_gravities),
            ("world_properties", c.world_properties),
            ("world_ceilings", c.world_ceilings),
            ("world_game_speeds", c.world_game_speeds),
            ("traffic_lights", c.traffic_lights),
            ("checkpoints", c.checkpoints),
            ("colshapes", c.colshapes),
            ("teams", c.teams),
        ] {
            let _ = write!(entities, " {name}={n}");
        }
        lines.push(entities);
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_cover_every_value_in_order() {
        let mut previous_high = None;
        for index in 0..BUCKETS {
            let high = bucket_high(index);
            if let Some(p) = previous_high {
                assert!(high > p, "bucket {index}");
            }
            previous_high = Some(high);
        }
        assert_eq!(previous_high, Some(u64::MAX));
        for value in [0, 1, 31, 32, 33, 63, 64, 1000, 123_456, u64::MAX / 3, u64::MAX] {
            let index = bucket_of(value);
            assert!(bucket_high(index) >= value);
            assert!(index == 0 || bucket_high(index - 1) < value, "value {value}");
        }
    }

    #[test]
    fn small_values_are_exact() {
        let mut h = Histogram::default();
        for v in 1..=20 {
            h.record(v);
        }
        assert_eq!(h.percentile(50.0), 10);
        assert_eq!(h.percentile(100.0), 20);
        assert_eq!(h.max(), 20);
        assert_eq!(h.count(), 20);
    }

    #[test]
    fn large_percentiles_stay_within_a_sixteenth() {
        let mut h = Histogram::default();
        for v in 1..=10_000u64 {
            h.record(v * 10);
        }
        for (percent, exact) in [(50.0, 50_000u64), (95.0, 95_000), (99.0, 99_000)] {
            let got = h.percentile(percent);
            assert!(got >= exact && got <= exact + exact / 16, "p{percent}: {got}");
        }
        assert_eq!(h.percentile(100.0), 100_000);
    }

    #[test]
    fn an_empty_histogram_reports_zero() {
        let h = Histogram::default();
        assert_eq!((h.percentile(99.0), h.max(), h.count()), (0, 0, 0));
    }

    #[test]
    fn a_report_closes_the_window() {
        let start = Instant::now();
        let mut perf = PerfCounters::new(start);
        let a: SocketAddr = "127.0.0.1:1000".parse().unwrap();
        let b: SocketAddr = "127.0.0.1:1001".parse().unwrap();
        perf.step(StepKind::Packet, Duration::from_micros(400));
        perf.wrote(3, Duration::from_micros(150));
        perf.wrote(1, Duration::from_micros(50));
        perf.step(StepKind::Packet, Duration::from_micros(600));
        perf.received(1, 100);
        let stranger: SocketAddr = "127.0.0.1:1002".parse().unwrap();
        perf.sent(a, 300, 1);
        perf.sent(a, 300, 1);
        perf.sent(b, 200, 1);
        perf.sent(stranger, 100, 1);
        perf.answered_query(50);
        let connected = |addr: &SocketAddr| *addr == a || *addr == b;

        let report = perf.report(
            start + Duration::from_secs(2),
            LaneStats::default(),
            LuaTimes::default(),
            Census::default(),
            connected,
        );
        assert_eq!(report.window, Duration::from_secs(2));
        assert_eq!(report.steps[StepKind::Packet.index()].count(), 2);
        assert_eq!((report.out_bytes, report.out_packets), (950, 5));
        assert_eq!((report.out_peer_avg_bytes, report.out_peer_max_bytes), (400, 600));
        assert_eq!((report.out_peer_avg_packets, report.out_peer_max_packets), (1, 2));
        let lines = report.lines();
        assert!(
            lines.iter().any(|l| l
                == "perf traffic in_bps=50 in_pps=1 out_bps=475 out_pps=3 out_peer_avg_bps=200 out_peer_max_bps=300 \
                    out_peer_avg_pps=1 out_peer_max_pps=1"),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l.starts_with("perf step kind=packet n=2 ")
            && l.ends_with(" send_p95_ms=0.200 send_max_ms=0.200 datagrams_p95=4 datagrams_max=4")));

        let next = perf.report(
            start + Duration::from_secs(3),
            LaneStats::default(),
            LuaTimes::default(),
            Census::default(),
            connected,
        );
        assert_eq!(next.window, Duration::from_secs(1));
        assert_eq!(next.steps[StepKind::Packet.index()].count(), 0);
        assert_eq!((next.out_bytes, next.out_peer_max_bytes), (0, 0));
    }

    #[test]
    fn the_lua_lines_list_the_resources_and_the_slowest_calls() {
        let start = Instant::now();
        let mut perf = PerfCounters::new(start);
        let lua = LuaTimes {
            resources: vec![ResourceLuaTime {
                resource: "race".into(),
                calls: 12,
                total: Duration::from_micros(45_500),
                max: Duration::from_micros(40_250),
                slow: 1,
            }],
            slowest: vec![
                LuaCall {
                    took: Duration::from_micros(40_250),
                    resource: "race".into(),
                    kind: "event",
                    name: "player_spawn".into(),
                    at: Some("race/server.lua:12".into()),
                },
                LuaCall {
                    took: Duration::from_micros(1_000),
                    resource: "race".into(),
                    kind: "timer",
                    name: String::new(),
                    at: Some("race/my file.lua:3".into()),
                },
            ],
        };
        let census = Census {
            resources: ResourceCensus {
                lua_bytes: 4096,
                ..ResourceCensus::default()
            },
            ..Census::default()
        };
        let lines = perf
            .report(
                start + Duration::from_secs(1),
                LaneStats::default(),
                lua,
                census,
                |_| false,
            )
            .lines();
        let lua: Vec<&String> = lines.iter().filter(|l| l.starts_with("perf lua")).collect();
        assert_eq!(
            lua,
            [
                "perf lua resource=race calls=12 total_ms=45.500 max_ms=40.250 slow=1",
                "perf lua_call took_ms=40.250 resource=race kind=event name=player_spawn at=race/server.lua:12",
                "perf lua_call took_ms=1.000 resource=race kind=timer name=- at=\"race/my file.lua:3\"",
            ]
        );
        assert!(lines[0].ends_with(" lua_kib=4"), "{}", lines[0]);
    }

    #[test]
    fn the_memory_line_gives_the_live_lua_memory_and_the_collection_time() {
        assert_eq!(
            memory_line(10 * 1024 + 1000, Duration::from_micros(2_500)),
            "perf memory lua_live_kib=10 lua_gc_ms=2.500"
        );
    }

    #[test]
    fn a_flood_of_addresses_stops_growing_the_per_address_map() {
        let start = Instant::now();
        let mut perf = PerfCounters::new(start);
        for port in 0..(MAX_TRACKED_PEERS as u16 + 10) {
            perf.sent(SocketAddr::from(([10, 0, 0, 1], port)), 10, 1);
        }
        assert_eq!(perf.out_by_peer.len(), MAX_TRACKED_PEERS);
        assert_eq!(perf.out_packets, MAX_TRACKED_PEERS as u64 + 10);
    }
}
