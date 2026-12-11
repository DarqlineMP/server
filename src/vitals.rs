//! A player's health and armor as the server counts them (docs/adr/0045-server-vital-ledger.md): server commands raise
//! and lower the count, the victim's frames and credited damage reports only lower it, in the order its client took
//! them. Lua, the relay and the detectors read the count.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::protocol::MAX_VITAL_SET;
use crate::reliable::RELIABLE_STALL_LIMIT;

/// What a client shows when a life starts, with no server command behind it yet.
pub(crate) const LIFE_START: (f32, f32) = (100.0, 0.0);
/// A frame's vitals may pass the count by this much: rounding of the game's own float.
pub(crate) const RAISE_MARGIN: f32 = 1.0;
/// How long a frame that shows the loss of a report still on its way waits for it; then it counts without it.
pub(crate) const REPORT_WAIT: Duration = Duration::from_secs(1);
/// A command its owner acked this long ago counts as taken, echoed or not: a client takes one at its next tick.
const ACK_GRACE: Duration = Duration::from_secs(2);
/// And one sent this long ago, acked or not: an honest lane delivers well within it.
const SEND_LIMIT: Duration = RELIABLE_STALL_LIMIT;
/// Frames that waited out their reports, kept for the reports to come: one a second at most, and a dropped one only takes
/// credit from its reports.
const SETTLED_CAP: usize = 8;

/// Which vital a command or a read names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vital {
    Health,
    Armor,
}

// The newest command sent: once it is surely taken, every echo is current.
#[derive(Debug, Clone, Copy)]
struct Sent {
    event: u32,
    at: Instant,
    acked: Option<Instant>,
}

// What a frame that waited out its reports took off the count, for the seqs it came past: `from` (the last one credited
// so far) exclusive, `upto` inclusive.
#[derive(Debug, Clone, Copy)]
struct Settled {
    from: u32,
    upto: u32,
    lost: f32,
}

// A frame that shows the loss of a report the server has not had yet.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    vitals: (f32, f32),
    report: u32,
    since: Instant,
}

/// What a frame's vitals did to the count.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct FrameVitals {
    /// How far the frame tried to pass the count, past `RAISE_MARGIN`: nothing in the game heals without the server.
    pub(crate) raised: Option<f32>,
    /// What the count lost.
    pub(crate) lost: f32,
}

/// The vitals a damage report claims. `at_once`: its client sent it with the hit, before any frame showed the loss (a
/// bullet, a blow, a blast or a ram of a player); a sum of fire, spray or environmental ticks comes after frames did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReportVitals {
    pub(crate) seq: u32,
    pub(crate) before: (f32, f32),
    pub(crate) after: (f32, f32),
    pub(crate) rev: u16,
    pub(crate) at_once: bool,
}

pub(crate) struct VitalLedger {
    hp: f32,
    armor: f32,
    // The last command revision sent, and the last one a frame echoed.
    rev: u16,
    echo: u16,
    newest: Option<Sent>,
    // The newest seq of a credited report and when it came, and the newest one a counted frame came past: its loss is in
    // the count already.
    reported: u32,
    reported_at: Option<Instant>,
    observed: u32,
    waiting: Option<Waiting>,
    // Frames that waited out their reports since the last command, oldest first: a report that comes later takes its
    // floor first from what the frame past its own seq took.
    settled: VecDeque<Settled>,
}

impl VitalLedger {
    pub(crate) fn new() -> Self {
        VitalLedger {
            hp: LIFE_START.0,
            armor: LIFE_START.1,
            rev: 0,
            echo: 0,
            newest: None,
            reported: 0,
            reported_at: None,
            observed: 0,
            waiting: None,
            settled: VecDeque::new(),
        }
    }

    pub(crate) fn get(&self) -> (f32, f32) {
        (self.hp, self.armor)
    }

    /// The count of a new life. Revisions and report seqs run on with the connection.
    pub(crate) fn start_life(&mut self) {
        (self.hp, self.armor) = LIFE_START;
        self.waiting = None;
        self.settled.clear();
    }

    /// The revision the next command carries; `commit_*` takes it once the command is queued.
    pub(crate) fn next_rev(&self) -> u16 {
        self.rev.wrapping_add(1)
    }

    /// The server set a vital, up or down.
    pub(crate) fn commit_set(&mut self, vital: Vital, value: f32, rev: u16, event: u32, now: Instant) {
        *self.slot(vital) = value.clamp(0.0, MAX_VITAL_SET);
        self.sent(rev, event, now);
    }

    /// The server added to a vital, up to `max`; never lowers it.
    pub(crate) fn commit_add(&mut self, vital: Vital, amount: f32, max: f32, rev: u16, event: u32, now: Instant) {
        let slot = self.slot(vital);
        *slot = (*slot + amount).min(max).clamp(*slot, MAX_VITAL_SET.max(*slot));
        self.sent(rev, event, now);
    }

    /// Notes when the owner acked the newest command: `ACK_GRACE` runs from there.
    pub(crate) fn note_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        if let Some(s) = self.newest.as_mut().filter(|s| s.acked.is_none() && acked(s.event)) {
            s.acked = Some(now);
        }
    }

    /// Whether an echo is not past the last command sent.
    pub(crate) fn echo_valid(&self, echo: u16) -> bool {
        self.rev.wrapping_sub(echo) < 0x8000
    }

    /// Takes a frame's vitals and echoes, in its client's order: one from before the newest command touches nothing, one
    /// that shows the loss of a report still on its way waits for it.
    pub(crate) fn frame(&mut self, vitals: (f32, f32), echo: u16, report: u32, now: Instant) -> FrameVitals {
        if self.echo_valid(echo) && self.rev.wrapping_sub(echo) < self.rev.wrapping_sub(self.echo) {
            self.echo = echo;
        }
        if !self.current(self.echo, now) {
            return FrameVitals::default();
        }
        let vitals = (vitals.0.clamp(0.0, MAX_VITAL_SET), vitals.1.clamp(0.0, MAX_VITAL_SET));
        // A frame taken before a report the server just counted still shows what it took: no raise for the wait.
        let behind = seq_newer(self.reported, report)
            && self
                .reported_at
                .is_some_and(|t| now.saturating_duration_since(t) < REPORT_WAIT);
        let raised = (vitals.0 - self.hp).max(vitals.1 - self.armor);
        let raised = (!behind && raised > RAISE_MARGIN).then_some(raised);
        if seq_newer(report, self.reported) {
            let since = self.waiting.map_or(now, |w| w.since);
            self.waiting = Some(Waiting { vitals, report, since });
            return FrameVitals {
                raised,
                lost: self.settle(now),
            };
        }
        self.waiting = None;
        FrameVitals {
            raised,
            lost: self.take_frame(vitals, report),
        }
    }

    /// Takes a report at its place in the order: a `credited` one from the current revision lowers the count to what it
    /// left, and one sent with its hit takes its loss from what the count held before (armor first as far as it went), no
    /// less than `floor`, also when a frame that waited it out counted it already. A credited report releases the frames
    /// that waited for it; a rejected one leaves them to their wait, or one made-up seq would release them all for good.
    /// Returns what the count lost.
    pub(crate) fn report(&mut self, r: ReportVitals, credited: bool, floor: f32, now: Instant) -> f32 {
        if !credited {
            return 0.0;
        }
        if seq_newer(r.seq, self.reported) {
            self.reported = r.seq;
            self.reported_at = Some(now);
        }
        // Credited seqs only grow: a frame's take for seqs behind this one can no longer pay for any.
        while self.settled.front().is_some_and(|f| seq_newer(r.seq, f.upto)) {
            self.settled.pop_front();
        }
        let mut lost = 0.0;
        // `before` is `after` less the deltas: finite inputs may still overflow it.
        let claimed = (
            r.before.0.clamp(0.0, MAX_VITAL_SET),
            r.before.1.clamp(0.0, MAX_VITAL_SET),
        );
        let r = ReportVitals { before: claimed, ..r };
        let current = self.echo_valid(r.rev) && self.current(r.rev, now);
        // A frame already counted past it showed this loss: taking it again would take it twice, or undo a heal since.
        if current && seq_newer(r.seq, self.observed) {
            let before = (self.hp.min(r.before.0), self.armor.min(r.before.1));
            let mut after = (r.after.0.min(before.0), r.after.1.min(before.1));
            // Claimed health over full health: a client that restores its own vitals between hits still pays for each.
            if r.at_once {
                let took_armor = (r.before.1 - r.after.1).max(0.0);
                let took_hp = (r.before.0 - r.after.0).max(0.0);
                let from_armor = took_armor.min(self.armor);
                after.1 = after.1.min(self.armor - from_armor);
                after.0 = after.0.min(self.hp - took_hp - (took_armor - from_armor));
            }
            let short = floor - ((before.0 - after.0) + (before.1 - after.1));
            if short > 0.0 {
                let from_armor = short.min(after.1);
                after.1 -= from_armor;
                after.0 -= short - from_armor;
            }
            lost = self.lower(after);
        } else if current {
            // Only a frame that waited it out passes a report not credited yet; what that frame took holds the floor
            // first, or holding a report back past the wait would skip it. A take from before the last command, or for
            // other seqs, pays for none.
            let drawn = match self.settled.front_mut().filter(|f| seq_newer(r.seq, f.from)) {
                Some(f) => {
                    // The frame's take is known only as a whole, and a report's own claim proves nothing: it pays the
                    // first report past its start alone, so no hit's loss pays another's floor.
                    let drawn = if r.seq == f.from.wrapping_add(1) {
                        floor.min(f.lost)
                    } else {
                        0.0
                    };
                    f.from = r.seq;
                    f.lost = 0.0;
                    drawn
                }
                None => 0.0,
            };
            let short = floor - drawn;
            if short > 0.0 {
                let from_armor = short.min(self.armor);
                lost = self.lower((self.hp - (short - from_armor), self.armor - from_armor));
            }
        }
        if self.waiting.is_some_and(|w| !seq_newer(w.report, self.reported)) {
            let w = self.waiting.take().expect("checked");
            lost += self.take_frame(w.vitals, w.report);
        }
        lost
    }

    /// When the frame waiting for its report counts without it (`settle`).
    pub(crate) fn settles_at(&self) -> Option<Instant> {
        self.waiting.map(|w| w.since + REPORT_WAIT)
    }

    /// A frame that waited past `REPORT_WAIT` counts without its report. Returns what the count lost.
    pub(crate) fn settle(&mut self, now: Instant) -> f32 {
        match self.waiting {
            Some(w) if now.saturating_duration_since(w.since) >= REPORT_WAIT => {
                self.waiting = None;
                // A report credited while the frame waited took its own loss already.
                let from = if seq_newer(self.reported, self.observed) {
                    self.reported
                } else {
                    self.observed
                };
                let lost = self.take_frame(w.vitals, w.report);
                if self.settled.len() == SETTLED_CAP {
                    self.settled.pop_front();
                }
                self.settled.push_back(Settled {
                    from,
                    upto: self.observed,
                    lost,
                });
                lost
            }
            _ => 0.0,
        }
    }

    /// Follows the frames as they are, both ways: the relaxed checks of the server's own tests.
    pub(crate) fn mirror(&mut self, vitals: (f32, f32)) {
        self.hp = vitals.0.clamp(0.0, MAX_VITAL_SET);
        self.armor = vitals.1.clamp(0.0, MAX_VITAL_SET);
    }

    fn slot(&mut self, vital: Vital) -> &mut f32 {
        match vital {
            Vital::Health => &mut self.hp,
            Vital::Armor => &mut self.armor,
        }
    }

    // A frame waiting for its report shows the vitals of before the command: it no longer counts, and what frames took
    // before it pays for no floor after it.
    fn sent(&mut self, rev: u16, event: u32, now: Instant) {
        self.waiting = None;
        self.settled.clear();
        self.rev = rev;
        self.newest = Some(Sent {
            event,
            at: now,
            acked: None,
        });
    }

    // Whether vitals the client took at `echo` count: it took the newest command, or that one is surely taken.
    fn current(&self, echo: u16, now: Instant) -> bool {
        echo == self.rev
            || self.newest.is_none_or(|s| {
                s.acked.is_some_and(|t| now.saturating_duration_since(t) >= ACK_GRACE)
                    || now.saturating_duration_since(s.at) >= SEND_LIMIT
            })
    }

    fn take_frame(&mut self, vitals: (f32, f32), report: u32) -> f32 {
        if seq_newer(report, self.observed) {
            self.observed = report;
        }
        self.lower(vitals)
    }

    fn lower(&mut self, (hp, armor): (f32, f32)) -> f32 {
        let (hp, armor) = (hp.clamp(0.0, MAX_VITAL_SET), armor.clamp(0.0, MAX_VITAL_SET));
        let lost = (self.hp - hp).max(0.0) + (self.armor - armor).max(0.0);
        self.hp = self.hp.min(hp);
        self.armor = self.armor.min(armor);
        lost
    }
}

/// Serial-number order of wrapping u32 counters: `seq` is newer than `last` when it is ahead by less than half the range.
fn seq_newer(seq: u32, last: u32) -> bool {
    (1..=i32::MAX as u32).contains(&seq.wrapping_sub(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    fn report(seq: u32, before: (f32, f32), after: (f32, f32), rev: u16) -> ReportVitals {
        ReportVitals {
            seq,
            before,
            after,
            rev,
            at_once: false,
        }
    }

    fn hit(seq: u32, before: (f32, f32), after: (f32, f32)) -> ReportVitals {
        ReportVitals {
            at_once: true,
            ..report(seq, before, after, 0)
        }
    }

    #[test]
    fn hits_of_a_client_that_restores_its_health_take_their_loss_each() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        for (seq, left) in [(1, 53.8), (2, 7.6), (3, 0.0)] {
            l.report(hit(seq, (100.0, 0.0), (53.8, 0.0)), true, 0.0, now);
            l.frame((100.0, 0.0), 0, seq, now);
            assert!((l.get().0 - left).abs() < 0.01, "{seq}: {:?}", l.get());
        }
    }

    #[test]
    fn a_hit_takes_armor_as_far_as_it_went_then_health() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.commit_set(Vital::Armor, 10.0, 1, 1, now);
        // It claims 30 off a 50 armor it no longer has: 10 from the armor, the rest from health.
        l.report(
            ReportVitals {
                rev: 1,
                ..hit(1, (100.0, 50.0), (100.0, 20.0))
            },
            true,
            0.0,
            now,
        );
        assert_eq!(l.get(), (80.0, 0.0));
        // An honest hit lands where it says.
        let mut l = VitalLedger::new();
        l.commit_set(Vital::Armor, 50.0, 1, 1, now);
        l.report(
            ReportVitals {
                rev: 1,
                ..hit(1, (100.0, 50.0), (96.0, 0.0))
            },
            true,
            0.0,
            now,
        );
        assert_eq!(l.get(), (96.0, 0.0));
    }

    #[test]
    fn a_hit_a_counted_frame_already_showed_is_not_taken_twice() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        // Report 2 overtook report 1; the frame past both counted, then 1 came in.
        l.report(hit(2, (54.0, 0.0), (8.0, 0.0)), true, 0.0, now);
        l.frame((8.0, 0.0), 0, 2, now);
        l.report(hit(1, (100.0, 0.0), (54.0, 0.0)), true, 0.0, now);
        assert_eq!(l.get(), (8.0, 0.0));
        // A frame that waited out its lost report counts it: the report coming later takes nothing more.
        let mut l = VitalLedger::new();
        l.frame((54.0, 0.0), 0, 1, now);
        l.settle(now + REPORT_WAIT);
        l.report(hit(1, (100.0, 0.0), (54.0, 0.0)), true, 0.0, now + REPORT_WAIT);
        assert_eq!(l.get(), (54.0, 0.0));
    }

    #[test]
    fn a_late_report_a_counted_frame_showed_does_not_undo_a_heal_since() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((54.0, 0.0), 0, 1, now);
        l.settle(now + REPORT_WAIT);
        let rev = l.next_rev();
        l.commit_set(Vital::Health, 150.0, rev, 7, now + REPORT_WAIT);
        l.note_acks(|e| e == 7, now + REPORT_WAIT);
        // An environmental report of before the heal, current by the grace, its loss already in the count.
        let late = now + REPORT_WAIT + ACK_GRACE;
        assert_eq!(l.report(report(1, (100.0, 0.0), (54.0, 0.0), 0), true, 0.0, late), 0.0);
        assert_eq!(l.get(), (150.0, 0.0));
    }

    #[test]
    fn a_command_drops_the_frame_that_waited_from_before_it() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((30.0, 0.0), 0, 1, now);
        l.commit_set(Vital::Health, 150.0, 1, 1, now);
        l.report(report(1, (100.0, 0.0), (30.0, 0.0), 0), true, 0.0, now);
        assert_eq!(l.get(), (150.0, 0.0));
    }

    #[test]
    fn frames_only_lower_and_a_raise_is_told() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        assert_eq!(l.frame((60.0, 0.0), 0, 0, now).lost, 40.0);
        let f = l.frame((100.0, 50.0), 0, 0, now);
        assert_eq!((f.raised, f.lost), (Some(50.0), 0.0));
        assert_eq!(l.get(), (60.0, 0.0));
        assert_eq!(l.frame((60.5, 0.0), 0, 0, now).raised, None, "the game's rounding");
    }

    #[test]
    fn a_frame_from_before_a_counted_report_raises_nothing() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.report(report(1, (100.0, 0.0), (54.0, 0.0), 0), true, 0.0, now);
        let f = l.frame((100.0, 0.0), 0, 0, now);
        assert_eq!((f.raised, f.lost), (None, 0.0));
        assert_eq!(l.frame((100.0, 0.0), 0, 1, now).raised, Some(46.0));
    }

    #[test]
    fn a_report_lowers_the_count_once_whichever_comes_first() {
        let now = Instant::now();
        // The report first, then the frame that shows it.
        let mut l = VitalLedger::new();
        assert_eq!(l.report(report(1, (100.0, 0.0), (54.0, 0.0), 0), true, 0.0, now), 46.0);
        assert_eq!(l.frame((54.0, 0.0), 0, 1, now).lost, 0.0);
        assert_eq!(l.get(), (54.0, 0.0));
        // The frame first: it waits for its report, which lowers the count once.
        let mut l = VitalLedger::new();
        assert_eq!(l.frame((54.0, 0.0), 0, 1, now).lost, 0.0);
        assert_eq!(l.get(), (100.0, 0.0), "the frame waits");
        assert_eq!(l.report(report(1, (100.0, 0.0), (54.0, 0.0), 0), true, 0.0, now), 46.0);
        assert_eq!(l.get(), (54.0, 0.0));
    }

    #[test]
    fn a_frame_past_a_lost_report_counts_after_the_wait() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((54.0, 0.0), 0, 1, now);
        assert_eq!(l.settle(now + MS(999)), 0.0);
        // A newer frame keeps the first one's clock: a stream of them cannot put the count off.
        l.frame((20.0, 0.0), 0, 2, now + MS(500));
        assert_eq!(l.settle(now + REPORT_WAIT), 80.0);
        assert_eq!(l.get(), (20.0, 0.0));
    }

    #[test]
    fn a_rejected_report_lowers_nothing_and_leaves_its_frame_to_the_wait() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((70.0, 0.0), 0, 1, now);
        assert_eq!(l.report(report(1, (100.0, 0.0), (10.0, 0.0), 0), false, 0.0, now), 0.0);
        assert_eq!(l.get(), (100.0, 0.0));
        assert_eq!(l.settle(now + REPORT_WAIT), 30.0);
        assert_eq!(l.get(), (70.0, 0.0), "the frame's observation, not the claim");
    }

    #[test]
    fn a_made_up_report_seq_neither_releases_frames_nor_hides_a_raise() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.report(report(0x7FFF_FFFF, (100.0, 0.0), (99.0, 0.0), 0), false, 0.0, now);
        assert_eq!(l.frame((40.0, 0.0), 0, 1, now).lost, 0.0, "waits for report 1");
        // A credited report hides the raise of the frames behind it only for the wait.
        let mut l = VitalLedger::new();
        l.report(report(5, (100.0, 0.0), (60.0, 0.0), 0), true, 0.0, now);
        assert_eq!(l.frame((100.0, 0.0), 0, 4, now).raised, None);
        assert_eq!(l.frame((100.0, 0.0), 0, 4, now + REPORT_WAIT).raised, Some(40.0));
    }

    #[test]
    fn sums_the_frames_showed_first_are_not_taken_twice() {
        // Fire hurts in every frame; its sum reports later with the vitals of before the first tick.
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((92.0, 0.0), 0, 0, now);
        assert_eq!(l.report(report(1, (100.0, 0.0), (90.0, 0.0), 0), true, 0.0, now), 2.0);
        assert_eq!(l.get(), (90.0, 0.0));
    }

    #[test]
    fn vitals_from_before_a_command_touch_nothing_until_it_is_surely_taken() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((40.0, 0.0), 0, 0, now);
        let rev = l.next_rev();
        l.commit_set(Vital::Health, 150.0, rev, 7, now);
        // Frames and a report from before it.
        assert_eq!(l.frame((40.0, 0.0), 0, 0, now), FrameVitals::default());
        assert_eq!(l.report(report(1, (60.0, 0.0), (40.0, 0.0), 0), true, 0.0, now), 0.0);
        assert_eq!(l.get(), (150.0, 0.0));
        // Acked and past the grace: the client has taken it, and an old echo is just a lie.
        l.note_acks(|e| e == 7, now);
        assert_eq!(l.frame((150.0, 0.0), 0, 1, now + ACK_GRACE).lost, 0.0);
        assert_eq!(
            l.report(report(2, (150.0, 0.0), (100.0, 0.0), 0), true, 0.0, now + ACK_GRACE),
            50.0
        );
        // Never acked: past the send limit all the same.
        let rev = l.next_rev();
        l.commit_set(Vital::Health, 150.0, rev, 8, now);
        assert_eq!(l.frame((90.0, 0.0), rev - 1, 2, now + MS(100)).lost, 0.0);
        assert_eq!(l.frame((90.0, 0.0), rev - 1, 2, now + SEND_LIMIT).lost, 60.0);
    }

    #[test]
    fn an_echo_past_the_last_command_is_not_taken() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        let rev = l.next_rev();
        l.commit_set(Vital::Health, 150.0, rev, 1, now);
        assert_eq!(l.frame((40.0, 0.0), rev + 1, 0, now), FrameVitals::default());
        assert!(!l.echo_valid(rev + 1));
        assert_eq!(
            l.report(report(1, (150.0, 0.0), (40.0, 0.0), rev + 1), true, 0.0, now),
            0.0
        );
        assert_eq!(l.get(), (150.0, 0.0));
        // The echo that came stays: a frame that goes back to an older one is judged by it.
        assert_eq!(l.frame((140.0, 0.0), rev, 0, now).lost, 10.0);
        assert_eq!(l.frame((130.0, 0.0), rev - 1, 0, now).lost, 10.0);
    }

    #[test]
    fn an_add_never_lowers_and_stops_at_its_max() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((20.0, 0.0), 0, 0, now);
        l.commit_add(Vital::Health, 25.0, 100.0, 1, 1, now);
        assert_eq!(l.get(), (45.0, 0.0));
        l.commit_add(Vital::Health, 100.0, 60.0, 2, 2, now);
        assert_eq!(l.get(), (60.0, 0.0));
        l.commit_set(Vital::Armor, 150.0, 3, 3, now);
        l.commit_add(Vital::Armor, 10.0, 100.0, 4, 4, now);
        assert_eq!(l.get(), (60.0, 150.0), "already past the max");
    }

    #[test]
    fn the_floor_takes_armor_first_from_what_the_count_held() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.commit_set(Vital::Armor, 10.0, 1, 1, now);
        // Claims 5 of a 46 floor, from more than the count holds.
        l.report(report(1, (100.0, 10.0), (100.0, 5.0), 1), true, 46.0, now);
        assert_eq!(l.get(), (64.0, 0.0));
    }

    #[test]
    fn a_report_held_past_the_wait_still_takes_its_floor() {
        let now = Instant::now();
        let late = now + REPORT_WAIT;
        // The frame showed 2 of the hit, the report comes after the wait claiming as little: the floor takes the rest.
        let mut l = VitalLedger::new();
        l.frame((98.0, 0.0), 0, 1, now);
        assert_eq!(l.settle(late), 2.0);
        assert_eq!(l.report(hit(1, (100.0, 0.0), (98.0, 0.0)), true, 23.0, late), 21.0);
        assert_eq!(l.get(), (77.0, 0.0));
        // An honest one late: its frame showed more than the floor, nothing more is taken.
        let mut l = VitalLedger::new();
        l.frame((54.0, 0.0), 0, 1, now);
        l.settle(late);
        assert_eq!(l.report(hit(1, (100.0, 0.0), (54.0, 0.0)), true, 23.0, late), 0.0);
        assert_eq!(l.get(), (54.0, 0.0));
        // Two hits in one frame that waited: the first draws on it, the second pays its own in full. The first, with no
        // floor of its own, still leaves the frame's 46 to nobody.
        let mut l = VitalLedger::new();
        l.frame((70.0, 0.0), 0, 2, now);
        l.settle(late);
        assert_eq!(l.report(hit(1, (100.0, 0.0), (85.0, 0.0)), true, 23.0, late), 0.0);
        assert_eq!(l.report(hit(2, (85.0, 0.0), (70.0, 0.0)), true, 23.0, late), 23.0);
        let mut l = VitalLedger::new();
        l.frame((52.0, 0.0), 0, 2, now);
        l.settle(late);
        assert_eq!(l.report(hit(1, (100.0, 0.0), (54.0, 0.0)), true, 0.0, late), 0.0);
        assert_eq!(l.report(hit(2, (54.0, 0.0), (52.0, 0.0)), true, 46.0, late), 46.0);
        assert_eq!(l.get(), (6.0, 0.0));
        // A rejected one takes nothing.
        let mut l = VitalLedger::new();
        l.frame((98.0, 0.0), 0, 1, now);
        l.settle(late);
        assert_eq!(l.report(hit(1, (100.0, 0.0), (98.0, 0.0)), false, 23.0, late), 0.0);
    }

    #[test]
    fn a_late_floor_draws_only_on_the_frame_past_its_own_seq() {
        let now = Instant::now();
        let late = now + REPORT_WAIT;
        // Hit 1 shown in full and never reported; hit 2 shown at 2 and reported late: 1's loss pays none of 2's floor.
        let mut l = VitalLedger::new();
        l.frame((54.0, 0.0), 0, 1, now);
        l.settle(late);
        l.frame((52.0, 0.0), 0, 2, late);
        l.settle(late + REPORT_WAIT);
        assert_eq!(
            l.report(hit(2, (54.0, 0.0), (52.0, 0.0)), true, 46.0, late + REPORT_WAIT),
            44.0
        );
        assert_eq!(l.get(), (8.0, 0.0));
        // Both hits in one frame, only the second reported: the frame's take is not known hit by hit, and pays none of it.
        let mut l = VitalLedger::new();
        l.frame((52.0, 0.0), 0, 2, now);
        l.settle(late);
        assert_eq!(l.report(hit(2, (54.0, 0.0), (52.0, 0.0)), true, 46.0, late), 46.0);
        assert_eq!(l.get(), (6.0, 0.0));
        // Report 1 counted on time while the frame of both waited: report 2 is next in line and draws on it.
        let mut l = VitalLedger::new();
        l.report(hit(1, (100.0, 0.0), (54.0, 0.0)), true, 46.0, now);
        l.frame((8.0, 0.0), 0, 2, now);
        assert_eq!(l.settle(late), 46.0);
        assert_eq!(l.report(hit(2, (54.0, 0.0), (8.0, 0.0)), true, 46.0, late), 0.0);
        assert_eq!(l.get(), (8.0, 0.0));
    }

    #[test]
    fn a_command_ends_what_earlier_frames_pay_for() {
        let now = Instant::now();
        let late = now + REPORT_WAIT;
        let mut l = VitalLedger::new();
        // A frame claims seqs ahead with a big loss, then a heal.
        l.frame((10.0, 0.0), 0, 5, now);
        l.settle(late);
        let rev = l.next_rev();
        l.commit_set(Vital::Health, 100.0, rev, 7, late);
        // A hit after it under one of those seqs pays its floor in full.
        assert_eq!(
            l.report(
                ReportVitals {
                    rev,
                    ..hit(1, (100.0, 0.0), (99.0, 0.0))
                },
                true,
                23.0,
                late
            ),
            23.0
        );
        assert_eq!(l.get(), (77.0, 0.0));
    }

    #[test]
    fn a_new_life_starts_over_and_drops_a_waiting_frame() {
        let now = Instant::now();
        let mut l = VitalLedger::new();
        l.frame((10.0, 0.0), 0, 3, now);
        l.start_life();
        assert_eq!(l.settle(now + REPORT_WAIT), 0.0);
        assert_eq!(l.get(), LIFE_START);
    }
}
