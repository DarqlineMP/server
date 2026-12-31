use super::*;
use crate::protocol::{ACTOR_DEAD, ACTOR_FIRING, ACTOR_VULNERABLE, DAMAGE_ATTACKER_ACTOR};
use crate::sdk::{ActorAimTarget, ActorId, ActorParams};

// The combat pair's attacker stands at [1, 2, 3] and `shot` ends at [10, 2, 3]: an actor there is on the ray.
const ON_RAY: [f32; 3] = [10.0, 2.0, 3.0];
// A pro deagle's bullet on a player-ped: 140 x 0.33.
const DEAGLE_LOSS: f32 = 46.2;

fn actor_at(s: &mut Session, pos: [f32; 3]) -> ActorId {
    let params = ActorParams {
        model: 28,
        variant: 1,
        pos,
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    };
    s.api().add_actor(params).expect("valid").0
}

fn vulnerable_actor_at(s: &mut Session, pos: [f32; 3]) -> ActorId {
    let id = actor_at(s, pos);
    s.api().set_actor_vulnerable(id, true).expect("known");
    id
}

fn hit(actor: ActorId, shot_order: u32, weapon: u8, amount: f32) -> Inbound {
    Inbound::ActorDamage {
        actor_id: actor.0,
        shot_order,
        weapon,
        body_part: 3,
        amount,
    }
}

fn health(s: &mut Session, actor: ActorId) -> f32 {
    s.api().actor_vitals(actor).expect("known").health
}

// The combat bits of the last ActorState `to` got in `sends`.
fn combat_to(sends: &[Send], to: SocketAddr) -> Option<u8> {
    sends.iter().rev().find_map(|send| match send.packet {
        Outbound::ActorState {
            combat, active: true, ..
        } if send.to.contains(&to) => Some(combat),
        _ => None,
    })
}

// Fires deagle shot `order` from the attacker after the weapon's gap, advancing the clock.
fn fire(s: &mut Session, order: u32) {
    s.advance(shot_gap());
    s.handle(shot(order, 24), addr(1));
}

#[test]
fn a_shot_takes_its_bullet_off_a_vulnerable_actor_and_the_third_kills_it() {
    let mut s = session();
    combat_pair(&mut s);
    s.api().set_weapon_skill(PlayerId(0), 2, 1000).expect("known");
    let id = vulnerable_actor_at(&mut s, ON_RAY);
    fire(&mut s, 1);
    // A claim above the bullet is cut to it.
    s.handle(hit(id, 1, 24, 500.0), addr(1));
    let h = health(&mut s, id);
    assert!((h - (100.0 - DEAGLE_LOSS)).abs() < 0.05, "health {h}");
    let damage = drain!(s, ActorDamage);
    assert_eq!(damage.len(), 1);
    assert_eq!(
        (damage[0].actor, damage[0].attacker, damage[0].weapon),
        (id, PlayerId(0), 24)
    );
    assert!((damage[0].amount - DEAGLE_LOSS).abs() < 0.05);
    fire(&mut s, 2);
    s.handle(hit(id, 2, 24, 30.0), addr(1));
    assert!((health(&mut s, id) - (100.0 - DEAGLE_LOSS - 30.0)).abs() < 0.05);
    fire(&mut s, 3);
    let sends = s.handle(hit(id, 3, 24, DEAGLE_LOSS), addr(1));
    let vitals = s.api().actor_vitals(id).expect("known");
    assert!(vitals.dead && vitals.health == 0.0);
    assert_eq!(combat_to(&sends, addr(1)), Some(ACTOR_VULNERABLE | ACTOR_DEAD));
    let death = drain!(s, ActorDeath);
    assert_eq!(death.len(), 1);
    assert_eq!((death[0].killer, death[0].weapon), (Some(PlayerId(0)), 24));
    // A body takes no more.
    fire(&mut s, 4);
    s.handle(hit(id, 4, 24, 10.0), addr(1));
    assert_eq!(drain!(s, ActorDamage).len(), 2, "the first was taken above");
    assert!(drain!(s, ActorDeath).is_empty());
}

#[test]
fn an_actor_takes_no_damage_while_invulnerable_unshown_or_off_the_ray() {
    let mut s = session();
    combat_pair(&mut s);
    let invulnerable = actor_at(&mut s, ON_RAY);
    fire(&mut s, 1);
    s.handle(hit(invulnerable, 1, 24, 20.0), addr(1));
    assert_eq!(health(&mut s, invulnerable), 100.0);
    // Within its stream distance but 40 m off the ray.
    let aside = vulnerable_actor_at(&mut s, [10.0, 42.0, 3.0]);
    fire(&mut s, 2);
    s.handle(hit(aside, 2, 24, 20.0), addr(1));
    assert_eq!(health(&mut s, aside), 100.0);
    // Far beyond the attacker's view: never shown to it.
    let far = vulnerable_actor_at(&mut s, [900.0, 2.0, 3.0]);
    fire(&mut s, 3);
    s.handle(hit(far, 3, 24, 20.0), addr(1));
    assert_eq!(health(&mut s, far), 100.0);
    // In another world.
    let elsewhere = vulnerable_actor_at(&mut s, ON_RAY);
    s.api().set_virtual_world(PlayerId(0), 3).expect("known");
    fire(&mut s, 4);
    s.handle(hit(elsewhere, 4, 24, 20.0), addr(1));
    assert_eq!(health(&mut s, elsewhere), 100.0);
    assert!(drain!(s, ActorDamage).is_empty());
}

#[test]
fn a_shot_hits_an_actor_once_with_its_own_weapon_and_order() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, ON_RAY);
    fire(&mut s, 1);
    s.handle(hit(id, 1, 24, 10.0), addr(1));
    s.handle(hit(id, 1, 24, 10.0), addr(1));
    s.handle(hit(id, 2, 24, 10.0), addr(1));
    s.handle(hit(id, 1, 31, 10.0), addr(1));
    assert_eq!(health(&mut s, id), 90.0);
    // The victim of a shot no longer recent.
    s.advance(Duration::from_secs(1));
    fire(&mut s, 3);
    s.advance(Duration::from_millis(600));
    s.handle(hit(id, 3, 24, 10.0), addr(1));
    assert_eq!(health(&mut s, id), 90.0);
}

#[test]
fn a_shotgun_shot_hits_with_each_of_its_pellets() {
    let mut s = session();
    combat_pair(&mut s);
    s.api().give_weapon(PlayerId(0), 25, 10, true).expect("arm");
    let id = vulnerable_actor_at(&mut s, ON_RAY);
    s.advance(Duration::from_secs(2));
    s.handle(shot(1, 25), addr(1));
    for _ in 0..20 {
        s.handle(hit(id, 1, 25, 1.0), addr(1));
    }
    assert_eq!(health(&mut s, id), 85.0);
}

#[test]
fn a_blow_hurts_an_actor_within_reach_only() {
    let mut s = session();
    combat_pair(&mut s);
    let near = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    let far = vulnerable_actor_at(&mut s, [20.0, 2.0, 3.0]);
    s.handle(hit(near, 0, 0, 500.0), addr(1));
    // The standard style's strongest move, 25, at the strongest strength, kept at the player share.
    assert!((health(&mut s, near) - (100.0 - 16.5)).abs() < 0.05);
    s.handle(hit(far, 0, 0, 5.0), addr(1));
    assert_eq!(health(&mut s, far), 100.0);
    // A blow naming a shot is not a blow.
    let other = vulnerable_actor_at(&mut s, [2.0, 2.0, 3.0]);
    s.advance(Duration::from_millis(100));
    s.handle(hit(other, 7, 0, 5.0), addr(1));
    assert_eq!(health(&mut s, other), 100.0);
}

#[test]
fn armor_takes_a_hit_first() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    s.api().set_actor_armor(id, 10.0).expect("alive");
    s.handle(hit(id, 0, 0, 15.0), addr(1));
    let vitals = s.api().actor_vitals(id).expect("known");
    assert_eq!((vitals.armor, vitals.health), (0.0, 95.0));
}

#[test]
fn blows_count_once_per_swing_and_by_the_attackers_fighting_style() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    s.handle(hit(id, 0, 0, 10.0), addr(1));
    // Replayed at once and again after 100 ms: the same swing.
    s.handle(hit(id, 0, 0, 10.0), addr(1));
    s.advance(Duration::from_millis(100));
    s.handle(hit(id, 0, 0, 10.0), addr(1));
    assert_eq!(health(&mut s, id), 90.0);
    s.advance(Duration::from_millis(150));
    s.handle(hit(id, 0, 0, 10.0), addr(1));
    assert_eq!(health(&mut s, id), 80.0);
    // A style with a stronger move strikes harder: style 7 has a move of 200.
    s.api().set_fighting_style(PlayerId(0), 7).expect("known");
    s.api().set_actor_health(id, 200.0).expect("alive");
    s.advance(Duration::from_millis(250));
    s.handle(hit(id, 0, 0, 500.0), addr(1));
    assert!((health(&mut s, id) - (200.0 - 132.0)).abs() < 0.05);
}

#[test]
fn a_chainsaw_reports_in_real_time_at_any_game_speed() {
    // Its client sums the damage for 250 ms of real time.
    for speed in [0.1, 0.5, 1.0, 3.0] {
        let mut s = session();
        combat_pair(&mut s);
        set_speed(&mut s, speed);
        s.api().give_weapon(PlayerId(0), 9, 1, true).expect("a chainsaw");
        let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
        for _ in 0..4 {
            s.advance(Duration::from_millis(250));
            s.handle(hit(id, 0, 9, 5.0), addr(1));
        }
        assert_eq!(health(&mut s, id), 80.0, "at {speed}");
        s.advance(Duration::from_millis(100));
        s.handle(hit(id, 0, 9, 5.0), addr(1));
        assert_eq!(health(&mut s, id), 80.0, "too soon at {speed}");
    }
}

#[test]
fn a_change_of_the_game_speed_brings_a_chainsaws_reports_no_closer() {
    let mut s = session();
    combat_pair(&mut s);
    s.api().give_weapon(PlayerId(0), 9, 1, true).expect("a chainsaw");
    let first = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    let second = vulnerable_actor_at(&mut s, [2.0, 2.0, 3.0]);
    set_speed(&mut s, 0.1);
    let params = crate::sdk::WorldGameSpeedParams {
        speed: 3.0,
        scope: WorldScope::default(),
    };
    s.api().set_world_game_speed(params).expect("room");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    // Its client may run at either speed now.
    s.handle(hit(first, 0, 9, 5.0), addr(1));
    s.advance(Duration::from_millis(20));
    s.handle(hit(second, 0, 9, 5.0), addr(1));
    assert_eq!((health(&mut s, first), health(&mut s, second)), (95.0, 100.0));
    s.advance(Duration::from_millis(20));
    s.handle(hit(second, 0, 9, 5.0), addr(1));
    assert_eq!(health(&mut s, second), 95.0);
}

#[test]
fn one_shot_hits_actors_only_as_many_times_as_it_has_pellets() {
    let mut s = session();
    combat_pair(&mut s);
    let first = vulnerable_actor_at(&mut s, ON_RAY);
    let second = vulnerable_actor_at(&mut s, [8.0, 2.0, 3.0]);
    fire(&mut s, 1);
    s.handle(hit(first, 1, 24, 10.0), addr(1));
    s.handle(hit(second, 1, 24, 10.0), addr(1));
    assert_eq!((health(&mut s, first), health(&mut s, second)), (90.0, 100.0));
}

#[test]
fn a_dead_or_unhurt_actor_and_a_corpse_attacker_change_nothing() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    s.handle(hit(id, 0, 0, 0.0), addr(1));
    s.handle(hit(id, 0, 0, -5.0), addr(1));
    assert_eq!(health(&mut s, id), 100.0);
    kill(&mut s, addr(1));
    s.handle(hit(id, 0, 0, 5.0), addr(1));
    assert_eq!(health(&mut s, id), 100.0);
}

#[test]
fn health_zero_kills_with_the_last_damage_and_respawn_stands_the_actor_up() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    s.handle(hit(id, 0, 0, 5.0), addr(1));
    let sends = s.api().set_actor_health(id, 0.0).expect("alive");
    assert_eq!(combat_to(&sends, addr(1)), Some(ACTOR_VULNERABLE | ACTOR_DEAD));
    let death = drain!(s, ActorDeath);
    assert_eq!((death[0].killer, death[0].weapon), (Some(PlayerId(0)), 0));
    assert_eq!(s.api().set_actor_health(id, 50.0), Err(ApiError::ActorDead(id)));
    assert_eq!(s.api().set_actor_armor(id, 50.0), Err(ApiError::ActorDead(id)));
    assert_eq!(s.api().set_actor_health(id, 201.0), Err(ApiError::InvalidVital(201.0)));
    let sends = s.api().respawn_actor(id).expect("known");
    assert_eq!(combat_to(&sends, addr(1)), Some(ACTOR_VULNERABLE));
    let vitals = s.api().actor_vitals(id).expect("known");
    assert_eq!((vitals.health, vitals.armor, vitals.dead), (100.0, 0.0, false));
    // A death by command with no damage in the life names nobody.
    s.api().set_actor_health(id, 0.0).expect("alive");
    let death = drain!(s, ActorDeath);
    assert_eq!(death[0].killer, None);
}

#[test]
fn the_firing_and_vulnerable_flags_reach_the_viewer_only_when_they_change() {
    let mut s = session();
    combat_pair(&mut s);
    let id = actor_at(&mut s, [3.0, 2.0, 3.0]);
    assert!(s.api().set_actor_vulnerable(id, false).expect("known").is_empty());
    let sends = s.api().set_actor_firing(id, true).expect("known");
    assert_eq!(combat_to(&sends, addr(1)), Some(ACTOR_FIRING));
    assert_eq!(s.api().actor_combat(id), Some((false, true)));
}

// An actor at [1, 12, 3] firing a deagle at player 1 (the victim, at [1, 2, 3]).
fn firing_actor(s: &mut Session) -> ActorId {
    let id = vulnerable_actor_at(s, [1.0, 12.0, 3.0]);
    s.api().set_actor_weapon(id, 24).expect("known");
    s.api()
        .set_actor_aim(id, Some(ActorAimTarget::Player(PlayerId(1))))
        .expect("there");
    s.api().set_actor_firing(id, true).expect("known");
    id
}

fn actor_report(seq: u32, actor: ActorId, weapon: u32, hp_after: f32) -> Inbound {
    let body = DamageReportBody {
        damage_seq: seq,
        attacker_id: actor.0,
        attacker_token: 0,
        shot_order: 0,
        weapon,
        body_part: 3,
        requested_damage: 25.0,
        applied_hp_delta: hp_after - 75.0,
        applied_armor_delta: 0.0,
        hp_after,
        armor_after: 50.0,
        vital_rev: 0,
        attacker_kind: DAMAGE_ATTACKER_ACTOR,
    };
    if hp_after <= 0.0 {
        Inbound::LethalDamageReport {
            event_id: seq,
            report: body,
        }
    } else {
        Inbound::DamageReport(body)
    }
}

#[test]
fn a_firing_actors_shot_at_a_player_names_the_actor() {
    let mut s = session();
    combat_pair(&mut s);
    let id = firing_actor(&mut s);
    s.handle(actor_report(1, id, 24, 60.0), addr(2));
    let damage = drain!(s, Damage);
    assert_eq!(damage.len(), 1);
    assert_eq!(
        (damage[0].attacker, damage[0].actor, damage[0].weapon),
        (None, Some(id), 24)
    );
    // A second report in the same shot window is the same bullet.
    s.handle(actor_report(2, id, 24, 50.0), addr(2));
    assert!(drain!(s, Damage).is_empty());
    s.advance(Duration::from_millis(400));
    s.handle(actor_report(3, id, 24, 45.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn an_actor_names_no_hit_unless_it_fires_that_weapon_at_the_victim() {
    let mut s = session();
    combat_pair(&mut s);
    let id = firing_actor(&mut s);
    // Another weapon.
    s.handle(actor_report(1, id, 31, 60.0), addr(2));
    // Not firing.
    s.api().set_actor_firing(id, false).expect("known");
    s.handle(actor_report(2, id, 24, 60.0), addr(2));
    // Firing, but at a point away from the victim.
    s.api().set_actor_firing(id, true).expect("known");
    s.api()
        .set_actor_aim(id, Some(ActorAimTarget::Point([80.0, 12.0, 3.0])))
        .expect("in the world");
    s.handle(actor_report(3, id, 24, 60.0), addr(2));
    // Dead.
    s.api()
        .set_actor_aim(id, Some(ActorAimTarget::Player(PlayerId(1))))
        .expect("there");
    s.api().set_actor_health(id, 0.0).expect("alive");
    s.handle(actor_report(4, id, 24, 60.0), addr(2));
    // No such actor.
    s.handle(actor_report(5, ActorId(999), 24, 60.0), addr(2));
    assert!(drain!(s, Damage).is_empty());
}

#[test]
fn a_player_an_actor_shot_dead_dies_by_that_actor() {
    let mut s = session();
    combat_pair(&mut s);
    let id = firing_actor(&mut s);
    s.handle(actor_report(1, id, 24, 0.0), addr(2));
    kill_as_event(&mut s, addr(2), 2);
    let death = drain!(s, Death);
    assert_eq!(death.len(), 1);
    assert_eq!((death[0].killer, death[0].actor, death[0].weapon), (None, Some(id), 24));
}

#[test]
fn a_shot_fired_right_after_a_skill_drop_is_capped_at_the_old_tier() {
    let mut s = session();
    combat_pair(&mut s);
    s.api().set_weapon_skill(PlayerId(0), 2, 1000).expect("known");
    s.advance(crate::roster::SKILL_CHANGE_GRACE);
    s.api().set_weapon_skill(PlayerId(0), 2, 0).expect("known");
    let id = vulnerable_actor_at(&mut s, ON_RAY);
    fire(&mut s, 1);
    s.handle(hit(id, 1, 24, 500.0), addr(1));
    let h = health(&mut s, id);
    assert!((h - (100.0 - DEAGLE_LOSS)).abs() < 0.05, "health {h}");
}

#[test]
fn a_shot_that_hit_an_actor_does_not_hit_it_again_after_a_respawn() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, ON_RAY);
    fire(&mut s, 1);
    s.handle(hit(id, 1, 24, 10.0), addr(1));
    s.api().set_actor_health(id, 0.0).expect("alive");
    s.api().respawn_actor(id).expect("known");
    s.handle(hit(id, 1, 24, 10.0), addr(1));
    assert_eq!(health(&mut s, id), 100.0);
}

#[test]
fn a_respawn_starts_the_animation_of_a_dead_actor_again() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", looped_anim())
        .expect("valid");
    s.advance(Duration::from_millis(1500));
    s.api().set_actor_health(id, 0.0).expect("alive");
    let sends = s.api().respawn_actor(id).expect("known");
    let elapsed = sends.iter().find_map(|send| match send.packet {
        Outbound::ActorState {
            active: true,
            elapsed_ms,
            ..
        } if send.to.contains(&addr(1)) => Some(elapsed_ms),
        _ => None,
    });
    assert_eq!(elapsed, Some(0));
}

#[test]
fn a_death_and_a_stop_of_fire_reach_the_viewer_over_a_crowded_queue() {
    let mut s = session();
    combat_pair(&mut s);
    let id = firing_actor(&mut s);
    // Room for a few packets only: an ordinary actor resend waits for more.
    s.fill_reliable_tx(0, 4);
    let sends = s.api().set_actor_firing(id, false).expect("known");
    assert_eq!(combat_to(&sends, addr(1)), Some(ACTOR_VULNERABLE));
    let sends = s.api().set_actor_health(id, 0.0).expect("alive");
    assert_eq!(combat_to(&sends, addr(1)), Some(ACTOR_VULNERABLE | ACTOR_DEAD));
    // Other changes still wait for room.
    assert_eq!(
        combat_to(&s.api().set_actor_vulnerable(id, false).expect("known"), addr(1)),
        None
    );
}

#[test]
fn a_stale_report_of_an_actors_shot_leaves_the_window_to_the_next_real_one() {
    let mut s = session();
    combat_pair(&mut s);
    let id = firing_actor(&mut s);
    s.handle(actor_report(5, id, 24, 60.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
    s.advance(Duration::from_millis(400));
    s.handle(actor_report(4, id, 24, 55.0), addr(2));
    s.handle(actor_report(6, id, 24, 50.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn a_shot_hits_an_actor_once_even_at_the_end_of_its_window() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, ON_RAY);
    fire(&mut s, 1);
    s.handle(hit(id, 1, 24, 10.0), addr(1));
    // The shot still matches at exactly its window's end, and so does its credit.
    s.advance(Duration::from_millis(500));
    s.handle(hit(id, 1, 24, 10.0), addr(1));
    assert_eq!(health(&mut s, id), 90.0);
}

#[test]
fn hits_on_actors_past_the_connections_rate_are_dropped_unread() {
    let mut s = session();
    combat_pair(&mut s);
    let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
    let other = vulnerable_actor_at(&mut s, [4.0, 2.0, 3.0]);
    for _ in 0..64 {
        s.handle(hit(other, 0, 31, -1.0), addr(1));
    }
    s.handle(hit(id, 0, 0, 5.0), addr(1));
    assert_eq!(health(&mut s, id), 100.0);
    s.advance(Duration::from_millis(100));
    s.handle(hit(id, 0, 0, 5.0), addr(1));
    assert_eq!(health(&mut s, id), 95.0);
}

#[test]
fn an_actors_shot_keeps_the_vehicle_killer_of_an_occupant() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    let id = vulnerable_actor_at(&mut s, [KILL_CAR_POS[0], KILL_CAR_POS[1] + 10.0, KILL_CAR_POS[2]]);
    s.api().set_actor_weapon(id, 24).expect("known");
    s.api()
        .set_actor_aim(id, Some(ActorAimTarget::Player(PlayerId(1))))
        .expect("there");
    s.api().set_actor_firing(id, true).expect("known");
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    s.handle(actor_report(5, id, 24, 60.0), addr(2));
    assert_eq!(drain!(s, Damage).last().map(|d| d.actor), Some(Some(id)));
    assert_eq!(driver_dies(&mut s).killer, Some(PlayerId(0)));
}

#[test]
fn a_blow_after_a_slow_world_sped_up_counts_and_a_swing_still_takes_its_time() {
    let blow = |s: &mut Session, id: ActorId| {
        s.handle(hit(id, 0, 0, 10.0), addr(1));
        health(s, id)
    };
    let slow = || {
        let mut s = session();
        combat_pair(&mut s);
        let id = vulnerable_actor_at(&mut s, [3.0, 2.0, 3.0]);
        set_speed(&mut s, 0.1);
        assert_eq!(blow(&mut s, id), 90.0);
        (s, id)
    };
    // 150 ms of game time.
    let (mut s, id) = slow();
    s.advance(Duration::from_millis(1500));
    assert_eq!(blow(&mut s, id), 90.0, "the same swing");

    // The rest of the swing goes by at the new speed, long before it would have at the old one.
    let (mut s, id) = slow();
    let start = s.now();
    set_speed(&mut s, 3.0);
    s.advance(Duration::from_millis(100));
    assert!(s.now().duration_since(start) < Duration::from_secs(2));
    assert_eq!(blow(&mut s, id), 80.0, "the next one");
}
