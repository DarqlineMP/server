//! How a train leaves its rails and what it may do off them (ADR 0040). The game derails only a fast train, and no driver
//! moves one that is off: it slides, falls and gets knocked about.

use super::*;

// The game derails a train only above 1.0 unit per step, 50 m/s (its driver's copy, on a curve). A derail counts only if
// the way the train made along its track shows a speed near that, with a margin for frames that come unevenly.
const DERAIL_RUN_SPEED: f32 = 40.0;
// How long a run along the track a speed is measured over.
const RUN_SPAN: Duration = Duration::from_secs(3);
// How long a run counts: a stalled link shows a fast train slow for a moment.
const RUN_HOLDS: Duration = Duration::from_secs(10);
// The most runs that count at once, one ending every `RUN_SPAN`.
const RUNS_HELD: usize = 4;

// The least that slows a derailed train, in the game's own units: the air by the drag of its lightest carriage, for each
// meter it goes, and the ground, m/s a second, under the game's gravity (2.5 measured on level ground).
const AIR_PER_DRAG: f32 = 0.0005;
const LIGHTEST_DRAG: f32 = 1.0;
const DRAG_PROPERTY: usize = 2;
const GROUND_SLOWDOWN: f32 = 2.0;
// How long it may fly off its track before the ground slows it.
const FLIGHT_SECS: f32 = 10.0;
// Its speed off the rails may be this much over the one its run showed.
const COAST_MARGIN: f32 = 1.1;
// A train at rest may still be nudged along at this speed; a harder knock fits the burst of its movement check.
const NUDGE_SPEED: f32 = 5.0;
// A height change up to this is a train rocking in place, m.
const ROCKING: f32 = 0.5;
// Below the ground of the map, whose lowest dry spot is a quarry some 40 m under the sea level: a train falls here only
// through water, which slows it, or by a false claim.
const LOWEST_FALL: f32 = -60.0;

/// How fast a train has lately gone along its track, by the places the server took or the gamemode's command.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct RailRun {
    leg: Option<Leg>,
    // The latest runs, newest first: m/s, and when each was measured.
    runs: [Option<(f32, Instant)>; RUNS_HELD],
}

// The run under way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Leg {
    from: RailPlace,
    // How far off the point its place gives the train stood.
    offset: [f32; 3],
    since: Instant,
    // Where it is, and how far it has moved to get there, m.
    pos: [f32; 3],
    moved: f32,
}

impl RailRun {
    /// A frame put the train at `place` of its track and at `pos` in the world at `now`, on the least game time.
    pub(super) fn push(&mut self, place: RailPlace, pos: [f32; 3], now: Instant) {
        let Some(point) = train_tracks::engine_at(place.track, place.distance) else {
            return;
        };
        let offset = [0, 1, 2].map(|i| pos[i] - point[i]);
        let start = Leg {
            from: place,
            offset,
            since: now,
            pos,
            moved: 0.0,
        };
        let Some(leg) = self.leg.as_mut().filter(|leg| leg.from.track == place.track) else {
            self.leg = Some(start);
            return;
        };
        leg.moved += apart(leg.pos, pos);
        leg.pos = pos;
        let passed = now.saturating_duration_since(leg.since);
        if passed < RUN_SPAN {
            return;
        }
        // A track is a ring: the shorter way round.
        let length = train_tracks::length(place.track).unwrap_or(f32::INFINITY);
        let way = (place.distance - leg.from.distance).abs() % length;
        // A claimed distance may run ahead of the position by the slack between them (`train_tracks::ENGINE_REACH`), and
        // across a bend by more: only the way the train itself went counts.
        let way = (way.min(length - way) - apart(leg.offset, offset)).clamp(0.0, leg.moved);
        self.runs.rotate_right(1);
        // Frames held back for a while and sent at once may show more than any train goes.
        let speed = (way / passed.as_secs_f32()).min(TRAIN_MAX_SPEED * STEPS_PER_SECOND);
        self.runs[0] = Some((speed, now));
        self.leg = Some(start);
    }

    /// The gamemode set its speed to `speed` m/s, which its copies take at once.
    pub(super) fn command(&mut self, speed: f32, now: Instant) {
        *self = Self::default();
        self.runs[0] = Some((speed, now));
    }

    /// The fastest it has gone lately, m/s.
    pub(super) fn speed(&self, now: Instant) -> f32 {
        self.runs
            .iter()
            .flatten()
            .filter(|(_, at)| now.saturating_duration_since(*at) <= RUN_HOLDS)
            .map(|&(speed, _)| speed)
            .fold(0.0, f32::max)
    }

    /// Whether the game could derail a train that has gone so.
    pub(super) fn derails(&self, now: Instant) -> bool {
        self.speed(now) >= DERAIL_RUN_SPEED
    }
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

/// What slows a derailed train: the gravity, m/s a second, and its drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CoastWorld {
    pub gravity: f32,
    pub drag: f32,
}

impl CoastWorld {
    /// Of the lightest gravity its controller's client may run (units per step a step) and a train of `handling`. A climb
    /// and a fall go by the same one: between two gravities a train that bobs up and down must gain nothing.
    pub(super) fn of(lightest: f32, handling: &VehicleHandling) -> Self {
        Self {
            gravity: lightest.max(0.0) * STEPS_PER_SECOND * STEPS_PER_SECOND,
            // Its carriages may be lighter than the engine and push it.
            drag: handling.effective()[DRAG_PROPERTY]
                .unwrap_or(LIGHTEST_DRAG)
                .clamp(0.0, LIGHTEST_DRAG),
        }
    }
}

/// The most a derailed train may still move: the speed it left its rails at, less what the air and the ground take, traded
/// for height as gravity trades it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Coast {
    // Its speed squared.
    energy: f32,
    // What it climbed without the speed for it, in the same units: a fall pays it back first.
    debt: f32,
    height: f32,
    // For how long the ground does not slow it yet, s.
    flight: f32,
    at: Instant,
}

impl Coast {
    /// Of a train that left its rails at `height` and about `speed` m/s.
    pub(super) fn of(speed: f32, height: f32, now: Instant) -> Self {
        let speed = speed * COAST_MARGIN;
        Self {
            energy: speed * speed,
            debt: 0.0,
            height,
            flight: FLIGHT_SECS,
            at: now,
        }
    }

    /// Slows it down up to `now`, on the least game time.
    pub(super) fn slow(&mut self, world: &CoastWorld, now: Instant) {
        let passed = now.saturating_duration_since(self.at).as_secs_f32();
        self.at = self.at.max(now);
        let on_ground = (passed - self.flight).max(0.0);
        self.flight = (self.flight - passed).max(0.0);
        let speed = self.energy.sqrt();
        let in_air = speed / (1.0 + world.drag * AIR_PER_DRAG * speed * passed);
        let game_gravity = DEFAULT_GRAVITY * STEPS_PER_SECOND * STEPS_PER_SECOND;
        let ground = GROUND_SLOWDOWN * (world.gravity / game_gravity).min(1.0);
        let left = (in_air - ground * on_ground).max(0.0);
        self.energy = left * left;
    }

    /// The server took it to be at `height`: a fall speeds it up, down to `LOWEST_FALL`, and a climb slows it down.
    pub(super) fn moved(&mut self, height: f32, world: &CoastWorld) {
        let height = height.max(LOWEST_FALL);
        let fell = self.height - height;
        if fell > ROCKING {
            let gained = 2.0 * world.gravity * (fell - ROCKING);
            let repaid = gained.min(self.debt);
            self.debt -= repaid;
            self.energy += gained - repaid;
            self.height = height + ROCKING;
        } else if fell < -ROCKING {
            let cost = 2.0 * world.gravity * (-fell - ROCKING);
            let paid = cost.min(self.energy);
            self.energy -= paid;
            self.debt += cost - paid;
            self.height = height - ROCKING;
        }
    }

    /// A train or an object that goes `speed` m/s shoves it along: it takes that speed, and still owes what it climbed.
    pub(super) fn pushed(&mut self, speed: f32) {
        self.energy = self.energy.max(speed * speed);
    }

    /// The fastest it may go, m/s.
    pub(super) fn speed(&self) -> f32 {
        self.energy.sqrt().max(NUDGE_SPEED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: CoastWorld = CoastWorld {
        gravity: 20.0,
        drag: 1.0,
    };

    fn at(track: u8, distance: f32) -> (RailPlace, [f32; 3]) {
        let distance = distance.rem_euclid(train_tracks::length(track).expect("a track"));
        let pos = train_tracks::engine_at(track, distance).expect("a track");
        (RailPlace { distance, track }, pos)
    }

    // The speed a train shows after `secs` at `speed` m/s, its claimed distance `ahead` and behind its place by turns.
    fn run(speed: f32, secs: u32, ahead: f32) -> f32 {
        let start = Instant::now();
        let mut run = RailRun::default();
        let mut now = start;
        for i in 0..=secs * 10 {
            now = start + Duration::from_millis(100) * i;
            let gone = 18_000.0 + speed * i as f32 * 0.1;
            let (place, _) = at(0, gone + if i % 2 == 0 { ahead } else { -ahead });
            run.push(place, at(0, gone).1, now);
        }
        run.speed(now)
    }

    #[test]
    fn a_run_shows_the_speed_along_the_track_and_not_a_distance_that_jumps_about() {
        assert!((run(60.0, 6, 0.0) - 60.0).abs() < 1.0, "past the end of the track");
        assert!((run(30.0, 6, 0.0) - 30.0).abs() < 1.0);
        assert_eq!(run(0.0, 6, train_tracks::ENGINE_REACH), 0.0, "standing");
        assert_eq!(run(60.0, 2, 0.0), 0.0, "too short a run");
    }

    // The tram's loop turns back on itself: points 121 m apart along it are 52 m apart in the world, so a train between
    // them is within reach of both.
    #[test]
    fn a_distance_claimed_across_a_bend_shows_no_speed() {
        let start = Instant::now();
        let ((from, a), (to, b)) = (at(2, 976.0), at(2, 1097.0));
        let toward = |a: [f32; 3], b: [f32; 3]| {
            let share = 24.9 / apart(a, b);
            [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * share)
        };
        let mut run = RailRun::default();
        run.push(from, toward(a, b), start);
        run.push(to, toward(b, a), start + RUN_SPAN);
        assert!(run.speed(start + RUN_SPAN) < 2.0, "{}", run.speed(start + RUN_SPAN));
    }

    #[test]
    fn a_run_counts_for_a_while_whatever_comes_after() {
        let start = Instant::now();
        let after = |secs: u64| start + Duration::from_secs(secs);
        let mut run = RailRun::default();
        run.command(60.0, start);
        assert!(run.derails(after(10)));
        assert!(!run.derails(after(11)), "without a frame since");
        for secs in 0..=10 {
            run.push(at(0, 100.0).0, at(0, 100.0).1, after(secs));
        }
        assert!(run.derails(after(10)));
        assert!(!run.derails(after(11)));

        // Slowing down, each run counts for its own while and not only the fastest.
        let mut run = RailRun::default();
        let mut gone = 100.0;
        run.push(at(0, gone).0, at(0, gone).1, start);
        for (i, speed) in [70.0, 60.0, 55.0, 50.0, 30.0].into_iter().enumerate() {
            gone += speed * 3.0;
            // Frames too far apart for a bend would cut it: this stretch is straight.
            run.push(at(0, gone).0, at(0, gone).1, after(3 * (i as u64 + 1)));
        }
        assert!(run.derails(after(15)), "{}", run.speed(after(15)));
    }

    #[test]
    fn a_coast_runs_out_and_a_nudge_is_left() {
        let start = Instant::now();
        let mut coast = Coast::of(60.0, 0.0, start);
        let mut last = coast.speed();
        for secs in 1..=60 {
            coast.slow(&GAME, start + Duration::from_secs(secs));
            assert!(coast.speed() <= last);
            last = coast.speed();
        }
        assert_eq!(last, NUDGE_SPEED);
    }

    #[test]
    fn a_fall_is_worth_its_height_once() {
        let start = Instant::now();
        let mut coast = Coast::of(0.0, 50.0, start);
        // Climbing at the nudge and diving back gains nothing.
        for height in [80.0, 50.0, 110.0, 50.0] {
            coast.moved(height, &GAME);
            assert_eq!(coast.speed(), NUDGE_SPEED, "at {height}");
        }
        // From a cliff, sqrt(2 g h).
        coast.moved(-40.5, &GAME);
        assert!((coast.speed() - 60.0).abs() < 1.0, "{}", coast.speed());
        // Rocking in place adds up to nothing.
        let held = coast;
        for i in 0..100 {
            coast.moved(-40.5 + if i % 2 == 0 { 0.2 } else { 0.0 }, &GAME);
        }
        assert_eq!(coast, held);
    }

    #[test]
    fn a_push_lends_its_speed_and_forgives_no_climb() {
        let mut coast = Coast::of(0.0, 0.0, Instant::now());
        coast.pushed(50.0);
        assert_eq!(coast.speed(), 50.0);
        coast.pushed(20.0);
        assert_eq!(coast.speed(), 50.0);

        let mut coast = Coast::of(0.0, 0.0, Instant::now());
        coast.moved(100.0, &GAME);
        coast.pushed(6.0);
        coast.moved(0.0, &GAME);
        assert_eq!(coast.speed(), 6.0);
    }

    // The way the game's own trains went off their rails, measured in the game: seconds since the derail, horizontal
    // speed (m/s) and height (m).
    #[test]
    fn the_games_own_slides_stay_within_the_coast() {
        let off_a_hill: &[(f32, f32, f32)] = &[
            (0.0, 138.0, 67.7),
            (1.1, 74.0, 97.7),
            (1.8, 67.3, 127.8),
            (3.3, 58.4, 154.0),
            (4.7, 51.6, 137.5),
            (5.8, 34.0, 136.1),
            (8.5, 30.8, 116.6),
            (10.6, 26.5, 89.1),
            (11.3, 18.6, 77.6),
            (12.8, 0.8, 80.0),
            (18.0, 4.2, 78.2),
            (19.8, 0.1, 78.0),
        ];
        let on_level_ground: &[(f32, f32, f32)] = &[
            (0.0, 67.6, 14.9),
            (1.0, 59.7, 14.8),
            (2.0, 52.4, 14.8),
            (3.4, 43.8, 14.8),
            (5.1, 37.2, 11.0),
            (6.2, 34.1, 5.9),
            (7.6, 18.5, 2.3),
            (10.0, 12.0, -0.2),
            (13.2, 6.8, -1.5),
            (16.1, 0.6, -2.1),
        ];
        for slide in [off_a_hill, on_level_ground] {
            let start = Instant::now();
            let mut coast = Coast::of(slide[0].1, slide[0].2, start);
            for &(secs, speed, height) in slide {
                coast.slow(&GAME, start + Duration::from_secs_f32(secs));
                coast.moved(height, &GAME);
                assert!(speed <= coast.speed(), "{speed} past {} at {secs} s", coast.speed());
            }
        }
    }

    #[test]
    fn a_dive_under_the_map_gains_no_more_than_a_fall_to_its_ground() {
        let start = Instant::now();
        let fall = |height: f32| {
            let mut coast = Coast::of(0.0, 0.0, start);
            coast.moved(height, &GAME);
            coast.speed()
        };
        assert_eq!(fall(-200.0), fall(LOWEST_FALL));
        assert!(fall(LOWEST_FALL) < 50.0);
    }

    #[test]
    fn frames_held_back_show_no_more_than_a_train_goes() {
        let start = Instant::now();
        let mut run = RailRun::default();
        for (secs, distance) in [(0, 0.0), (3, 2000.0)] {
            let (place, pos) = at(0, distance);
            run.push(place, pos, start + Duration::from_secs(secs));
        }
        assert_eq!(
            run.speed(start + Duration::from_secs(3)),
            TRAIN_MAX_SPEED * STEPS_PER_SECOND
        );
    }
}
