use super::*;
use crate::protocol::{DAMAGE_ATTACKER_WORLD_WEAPON, WorldWeaponAim};
use crate::sdk::{WorldWeaponAimTarget, WorldWeaponId, WorldWeaponParams, default_world_weapon_interval};

// The combat pair stands at [1, 2, 3]; a world weapon at [1, 12, 3] stands 10 m north of it.
const NORTH: [f32; 3] = [1.0, 12.0, 3.0];

fn weapon_at(s: &mut Session, pos: [f32; 3], weapon: u32, rot: [f32; 3]) -> WorldWeaponId {
    let params = WorldWeaponParams {
        weapon,
        pos,
        rot,
        scope: WorldScope::default(),
    };
    s.api().add_world_weapon(params).expect("valid").0
}

// An M4 10 m north of the victim (id 1), firing at it.
fn turret(s: &mut Session) -> WorldWeaponId {
    let id = weapon_at(s, NORTH, 31, [0.0; 3]);
    s.api()
        .set_world_weapon_aim(id, Some(WorldWeaponAimTarget::Player(PlayerId(1))))
        .expect("there");
    s.api().set_world_weapon_firing(id, true).expect("known");
    id
}

fn weapon_report(seq: u32, id: WorldWeaponId, weapon: u32, hp_after: f32) -> Inbound {
    let body = DamageReportBody {
        damage_seq: seq,
        attacker_id: id.0,
        attacker_token: 0,
        shot_order: 0,
        weapon,
        body_part: 3,
        requested_damage: 10.0,
        applied_hp_delta: hp_after - 75.0,
        applied_armor_delta: 0.0,
        hp_after,
        armor_after: 50.0,
        vital_rev: 0,
        attacker_kind: DAMAGE_ATTACKER_WORLD_WEAPON,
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

// The last WorldWeaponState `to` got in `sends`: whether it shows the weapon, whether it fires, its aim and shots.
fn state_to(sends: &[Send], to: SocketAddr) -> Option<(bool, bool, WorldWeaponAim, u32)> {
    sends.iter().rev().find_map(|send| match send.packet {
        Outbound::WorldWeaponState {
            active,
            firing,
            aim,
            shots,
            ..
        } if send.to.contains(&to) => Some((active, firing, aim, shots)),
        _ => None,
    })
}

#[test]
fn a_world_weapon_is_shown_to_the_players_of_its_world_within_its_range() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, at the spawn
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move id 1 away");
    let spawn = s.api().player(PlayerId(0)).expect("joined").pos;
    let params = WorldWeaponParams {
        weapon: 38,
        pos: spawn,
        rot: [0.0, 0.0, 90.0],
        scope: WorldScope::default(),
    };
    let (id, sends) = s.api().add_world_weapon(params).expect("valid");
    let shown: Vec<_> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::WorldWeaponState {
                weapon_id,
                active: true,
                weapon,
                firing,
                interval_ms,
                ..
            } => Some((send.to[0], weapon_id, weapon, firing, interval_ms)),
            _ => None,
        })
        .collect();
    let interval = default_world_weapon_interval(38) as u16;
    assert_eq!(
        shown,
        vec![(addr(1), id.0, 38, false, interval)],
        "its world only, not firing"
    );
    let far = [spawn[0] + 1000.0, spawn[1], spawn[2]];
    let (_, sends) = s
        .api()
        .add_world_weapon(WorldWeaponParams { pos: far, ..params })
        .expect("valid");
    assert_eq!(state_to(&sends, addr(1)), None, "past its range");
    let sends = s.api().remove_world_weapon(id).expect("known");
    assert!(matches!(state_to(&sends, addr(1)), Some((false, ..))));
}

#[test]
fn a_world_weapons_shot_at_a_player_names_the_weapon() {
    let mut s = session();
    combat_pair(&mut s);
    let id = turret(&mut s);
    s.handle(weapon_report(1, id, 31, 60.0), addr(2));
    let damage = drain!(s, Damage);
    assert_eq!(damage.len(), 1);
    assert_eq!(
        (
            damage[0].attacker,
            damage[0].actor,
            damage[0].world_weapon,
            damage[0].weapon
        ),
        (None, None, Some(id), 31)
    );
    // A second report within half its interval is the same bullet.
    s.handle(weapon_report(2, id, 31, 50.0), addr(2));
    assert!(drain!(s, Damage).is_empty());
    s.advance(Duration::from_millis(u64::from(default_world_weapon_interval(31))));
    s.handle(weapon_report(3, id, 31, 45.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn a_world_weapon_names_no_hit_unless_it_fires_that_weapon_at_the_victim() {
    let mut s = session();
    combat_pair(&mut s);
    let id = turret(&mut s);
    // Another weapon.
    s.handle(weapon_report(1, id, 24, 60.0), addr(2));
    // Firing, but at a point away from the victim, since longer than a copy keeps the old line.
    s.api()
        .set_world_weapon_aim(id, Some(WorldWeaponAimTarget::Point([80.0, 12.0, 3.0])))
        .expect("in the world");
    s.advance(Duration::from_secs(3));
    s.handle(weapon_report(2, id, 31, 60.0), addr(2));
    // Stopped a while ago.
    s.api()
        .set_world_weapon_aim(id, Some(WorldWeaponAimTarget::Player(PlayerId(1))))
        .expect("there");
    s.api().set_world_weapon_firing(id, false).expect("known");
    s.advance(Duration::from_secs(3));
    s.handle(weapon_report(3, id, 31, 60.0), addr(2));
    // No such weapon.
    s.handle(weapon_report(4, WorldWeaponId(999), 31, 60.0), addr(2));
    // Not shown to the victim: in another world.
    let other = weapon_at(&mut s, NORTH, 31, [0.0; 3]);
    s.api().set_world_weapon_firing(other, true).expect("known");
    s.api().set_virtual_world(PlayerId(1), 1).expect("move the victim away");
    s.handle(weapon_report(5, other, 31, 60.0), addr(2));
    assert!(drain!(s, Damage).is_empty());
}

#[test]
fn a_world_weapon_hits_for_a_moment_after_it_stops_or_fires_once() {
    let mut s = session();
    combat_pair(&mut s);
    let id = turret(&mut s);
    let interval = Duration::from_millis(u64::from(default_world_weapon_interval(31)));
    // A copy still fires until the stop reaches it: its last shot, once.
    s.api().set_world_weapon_firing(id, false).expect("known");
    s.advance(Duration::from_millis(500));
    s.handle(weapon_report(1, id, 31, 60.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
    s.advance(interval);
    s.handle(weapon_report(2, id, 31, 58.0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "the stop is one shot");
    s.advance(Duration::from_secs(3));
    s.handle(weapon_report(3, id, 31, 55.0), addr(2));
    assert!(drain!(s, Damage).is_empty());
    // One shot of `fire` counts as long, once however long its reports take.
    let sends = s.api().fire_world_weapon(id).expect("known");
    assert!(matches!(state_to(&sends, addr(2)), Some((true, false, _, 1))));
    s.advance(Duration::from_millis(500));
    s.handle(weapon_report(4, id, 31, 50.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
    s.advance(interval);
    s.handle(weapon_report(5, id, 31, 48.0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "the same shot");
    // Two more shots, two more hits.
    s.api().fire_world_weapon(id).expect("known");
    s.api().fire_world_weapon(id).expect("known");
    for seq in 6..=8 {
        s.advance(interval);
        s.handle(weapon_report(seq, id, 31, 50.0 - seq as f32), addr(2));
    }
    assert_eq!(drain!(s, Damage).len(), 2);
}

#[test]
fn a_world_weapon_hits_along_a_line_it_fired_along_for_a_moment_after_it_turns_away() {
    let mut s = session();
    combat_pair(&mut s);
    let victim = Some(WorldWeaponAimTarget::Player(PlayerId(1)));
    let away = Some(WorldWeaponAimTarget::Point([80.0, 12.0, 3.0]));
    // One shot at the victim, then turned away before the victim's report arrives.
    let id = weapon_at(&mut s, NORTH, 31, [0.0; 3]);
    s.api().set_world_weapon_aim(id, victim).expect("there");
    s.api().fire_world_weapon(id).expect("known");
    s.api().set_world_weapon_aim(id, away).expect("in the world");
    s.advance(Duration::from_millis(500));
    s.handle(weapon_report(1, id, 31, 60.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "the line of its shot");
    // The same while it fires, for as long as a copy keeps the old line.
    s.api().set_world_weapon_aim(id, victim).expect("there");
    s.api().set_world_weapon_firing(id, true).expect("known");
    s.api().set_world_weapon_aim(id, away).expect("in the world");
    s.advance(Duration::from_millis(500));
    s.handle(weapon_report(2, id, 31, 55.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "the line it fired along");
    s.advance(Duration::from_secs(2));
    s.handle(weapon_report(3, id, 31, 50.0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "the old line is gone");
    // A line it only held, firing nothing along it, explains no hit.
    let idle = weapon_at(&mut s, NORTH, 31, [0.0; 3]);
    s.api().set_world_weapon_aim(idle, victim).expect("there");
    s.api().set_world_weapon_aim(idle, away).expect("in the world");
    s.api().fire_world_weapon(idle).expect("known");
    s.handle(weapon_report(4, idle, 31, 50.0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "a line it never fired along");
    // A line it fired along long before it turned away explains no hit of a later shot.
    let stale = weapon_at(&mut s, NORTH, 31, [0.0; 3]);
    s.api().set_world_weapon_aim(stale, victim).expect("there");
    s.api().fire_world_weapon(stale).expect("known");
    s.advance(Duration::from_secs(3));
    s.api().set_world_weapon_aim(stale, away).expect("in the world");
    s.api().fire_world_weapon(stale).expect("known");
    s.handle(weapon_report(5, stale, 31, 50.0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "the old shot's line is gone");
}

#[test]
fn a_world_weapon_with_no_aim_hits_along_its_rotation() {
    let mut s = session();
    combat_pair(&mut s);
    // Facing north, away from the victim south of it.
    let away = weapon_at(&mut s, NORTH, 31, [0.0; 3]);
    s.api().set_world_weapon_firing(away, true).expect("known");
    s.handle(weapon_report(1, away, 31, 60.0), addr(2));
    assert!(drain!(s, Damage).is_empty());
    // Turned south, toward it.
    let toward = weapon_at(&mut s, NORTH, 31, [0.0, 0.0, 180.0]);
    s.api().set_world_weapon_firing(toward, true).expect("known");
    s.handle(weapon_report(2, toward, 31, 60.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn a_world_weapon_aimed_at_someone_the_victim_is_not_shown_hits_along_its_rotation() {
    let mut s = session();
    combat_pair(&mut s);
    join(&mut s, addr(3)); // id 2
    s.place_for_test(&addr(3), [1.0, 1000.0, 3.0]);
    s.tick();
    // Turned south toward the victim, aimed at id 2 far north, whom the victim's copy does not know.
    let id = weapon_at(&mut s, NORTH, 31, [0.0, 0.0, 180.0]);
    s.api()
        .set_world_weapon_aim(id, Some(WorldWeaponAimTarget::Player(PlayerId(2))))
        .expect("there");
    s.api().set_world_weapon_firing(id, true).expect("known");
    s.handle(weapon_report(1, id, 31, 60.0), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "along its rotation");
    // Shown to the victim east of the weapon, id 2 draws the fire away from it.
    s.place_for_test(&addr(3), [60.0, 12.0, 3.0]);
    s.tick();
    s.advance(Duration::from_secs(1));
    s.handle(weapon_report(2, id, 31, 55.0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "toward id 2");
}

#[test]
fn a_player_a_world_weapon_shot_dead_dies_by_that_weapon() {
    let mut s = session();
    combat_pair(&mut s);
    let id = turret(&mut s);
    s.handle(weapon_report(1, id, 31, 0.0), addr(2));
    kill_as_event(&mut s, addr(2), 2);
    let death = drain!(s, Death);
    assert_eq!(death.len(), 1);
    assert_eq!(
        (death[0].killer, death[0].actor, death[0].world_weapon, death[0].weapon),
        (None, None, Some(id), 31)
    );
}

#[test]
fn a_stop_of_fire_reaches_the_viewer_over_a_crowded_queue() {
    let mut s = session();
    combat_pair(&mut s);
    let id = turret(&mut s);
    s.fill_reliable_tx(0, 4);
    let sends = s.api().set_world_weapon_firing(id, false).expect("known");
    assert!(matches!(state_to(&sends, addr(1)), Some((true, false, ..))));
    // Other changes wait for room.
    let sends = s.api().set_world_weapon_rotation(id, [0.0, 0.0, 45.0]).expect("known");
    assert_eq!(state_to(&sends, addr(1)), None);
}

#[test]
fn the_aim_at_a_player_ends_when_they_leave_and_at_a_vehicle_when_it_goes() {
    let mut s = session();
    combat_pair(&mut s);
    let id = turret(&mut s);
    s.api().kick(PlayerId(1), "bye").expect("there");
    assert_eq!(s.api().world_weapon(id).expect("known").aim, None);
    let car = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: NORTH,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid")
        .0;
    s.api()
        .set_world_weapon_aim(id, Some(WorldWeaponAimTarget::Vehicle(car)))
        .expect("there");
    assert_eq!(
        s.api().world_weapon(id).expect("known").aim,
        Some(WorldWeaponAimTarget::Vehicle(car))
    );
    s.api().remove_vehicle(car).expect("known");
    assert_eq!(s.api().world_weapon(id).expect("known").aim, None);
}

#[test]
fn world_weapon_commands_are_checked() {
    let mut s = session();
    join(&mut s, addr(1));
    let mut api = s.api();
    let params = WorldWeaponParams {
        weapon: 31,
        pos: NORTH,
        rot: [0.0; 3],
        scope: WorldScope::default(),
    };
    assert_eq!(
        api.add_world_weapon(WorldWeaponParams { weapon: 35, ..params })
            .map(|r| r.0),
        Err(ApiError::InvalidWorldWeapon(35)),
        "a launcher fires no bullet"
    );
    assert_eq!(
        api.add_world_weapon(WorldWeaponParams {
            pos: [7000.0, 0.0, 0.0],
            ..params
        })
        .map(|r| r.0),
        Err(ApiError::InvalidWorldWeaponPosition)
    );
    assert_eq!(
        api.add_world_weapon(WorldWeaponParams {
            rot: [f32::NAN, 0.0, 0.0],
            ..params
        })
        .map(|r| r.0),
        Err(ApiError::InvalidWorldWeaponRotation)
    );
    let id = api.add_world_weapon(params).expect("valid").0;
    assert_eq!(
        api.world_weapon(id).expect("known").interval_ms,
        default_world_weapon_interval(31)
    );
    assert_eq!(
        api.set_world_weapon_interval(id, Some(14)),
        Err(ApiError::InvalidWorldWeaponInterval(14))
    );
    api.set_world_weapon_interval(id, Some(500)).expect("in range");
    assert_eq!(api.world_weapon(id).expect("known").interval_ms, 500);
    api.set_world_weapon_interval(id, None).expect("the game's");
    assert_eq!(
        api.world_weapon(id).expect("known").interval_ms,
        default_world_weapon_interval(31)
    );
    assert_eq!(
        api.set_world_weapon_aim(id, Some(WorldWeaponAimTarget::Player(PlayerId(9)))),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
    api.remove_world_weapon(id).expect("known");
    assert_eq!(api.fire_world_weapon(id), Err(ApiError::WorldWeaponNotFound(id)));
    assert_eq!(
        api.set_world_weapon_firing(id, true),
        Err(ApiError::WorldWeaponNotFound(id))
    );
}
