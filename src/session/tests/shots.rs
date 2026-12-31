use super::*;

// --- hit registration: WeaponShot validation (Phase A) + DamageReport (Phase B) ---------

// A deagle shot whose ray is `len` long, fired at weapon properties revision `props_rev`.
fn shot_of_length(order: u32, len: f32, props_rev: u16) -> Inbound {
    Inbound::WeaponShot {
        order,
        weapon: 24,
        start: [1.0, 2.0, 3.0],
        end: [1.0 + len, 2.0, 3.0],
        props_rev,
        hit: ShotHit::None,
    }
}

// `shot` fired at weapon properties revision `props_rev`.
fn shot_at(order: u32, weapon: u32, props_rev: u16) -> Inbound {
    let Inbound::WeaponShot { start, end, .. } = shot(order, weapon) else {
        unreachable!()
    };
    Inbound::WeaponShot {
        order,
        weapon,
        start,
        end,
        props_rev,
        hit: ShotHit::None,
    }
}

#[test]
fn a_shorter_weapon_range_bounds_the_ray_at_the_shooters_tier() {
    use crate::protocol::{WEAPON_PROPERTY_RANGE, WEAPON_SKILL_POOR, WEAPON_SKILL_PRO};
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let full = crate::weapons::hitscan_spec(24).unwrap().range;
    // A skill-0 shooter fires the deagle at the poor tier (game range 30); a third of it scales the bound alike.
    s.api()
        .set_weapon_property(24, WEAPON_SKILL_POOR, WEAPON_PROPERTY_RANGE, Some(10.0))
        .expect("valid range");
    let rev = s.api().weapon_properties_rev();
    assert!(
        s.handle(shot_of_length(1, full / 3.0 + 5.0, rev), addr(1)).is_empty(),
        "past the new range"
    );
    assert_eq!(
        s.handle(shot_of_length(2, full / 3.0 - 5.0, rev), addr(1)).len(),
        1,
        "within it"
    );
    // At the pro tier the poor tier's range does not apply.
    s.api().set_weapon_skill(PlayerId(0), 2, 1000).expect("pro deagle");
    s.advance(shot_gap());
    assert_eq!(s.handle(shot_of_length(3, full - 5.0, rev), addr(1)).len(), 1);
    s.api()
        .set_weapon_property(24, WEAPON_SKILL_PRO, WEAPON_PROPERTY_RANGE, Some(7.0))
        .expect("valid range");
    let rev = s.api().weapon_properties_rev();
    // Right after the skill change a shot may still come at the poor tier: the looser of the two ranges holds.
    s.advance(shot_gap());
    assert_eq!(s.handle(shot_of_length(4, full / 5.0 + 5.0, rev), addr(1)).len(), 1);
    s.advance(shot_gap());
    assert!(
        s.handle(shot_of_length(5, full / 3.0 + 5.0, rev), addr(1)).is_empty(),
        "past both"
    );
    // Past the grace only the pro tier's range.
    let later = s.now() + crate::roster::SKILL_CHANGE_GRACE;
    let (range, _) = s.shot_scales(addr(1), 24, rev, later).expect("current revision");
    assert!((range - 7.0 / 35.0).abs() < 1e-6, "{range}");
}

#[test]
fn a_near_zero_fire_loop_keeps_the_global_cadence_floor() {
    use crate::protocol::WEAPON_SKILL_POOR;
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    // Poor deagle loops of 0.0067 and 0.01 s: scaled, its 100 ms floor would be about a millisecond.
    let api = &mut s.api();
    api.set_weapon_property(24, WEAPON_SKILL_POOR, 5, Some(0.24))
        .expect("loop end");
    api.set_weapon_property(24, WEAPON_SKILL_POOR, 8, Some(0.21))
        .expect("crouched loop end");
    let rev = s.api().weapon_properties_rev();
    assert_eq!(s.handle(shot_at(1, 24, rev), addr(1)).len(), 1);
    assert!(
        s.handle(shot_at(2, 24, rev), addr(1)).is_empty(),
        "a back-to-back shot is still too fast"
    );
    s.advance(crate::weapons::MIN_SHOT_INTERVAL * 2);
    assert_eq!(s.handle(shot_at(3, 24, rev), addr(1)).len(), 1);
}

#[test]
fn a_slower_fire_loop_raises_the_cadence_floor() {
    use crate::protocol::WEAPON_SKILL_POOR;
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    // Both deagle loops at the poor tier end three seconds in: the shorter one grows about 3.5 times.
    let api = &mut s.api();
    api.set_weapon_property(24, WEAPON_SKILL_POOR, 5, Some(3.0))
        .expect("loop end");
    api.set_weapon_property(24, WEAPON_SKILL_POOR, 8, Some(3.0))
        .expect("crouched loop end");
    let rev = s.api().weapon_properties_rev();
    assert_eq!(s.handle(shot_at(1, 24, rev), addr(1)).len(), 1);
    s.advance(shot_gap());
    assert!(
        s.handle(shot_at(2, 24, rev), addr(1)).is_empty(),
        "the game's own pace is now too fast"
    );
    s.advance(crate::weapons::hitscan_spec(24).unwrap().min_interval * 4);
    assert_eq!(s.handle(shot_at(3, 24, rev), addr(1)).len(), 1);
}

#[test]
fn a_shot_is_checked_by_the_properties_its_shooter_had_applied() {
    use crate::protocol::{WEAPON_PROPERTY_RANGE, WEAPON_SKILL_POOR};
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let full = crate::weapons::hitscan_spec(24).unwrap().range;
    let before = s.api().weapon_properties_rev();
    s.api()
        .set_weapon_property(24, WEAPON_SKILL_POOR, WEAPON_PROPERTY_RANGE, Some(10.0))
        .expect("valid range");
    let after = s.api().weapon_properties_rev();
    assert_ne!(before, after);
    // Fired before the client applied the change, delivered after it: checked by the range in force then.
    assert_eq!(s.handle(shot_of_length(1, full - 5.0, before), addr(1)).len(), 1);
    // Fired after: the new range.
    s.advance(shot_gap());
    assert!(s.handle(shot_of_length(2, full - 5.0, after), addr(1)).is_empty());
    // A revision the server never issued is dropped; a replaced one expires after the grace.
    s.advance(shot_gap());
    assert!(
        s.handle(shot_of_length(3, 10.0, after.wrapping_add(1)), addr(1))
            .is_empty()
    );
    let later = s.now() + crate::roster::WEAPON_PROPERTY_REV_GRACE;
    assert!(s.shot_scales(addr(1), 24, before, later).is_none());
    assert!(
        s.shot_scales(addr(1), 24, after, later).is_some(),
        "the current one never expires"
    );
    // Once a shot at the new revision is accepted, a later one may not go back to the replaced one within its grace.
    s.advance(shot_gap());
    assert_eq!(s.handle(shot_of_length(4, 10.0, after), addr(1)).len(), 1);
    s.advance(shot_gap());
    assert!(
        s.handle(shot_of_length(5, full - 5.0, before), addr(1)).is_empty(),
        "a regressed revision"
    );
}

#[test]
fn the_properties_revision_barrier_holds_across_the_u16_wrap() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_POOR};
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    s.force_weapon_properties_rev(u16::MAX);
    s.api()
        .set_weapon_property(24, WEAPON_SKILL_POOR, WEAPON_PROPERTY_DAMAGE, Some(5.0))
        .expect("damage");
    assert_eq!(s.api().weapon_properties_rev(), 0, "wrapped");
    assert_eq!(
        s.handle(shot_at(1, 24, u16::MAX), addr(1)).len(),
        1,
        "the replaced one in its grace"
    );
    s.advance(shot_gap());
    assert_eq!(
        s.handle(shot_at(2, 24, 0), addr(1)).len(),
        1,
        "0 is newer than 65535 here"
    );
    s.advance(shot_gap());
    assert!(s.handle(shot_at(3, 24, u16::MAX), addr(1)).is_empty());
}

#[test]
fn a_gun_volley_may_not_regress_the_revision_of_a_shot_on_foot() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_STD};
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let before = s.api().weapon_properties_rev();
    s.api()
        .set_weapon_property(38, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, Some(50.0))
        .expect("damage");
    let after = s.api().weapon_properties_rev();
    assert_eq!(s.handle(shot_at(1, 24, after), addr(1)).len(), 1);
    let vid = armed_vehicle(&mut s, 425);
    let volley = |order, props_rev| {
        let Inbound::VehicleShot {
            vehicle_id,
            count,
            rays,
            ..
        } = vshot(order, vid, &[GUN_RAY])
        else {
            unreachable!()
        };
        Inbound::VehicleShot {
            order,
            vehicle_id,
            count,
            rays,
            props_rev,
        }
    };
    assert!(
        s.handle(volley(2, before), addr(1)).is_empty(),
        "the shared order regressed"
    );
    assert_eq!(s.handle(volley(3, after), addr(1)).len(), 1);
}

#[test]
fn a_relayed_shot_and_volley_carry_the_revision_they_were_fired_at() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_STD};
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let before = s.api().weapon_properties_rev();
    s.api()
        .set_weapon_property(38, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, Some(50.0))
        .expect("damage");
    let after = s.api().weapon_properties_rev();
    assert_ne!(before, after);
    let relayed_rev = |sends: &[Send]| match sends {
        [send] => match send.packet {
            Outbound::RemoteWeaponShot { props_rev, .. } | Outbound::RemoteVehicleShot { props_rev, .. } => props_rev,
            ref other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let sends = s.handle(shot_at(1, 24, before), addr(1));
    assert_eq!(relayed_rev(&sends), before, "the replaced revision in its grace");
    s.advance(shot_gap());
    let sends = s.handle(shot_at(2, 24, after), addr(1));
    assert_eq!(relayed_rev(&sends), after);
    let vid = armed_vehicle(&mut s, 425);
    let Inbound::VehicleShot {
        vehicle_id,
        count,
        rays,
        ..
    } = vshot(3, vid, &[GUN_RAY])
    else {
        unreachable!()
    };
    let volley = Inbound::VehicleShot {
        order: 3,
        vehicle_id,
        count,
        rays,
        props_rev: after,
    };
    assert_eq!(relayed_rev(&s.handle(volley, addr(1))), after);
}

#[test]
fn a_newcomer_takes_the_revision_as_whole_with_its_last_entry() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_STD};
    let mut s = session();
    for weapon in [24, 31, 34] {
        let sends = s
            .api()
            .set_weapon_property(weapon, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, Some(40.0))
            .expect("damage");
        assert!(
            sends
                .iter()
                .all(|send| matches!(send.packet, Outbound::WeaponProperties { following: 0, .. })),
            "a change is whole by itself"
        );
    }
    let rev = s.api().weapon_properties_rev();
    let joined = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    let snapshot: Vec<(u16, u8)> = joined
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::WeaponProperties { rev, following, .. } => Some((rev, following)),
            _ => None,
        })
        .collect();
    assert_eq!(snapshot, vec![(rev, 2), (rev, 1), (rev, 0)]);
}

#[test]
fn a_newcomer_learns_the_properties_revision_even_with_none_set() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_STD};
    let mut s = session();
    let fresh = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(
        !fresh
            .iter()
            .any(|send| matches!(send.packet, Outbound::WeaponProperties { .. })),
        "revision 0 needs no carrier"
    );
    s.api()
        .set_weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, Some(45.0))
        .expect("set");
    s.api()
        .set_weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, None)
        .expect("unset");
    let rev = s.api().weapon_properties_rev();
    let joined = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    let carriers: Vec<_> = joined
        .iter()
        .filter(|send| matches!(send.packet, Outbound::WeaponProperties { .. }))
        .collect();
    assert_eq!(carriers.len(), 1);
    assert!(matches!(
        carriers[0].packet,
        Outbound::WeaponProperties { mask: 0, rev: r, .. } if r == rev
    ));
}

#[test]
fn a_newcomer_gets_the_damage_multipliers_only_while_any_is_set() {
    let mut s = session();
    let hello = |s: &mut Session, a: SocketAddr| {
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(a),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            a,
        )
    };
    let tables = |sends: &[Send]| {
        sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::DamageMultipliers { multipliers, .. } => Some(multipliers),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(
        tables(&hello(&mut s, addr(1))).is_empty(),
        "a fresh connection starts at the game's own"
    );
    s.api().set_damage_multiplier(37, Some(0.25)).expect("fire");
    let got = tables(&hello(&mut s, addr(2)));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0][crate::protocol::damage_multiplier_index(37).unwrap()], 0.25);
    s.api().set_damage_multiplier(37, None).expect("reset");
    assert!(tables(&hello(&mut s, addr(3))).is_empty());
}

fn action_input(s: &mut Session, event_id: u32, from: SocketAddr, action_id: u32, pressed: bool) {
    s.handle(
        Inbound::ActionInput {
            event_id,
            action_id,
            pressed,
        },
        from,
    );
}

fn declared_id(sends: &[Send]) -> u32 {
    sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ActionDeclare { action_id, .. } => Some(action_id),
            _ => None,
        })
        .expect("declared")
}

fn inputs(s: &mut Session) -> Vec<(u32, String, bool, bool)> {
    drain!(s, ActionInput)
        .into_iter()
        .map(|i| (i.player.0, i.name, i.pressed, i.from_client))
        .collect()
}

#[test]
fn an_action_input_must_be_declared_and_alternate() {
    let mut s = session();
    join(&mut s, addr(1));
    action_input(&mut s, 1, addr(1), 1, true);
    assert!(inputs(&mut s).is_empty(), "nothing is declared");

    let id = declared_id(
        &s.api()
            .register_action("wave", "Wave", Some(crate::input_actions::Chord::plain(b'U')))
            .expect("valid"),
    );
    action_input(&mut s, 2, addr(1), id, false);
    assert!(inputs(&mut s).is_empty(), "a release before any press");
    action_input(&mut s, 3, addr(1), id, true);
    action_input(&mut s, 4, addr(1), id, true);
    assert_eq!(
        inputs(&mut s),
        vec![(0, "wave".to_string(), true, true)],
        "a repeated press is dropped"
    );
    action_input(&mut s, 5, addr(1), id, false);
    assert_eq!(inputs(&mut s), vec![(0, "wave".to_string(), false, true)]);

    // Another address and an out-of-order event never reach the gamemode.
    action_input(&mut s, 6, addr(9), id, true);
    action_input(&mut s, 7, addr(1), id, true);
    assert!(inputs(&mut s).is_empty());
}

#[test]
fn an_action_input_is_dropped_after_the_action_is_taken_back_and_its_id_stays_dead() {
    let mut s = session();
    join(&mut s, addr(1));
    let id = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    action_input(&mut s, 1, addr(1), id, true);
    assert_eq!(inputs(&mut s).len(), 1);

    let sends = s.api().unregister_action("wave").expect("declared");
    assert!(sends.iter().any(|send| send.to == vec![addr(1)]
        && matches!(send.packet, Outbound::ActionRemove { action_id, .. } if action_id == id)));
    action_input(&mut s, 2, addr(1), id, false);
    assert_eq!(
        inputs(&mut s),
        vec![(0, "wave".to_string(), false, false)],
        "the server's release alone, not the client's late one, and the server's is not a request of the player"
    );

    let again = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    assert_ne!(again, id, "a press on its way cannot hit the new action");
    action_input(&mut s, 3, addr(1), id, true);
    assert!(inputs(&mut s).is_empty());
    action_input(&mut s, 4, addr(1), again, true);
    assert_eq!(inputs(&mut s).len(), 1, "the new action starts released");
}

#[test]
fn an_action_prompt_needs_a_declared_action_and_goes_with_it() {
    use crate::sdk::{ApiError, HudOwner};
    const OWNER: HudOwner = HudOwner(1);

    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    assert!(matches!(
        s.api().show_action_prompt(PlayerId(0), OWNER, "wave", "Wave"),
        Err(ApiError::ActionNotFound)
    ));

    let wave = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    s.api().register_action("sit", "Sit", None).expect("valid");
    for bad in ["", "  \n", &"x".repeat(64)] {
        assert!(
            matches!(
                s.api().show_action_prompt(PlayerId(0), OWNER, "wave", bad),
                Err(ApiError::InvalidHud(_))
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        s.api().show_action_prompt(PlayerId(9), OWNER, "wave", "Wave"),
        Err(ApiError::PlayerNotFound(_))
    ));

    let sends = s
        .api()
        .show_action_prompt(PlayerId(0), OWNER, "wave", " Wave\n")
        .expect("valid");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)], "to that player alone");
    let Outbound::ActionPrompt { action_id, text, .. } = sends[0].packet else {
        panic!("{:?}", sends[0].packet);
    };
    assert_eq!(action_id, wave);
    assert_eq!(&text[..5], b"Wave\0", "the chat policy cleaned it");
    s.api()
        .show_action_prompt(PlayerId(1), OWNER, "sit", "Sit")
        .expect("valid");

    let sends = s.api().unregister_action("wave").expect("declared");
    let to_first: Vec<&Outbound> = sends
        .iter()
        .filter(|send| send.to == vec![addr(1)])
        .map(|send| &send.packet)
        .collect();
    assert!(
        matches!(
            to_first[..],
            [
                Outbound::ActionPrompt { active: false, .. },
                Outbound::ActionRemove { .. }
            ]
        ),
        "never a prompt of an action the client no longer has: {to_first:?}"
    );
    assert!(
        !sends
            .iter()
            .any(|send| send.to == vec![addr(2)] && matches!(send.packet, Outbound::ActionPrompt { .. })),
        "the prompt of another action stays"
    );

    assert_eq!(
        s.api().hide_action_prompt(PlayerId(1), None).expect("connected").len(),
        1
    );
    assert!(
        s.api()
            .hide_action_prompt(PlayerId(1), None)
            .expect("connected")
            .is_empty()
    );
    assert!(matches!(
        s.api().hide_action_prompt(PlayerId(9), None),
        Err(ApiError::PlayerNotFound(_))
    ));
}

#[test]
fn action_inputs_are_rate_limited_per_connection() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let id = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    for event_id in 1..=500u32 {
        action_input(&mut s, event_id, addr(1), id, event_id % 2 == 1);
    }
    let accepted = inputs(&mut s).len();
    assert!((40..=80).contains(&accepted), "the burst, not the flood: {accepted}");
    action_input(&mut s, 1, addr(2), id, true);
    assert_eq!(inputs(&mut s).len(), 1, "another connection keeps its budget");
}

#[test]
fn the_release_of_a_held_action_passes_a_spent_budget() {
    let mut s = session();
    join(&mut s, addr(1));
    let wave = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    let dance = declared_id(&s.api().register_action("dance", "Dance", None).expect("valid"));
    action_input(&mut s, 1, addr(1), wave, true);
    for event_id in 2..=200u32 {
        action_input(&mut s, event_id, addr(1), dance, event_id % 2 == 0);
    }
    inputs(&mut s);
    action_input(&mut s, 201, addr(1), wave, false);
    assert_eq!(inputs(&mut s), vec![(0, "wave".to_string(), false, true)]);
}

#[test]
fn taking_back_a_held_action_releases_it_for_the_holders_only() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let id = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    action_input(&mut s, 1, addr(1), id, true);
    inputs(&mut s);

    s.api().unregister_action("wave").expect("declared");
    let again = declared_id(&s.api().register_action("wave", "Wave", None).expect("valid"));
    action_input(&mut s, 2, addr(1), again, true);
    assert_eq!(
        inputs(&mut s),
        vec![
            (0, "wave".to_string(), false, false),
            (0, "wave".to_string(), true, true)
        ],
        "the release comes first, the holder alone gets it"
    );

    s.api().unregister_action("wave").expect("declared");
    inputs(&mut s);
    s.api().register_action("idle", "", None).expect("valid");
    s.api().unregister_action("idle").expect("declared");
    assert!(inputs(&mut s).is_empty(), "nobody held it");
}

#[test]
fn a_newcomer_gets_the_declared_actions_and_only_changed_platform_keys() {
    use crate::sdk::PlatformAction;
    let is_keys = |send: &Send| matches!(send.packet, Outbound::PlatformKeys { .. });
    let is_declare = |send: &Send| matches!(send.packet, Outbound::ActionDeclare { .. });

    let mut s = session();
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(
        !sends.iter().any(|send| is_keys(send) || is_declare(send)),
        "the defaults go unsaid"
    );

    s.api()
        .register_action("wave", "Wave", Some(crate::input_actions::Chord::plain(b'U')))
        .expect("valid");
    let moved = s
        .api()
        .set_platform_action_key(PlatformAction::Engine, Some(b'J'))
        .expect("free");
    assert!(moved.iter().any(|send| send.to == vec![addr(1)]
        && matches!(send.packet, Outbound::PlatformKeys { keys, .. } if keys == [b'J', b'L', b'G', 0xA4, 0x09, b'Z'])));

    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(sends.iter().any(|send| send.to == vec![addr(2)] && is_keys(send)));
    assert!(sends.iter().any(|send| send.to == vec![addr(2)] && is_declare(send)));
}

#[test]
fn a_newcomer_hears_that_a_key_is_free_before_the_action_that_took_it() {
    use crate::sdk::PlatformAction;
    let mut s = session();
    s.api()
        .set_platform_action_key(PlatformAction::ShowHud, None)
        .expect("off");
    s.api()
        .register_action("menu", "Menu", Some(crate::input_actions::Chord::plain(0xA4)))
        .expect("freed");
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    let at = |wanted: fn(&Outbound) -> bool| sends.iter().position(|send| wanted(&send.packet)).expect("sent");
    let freed = at(|p| matches!(p, Outbound::PlatformKeys { keys, .. } if *keys == [b'K', b'L', b'G', 0, 0x09, b'Z']));
    let taken = at(|p| matches!(p, Outbound::ActionDeclare { default_key: 0xA4, .. }));
    assert!(freed < taken);
}

#[test]
fn a_freed_stock_key_goes_to_one_action_at_a_time() {
    use crate::sdk::PlatformAction;
    let mut s = session();
    let mut api = s.api();
    api.set_platform_action_key(PlatformAction::Engine, Some(b'J'))
        .expect("moved");
    assert_eq!(
        api.set_platform_action_key(PlatformAction::Engine, Some(b'J')),
        Ok(vec![]),
        "its own key again: nothing to send"
    );
    api.set_platform_action_key(PlatformAction::Lights, None).expect("off");
    assert_eq!(
        api.set_platform_action_key(PlatformAction::Lights, Some(b'K')),
        Err(ApiError::ActionKeyTaken),
        "another platform action's stock key"
    );
    for (name, action, key) in [
        ("start", PlatformAction::Engine, b'K'),
        ("beam", PlatformAction::Lights, b'L'),
    ] {
        api.register_action(name, "", Some(crate::input_actions::Chord::plain(key)))
            .expect("freed");
        assert_eq!(
            api.reset_platform_action_key(action),
            Err(ApiError::ActionKeyTaken),
            "one press would fire both"
        );
        assert_eq!(
            api.set_platform_action_key(action, Some(key)),
            Err(ApiError::ActionKeyTaken)
        );
        assert_eq!(
            api.register_action("late", "", Some(crate::input_actions::Chord::plain(key))),
            Err(ApiError::ActionKeyTaken)
        );
        api.unregister_action(name).expect("declared");
    }

    api.register_action("wave", "", Some(crate::input_actions::Chord::plain(b'U')))
        .expect("valid");
    api.reset_platform_action_key(PlatformAction::Engine)
        .expect("back on K");
    api.reset_platform_action_key(PlatformAction::Lights)
        .expect("back on L");
    assert_eq!(
        api.register_action("dance", "", Some(crate::input_actions::Chord::plain(b'J')))
            .map(|_| ()),
        Ok(()),
        "the reset gave J back"
    );
}

#[test]
fn a_server_cannot_take_a_key_that_is_not_its_to_give() {
    use crate::sdk::PlatformAction;
    let mut s = session();
    let mut api = s.api();
    assert_eq!(
        api.register_action("Bad Name", "", None),
        Err(ApiError::InvalidActionName)
    );
    assert_eq!(
        api.register_action("a", "two\nlines", None),
        Err(ApiError::InvalidActionDescription)
    );
    for key in [b'T', 0x09, b'F', b'W', b'K', 0xA4, b'Z'] {
        assert_eq!(
            api.register_action("a", "", Some(crate::input_actions::Chord::plain(key))),
            Err(ApiError::ActionKeyTaken),
            "{key:#x}"
        );
    }
    api.register_action("a", "", Some(crate::input_actions::Chord::plain(b'U')))
        .expect("valid");
    assert_eq!(api.register_action("a", "", None), Err(ApiError::ActionExists));
    assert_eq!(
        api.register_action("b", "", Some(crate::input_actions::Chord::plain(b'U'))),
        Err(ApiError::ActionKeyTaken)
    );
    assert_eq!(api.unregister_action("nope"), Err(ApiError::ActionNotFound));
    assert_eq!(
        api.set_platform_action_key(PlatformAction::Lights, Some(b'U')),
        Err(ApiError::ActionKeyTaken)
    );
    // G is a game key, yet the passenger action's own.
    api.set_platform_action_key(PlatformAction::Passenger, None)
        .expect("off");
    api.set_platform_action_key(PlatformAction::Passenger, Some(b'G'))
        .expect("its own");
    for n in 0..63 {
        api.register_action(&format!("n{n}"), "", None)
            .expect("under the limit");
    }
    assert_eq!(api.register_action("over", "", None), Err(ApiError::TooManyActions));
}

#[test]
fn a_newcomer_gets_the_bar_where_it_stands_and_a_flood_of_notifications_keeps_the_connection() {
    use crate::sdk::{HudOwner, HudTarget, NotificationParams, ProgressParams};
    const OWNER: HudOwner = HudOwner(1);

    let join = |s: &mut Session, from: SocketAddr| {
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(from),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            from,
        )
    };
    let mut s = session();
    join(&mut s, addr(1));
    let bar = ProgressParams {
        value: 0.5,
        ..ProgressParams::default()
    };
    s.api().show_progress(HudTarget::Root, OWNER, &bar).expect("valid");
    let row = NotificationParams {
        text: "B taken".into(),
        duration_ms: 5000,
        ..NotificationParams::default()
    };
    s.api().add_notification(HudTarget::Root, OWNER, &row).expect("valid");

    let sends = join(&mut s, addr(2));
    let hud: Vec<&Outbound> = sends
        .iter()
        .map(|send| &send.packet)
        .filter(|p| matches!(p, Outbound::HudProgress { .. } | Outbound::HudNotificationAdd { .. }))
        .collect();
    assert!(
        matches!(
            hud[..],
            [
                Outbound::HudProgress {
                    active: true,
                    from: 500,
                    ..
                },
                Outbound::HudNotificationAdd { .. }
            ]
        ),
        "{hud:?}"
    );

    let mut last = Vec::new();
    for _ in 0..10_000 {
        last = s
            .api()
            .add_notification(HudTarget::Player(0), OWNER, &row)
            .expect("valid");
    }
    assert!(
        last.is_empty(),
        "past the queue a row is dropped, which ends no connection"
    );
}

#[test]
fn a_newcomer_gets_the_hud_of_the_root_and_the_last_write_wins() {
    use crate::sdk::{AnnouncementParams, HudOwner, HudTarget, StatusLineParams};
    const OWNER: HudOwner = HudOwner(1);
    let join = |s: &mut Session, from: SocketAddr| {
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(from),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            from,
        )
    };
    let is_hud = |p: &Outbound| {
        matches!(
            p,
            Outbound::HudAnnouncement { .. }
                | Outbound::HudCountdown { .. }
                | Outbound::HudStatusLine { .. }
                | Outbound::HudKillFeedAdd { .. }
        )
    };
    let mut s = session();
    let joined = join(&mut s, addr(1));
    assert!(!joined.iter().any(|send| is_hud(&send.packet)), "nothing to show yet");

    let mut api = s.api();
    api.show_announcement(
        HudTarget::Root,
        OWNER,
        &AnnouncementParams {
            title: "Round".into(),
            duration_ms: 60_000,
            ..AnnouncementParams::default()
        },
    )
    .expect("valid");
    api.show_countdown(HudTarget::Root, OWNER, 60_000, "left")
        .expect("valid");
    let root_line = StatusLineParams {
        text: "root".into(),
        ..StatusLineParams::default()
    };
    let mine = StatusLineParams {
        text: "mine".into(),
        color: Some(0xFF0000),
        ..StatusLineParams::default()
    };
    api.set_status_line(HudTarget::Root, OWNER, 0, &root_line)
        .expect("valid");
    api.set_status_line(HudTarget::Player(0), OWNER, 0, &mine)
        .expect("valid");
    api.add_kill_feed(HudTarget::Root, OWNER, None, PlayerId(0), 54)
        .expect("valid");

    let joined = join(&mut s, addr(2));
    let hud: Vec<&Outbound> = joined.iter().map(|send| &send.packet).filter(|p| is_hud(p)).collect();
    assert_eq!(hud.len(), 4, "announcement, countdown, line, row: {hud:?}");
    let Outbound::HudStatusLine { text, color, .. } = hud[2] else {
        panic!("{:?}", hud[2]);
    };
    assert_eq!(&text[..5], b"root\0", "the root's, not the personal one");
    assert_eq!(*color, crate::protocol::HUD_COLOR_THEME);
    let Outbound::HudCountdown {
        remaining_ms, total_ms, ..
    } = hud[1]
    else {
        panic!("{:?}", hud[1]);
    };
    assert_eq!(*total_ms, 60_000);
    assert!(*remaining_ms <= 60_000 && *remaining_ms > 59_000, "{remaining_ms}");

    let mut api = s.api();
    let sends = api
        .set_status_line(HudTarget::Root, OWNER, 0, &root_line)
        .expect("valid");
    assert_eq!(sends.len(), 1, "only the player whose line differed");
    assert_eq!(sends[0].to, vec![addr(1)]);

    assert_eq!(
        api.set_status_line(HudTarget::Player(9), OWNER, 0, &mine).err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert_eq!(
        api.add_kill_feed(HudTarget::Root, OWNER, Some(PlayerId(9)), PlayerId(0), 1)
            .err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_full_queue_does_not_lose_the_rows_of_others_when_a_stop_rebuilds_the_feed() {
    use crate::sdk::{HudOwner, HudTarget};
    const STOPPED: HudOwner = HudOwner(1);
    const OTHER: HudOwner = HudOwner(2);
    let mut s = session();
    let from = addr(1);
    s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(from),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        from,
    );
    let mut api = s.api();
    for (owner, cause) in [(STOPPED, 1), (OTHER, 2), (OTHER, 3)] {
        api.add_kill_feed(HudTarget::Root, owner, None, PlayerId(0), cause)
            .expect("valid");
    }

    s.saturate_reliable_tx(0);
    let sends = s.api().remove_hud_owner(STOPPED);
    let causes: Vec<Option<u8>> = sends
        .iter()
        .map(|send| match send.packet {
            Outbound::HudKillFeedClear { .. } => None,
            Outbound::HudKillFeedAdd { cause, .. } => Some(cause),
            ref other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(causes, [None, Some(2), Some(3)]);

    // A later step: the rebuilt feed's bundle is gone to the wire.
    s.seal_reliable();
    let refused = s
        .api()
        .add_kill_feed(HudTarget::Root, OTHER, None, PlayerId(0), 4)
        .expect("valid");
    assert!(refused.is_empty(), "a new row stays droppable: {refused:?}");
}

#[test]
fn ui_theme_goes_to_everyone_and_only_a_changed_one_to_a_newcomer() {
    use crate::protocol::UiTheme;
    let is_theme = |send: &Send, to: SocketAddr| send.to == vec![to] && matches!(send.packet, Outbound::UiTheme { .. });
    let join = |s: &mut Session, from: SocketAddr| {
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(from),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            from,
        )
    };
    let mut s = session();
    let joined = join(&mut s, addr(1));
    assert!(
        !joined.iter().any(|send| is_theme(send, addr(1))),
        "a client starts at the default"
    );

    let theme = UiTheme {
        chat_rows: 5,
        ..UiTheme::default()
    };
    let sends = s.api().set_ui_theme(theme).expect("valid");
    assert_eq!(sends.len(), 1);
    assert!(is_theme(&sends[0], addr(1)));

    let joined = join(&mut s, addr(2));
    assert!(joined.iter().any(
        |send| send.to == vec![addr(2)] && matches!(send.packet, Outbound::UiTheme { theme: t, .. } if t == theme)
    ));
}

#[test]
fn weapon_properties_go_to_everyone_and_to_a_newcomer() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_STD};
    let mut s = session();
    join(&mut s, addr(1));
    let sends = s
        .api()
        .set_weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, Some(45.0))
        .expect("valid damage");
    assert_eq!(sends.len(), 1);
    assert!(matches!(
        sends[0].packet,
        Outbound::WeaponProperties { weapon: 31, skill: WEAPON_SKILL_STD, mask: 1, values, .. } if values[0] == 45.0
    ));
    assert_eq!(
        s.api().weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE),
        Ok(45.0)
    );
    assert_eq!(
        s.api().weapon_property(31, WEAPON_SKILL_STD, 1),
        Ok(90.0),
        "the game's own range"
    );
    let joined = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(joined.iter().any(|send| send.to == vec![addr(2)]
        && matches!(
            send.packet,
            Outbound::WeaponProperties {
                weapon: 31,
                mask: 1,
                ..
            }
        )));
    // Back to the game's own: an empty entry goes out, a newcomer gets none.
    let sends = s
        .api()
        .set_weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, None)
        .expect("unset");
    assert!(
        sends
            .iter()
            .all(|send| matches!(send.packet, Outbound::WeaponProperties { mask: 0, .. }))
    );
    assert_eq!(
        s.api()
            .set_weapon_property(33, crate::protocol::WEAPON_SKILL_PRO, 0, Some(1.0)),
        Err(ApiError::NoWeaponProperties(33, crate::protocol::WEAPON_SKILL_PRO))
    );
}

#[test]
fn a_disallowed_weapon_is_taken_and_never_given_again() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s); // the attacker holds the deagle
    let sends = s.api().set_weapon_allowed(24, false).expect("valid weapon");
    assert_eq!(sends.len(), 1, "taken from its only holder");
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(sends[0].packet, Outbound::TakeWeapon { weapon_type: 24, .. }));
    assert!(!s.api().weapon_allowed(24));
    assert_eq!(
        s.api().give_weapon(PlayerId(0), 24, 10, true).map(|_| ()),
        Err(ApiError::WeaponNotAllowed(24))
    );
    assert!(s.handle(shot(1, 24), addr(1)).is_empty());
    assert_eq!(
        s.api().set_weapon_allowed(19, false).map(|_| ()),
        Err(ApiError::InvalidWeapon(19))
    );
    // Allowed again: given as before.
    assert!(s.api().set_weapon_allowed(24, true).expect("valid").is_empty());
    s.api().give_weapon(PlayerId(0), 24, 10, true).expect("allowed again");
    s.advance(shot_gap());
    assert_eq!(s.handle(shot(2, 24), addr(1)).len(), 1);
}

#[test]
fn a_hit_by_a_disallowed_weapon_is_not_credited() {
    // A disallowed weapon is held by nobody: its shot is dropped, so no hit correlates with it; a melee hit fails the
    // inventory check alike.
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.api().set_weapon_allowed(24, false).expect("valid weapon");
    assert!(s.handle(shot(1, 24), addr(1)).is_empty());
    assert!(s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2)).is_empty());
    assert!(
        s.handle(report(2, 0, gen_of(atk), 0, 24), addr(2)).is_empty(),
        "a gun-butt bash"
    );
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "rejected");
}

#[test]
fn a_throw_of_a_disallowed_weapon_is_dropped() {
    let mut s = session();
    thrower_pair(&mut s);
    s.api().set_weapon_allowed(16, false).expect("valid weapon");
    let sends = s.handle(throw(1, 0.5), addr(1));
    assert_eq!(sends.len(), 1, "acked, not relayed");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 1 }));
}

#[test]
fn a_slower_driveby_pace_bounds_a_seated_shooter() {
    // The mode slows the deagle from a vehicle to 1000 ms: a shot past the on-foot bound but inside half the
    // interval is rejected, one past half the interval is accepted.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let vid = infernus_at(&mut s, test_frame().pos);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("seat the shooter");
    s.api().set_driveby_interval(24, Some(1000)).expect("valid interval");
    let on_foot = crate::weapons::hitscan_spec(24).unwrap().min_interval;
    assert!(on_foot + Duration::from_millis(50) < Duration::from_millis(500));

    assert_eq!(s.handle(shot(1, 24), addr(1)).len(), 1);
    s.advance(on_foot + Duration::from_millis(50));
    assert!(s.handle(shot(2, 24), addr(1)).is_empty(), "faster than the mode's pace");
    s.advance(Duration::from_millis(400));
    assert_eq!(s.handle(shot(3, 24), addr(1)).len(), 1, "at the mode's pace");
}

#[test]
fn a_seated_shooter_fires_at_the_mode_driveby_pace() {
    // The mode sets the deagle's drive-by interval below its on-foot cadence bound: seated, a shot that fast is
    // accepted; one faster than half the interval is not, and on foot the on-foot bound applies again.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let vid = infernus_at(&mut s, test_frame().pos);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("seat the shooter");
    s.api().set_driveby_interval(24, Some(60)).expect("valid interval");
    let between = Duration::from_millis(40);
    assert!(between < crate::weapons::hitscan_spec(24).unwrap().min_interval);

    assert_eq!(s.handle(shot(1, 24), addr(1)).len(), 1);
    s.advance(between);
    assert_eq!(s.handle(shot(2, 24), addr(1)).len(), 1, "drive-by pace accepted");
    assert!(
        s.handle(shot(3, 24), addr(1)).is_empty(),
        "faster than half the interval"
    );

    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    s.advance(between);
    assert!(s.handle(shot(4, 24), addr(1)).is_empty(), "on foot: the on-foot bound");
}

#[test]
fn weapon_shot_relays_when_valid() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let sends = s.handle(shot(1, 24), addr(1));
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(2)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::RemoteWeaponShot {
            order: 1,
            weapon: 24,
            ..
        }
    ));
}

#[test]
fn weapon_shot_rejects_non_hitscan() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    assert!(s.handle(shot(1, 9), addr(1)).is_empty()); // weapon 9 is not hitscan
}

#[test]
fn a_shot_starts_near_its_shooter_and_only_from_a_seat_that_fires_it() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let mut still = test_frame();
    still.vel = [0.0; 3];
    s.handle(Inbound::PlayerSync { seq: 2, frame: still }, addr(1));
    let fire = |s: &mut Session, order: u32, weapon: u32, dx: f32| {
        s.advance(shot_gap());
        !s.handle(
            Inbound::WeaponShot {
                order,
                weapon,
                start: [1.0 + dx, 2.0, 3.0],
                end: [10.0, 2.0, 3.0],
                props_rev: 0,
                hit: ShotHit::None,
            },
            addr(1),
        )
        .is_empty()
    };
    // On foot: from the gun, not from behind a wall eight metres away.
    assert!(!fire(&mut s, 1, 24, 8.0));
    assert!(fire(&mut s, 2, 24, 3.0));

    // A driver fires only a sub-machine gun; a passenger nothing from an aircraft.
    let car = infernus_at(&mut s, test_frame().pos);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(car), 0)
        .expect("drive");
    assert!(!fire(&mut s, 3, 24, 0.0), "a driver's pistol");
    s.api().give_weapon(PlayerId(0), 28, 100, true).expect("uzi");
    assert!(fire(&mut s, 4, 28, 0.0), "a driver's uzi");
    // Nothing is thrown from a seat.
    s.api().give_weapon(PlayerId(0), 16, 5, false).expect("grenades");
    let sends = s.handle(throw(1, 0.3), addr(1));
    assert!(
        !sends
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RemoteProjectileCreate { .. })),
        "a grenade from the driver's seat"
    );
    let heli = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 487,
            pos: test_frame().pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(heli), 1)
        .expect("ride");
    assert!(!fire(&mut s, 5, 28, 0.0), "a passenger of a helicopter");
}

#[test]
fn a_hit_needs_a_live_victim_near_the_ray_and_a_loss_within_full_vitals() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let credited = |s: &mut Session, report: Inbound| {
        s.handle(report, addr(2));
        !drain!(s, Damage).is_empty()
    };
    // The victim stands 50 m off the ray ([1,2,3] -> [10,2,3]).
    sync_pos(&mut s, 1, addr(2), [5.0, 52.0, 3.0]);
    s.handle(shot(1, 24), addr(1));
    assert!(
        !credited(&mut s, report(1, 0, gen_of(atk), 1, 24)),
        "named from across the map"
    );

    sync_pos(&mut s, 2, addr(2), [5.0, 2.0, 3.0]);
    let mut heavy = report(2, 0, gen_of(atk), 1, 24);
    if let Inbound::DamageReport(ref mut b) = heavy {
        b.applied_hp_delta = -1000.0;
    }
    assert!(!credited(&mut s, heavy), "more than any hit takes");
    let mut nowhere = report(3, 0, gen_of(atk), 1, 24);
    if let Inbound::DamageReport(ref mut b) = nowhere {
        b.body_part = MAX_BODY_PART + 1;
    }
    assert!(!credited(&mut s, nowhere), "a body part the game has not");
    assert!(credited(&mut s, report(3, 0, gen_of(atk), 1, 24)));

    // A corpse takes no damage.
    kill(&mut s, addr(2));
    s.advance(shot_gap());
    s.handle(shot(2, 24), addr(1));
    assert!(!credited(&mut s, report(4, 0, gen_of(atk), 2, 24)));
}

#[test]
fn a_moving_victim_may_stand_further_from_the_ray() {
    // The shooter aimed where it saw the victim a latency ago; at speed the victim has moved on since.
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let credited = |s: &mut Session, report: Inbound| {
        s.handle(report, addr(2));
        !drain!(s, Damage).is_empty()
    };
    // 11 m off the ray ([1,2,3] -> [10,2,3]), standing still.
    let mut still = test_frame();
    still.pos = [5.0, 13.0, 3.0];
    still.vel = [0.0; 3];
    s.handle(Inbound::PlayerSync { seq: 1, frame: still }, addr(2));
    s.handle(shot(1, 24), addr(1));
    assert!(!credited(&mut s, report(1, 0, gen_of(atk), 1, 24)), "standing 11 m off");

    // Driving there at 25 m/s: the vehicle's speed counts.
    let vid = infernus_at(&mut s, still.pos);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("seat the victim");
    vehicle_frame(&mut s, addr(2), vid, driving_state(still.pos));
    // Its claim alone is not enough.
    s.advance(shot_gap());
    s.handle(shot(2, 24), addr(1));
    assert!(
        !credited(&mut s, report(2, 0, gen_of(atk), 2, 24)),
        "claiming a speed 11 m off"
    );
    s.advance(shot_gap());
    s.drive_vehicle_for_test(vid, 25.0);
    s.handle(shot(3, 24), addr(1));
    assert!(credited(&mut s, report(3, 0, gen_of(atk), 3, 24)), "driving 11 m off");
}

#[test]
fn weapon_shot_rejects_overlong_ray() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let far = Inbound::WeaponShot {
        order: 1,
        weapon: 24,
        start: [1.0, 2.0, 3.0],
        end: [1000.0, 2.0, 3.0],
        props_rev: 0,
        hit: ShotHit::None,
    };
    assert!(s.handle(far, addr(1)).is_empty()); // length > MAX_SHOT_DISTANCE
}

#[test]
fn weapon_shot_rejects_stale_order_and_rapid_fire() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    assert!(!s.handle(shot(5, 24), addr(1)).is_empty()); // first shot accepted
    assert!(s.handle(shot(6, 24), addr(1)).is_empty()); // immediate next -> rate-limited
    s.advance(shot_gap());
    assert!(s.handle(shot(5, 24), addr(1)).is_empty()); // <= last order -> monotonic guard
    s.advance(shot_gap());
    assert!(!s.handle(shot(7, 24), addr(1)).is_empty()); // strictly newer order -> accepted
}

#[test]
fn weapon_shot_requires_inventory_backing() {
    // ADR 0024: a shot must be backed by the server-owned store — a hitscan weapon the
    // shooter does not hold is dropped, and so is a shot with no ammo left; each accepted shot decrements
    // the stored total (a frozen client-reported counter cannot fake infinite ammo).
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s); // holds 24 with 100 ammo
    // Held but wrong type: 28 (uzi) is hitscan yet not in the inventory -> dropped.
    assert!(s.handle(shot(1, 28), addr(1)).is_empty());
    // Run the deagle down to a single round, fire it dry, then the next shot is dropped.
    s.api().set_ammo(PlayerId(0), 24, 1, None).expect("retune");
    assert!(!s.handle(shot(2, 24), addr(1)).is_empty()); // the last round is accepted (1 -> 0)
    s.advance(shot_gap());
    assert!(s.handle(shot(3, 24), addr(1)).is_empty()); // dry -> dropped
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().weapon(24).unwrap().total_ammo,
        0,
        "the accepted shot decremented the store"
    );
}

#[test]
fn weapon_shot_rejects_dead_and_pre_spawn_shooters() {
    // A corpse cannot pull a trigger and a PreSpawn player has no ped anywhere.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    kill(&mut s, addr(1));
    assert!(s.handle(shot(1, 24), addr(1)).is_empty(), "dead shooter dropped");

    // A registered-but-unspawned player (raw hello, no RequestSpawn pull) is dropped too.
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(3)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(3),
    );
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    assert!(s.handle(shot(1, 24), addr(3)).is_empty(), "pre-spawn shooter dropped");
}

#[test]
fn weapon_shot_is_an_armed_observation_not_an_armed_equality_check() {
    // Firing a held weapon is accepted even when the stored armed weapon differs (the
    // switch-and-fire race: the WeaponShot outruns the Frame carrying the new held weapon), and the shot
    // itself re-arms the store.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s); // holds 24 (armed)
    s.api().give_weapon(PlayerId(0), 30, 60, true).expect("give ak"); // armed is now 30
    assert_eq!(s.api().player(PlayerId(0)).unwrap().armed_weapon, 30);
    // The player scroll-switched back to the deagle locally and fired before any Frame reported it.
    assert!(!s.handle(shot(1, 24), addr(1)).is_empty(), "held-weapon shot accepted");
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().armed_weapon,
        24,
        "the accepted shot re-armed the store"
    );
}

#[test]
fn accepted_shot_surfaces_player_weapon_fire() {
    // Exactly one PlayerWeaponFire per ACCEPTED shot; a rejected one surfaces nothing.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    assert!(!s.handle(shot(1, 24), addr(1)).is_empty());
    let fires = drain!(s, WeaponFire);
    assert_eq!(
        fires,
        vec![PlayerWeaponFire {
            player: PlayerId(0),
            weapon: 24,
            start: [1.0, 2.0, 3.0],
            end: [10.0, 2.0, 3.0],
            order: 1,
            hit: None,
        }]
    );
    // A rejected shot (not held) surfaces no event.
    assert!(s.handle(shot(2, 28), addr(1)).is_empty());
    assert!(drain!(s, WeaponFire).is_empty());
}

// --- Claim checks ---

#[test]
fn a_frame_far_from_the_last_flags_a_teleport_and_moves_nothing_the_server_reads() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.tick();
    let sends = send_frame(&mut s, addr(1), 1, frame_at([1100.0, 100.0, 20.0]));
    assert_eq!(suspicions(&mut s), vec![(0, "teleport")]);
    let pos = relayed_pos(&sends).expect("the frame is still relayed");
    assert!(dist(pos, ORIGIN) < 20.0, "held to the limits, relayed at {pos:?}");
    assert!(dist(s.api().player(PlayerId(0)).unwrap().pos, ORIGIN) < 20.0);
    // It keeps claiming the far place: one suspicion per interval, not one per frame.
    send_frame(&mut s, addr(1), 2, frame_at([1100.0, 100.0, 20.0]));
    assert!(suspicions(&mut s).is_empty(), "within the interval");
}

#[test]
fn running_past_the_game_speed_flags_and_is_held_to_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let start = s.now();
    let mut flagged = None;
    for seq in 1..100u32 {
        s.advance(Duration::from_millis(16));
        let secs = s.now().duration_since(start).as_secs_f32();
        send_frame(&mut s, addr(1), seq, frame_at([100.0 + 60.0 * secs, 100.0, 20.0]));
        let found = suspicions(&mut s);
        if !found.is_empty() {
            flagged = Some(found);
            break;
        }
    }
    assert_eq!(flagged, Some(vec![(0, "speed")]));
    let at = s.api().player(PlayerId(0)).unwrap().pos;
    let most = 100.0 + 15.0 + 11.0 * s.now().duration_since(start).as_secs_f32();
    assert!(at[0] <= most, "{} past {most}", at[0]);
}

#[test]
fn a_run_at_the_game_speed_with_jitter_and_a_stall_flags_nothing() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let start = s.now();
    let mut seq = 0;
    // Sprinting: frames at game pace, then nothing for a moment, then what the moment held at once.
    for burst in 0..6u32 {
        for _ in 0..8 {
            seq += 1;
            let secs = s.now().duration_since(start).as_secs_f32();
            send_frame(&mut s, addr(1), seq, frame_at([100.0 + 9.0 * secs, 100.0, 20.0]));
            s.advance(Duration::from_millis(5));
        }
        if burst == 2 {
            s.advance(Duration::from_millis(400));
        }
    }
    assert!(suspicions(&mut s).is_empty());
    assert!(
        dist(
            s.api().player(PlayerId(0)).unwrap().pos,
            [100.0 + 9.0 * s.now().duration_since(start).as_secs_f32(), 100.0, 20.0]
        ) < 3.0
    );
}

#[test]
fn rising_with_nothing_under_it_flags_flight_and_a_fall_does_not() {
    let (mut s, _, _) = strict_pair([100.0, 100.0, 500.0]);
    send_frame(&mut s, addr(1), 1, frame_at([100.0, 100.0, 20.0]));
    assert!(suspicions(&mut s).is_empty(), "a fall is free");
    send_frame(&mut s, addr(1), 2, frame_at([100.0, 100.0, 80.0]));
    assert_eq!(suspicions(&mut s), vec![(0, "fly")]);
}

#[test]
fn hanging_in_the_air_flags_flight_but_a_body_coming_down_or_on_the_ground_does_not() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let air = Frame {
        on_ground: false,
        ..frame_at(ORIGIN)
    };
    send_frame(&mut s, addr(1), 1, air);
    s.advance(Duration::from_secs(3));
    send_frame(&mut s, addr(1), 2, air);
    assert!(suspicions(&mut s).is_empty(), "a jump lasts this long");
    s.advance(Duration::from_secs(2));
    send_frame(&mut s, addr(1), 3, air);
    assert_eq!(suspicions(&mut s), vec![(0, "fly")]);

    // Falling all the while: each drop starts the clock over.
    let (mut s, _, _) = strict_pair(ORIGIN);
    for seq in 1..=5u32 {
        let air = Frame {
            on_ground: false,
            ..frame_at([100.0, 100.0, 20.0 - 3.0 * seq as f32])
        };
        send_frame(&mut s, addr(1), seq, air);
        s.advance(Duration::from_secs(5));
    }
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_teleport_of_the_server_takes_frames_from_either_side_of_it_without_a_flag() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let to = [2000.0, 2000.0, 30.0];
    s.api().teleport(PlayerId(0), to, 0.0, 0).expect("teleport");
    // Frames from before it landed: the old place is no suspicion, and the server holds it at the target.
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, to);
    send_frame(&mut s, addr(1), 2, frame_at([2001.0, 2000.0, 29.0]));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, [2001.0, 2000.0, 29.0]);
    assert!(suspicions(&mut s).is_empty());
    // Landed: from now on the old place is a teleport like any.
    send_frame(&mut s, addr(1), 3, frame_at(ORIGIN));
    assert_eq!(suspicions(&mut s), vec![(0, "teleport")]);
}

#[test]
fn a_respawn_lands_without_a_flag_and_the_old_life_leaves_no_path() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(1));
    let spawn = s.api().spawn_point().pos;
    send_frame(&mut s, addr(1), 10, frame_at(spawn));
    assert!(suspicions(&mut s).is_empty());
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, spawn);
}

#[test]
fn a_seated_players_frame_stays_with_its_vehicle() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("seat");
    send_frame(&mut s, addr(1), 1, frame_at([1000.0, 100.0, 20.0]));
    assert!(dist(s.api().player(PlayerId(0)).unwrap().pos, ORIGIN) <= crate::roster::FROZEN_SEATED_REACH + 0.01);
    assert!(suspicions(&mut s).is_empty(), "a seat holds it, nothing to flag");
}

#[test]
fn a_vehicle_past_its_top_speed_or_teleported_flags_its_controller_and_is_held() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state([3000.0, 100.0, 20.0]));
    assert_eq!(suspicions(&mut s), vec![(0, "vehicle_teleport")]);
    assert!(dist(s.api().vehicle(VehicleId(vid)).unwrap().pos, ORIGIN) < 45.0);
}

#[test]
fn a_lowered_top_speed_bounds_a_vehicle_once_it_had_time_to_slow_down() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let start = s.now();
    let mut seq = 0;
    // 60 m/s: within the Infernus's 240 km/h, three times past a 50 km/h profile.
    let mut drive_for = |s: &mut Session, secs: u32| {
        for _ in 0..secs * 10 {
            seq += 1;
            s.advance(Duration::from_millis(100));
            let x = ORIGIN[0] + 60.0 * s.now().duration_since(start).as_secs_f32();
            let mut st = driving_state([x, 100.0, 20.0]);
            st.move_speed = [60.0 / 50.0, 0.0, 0.0];
            vehicle_frame_seq(s, addr(1), vid, seq, st);
        }
    };
    drive_for(&mut s, 2);
    let mut slow = crate::sdk::HandlingProfile::default();
    slow[crate::sdk::vehicle_handling_property("max_velocity").unwrap()] = Some(50.0);
    s.api()
        .set_model_handling(411, slow, crate::sdk::HandlingOwner(1))
        .expect("profile");
    drive_for(&mut s, 20);
    // A change that does not lower the top speed again leaves the window where it was.
    slow[crate::sdk::vehicle_handling_property("mass").unwrap()] = Some(1500.0);
    s.api()
        .set_model_handling(411, slow, crate::sdk::HandlingOwner(1))
        .expect("profile");
    drive_for(&mut s, 9);
    assert!(
        suspicions(&mut s).is_empty(),
        "the top speed before holds while it slows down"
    );
    drive_for(&mut s, 3);
    assert!(!suspicions(&mut s).is_empty(), "then the lowered one");
}

#[test]
fn a_respawn_ends_the_slowdown_of_a_lowered_top_speed() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    let mut slow = crate::sdk::HandlingProfile::default();
    slow[crate::sdk::vehicle_handling_property("max_velocity").unwrap()] = Some(50.0);
    s.api()
        .set_model_handling(411, slow, crate::sdk::HandlingOwner(1))
        .expect("profile");
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let start = s.now();
    for seq in 1..=30u32 {
        s.advance(Duration::from_millis(100));
        let x = ORIGIN[0] + 60.0 * s.now().duration_since(start).as_secs_f32();
        let mut st = driving_state([x, 100.0, 20.0]);
        st.move_speed = [60.0 / 50.0, 0.0, 0.0];
        st.epoch = 1;
        vehicle_frame_seq(&mut s, addr(1), vid, seq, st);
    }
    assert!(
        !suspicions(&mut s).is_empty(),
        "the new life starts at rest under the lowered top speed"
    );
}

#[test]
fn world_bounds_that_leave_a_driven_vehicle_outside_move_its_movement_check_to_the_edge() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let edge = [300.0, 100.0, 20.0];
    s.api()
        .set_world_bounds(PlayerId(0), Some(([300.0, 0.0], [400.0, 200.0])))
        .expect("bounds");
    vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state(edge));
    assert!(suspicions(&mut s).is_empty(), "its driver's client put it at the edge");
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, edge);

    s.api()
        .set_vehicle_position(VehicleId(vid), [100.0, 100.0, 20.0])
        .expect("moved out");
    let mut st = driving_state(edge);
    st.pose_rev = s.api().vehicle_pose_rev(VehicleId(vid)).unwrap();
    vehicle_frame_seq(&mut s, addr(1), vid, 2, st);
    assert!(suspicions(&mut s).is_empty(), "and again after the mode moved it out");
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, edge);
}

#[test]
fn a_transform_of_the_mode_is_no_suspicion() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let to = [2000.0, 2000.0, 20.0];
    s.api().set_vehicle_position(VehicleId(vid), to).expect("move");
    let rev = s.api().vehicle_pose_rev(VehicleId(vid)).unwrap();
    let mut st = driving_state(to);
    st.pose_rev = rev;
    vehicle_frame_seq(&mut s, addr(1), vid, 1, st);
    assert!(suspicions(&mut s).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, to);
}

#[test]
fn a_trailer_stays_with_its_tractor_whatever_its_frames_say() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let tractor = s.api().add_vehicle(crate::sdk::VehicleSpec {
        model: 403,
        pos: ORIGIN,
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    });
    let tractor = tractor.expect("tractor").0;
    let trailer = s.api().add_vehicle(crate::sdk::VehicleSpec {
        model: 435,
        pos: [100.0, 90.0, 20.0],
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    });
    let trailer = trailer.expect("trailer").0;
    s.tick();
    s.api().attach_trailer(trailer, tractor).expect("hitch");
    s.api().put_player_in_vehicle(PlayerId(0), tractor, 0).expect("driver");
    s.tick();
    s.enable_vehicle_burst_for_test(trailer.0);
    vehicle_frame_seq(&mut s, addr(1), trailer.0, 1, driving_state([100.0, 300.0, 20.0]));
    let held = s.api().vehicle(VehicleId(trailer.0)).unwrap().pos;
    assert!(dist(held, ORIGIN) <= 45.01, "{held:?}");
}

#[test]
fn an_rc_frame_past_its_range_goes_nowhere_and_lets_the_rc_go() {
    let (mut s, _, rc) = rc_setup(441);
    s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    let spawn = s.api().spawn_point().pos;
    let far = [spawn[0] + crate::roster::RC_MAX_RANGE + 50.0, spawn[1], spawn[2]];
    let sends = vehicle_frame(&mut s, addr(1), rc, rc_state(far));
    assert!(
        !sends
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RemoteVehicleFrame { .. })),
        "relayed past its range"
    );
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None);
}

#[test]
fn walking_out_of_range_without_rc_frames_lets_the_rc_go() {
    let (mut s, _, rc) = rc_setup(441);
    s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    let spawn = s.api().spawn_point().pos;
    sync_pos(&mut s, 50, addr(1), [spawn[0] + 400.0, spawn[1], spawn[2]]);
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None);
}

#[test]
fn the_body_of_an_rc_driver_has_no_hands_free() {
    let (mut s, _, rc) = rc_setup(441);
    s.api().give_weapon(PlayerId(0), 24, 100, true).expect("arm");
    s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    s.handle(shot(1, 24), addr(1));
    assert!(drain!(s, WeaponFire).is_empty(), "a shot of its body");
}

#[test]
fn fire_is_held_to_the_game_pace_on_average() {
    let (mut s, _, _) = strict_pair([1.0, 2.0, 3.0]);
    s.api().give_weapon(PlayerId(0), 24, 100, true).expect("arm");
    let fired = |s: &mut Session, order: u32| {
        s.advance(shot_gap());
        s.handle(shot(order, 24), addr(1));
        !drain!(s, WeaponFire).is_empty()
    };
    // Past the old floor for each shot, but the deagle's loop is near a second: its burst, then refused.
    assert!(fired(&mut s, 1) && fired(&mut s, 2) && fired(&mut s, 3));
    assert!(!fired(&mut s, 4), "faster than the game fires it");
}

// How many of `n` deagle shots `gap` apart a strict server takes from player 0.
fn deagle_shots_taken(s: &mut Session, orders: std::ops::Range<u32>, gap: Duration) -> usize {
    orders
        .filter(|&order| {
            s.advance(gap);
            s.handle(shot(order, 24), addr(1));
            !drain!(s, WeaponFire).is_empty()
        })
        .count()
}

#[test]
fn fast_fire_is_taken_only_while_the_gamemode_allows_it() {
    // The crouch-cut pace measured in game: 583 ms, while the poor deagle's shorter loop is 794 ms.
    const CUT: Duration = Duration::from_millis(583);
    let (mut s, _, _) = strict_pair([1.0, 2.0, 3.0]);
    s.api().give_weapon(PlayerId(0), 24, 1000, true).expect("arm");
    assert_eq!(s.api().glitch_allowed("fast_fire"), Ok(false), "forbidden by default");
    let taken = deagle_shots_taken(&mut s, 1..41, CUT);
    assert!(taken < 36, "forbidden: {taken} of 40");

    s.api().set_glitch_allowed("fast_fire", true).expect("allow");
    s.advance(Duration::from_secs(5));
    assert_eq!(deagle_shots_taken(&mut s, 41..81, CUT), 40, "allowed");
    // Even allowed, not faster than a cut animation reaches the shot.
    let taken = deagle_shots_taken(&mut s, 81..121, shot_gap());
    assert!(taken < 25, "past the cut pace: {taken} of 40");

    s.advance(Duration::from_secs(5));
    s.api().set_glitch_allowed("fast_fire", false).expect("forbid");
    let grace = (crate::roster::GLITCH_CHANGE_GRACE.as_millis() / CUT.as_millis()) as u32;
    assert_eq!(
        deagle_shots_taken(&mut s, 121..121 + grace, CUT),
        grace as usize,
        "fired before the client heard of it"
    );
    s.advance(Duration::from_secs(5));
    let taken = deagle_shots_taken(&mut s, 200..240, CUT);
    assert!(taken < 36, "forbidden again: {taken} of 40");
}

#[test]
fn fast_fire_does_not_speed_up_a_weapon_that_reloads_between_shots() {
    let (mut s, _, _) = strict_pair([1.0, 2.0, 3.0]);
    s.api().give_weapon(PlayerId(0), 25, 1000, true).expect("arm");
    s.api().set_glitch_allowed("fast_fire", true).expect("allow");
    let taken = (1..21)
        .filter(|&order| {
            s.advance(Duration::from_millis(500));
            s.handle(shot(order, 25), addr(1));
            !drain!(s, WeaponFire).is_empty()
        })
        .count();
    assert!(taken < 15, "{taken} of 20");
}

#[test]
fn a_newcomer_gets_the_allowed_glitches_only_while_any_is_allowed() {
    let mut s = session();
    let glitches = |sends: &[Send]| -> Vec<u8> {
        sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::WeaponGlitches { allowed, .. } => Some(allowed),
                _ => None,
            })
            .collect()
    };
    let hello = |s: &mut Session, a: SocketAddr| {
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(a),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            a,
        )
    };
    assert!(glitches(&hello(&mut s, addr(1))).is_empty());
    let sends = s.api().set_glitch_allowed("quick_reload", true).expect("allow");
    assert_eq!(glitches(&sends), [crate::protocol::GLITCH_QUICK_RELOAD]);
    assert!(
        s.api()
            .set_glitch_allowed("quick_reload", true)
            .expect("again")
            .is_empty()
    );
    assert_eq!(
        glitches(&hello(&mut s, addr(2))),
        [crate::protocol::GLITCH_QUICK_RELOAD]
    );
    assert_eq!(
        s.api().set_glitch_allowed("wallhack", true),
        Err(ApiError::UnknownGlitch)
    );
}

#[test]
fn a_forced_reload_needs_a_weapon_with_room_in_its_clip() {
    let (mut s, _, _) = strict_pair([1.0, 2.0, 3.0]);
    let nothing = Err(ApiError::NothingToReload(PlayerId(0)));
    assert_eq!(
        s.api().reload_weapon(PlayerId(9)).map(|_| ()),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert_eq!(s.api().reload_weapon(PlayerId(0)).map(|_| ()), nothing, "unarmed");
    s.api().give_weapon(PlayerId(0), 24, 20, true).expect("arm");
    assert_eq!(s.api().reload_weapon(PlayerId(0)).map(|_| ()), nothing, "a full clip");
    s.advance(shot_gap());
    s.handle(shot(1, 24), addr(1));
    assert!(matches!(
        s.api().reload_weapon(PlayerId(0)).expect("one round gone").packet,
        Outbound::ReloadWeapon { weapon_type: 24, .. }
    ));
    s.api().set_ammo(PlayerId(0), 24, 3, Some(3)).expect("ammo");
    assert_eq!(
        s.api().reload_weapon(PlayerId(0)).map(|_| ()),
        nothing,
        "every round is in the clip"
    );
}

#[test]
fn a_claim_of_running_does_not_make_a_standing_body_a_moving_one() {
    let (mut s, _, vic) = strict_pair([100.0, 100.0, 20.0]);
    s.api().give_weapon(PlayerId(0), KNIFE, 1, true).expect("knife");
    let yaw = 0.0; // the victim faces +y, the attacker stands behind it
    send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            weapon: KNIFE as u8,
            ducked: false,
            weapon_rev: 1,
            ..frame_at([100.0, 98.0, 20.0])
        },
    );
    send_frame(
        &mut s,
        addr(2),
        2,
        Frame {
            yaw,
            move_state: 7,
            ducked: false,
            ..frame_at([100.0, 100.0, 20.0])
        },
    );
    s.handle(
        Inbound::StealthKillRequest {
            event_id: 1,
            target_id: 1,
            target_token: gen_of(vic),
        },
        addr(1),
    );
    assert_eq!(drain!(s, StealthKill).len(), 1, "its feet say it stands");
}

#[test]
fn hits_that_take_nothing_flag_god_mode_and_hits_that_hurt_do_not() {
    let hits = |s: &mut Session, shooter: u32, target: u32| {
        for _ in 0..8 {
            s.note_hit(target, shooter, 30, ([100.0, 90.0, 20.0], [100.0, 100.0, 20.0]));
        }
        s.settle_hits(target, s.now() + Duration::from_secs(1));
    };
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 3, frame_at(ORIGIN));
    hits(&mut s, 0, 1);
    assert_eq!(suspicions(&mut s), vec![(1, "god_mode")]);

    // The same hits, on one who lost its health.
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    send_frame(
        &mut s,
        addr(2),
        3,
        Frame {
            hp: 100.0,
            ..frame_at(ORIGIN)
        },
    );
    send_frame(
        &mut s,
        addr(2),
        4,
        Frame {
            hp: 40.0,
            ..frame_at(ORIGIN)
        },
    );
    hits(&mut s, 0, 1);
    assert!(suspicions(&mut s).is_empty());

    // A ray that passes well off its path proves nothing, whatever the shooter claims.
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at([110.0, 100.0, 20.0]));
    send_frame(&mut s, addr(2), 3, frame_at([110.0, 100.0, 20.0]));
    hits(&mut s, 0, 1);
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_seated_or_teammate_victim_owes_no_loss() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    let team = s.api().add_team("t", 0, false).expect("team");
    s.api().set_player_team(PlayerId(0), Some(team)).expect("join");
    s.api().set_player_team(PlayerId(1), Some(team)).expect("join");
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([100.0, 90.0, 20.0], ORIGIN));
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn health_a_frame_gives_itself_is_cut_and_flagged_and_a_grant_is_not() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            hp: 40.0,
            ..frame_at(ORIGIN)
        },
    );
    send_frame(
        &mut s,
        addr(1),
        3,
        Frame {
            hp: 100.0,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(suspicions(&mut s), vec![(0, "god_mode")]);
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().health,
        40.0,
        "the frame's health is not believed"
    );

    // The mode heals it, and the frame that shows it is fine.
    s.api().set_health(PlayerId(0), 100.0).expect("heal");
    send_frame(
        &mut s,
        addr(1),
        4,
        Frame {
            hp: 100.0,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().health, 100.0);
}

#[test]
fn a_vehicle_is_judged_where_the_shooter_saw_it() {
    let flagged = |rtt: Duration| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        let vid = infernus_at(&mut s, ORIGIN);
        s.api()
            .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
            .expect("driver");
        s.set_rtt_for_test(&addr(2), rtt);
        // It went 20 m along x since the shooter's view of it.
        let ahead = [ORIGIN[0] + 20.0, ORIGIN[1], ORIGIN[2]];
        s.set_vehicle_path_for_test(vid, &[(MS(400), ORIGIN, yawed(0.0)), (MS(0), ahead, yawed(0.0))]);
        for _ in 0..8 {
            s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
        }
        s.settle_quiet_hits(s.now() + Duration::from_secs(2));
        suspicions(&mut s) == vec![(0, "vehicle_god_mode")]
    };
    assert!(flagged(MS(400)), "rays through where it stood for them");
    assert!(!flagged(Duration::ZERO), "rays where it is no more");
}

#[test]
fn a_vehicle_let_go_is_judged_where_it_was_held_not_on_its_path_from_before() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let ahead = [ORIGIN[0] + 20.0, ORIGIN[1], ORIGIN[2]];
    let vid = infernus_at(&mut s, ahead);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    s.set_rtt_for_test(&addr(2), MS(400));
    s.set_vehicle_path_for_test(vid, &[(MS(400), ORIGIN, yawed(0.0)), (MS(0), ahead, yawed(0.0))]);
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("frozen");
    s.api().set_vehicle_frozen(VehicleId(vid), false).expect("let go");
    // Rays through where its path stood a round trip ago, before the hold.
    for _ in 0..8 {
        s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn shots_on_a_vehicle_that_loses_no_health_flag_its_controller() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    for _ in 0..8 {
        s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    assert!(
        suspicions(&mut s).is_empty(),
        "its frames with the loss are still on their way"
    );
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert_eq!(suspicions(&mut s), vec![(0, "vehicle_god_mode")]);
    vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state(ORIGIN));

    // A ray well off the vehicle proves nothing.
    let off = (
        [ORIGIN[0] + 50.0, ORIGIN[1], ORIGIN[2]],
        [ORIGIN[0] + 50.0, ORIGIN[1] + 5.0, ORIGIN[2]],
    );
    for _ in 0..8 {
        s.note_vehicle_hit(vid, 1, 30, off);
    }
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty());

    // A vehicle the game itself keeps from bullets owes nothing.
    let (mut s, _, _) = strict_pair(ORIGIN);
    let rhino = s.api().add_vehicle(crate::sdk::VehicleSpec {
        model: 432,
        pos: ORIGIN,
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    });
    let rhino = rhino.expect("rhino").0;
    s.api().put_player_in_vehicle(PlayerId(0), rhino, 0).expect("driver");
    for _ in 0..8 {
        s.note_vehicle_hit(rhino.0, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn shots_on_a_damage_proof_vehicle_flag_nobody_until_its_removal_settles() {
    use crate::damage_proof::DAMAGE_PROOF_ACK_GRACE;
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let volley = |s: &mut Session| {
        for _ in 0..8 {
            s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
        }
        s.settle_quiet_hits(s.now() + Duration::from_secs(2));
        suspicions(s)
    };
    s.api()
        .set_vehicle_damage_proof(VehicleId(vid), true)
        .expect("damage-proof");
    assert!(volley(&mut s).is_empty(), "its copy holds it whole");

    // Its controller's copy holds it whole until the removal arrives, and a hit already on its way past that.
    s.api().set_vehicle_damage_proof(VehicleId(vid), false).expect("off");
    assert!(volley(&mut s).is_empty(), "not acknowledged");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert!(volley(&mut s).is_empty(), "just acknowledged");
    s.advance(DAMAGE_PROOF_ACK_GRACE);
    assert_eq!(volley(&mut s), vec![(0, "vehicle_god_mode")]);
}

#[test]
fn a_new_life_counts_from_its_first_frame_and_corpse_frames_count_for_nothing() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    kill(&mut s, addr(1));
    let spawn = crate::spawn::SpawnPoint {
        pos: ORIGIN,
        heading: 0.0,
        interior: 0,
    };
    s.grant_respawn_for_test(&addr(1), spawn);
    // A corpse frame of the old life, then the first frame of the new one: neither is judged.
    let corpse = Frame {
        alive: false,
        hp: 0.0,
        ..frame_at(ORIGIN)
    };
    send_frame(&mut s, addr(1), 1, corpse);
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            hp: 200.0,
            armor: 200.0,
            ..frame_at(ORIGIN)
        },
    );
    let v = s.api().player(PlayerId(0)).unwrap();
    assert_eq!((v.health, v.armor), (100.0, 0.0));
    assert!(suspicions(&mut s).is_empty());
    // From the next one on the life is counted.
    send_frame(
        &mut s,
        addr(1),
        3,
        Frame {
            hp: 200.0,
            armor: 200.0,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(suspicions(&mut s), vec![(0, "god_mode")]);
}

#[test]
fn a_frame_claiming_its_own_death_is_held_like_any_other() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    let far = [ORIGIN[0] + 1000.0, ORIGIN[1], ORIGIN[2]];
    let sends = send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            alive: false,
            hp: 200.0,
            ..frame_at(far)
        },
    );
    let pos = relayed_pos(&sends).expect("relayed");
    assert!(pos[0] < ORIGIN[0] + 50.0, "{pos:?}");
    assert_eq!(suspicions(&mut s), vec![(0, "teleport"), (0, "god_mode")]);
}

#[test]
fn a_set_vital_is_the_count_up_and_down_and_old_frames_do_not_touch_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    // Up: a frame from before the client took it does not take it back.
    s.api().set_health(PlayerId(0), 150.0).expect("set");
    send_frame(&mut s, addr(1), 2, frame_at(ORIGIN));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().health, 150.0);
    send_frame(
        &mut s,
        addr(1),
        3,
        Frame {
            hp: 150.0,
            vital_rev: 1,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().health, 150.0);
    assert!(suspicions(&mut s).is_empty());
    // Down: a client that ignores it stays held, and is flagged once its frames echo the command.
    s.api().set_health(PlayerId(0), 40.0).expect("set");
    send_frame(
        &mut s,
        addr(1),
        4,
        Frame {
            hp: 150.0,
            vital_rev: 1,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().health, 40.0);
    assert!(suspicions(&mut s).is_empty());
    send_frame(
        &mut s,
        addr(1),
        5,
        Frame {
            hp: 150.0,
            vital_rev: 2,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().health, 40.0);
    assert_eq!(suspicions(&mut s), vec![(0, "god_mode")]);
}

#[test]
fn a_grant_adds_to_the_ceiling_only_what_it_gives() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            hp: 20.0,
            ..frame_at(ORIGIN)
        },
    );
    s.api().add_health(PlayerId(0), 25.0, 100.0).expect("grant");
    send_frame(
        &mut s,
        addr(1),
        3,
        Frame {
            hp: 100.0,
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().health, 45.0);
}

// A report of `victim` (addr 2 of a strict pair) taking its vitals from `before` to `after` at vital revision `rev`:
// a punch of player 0 (`atk`), or environmental damage of `cause` without one.
fn vitals_report(seq: u32, atk: Option<u64>, cause: u32, before: (f32, f32), after: (f32, f32), rev: u16) -> Inbound {
    Inbound::DamageReport(DamageReportBody {
        damage_seq: seq,
        attacker_id: atk.map_or(NO_PLAYER, |_| 0),
        attacker_token: atk.map_or(0, gen_of),
        shot_order: 0,
        weapon: atk.map_or(cause, |_| 0),
        body_part: 3,
        requested_damage: before.0 - after.0 + before.1 - after.1,
        applied_hp_delta: after.0 - before.0,
        applied_armor_delta: after.1 - before.1,
        hp_after: after.0,
        armor_after: after.1,
        vital_rev: rev,
        attacker_kind: 0,
    })
}

// A frame of the strict pair's victim showing `hp`, at vital revision `rev`, past report `seq`.
fn vitals_frame(hp: f32, rev: u16, seq: u32) -> Frame {
    Frame {
        hp,
        vital_rev: rev,
        damage_seq: seq,
        ..frame_at(ORIGIN)
    }
}

fn health_of(s: &mut Session, id: u32) -> f32 {
    s.api().player(PlayerId(id)).expect("connected").health
}

fn set_healths_to(sends: &[Send], to: SocketAddr) -> Vec<f32> {
    sends
        .iter()
        .filter(|snd| snd.to == vec![to])
        .filter_map(|snd| match snd.packet {
            Outbound::SetHealth { value, .. } => Some(value),
            _ => None,
        })
        .collect()
}

fn wasted_poses(sends: &[Send]) -> Vec<(SocketAddr, u32, (u8, u16, u16))> {
    sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerWasted {
                id,
                weapon,
                anim_group,
                anim,
                ..
            } => Some((snd.to[0], id, (weapon, anim_group, anim))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_victim_that_reports_its_hits_but_holds_its_health_dies_by_the_count() {
    let (mut s, a, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    // Three falls and a punch, each at once: the count drops with them, the frames stay full like a trainer's.
    for (seq, cause) in [(1, 54), (2, 53), (3, 37)] {
        let hp = 100.0 - 25.0 * seq as f32;
        s.handle(vitals_report(seq, None, cause, (hp + 25.0, 0.0), (hp, 0.0), 0), addr(2));
        send_frame(&mut s, addr(2), seq + 1, vitals_frame(100.0, 0, seq));
        assert_eq!(health_of(&mut s, 1), hp);
    }
    s.handle(vitals_report(4, Some(a), 0, (25.0, 0.0), (0.0, 0.0), 0), addr(2));
    let sends = send_frame(&mut s, addr(2), 5, vitals_frame(100.0, 0, 4));
    assert_eq!(health_of(&mut s, 1), 0.0);
    let relayed = sends
        .iter()
        .find_map(|snd| match snd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame),
            _ => None,
        })
        .expect("relayed");
    assert!(
        relayed.alive && relayed.hp == 1.0,
        "alive until the death commits: {relayed:?}"
    );
    assert!(
        s.api().set_health(PlayerId(1), 100.0).is_err(),
        "a life counted out takes no heal"
    );
    assert!(drain!(s, Death).is_empty(), "the victim has its chance to report");

    s.advance(Duration::from_secs(5));
    let sends = s.commit_due_deaths();
    assert_eq!(set_healths_to(&sends, addr(2)), vec![0.0]);
    assert_eq!(wasted_poses(&sends), vec![(addr(1), 1, DEFAULT_DEATH_POSE)]);
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!((deaths[0].player, deaths[0].killer), (PlayerId(1), Some(PlayerId(0))));
    assert!(!s.api().player(PlayerId(1)).unwrap().alive);
    // Its frames lie dead from here, and a late report of its own death commits nothing more.
    let sends = send_frame(&mut s, addr(2), 6, vitals_frame(100.0, 0, 4));
    assert!(!relayed_frame_of(&sends, 1).alive);
    kill(&mut s, addr(2));
    assert!(drain!(s, Death).is_empty());
    s.advance(Duration::from_secs(10));
    assert!(s.commit_due_deaths().is_empty());
}

// The relayed frame of player `id`.
fn relayed_frame_of(sends: &[Send], id: u32) -> Frame {
    sends
        .iter()
        .find_map(|snd| match snd.packet {
            Outbound::RemotePlayerSync { id: i, frame, .. } if i == id => Some(frame),
            _ => None,
        })
        .expect("frame relayed")
}

#[test]
fn a_death_reported_in_time_is_the_victims_own() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.handle(vitals_report(1, None, 54, (100.0, 0.0), (0.0, 0.0), 0), addr(2));
    assert_eq!(health_of(&mut s, 1), 0.0);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: 0,
            anim: 17,
        },
        addr(2),
    );
    assert_eq!(drain!(s, Death).len(), 1);
    s.advance(Duration::from_secs(5));
    let sends = s.commit_due_deaths();
    assert!(sends.is_empty(), "no SetHealth(0), no second death: {sends:?}");
    assert!(drain!(s, Death).is_empty());
}

#[test]
fn a_frame_ahead_of_its_report_waits_for_it_and_the_loss_counts_once() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let sends = send_frame(&mut s, addr(2), 2, vitals_frame(75.0, 0, 1));
    assert_eq!(health_of(&mut s, 1), 100.0, "the frame waits for report 1");
    assert_eq!(relayed_frame_of(&sends, 1).hp, 100.0);
    s.handle(vitals_report(1, None, 54, (100.0, 0.0), (75.0, 0.0), 0), addr(2));
    assert_eq!(health_of(&mut s, 1), 75.0);
    send_frame(&mut s, addr(2), 3, vitals_frame(75.0, 0, 1));
    assert_eq!(health_of(&mut s, 1), 75.0);
}

#[test]
fn a_frame_whose_report_is_lost_counts_after_the_wait() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(2), 2, vitals_frame(75.0, 0, 1));
    s.commit_due_deaths();
    assert_eq!(health_of(&mut s, 1), 100.0);
    s.advance(crate::vitals::REPORT_WAIT);
    s.commit_due_deaths();
    assert_eq!(health_of(&mut s, 1), 75.0);
}

#[test]
fn frames_that_claim_reports_never_sent_count_after_the_wait_all_the_same() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    for seq in 2..20 {
        send_frame(&mut s, addr(2), seq, vitals_frame(30.0, 0, 1000 + seq));
    }
    assert_eq!(health_of(&mut s, 1), 100.0);
    s.advance(crate::vitals::REPORT_WAIT);
    s.commit_due_deaths();
    assert_eq!(
        health_of(&mut s, 1),
        30.0,
        "the first frame's clock, not the last one's"
    );
}

#[test]
fn a_report_from_before_a_heal_only_names_the_attacker() {
    let (mut s, a, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(2), 2, vitals_frame(60.0, 0, 0));
    s.api().set_health(PlayerId(1), 150.0).expect("heal");
    // Made before the heal reached the client, here after it.
    s.handle(vitals_report(1, Some(a), 0, (60.0, 0.0), (40.0, 0.0), 0), addr(2));
    assert_eq!(health_of(&mut s, 1), 150.0);
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1, "still the attacker's hit");
    // Once the client echoes the heal, its reports count again.
    send_frame(&mut s, addr(2), 3, vitals_frame(150.0, 1, 1));
    s.handle(env_report_at(2, 54, (150.0, 0.0), (120.0, 0.0), 1), addr(2));
    assert_eq!(health_of(&mut s, 1), 120.0);
}

fn env_report_at(seq: u32, cause: u32, before: (f32, f32), after: (f32, f32), rev: u16) -> Inbound {
    vitals_report(seq, None, cause, before, after, rev)
}

#[test]
fn a_report_echoing_a_revision_never_sent_is_dropped() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.handle(vitals_report(1, None, 54, (100.0, 0.0), (75.0, 0.0), 5), addr(2));
    assert!(drain!(s, Damage).is_empty());
    assert_eq!(health_of(&mut s, 1), 100.0);
    // The next honest one is taken.
    s.handle(vitals_report(2, None, 54, (100.0, 0.0), (75.0, 0.0), 0), addr(2));
    assert_eq!(health_of(&mut s, 1), 75.0);
}

#[test]
fn the_same_loss_from_a_report_and_its_frame_is_taken_once() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.handle(vitals_report(1, None, 54, (100.0, 0.0), (60.0, 0.0), 0), addr(2));
    send_frame(&mut s, addr(2), 2, vitals_frame(60.0, 0, 1));
    // A retransmit of the report does nothing either.
    s.handle(vitals_report(1, None, 54, (100.0, 0.0), (60.0, 0.0), 0), addr(2));
    assert_eq!(health_of(&mut s, 1), 60.0);
}

#[test]
fn a_silent_victim_set_to_zero_dies_by_the_server() {
    let (mut s, _, b) = strict_pair(ORIGIN);
    s.api().set_health(PlayerId(1), 0.0).expect("kill");
    assert!(s.api().add_armor(PlayerId(1), 10.0, 100.0).is_err(), "counted out");
    assert!(s.commit_due_deaths().is_empty(), "not before the deadline");
    s.advance(Duration::from_secs(5));
    let sends = s.commit_due_deaths();
    assert_eq!(set_healths_to(&sends, addr(2)), vec![0.0]);
    let deaths = drain!(s, Death);
    assert_eq!((deaths.len(), deaths[0].killer), (1, None));
    let _ = b;
}

#[test]
fn a_player_who_leaves_while_counted_dead_dies_first() {
    let (mut s, a, _) = strict_pair(ORIGIN);
    s.handle(vitals_report(1, Some(a), 0, (100.0, 0.0), (0.0, 0.0), 0), addr(2));
    s.closed(addr(2));
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!((deaths[0].player, deaths[0].killer), (PlayerId(1), Some(PlayerId(0))));
    // One who leaves alive leaves no death.
    s.closed(addr(1));
    assert!(drain!(s, Death).is_empty());
}

#[test]
fn a_vehicle_explosion_kills_those_inside_however_fast_they_get_out() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    assert!(s.api().set_health(PlayerId(1), 100.0).is_err(), "counted out");
    // Out at once: a client answers the explosion faster than any exit in flight would need.
    s.handle(
        Inbound::VehicleExit {
            event_id: 3,
            vehicle_id: vid,
        },
        addr(2),
    );
    // Past the wait for its own report, within the vehicle kill's window.
    s.advance(Duration::from_secs(2));
    let sends = s.commit_due_deaths();
    assert_eq!(set_healths_to(&sends, addr(2)), vec![0.0]);
    let deaths = drain!(s, Death);
    assert_eq!(
        (deaths[0].killer, deaths[0].weapon),
        (Some(PlayerId(0)), 51),
        "the killer stays named"
    );
}

#[test]
fn of_two_counted_deaths_the_earlier_stands() {
    let (mut s, _, vic) = strict_pair(ORIGIN);
    let behind = [ORIGIN[0], ORIGIN[1] - 1.0, ORIGIN[2]];
    send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            hp: 100.0,
            ..stealth_frame(behind, 0.0)
        },
    );
    send_frame(
        &mut s,
        addr(2),
        2,
        Frame {
            hp: 100.0,
            ..stealth_frame(ORIGIN, 0.0)
        },
    );
    s.api().give_weapon(PlayerId(0), 4, 1, true).expect("arm the knife");
    let kill = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert!(
        kill.iter()
            .any(|snd| matches!(snd.packet, Outbound::RemoteStealthKill { .. })),
        "the kill is on"
    );
    // Brought to 0 during the kill's animation: the health count's deadline, not the kill's.
    s.handle(
        Inbound::DamageReport(DamageReportBody {
            damage_seq: 1,
            attacker_id: NO_PLAYER,
            attacker_token: 0,
            shot_order: 0,
            weapon: 54,
            body_part: 3,
            requested_damage: 100.0,
            applied_hp_delta: -100.0,
            applied_armor_delta: 0.0,
            hp_after: 0.0,
            armor_after: 0.0,
            vital_rev: 0,
            attacker_kind: 0,
        }),
        addr(2),
    );
    assert_eq!(s.api().player(PlayerId(1)).unwrap().health, 0.0);
    s.advance(Duration::from_secs(5));
    let sends = s.commit_due_deaths();
    assert_eq!(set_healths_to(&sends, addr(2)), vec![0.0]);
}

#[test]
fn a_teammate_spared_by_friendly_fire_is_not_counted_dead_in_a_vehicle_that_blew_up() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    one_team(&mut s, &[0, 1], false);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    s.advance(Duration::from_secs(5));
    assert!(s.commit_due_deaths().is_empty());
}

#[test]
fn a_stealth_kill_the_victim_never_plays_dies_by_the_server_with_its_killer() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    s.advance(Duration::from_secs(5));
    assert!(s.commit_due_deaths().is_empty(), "its animation takes a while");
    // Past the kill's death delay and the wait for the victim's report, while the kill still holds its victim.
    s.advance(Duration::from_secs(7));
    let sends = s.commit_due_deaths();
    assert_eq!(set_healths_to(&sends, addr(2)), vec![0.0]);
    assert_eq!(wasted_poses(&sends), vec![(addr(1), 1, (4, 87, 352))]);
    let deaths = drain!(s, Death);
    assert_eq!((deaths[0].killer, deaths[0].weapon), (Some(PlayerId(0)), 4));
}

#[test]
fn a_stealth_kills_death_delay_follows_a_change_of_the_game_speed() {
    // 10 s of game time, of which 2 pass at the first speed, then the wait for the report.
    for (first, then, within, past) in [(2.0, 0.5, 15.0, 5.0), (0.5, 2.0, 3.5, 4.0)] {
        let mut s = session();
        let (_, vic) = stealth_pair(&mut s);
        set_speed(&mut s, first);
        handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
        s.advance(Duration::from_secs_f32(2.0 / first));
        set_speed(&mut s, then);
        s.advance(Duration::from_secs_f32(within));
        assert!(s.commit_due_deaths().is_empty(), "from {first} to {then}");
        s.advance(Duration::from_secs_f32(past));
        let sends = s.commit_due_deaths();
        assert_eq!(set_healths_to(&sends, addr(2)), vec![0.0], "from {first} to {then}");
    }
}

#[test]
fn a_respawn_waits_for_the_set_health_of_a_death_the_server_committed() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_health(PlayerId(1), 0.0).expect("kill");
    s.advance(Duration::from_secs(5));
    let sends = s.commit_due_deaths();
    let zero = sends
        .iter()
        .find_map(|snd| match snd.packet {
            Outbound::SetHealth { event_id, value, .. } if snd.to == vec![addr(2)] && value == 0.0 => Some(event_id),
            _ => None,
        })
        .expect("SetHealth(0)");
    let point = crate::spawn::SpawnPoint {
        pos: ORIGIN,
        heading: 0.0,
        interior: 0,
    };
    s.api()
        .set_respawn(PlayerId(1), Duration::ZERO, point)
        .expect("at once");
    let granted = |sends: &[Send]| {
        sends
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RespawnPlayer { .. }))
    };
    assert!(
        !granted(&s.handle(Inbound::RespawnRequest, addr(2))),
        "its zero is in flight"
    );
    s.handle(Inbound::ClientAck { ack: zero }, addr(2));
    assert!(granted(&s.handle(Inbound::RespawnRequest, addr(2))));
}

#[test]
fn a_report_of_the_last_life_counts_for_nothing_in_the_next() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    kill(&mut s, addr(2));
    let spawn = crate::spawn::SpawnPoint {
        pos: ORIGIN,
        heading: 0.0,
        interior: 0,
    };
    s.grant_respawn_for_test(&addr(2), spawn);
    // The first frame of the new life: the client had sent reports up to 5.
    send_frame(&mut s, addr(2), 2, vitals_frame(100.0, 0, 5));
    s.handle(vitals_report(3, None, 54, (100.0, 0.0), (60.0, 0.0), 0), addr(2));
    assert!(drain!(s, Damage).is_empty(), "late, of the old life");
    assert_eq!(health_of(&mut s, 1), 100.0);
    s.handle(vitals_report(6, None, 54, (100.0, 0.0), (60.0, 0.0), 0), addr(2));
    assert_eq!(health_of(&mut s, 1), 60.0);
}

#[test]
fn the_relay_carries_no_vital_echoes() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let sends = send_frame(&mut s, addr(1), 1, vitals_frame(100.0, 3, 9));
    let relayed = relayed_frame_of(&sends, 0);
    assert_eq!((relayed.vital_rev, relayed.damage_seq), (0, 0));
}

#[test]
fn a_relayed_velocity_is_one_a_game_can_take() {
    let relayed_vel = |sends: &[Send]| {
        sends
            .iter()
            .find_map(|snd| match snd.packet {
                Outbound::RemotePlayerSync { frame, .. } => Some(frame.vel),
                _ => None,
            })
            .expect("relayed")
    };
    let (mut s, _, _) = strict_pair(ORIGIN);
    let sends = send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            vel: [1e6, 0.0, 0.0],
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(relayed_vel(&sends), [5.0, 0.0, 0.0]);
    let sends = send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            vel: [3e19, 0.0, 0.0],
            ..frame_at(ORIGIN)
        },
    );
    assert_eq!(relayed_vel(&sends), [0.0; 3]);
}

#[test]
fn a_fast_weapon_and_a_silent_victim_do_not_escape_their_hits() {
    // A burst far past the queue: the oldest stay to be judged.
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    for _ in 0..100 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert_eq!(suspicions(&mut s), vec![(1, "god_mode")]);

    // No frames at all: judged against where it last was.
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_quiet_hits(s.now());
    assert!(suspicions(&mut s).is_empty(), "not yet");
    s.settle_quiet_hits(s.now() + Duration::from_secs(4));
    let flagged = drain!(s, Suspicion);
    assert_eq!(
        (flagged[0].player.0, flagged[0].class.name(), flagged[0].witnesses),
        (1, "god_mode", 1)
    );
}

#[test]
fn a_victim_that_died_of_its_hits_is_not_flagged_for_them() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    kill(&mut s, addr(2));
    s.settle_quiet_hits(s.now() + Duration::from_secs(4));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_new_driver_does_not_answer_for_shots_at_the_last_one() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    for _ in 0..8 {
        s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("new driver");
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn what_the_server_took_pays_for_no_hit() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    s.api().set_health(PlayerId(1), 40.0).expect("set");
    send_frame(&mut s, addr(2), 3, frame_at(ORIGIN));
    send_frame(
        &mut s,
        addr(2),
        4,
        Frame {
            hp: 40.0,
            ..frame_at(ORIGIN)
        },
    );
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert_eq!(suspicions(&mut s), vec![(1, "god_mode")]);
}

#[test]
fn a_reused_id_answers_for_nothing_of_its_old_owner() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state(ORIGIN));
    for _ in 0..8 {
        s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.closed(addr(1));
    join(&mut s, addr(3));
    s.place_for_test(&addr(3), ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("the same id, a new driver");
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_vehicle_held_by_its_link_keeps_no_hidden_position() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let tractor = vehicle_of(&mut s, 403, ORIGIN);
    let trailer = vehicle_of(&mut s, 435, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(tractor), 0)
        .expect("driver");
    s.api()
        .attach_trailer(VehicleId(trailer), VehicleId(tractor))
        .expect("hitch");
    let east = [ORIGIN[0] + 1000.0, ORIGIN[1], ORIGIN[2]];
    let west = [ORIGIN[0] - 1000.0, ORIGIN[1], ORIGIN[2]];
    vehicle_frame_seq(&mut s, addr(1), trailer, 1, driving_state(west));
    vehicle_frame_seq(&mut s, addr(1), tractor, 2, driving_state(east));
    vehicle_frame_seq(&mut s, addr(1), trailer, 3, driving_state(west));
    let held = s.api().vehicle(VehicleId(trailer)).expect("trailer").pos;
    let parent = s.api().vehicle(VehicleId(tractor)).expect("tractor").pos;
    assert!(held[0] > parent[0] - 46.0, "{held:?} {parent:?}");
    assert_eq!(s.vehicle_mover_pos_for_test(trailer), held);
}

#[test]
fn a_vehicle_taken_elsewhere_takes_its_occupants_paths_with_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    let far = [ORIGIN[0] + 2000.0, ORIGIN[1], ORIGIN[2]];
    s.api().set_vehicle_position(VehicleId(vid), far).expect("moved");
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    // A frame sent before the client took any of it: held at the target, no flag.
    send_frame(&mut s, addr(1), 2, frame_at(ORIGIN));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, far);
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn every_live_satchel_keeps_its_origin() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    assert_eq!(s.satchel_origins_for_test(&addr(1), 32), 32);
    assert_eq!(s.satchel_origins_for_test(&addr(1), 1), 32, "bounded all the same");
}

#[test]
fn a_victim_not_shown_its_shooter_owes_no_loss() {
    let (mut s, a, _) = strict_pair(ORIGIN);
    s.api()
        .teleport(PlayerId(0), [ORIGIN[0] + 2000.0, ORIGIN[1], ORIGIN[2]], 0.0, 0)
        .expect("moved");
    s.tick();
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    let _ = a;
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_short_camera_vector_goes_out_as_a_unit_one() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let sends = send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            cam: [0.0, 0.001, 0.0],
            ..frame_at(ORIGIN)
        },
    );
    let cam = sends
        .iter()
        .find_map(|snd| match snd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame.cam),
            _ => None,
        })
        .expect("relayed");
    assert!((cam[1] - 1.0).abs() < 1e-5, "{cam:?}");
}

#[test]
fn a_shot_from_before_a_weapon_properties_change_owes_no_loss() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_POOR};
    let mut s = session();
    let (_, vic) = combat_pair(&mut s);
    let Inbound::WeaponShot { end, .. } = shot(1, 24) else {
        unreachable!()
    };
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: end,
                ..test_frame()
            },
        },
        addr(2),
    );
    s.place_for_test(&addr(2), end);
    s.tick();
    let old = s.api().weapon_properties_rev();
    s.api()
        .set_weapon_property(24, WEAPON_SKILL_POOR, WEAPON_PROPERTY_DAMAGE, Some(5.0))
        .expect("damage");
    let hit_at = |order: u32, rev: u16| {
        let Inbound::WeaponShot { weapon, start, end, .. } = shot_at(order, 24, rev) else {
            unreachable!()
        };
        Inbound::WeaponShot {
            order,
            weapon,
            start,
            end,
            props_rev: rev,
            hit: ShotHit::Player {
                id: 1,
                token: gen_of(vic),
            },
        }
    };
    assert_eq!(
        s.handle(hit_at(1, old), addr(1)).len(),
        1,
        "the replaced one in its grace"
    );
    assert_eq!(s.pending_hits_for_test(&addr(2)), 0);
    s.advance(shot_gap());
    let current = s.api().weapon_properties_rev();
    assert_eq!(s.handle(hit_at(2, current), addr(1)).len(), 1);
    assert_eq!(s.pending_hits_for_test(&addr(2)), 1);
}

// A strict pair with the victim's frames in, and eight sure hits on it.
fn victim_with_hits(s: &mut Session) {
    send_frame(s, addr(1), 100, frame_at(ORIGIN));
    send_frame(s, addr(2), 100, frame_at(ORIGIN));
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
}

// The deagle ray of the attacker of a combat pair, ending at `end`.
fn shot_to(order: u32, end: [f32; 3]) -> Inbound {
    Inbound::WeaponShot {
        order,
        weapon: 24,
        start: [1.0, 2.0, 3.0],
        end,
        props_rev: 0,
        hit: ShotHit::None,
    }
}

const MS: fn(u64) -> Duration = Duration::from_millis;

// A combat pair whose victim has run along x at y = 10.
fn running_victim(xs: &[(u64, f32)]) -> (Session, u64, u64) {
    let mut s = session();
    let (atk, vic) = combat_pair(&mut s);
    s.place_for_test(&addr(2), [xs[0].1, 10.0, 3.0]);
    let path: Vec<(Duration, [f32; 3])> = xs.iter().map(|&(ago, x)| (MS(ago), [x, 10.0, 3.0])).collect();
    s.set_path_for_test(&addr(2), &path);
    (s, atk, vic)
}

// The rewind of the only relay of a shot or volley, to its only recipient.
fn relayed_shot_rewind(sends: &[Send]) -> Option<ShotRewind> {
    assert_eq!(sends.len(), 1, "{sends:?}");
    assert_eq!(sends[0].to, vec![addr(2)]);
    match sends[0].packet {
        Outbound::RemoteWeaponShot { rewind, .. } | Outbound::RemoteVehicleShot { rewind, .. } => rewind,
        ref other => panic!("{other:?}"),
    }
}

// Where the only recipient of a shot stood on foot for it.
fn relayed_rewind(sends: &[Send]) -> Option<[f32; 3]> {
    relayed_shot_rewind(sends).map(|rewind| match rewind {
        ShotRewind::Body(pos) => pos,
        other => panic!("{other:?}"),
    })
}

// Turned `yaw` radians about z, as `VehicleState.rot`.
fn yawed(yaw: f32) -> [f32; 4] {
    [0.0, 0.0, (yaw / 2.0).sin(), (yaw / 2.0).cos()]
}

// A running pair whose victim (id 1) drives a vehicle that went along x at y = 10, turning from yaw 0 to 1.
fn driving_victim(xs: [(u64, f32); 2]) -> (Session, u64, u32) {
    let (mut s, atk, _) = running_victim(&[(0, xs[1].1)]);
    s.set_rtt_for_test(&addr(1), MS(200));
    let vid = infernus_at(&mut s, [xs[1].1, 10.0, 3.0]);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("seated");
    s.set_vehicle_path_for_test(
        vid,
        &[
            (MS(xs[0].0), [xs[0].1, 10.0, 3.0], yawed(0.0)),
            (MS(xs[1].0), [xs[1].1, 10.0, 3.0], yawed(1.0)),
        ],
    );
    (s, atk, vid)
}

#[test]
fn a_shot_tells_its_recipient_where_it_stood_a_round_trip_of_the_shooter_ago() {
    let (mut s, _, _) = running_victim(&[(400, 4.0), (200, 6.0), (0, 8.0)]);
    s.set_rtt_for_test(&addr(1), MS(200));
    let sends = s.handle(shot_to(1, [6.0, 10.0, 3.0]), addr(1));
    let at = relayed_rewind(&sends).expect("near the ray");
    assert!((5.9..=6.5).contains(&at[0]), "{at:?}");
}

#[test]
fn a_shooter_holding_back_its_acks_rewinds_no_further_than_the_cap() {
    let (mut s, _, _) = running_victim(&[(800, 0.0), (400, 4.0), (0, 8.0)]);
    s.set_rtt_for_test(&addr(1), Duration::from_secs(2));
    let sends = s.handle(shot_to(1, [4.0, 10.0, 3.0]), addr(1));
    let at = relayed_rewind(&sends).expect("near the ray");
    assert!((3.9..=4.5).contains(&at[0]), "{at:?}");
}

#[test]
fn a_shooter_not_measured_yet_gets_no_rewind_to_speak_of() {
    let (mut s, _, _) = running_victim(&[(100, 6.0), (0, 8.0)]);
    let sends = s.handle(shot_to(1, [8.0, 10.0, 3.0]), addr(1));
    let at = relayed_rewind(&sends).expect("near the ray");
    assert!((7.9..=8.5).contains(&at[0]), "{at:?}");
}

#[test]
fn a_ray_far_from_where_the_recipient_stood_rewinds_nothing() {
    let (mut s, _, _) = running_victim(&[(200, 6.0), (0, 8.0)]);
    s.set_rtt_for_test(&addr(1), MS(200));
    // Through where it stands now, past the reach of where it stood.
    let (mut far, _, _) = running_victim(&[(200, 0.0), (0, 40.0)]);
    far.set_rtt_for_test(&addr(1), MS(200));
    assert_eq!(
        relayed_rewind(&far.handle(shot_to(1, [40.0, 10.0, 3.0]), addr(1))),
        None
    );
    // Clear of it either way, by more than the replay's extension of the ray.
    assert_eq!(relayed_rewind(&s.handle(shot_to(1, [1.0, -40.0, 3.0]), addr(1))), None);
}

#[test]
fn a_recipient_on_its_way_to_a_warp_does_not_stand_back() {
    let (mut s, _, _) = running_victim(&[(200, 6.0), (0, 8.0)]);
    s.set_rtt_for_test(&addr(1), MS(200));
    s.enable_strict_checks();
    s.api().teleport(PlayerId(1), [6.0, 10.0, 3.0], 0.0, 0).expect("moved");
    s.set_path_for_test(&addr(2), &[(MS(200), [6.0, 10.0, 3.0]), (MS(0), [8.0, 10.0, 3.0])]);
    assert_eq!(relayed_rewind(&s.handle(shot_to(1, [6.0, 10.0, 3.0]), addr(1))), None);
}

#[test]
fn a_seated_recipient_stands_back_with_its_vehicle_where_the_shooter_saw_it() {
    let (mut s, _, vid) = driving_victim([(400, 0.0), (0, 20.0)]);
    let sends = s.handle(shot_to(1, [10.0, 10.0, 3.0]), addr(1));
    let Some(ShotRewind::Vehicle { id, epoch, pos, rot }) = relayed_shot_rewind(&sends) else {
        panic!("{sends:?}");
    };
    assert_eq!((id, epoch), (vid, 0));
    assert!((9.5..=10.5).contains(&pos[0]), "{pos:?}");
    // Half way round, the shorter way.
    let half = yawed(0.5);
    let dot: f32 = (0..4).map(|i| rot[i] * half[i]).sum();
    assert!(dot > 0.999, "{rot:?}");
}

#[test]
fn a_vehicle_does_not_stand_back_far_from_the_ray_frozen_or_with_the_shooter_in_it() {
    let (mut s, _, _) = driving_victim([(400, 60.0), (0, 80.0)]);
    assert_eq!(
        relayed_shot_rewind(&s.handle(shot_to(1, [-40.0, 2.0, 3.0]), addr(1))),
        None,
        "past the reach of where it stood"
    );
    let (mut s, _, vid) = driving_victim([(400, 0.0), (0, 20.0)]);
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("frozen");
    assert_eq!(
        relayed_shot_rewind(&s.handle(shot_to(1, [10.0, 10.0, 3.0]), addr(1))),
        None,
        "held where it stands"
    );

    let (mut s, _, vid) = driving_victim([(400, 0.0), (0, 20.0)]);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("the shooter rides along");
    assert_eq!(
        relayed_shot_rewind(&s.handle(shot_to(1, [10.0, 10.0, 3.0]), addr(1))),
        None
    );
}

#[test]
fn a_vehicle_put_somewhere_by_the_gamemode_stands_back_no_further_than_there() {
    let (mut s, _, vid) = driving_victim([(400, 0.0), (0, 20.0)]);
    s.api()
        .set_vehicle_position(VehicleId(vid), [30.0, 10.0, 3.0])
        .expect("moved");
    let Some(ShotRewind::Vehicle { pos, .. }) = relayed_shot_rewind(&s.handle(shot_to(1, [30.0, 10.0, 3.0]), addr(1)))
    else {
        panic!("near the ray");
    };
    assert_eq!(pos, [30.0, 10.0, 3.0]);
}

#[test]
fn a_vehicle_let_go_stands_back_no_further_than_where_it_was_held() {
    let (mut s, _, vid) = driving_victim([(400, 0.0), (0, 20.0)]);
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("frozen");
    s.api().set_vehicle_frozen(VehicleId(vid), false).expect("let go");
    // No frame since: neither the path from before the hold nor its run on past the last frame.
    let Some(ShotRewind::Vehicle { pos, .. }) = relayed_shot_rewind(&s.handle(shot_to(1, [20.0, 10.0, 3.0]), addr(1)))
    else {
        panic!("near the ray");
    };
    assert_eq!(pos, [20.0, 10.0, 3.0]);
}

#[test]
fn a_gun_volley_tells_a_running_recipient_where_it_stood_and_a_cannon_shell_does_not() {
    let volley_rewind = |model: u16| {
        let mut s = session();
        let (_, _) = combat_pair(&mut s);
        s.set_rtt_for_test(&addr(1), MS(200));
        let vid = armed_vehicle(&mut s, model);
        s.place_for_test(&addr(2), [14.0, 2.0, 3.0]);
        s.set_path_for_test(&addr(2), &[(MS(400), [6.0, 2.0, 3.0]), (MS(0), [14.0, 2.0, 3.0])]);
        relayed_rewind(&s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)))
    };
    let at = volley_rewind(425).expect("near the Hunter's ray");
    assert!((9.5..=10.5).contains(&at[0]), "{at:?}");
    assert_eq!(volley_rewind(432), None, "the Rhino's shell bursts where it lands");
}

#[test]
fn a_report_credits_a_ray_through_where_the_victim_stood_for_it() {
    // The ray passed 10 m behind the body by the time it reached the server.
    let credited = |rtt: Option<Duration>| {
        let (mut s, atk, _) = running_victim(&[(300, 4.0), (0, 14.0)]);
        if let Some(rtt) = rtt {
            s.set_rtt_for_test(&addr(1), rtt);
        }
        s.handle(shot_to(1, [4.0, 10.0, 3.0]), addr(1));
        s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
        s.last_damage_seq(&addr(2)) == 1
    };
    assert!(credited(Some(MS(300))));
    assert!(!credited(None), "a shooter with no lag saw the body where it is");
}

#[test]
fn god_mode_is_judged_where_the_victim_stood_for_the_ray() {
    let hits = |ray_end: [f32; 3]| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
        send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
        send_frame(&mut s, addr(2), 3, frame_at(ORIGIN));
        s.set_rtt_for_test(&addr(1), MS(200));
        let (y, z) = (ORIGIN[1], ORIGIN[2]);
        s.set_path_for_test(
            &addr(2),
            &[(MS(200), [ORIGIN[0], y, z]), (MS(0), [ORIGIN[0] + 2.0, y, z])],
        );
        for _ in 0..8 {
            s.note_hit(1, 0, 30, ([ray_end[0], y - 10.0, z], ray_end));
        }
        let pending = s.pending_hits_for_test(&addr(2));
        s.settle_hits(1, s.now() + Duration::from_secs(1));
        (pending, suspicions(&mut s))
    };
    let (x, y, z) = (ORIGIN[0], ORIGIN[1], ORIGIN[2]);
    // Through where it stood: it should have felt them.
    assert_eq!(hits([x, y, z]), (8, vec![(1, "god_mode")]));
    // Through where it stands by now, 2 m from where it stood: its trace missed them, rightly.
    assert_eq!(hits([x + 2.0, y, z]), (8, vec![]));
    // Past the reach of where it stood: not even noted.
    assert_eq!(hits([x + 4.0, y, z]).0, 0);
}

#[test]
fn a_dead_victim_is_owed_nothing_by_later_shots() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    kill(&mut s, addr(2));
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    assert_eq!(s.pending_hits_for_test(&addr(2)), 0);
}

// --- Damage floor (docs/adr/0045-server-vital-ledger.md §4) ---

// A strict combat pair whose victim (id 1) holds 75 health and no armor in the server's count.
fn floor_pair() -> (Session, u64, u64) {
    let mut s = session();
    s.enable_strict_checks();
    let (atk, vic) = combat_pair(&mut s);
    let at = test_frame().pos;
    s.place_for_test(&addr(1), at);
    s.place_for_test(&addr(2), at);
    let frame = Frame {
        armor: 0.0,
        ..test_frame()
    };
    send_frame(&mut s, addr(2), 1, frame);
    s.tick();
    assert_eq!(health_of(&mut s, 1), 75.0);
    (s, atk, vic)
}

// The victim's report of deagle shot `order` of player 0 taking its health from `before` to `after`.
fn hit_report(atk: u64, seq: u32, order: u32, before: f32, after: f32) -> Inbound {
    weapon_report(atk, seq, order, 24, before, after)
}

// The same for a bullet of `weapon`.
fn weapon_report(atk: u64, seq: u32, order: u32, weapon: u32, before: f32, after: f32) -> Inbound {
    Inbound::DamageReport(DamageReportBody {
        damage_seq: seq,
        attacker_id: 0,
        attacker_token: gen_of(atk),
        shot_order: order,
        weapon,
        body_part: 3,
        requested_damage: before - after,
        applied_hp_delta: after - before,
        applied_armor_delta: 0.0,
        hp_after: after,
        armor_after: 0.0,
        vital_rev: 0,
        attacker_kind: 0,
    })
}

// The deagle's damage at `tier` taken a third of: the least loss of its hit.
fn deagle_floor(tier: u8) -> f32 {
    crate::weapons::bullet_damage_floor(crate::weapons::game_properties(24, tier).unwrap()[0])
}

#[test]
fn an_under_reported_hit_takes_its_weapons_floor() {
    use crate::protocol::WEAPON_SKILL_POOR;
    let (mut s, atk, _) = floor_pair();
    assert_eq!(s.handle(shot(1, 24), addr(1)).len(), 1);
    // The weapon takes 23.1 off a player at the attacker's poor tier; the report claims 5.
    s.handle(hit_report(atk, 1, 1, 75.0, 70.0), addr(2));
    let floor = deagle_floor(WEAPON_SKILL_POOR);
    assert!((floor - 23.09).abs() < 1e-3, "{floor}");
    assert!((health_of(&mut s, 1) - (75.0 - floor)).abs() < 1e-3);
    assert_eq!(drain!(s, Damage)[0].amount, 5.0, "the event keeps the victim's word");
    // An honest hit loses its own, more than the floor: the count follows it.
    s.advance(shot_gap());
    assert_eq!(s.handle(shot(2, 24), addr(1)).len(), 1);
    let now = health_of(&mut s, 1);
    s.handle(hit_report(atk, 2, 2, now, now - 23.1), addr(2));
    assert!((health_of(&mut s, 1) - (now - 23.1)).abs() < 1e-3);
}

#[test]
fn a_rejected_or_uncorrelated_report_takes_no_floor() {
    let (mut s, atk, _) = floor_pair();
    // No shot behind it.
    s.handle(hit_report(atk, 1, 1, 75.0, 74.0), addr(2));
    assert_eq!(health_of(&mut s, 1), 75.0);
    // A retransmit of a credited one takes nothing again.
    assert_eq!(s.handle(shot(1, 24), addr(1)).len(), 1);
    s.handle(hit_report(atk, 2, 1, 75.0, 74.0), addr(2));
    let once = health_of(&mut s, 1);
    s.handle(hit_report(atk, 2, 1, 75.0, 74.0), addr(2));
    assert_eq!(health_of(&mut s, 1), once);
    // Environmental damage keeps what the victim saw.
    s.handle(env_report_at(3, 54, (once, 0.0), (once - 1.0, 0.0), 0), addr(2));
    assert!((health_of(&mut s, 1) - (once - 1.0)).abs() < 1e-3);
}

#[test]
fn the_modes_damage_scales_the_floor_at_the_shots_revision() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_POOR};
    let (mut s, atk, _) = floor_pair();
    let old = s.api().weapon_properties_rev();
    s.api()
        .set_weapon_property(24, WEAPON_SKILL_POOR, WEAPON_PROPERTY_DAMAGE, Some(150.0))
        .expect("damage");
    let new = s.api().weapon_properties_rev();
    // Fired before the change reached the shooter: the replaced table, as every client replays it.
    assert_eq!(s.handle(shot_at(1, 24, old), addr(1)).len(), 1);
    s.handle(hit_report(atk, 1, 1, 75.0, 74.0), addr(2));
    let after_old = 75.0 - deagle_floor(WEAPON_SKILL_POOR);
    assert!((health_of(&mut s, 1) - after_old).abs() < 1e-3);
    s.advance(shot_gap());
    assert_eq!(s.handle(shot_at(2, 24, new), addr(1)).len(), 1);
    s.handle(hit_report(atk, 2, 2, after_old, after_old - 1.0), addr(2));
    let floor = crate::weapons::bullet_damage_floor(150.0);
    assert!((floor - 49.49).abs() < 1e-3);
    assert!((health_of(&mut s, 1) - (after_old - floor).max(0.0)).abs() < 1e-3);
}

#[test]
fn a_shot_across_a_skill_change_takes_the_weaker_tiers_floor() {
    use crate::protocol::WEAPON_SKILL_POOR;
    let (mut s, atk, _) = floor_pair();
    // Desert Eagle skill to pro: 140 against the poor tier's 70, and the client may not have it yet.
    s.api().set_weapon_skill(PlayerId(0), 2, 1000).expect("skill");
    assert_eq!(s.handle(shot(1, 24), addr(1)).len(), 1);
    s.handle(hit_report(atk, 1, 1, 75.0, 74.0), addr(2));
    assert!((health_of(&mut s, 1) - (75.0 - deagle_floor(WEAPON_SKILL_POOR))).abs() < 1e-3);
}

#[test]
fn a_vehicle_gun_bullet_takes_its_guns_floor() {
    let (mut s, atk, _) = floor_pair();
    // A Hunter fires the minigun at the standard tier: 46.2 a bullet.
    let hunter = armed_vehicle(&mut s, 425);
    assert_eq!(s.handle(vshot(1, hunter, &[GUN_RAY]), addr(1)).len(), 1);
    s.handle(weapon_report(atk, 1, 1, 38, 75.0, 74.0), addr(2));
    let after_hunter = 75.0 - crate::weapons::bullet_damage_floor(140.0);
    assert!((health_of(&mut s, 1) - after_hunter).abs() < 1e-3);
    // A Predator's two guns hit with their own 15, whatever the weapon table says.
    let predator = armed_vehicle(&mut s, 430);
    s.advance(vehicle_shot_gap(430));
    assert_eq!(s.handle(vshot(2, predator, &[GUN_RAY, SIDE_GUN_RAY]), addr(1)).len(), 1);
    s.handle(weapon_report(atk, 2, 3, 52, after_hunter, after_hunter - 1.0), addr(2));
    let floor = crate::weapons::bullet_damage_floor(15.0);
    assert!((health_of(&mut s, 1) - (after_hunter - floor)).abs() < 1e-3);
}

// Sets damage class `weapon` to `multiplier` and has the victim at `victim` (token `token`) take the table: its ack, then
// the grace for hits dealt before it.
fn take_damage_multiplier(s: &mut Session, victim: SocketAddr, weapon: u32, multiplier: f32) {
    let sends = s
        .api()
        .set_damage_multiplier(weapon, Some(multiplier))
        .expect("multiplier");
    let ack = sends
        .iter()
        .filter(|send| send.to == vec![victim])
        .find_map(|send| match send.packet {
            Outbound::DamageMultipliers { event_id, .. } => Some(event_id),
            _ => None,
        })
        .expect("the table to the victim");
    s.handle(Inbound::ClientAck { ack }, victim);
    s.advance(crate::weapons::DAMAGE_MULTIPLIER_ACK_GRACE);
}

#[test]
fn the_predator_guns_multiplier_scales_their_floor() {
    let (mut s, atk, _) = floor_pair();
    take_damage_multiplier(&mut s, addr(2), 52, 2.0);
    let predator = armed_vehicle(&mut s, 430);
    assert_eq!(s.handle(vshot(1, predator, &[GUN_RAY, SIDE_GUN_RAY]), addr(1)).len(), 1);
    s.handle(weapon_report(atk, 1, 1, 52, 75.0, 74.0), addr(2));
    let floor = 2.0 * crate::weapons::bullet_damage_floor(15.0);
    assert!((health_of(&mut s, 1) - (75.0 - floor)).abs() < 1e-3);
}

#[test]
fn a_blow_under_the_weakest_takes_the_melee_floor() {
    let (mut s, a, _) = strict_pair(ORIGIN);
    s.handle(vitals_report(1, Some(a), 0, (100.0, 0.0), (99.9, 0.0), 0), addr(2));
    let floor = crate::weapons::MELEE_DAMAGE_FLOOR;
    assert!((floor - 1.31).abs() < 1e-3, "{floor}");
    assert!((health_of(&mut s, 1) - (100.0 - floor)).abs() < 1e-3);
}

#[test]
fn a_blows_floor_scales_with_its_class_multiplier_once_the_victim_has_the_table() {
    use crate::weapons::MELEE_DAMAGE_FLOOR;
    let (mut s, a, _) = strict_pair(ORIGIN);
    let punch = |s: &mut Session, seq: u32| {
        // Past the attacker's melee cadence.
        s.advance(Duration::from_millis(50));
        let now = health_of(s, 1);
        s.handle(vitals_report(seq, Some(a), 0, (now, 0.0), (now - 0.1, 0.0), 0), addr(2));
        now - health_of(s, 1)
    };
    let sends = s.api().set_damage_multiplier(0, Some(3.0)).expect("fists");
    // The table held behind a lost event, the lane not stalled yet: punches dealt at the old table take its floor.
    for seq in 2..=3 {
        s.advance(Duration::from_secs(7));
        send_frame(&mut s, addr(1), seq, frame_at(ORIGIN));
        send_frame(&mut s, addr(2), seq, frame_at(ORIGIN));
    }
    assert!((punch(&mut s, 1) - MELEE_DAMAGE_FLOOR).abs() < 1e-3);
    // Acked: hits dealt before it may still come for the grace, then the new floor.
    let ack = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::DamageMultipliers { event_id, .. } if send.to == vec![addr(2)] => Some(event_id),
            _ => None,
        })
        .expect("the table to the victim");
    s.handle(Inbound::ClientAck { ack }, addr(2));
    assert!((punch(&mut s, 2) - MELEE_DAMAGE_FLOOR).abs() < 1e-3);
    s.advance(crate::weapons::DAMAGE_MULTIPLIER_ACK_GRACE);
    assert!((punch(&mut s, 3) - 3.0 * MELEE_DAMAGE_FLOOR).abs() < 1e-3);
    // Lowered: at once, a hit dealt at either table takes the lower floor.
    s.api().set_damage_multiplier(0, Some(0.5)).expect("fists");
    assert!((punch(&mut s, 4) - 0.5 * MELEE_DAMAGE_FLOOR).abs() < 1e-3);
}

#[test]
fn a_newcomer_takes_the_games_own_floor_until_it_has_the_table() {
    use crate::weapons::MELEE_DAMAGE_FLOOR;
    let mut s = session();
    s.api().set_damage_multiplier(0, Some(4.0)).expect("fists");
    s.enable_strict_checks();
    let a = join(&mut s, addr(1)).token;
    join(&mut s, addr(2));
    s.place_for_test(&addr(1), ORIGIN);
    s.place_for_test(&addr(2), ORIGIN);
    send_frame(&mut s, addr(2), 1, frame_at(ORIGIN));
    s.tick();
    s.handle(vitals_report(1, Some(a), 0, (100.0, 0.0), (99.9, 0.0), 0), addr(2));
    assert!((health_of(&mut s, 1) - (100.0 - MELEE_DAMAGE_FLOOR)).abs() < 1e-3);
}

#[test]
fn setting_a_damage_multiplier_to_its_value_sends_nothing() {
    let mut s = session();
    crate::test_support::connect(&mut s, addr(1));
    assert!(s.api().set_damage_multiplier(8, None).expect("reset").is_empty());
    assert_eq!(s.api().set_damage_multiplier(8, Some(2.0)).expect("set").len(), 1);
    assert!(s.api().set_damage_multiplier(8, Some(2.0)).expect("again").is_empty());
}

#[test]
fn a_class_multiplier_scales_no_other_weapons_floor() {
    let (mut s, atk, _) = floor_pair();
    // Fists and explosions scaled; a deagle bullet keeps its own floor, an explosion still has none.
    take_damage_multiplier(&mut s, addr(2), 0, 5.0);
    take_damage_multiplier(&mut s, addr(2), 51, 5.0);
    assert_eq!(s.handle(shot(1, 24), addr(1)).len(), 1);
    s.handle(hit_report(atk, 1, 1, 75.0, 74.0), addr(2));
    let after = 75.0 - deagle_floor(crate::protocol::WEAPON_SKILL_POOR);
    assert!((health_of(&mut s, 1) - after).abs() < 1e-3);
    s.handle(env_report_at(2, 51, (after, 0.0), (after - 1.0, 0.0), 0), addr(2));
    assert!((health_of(&mut s, 1) - (after - 1.0)).abs() < 1e-3);
}

#[test]
fn a_victim_that_reports_a_third_of_each_hit_dies_in_as_many_hits_as_an_honest_one() {
    use crate::protocol::{WEAPON_PROPERTY_DAMAGE, WEAPON_SKILL_POOR};
    // The mode's deagle takes 33 a hit: three from 75.
    let hits_to_death = |scale: f32| {
        let (mut s, atk, _) = floor_pair();
        s.api()
            .set_weapon_property(24, WEAPON_SKILL_POOR, WEAPON_PROPERTY_DAMAGE, Some(100.0))
            .expect("damage");
        let rev = s.api().weapon_properties_rev();
        let mut claimed = 75.0;
        for order in 1..=3 {
            s.advance(shot_gap());
            assert_eq!(s.handle(shot_at(order, 24, rev), addr(1)).len(), 1);
            let loss = 33.0 * scale;
            s.handle(
                hit_report(atk, order, order, claimed, (claimed - loss).max(0.0)),
                addr(2),
            );
            // The cheat keeps its health full between hits.
            if scale == 1.0 {
                claimed -= loss;
            }
            if health_of(&mut s, 1) <= 0.0 {
                return order;
            }
        }
        u32::MAX
    };
    assert_eq!(hits_to_death(1.0), 3);
    assert_eq!(hits_to_death(1.0 / 3.0), 3);
}

#[test]
fn a_victim_on_its_way_to_a_warp_owes_no_loss() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    s.api().teleport(PlayerId(1), ORIGIN, 0.0, 0).expect("moved");
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    assert_eq!(s.pending_hits_for_test(&addr(2)), 0);
    // Landed: it is there to be hit again.
    send_frame(&mut s, addr(2), 3, frame_at(ORIGIN));
    s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    assert_eq!(s.pending_hits_for_test(&addr(2)), 1);
}

#[test]
fn hits_waiting_when_a_game_pauses_are_not_judged_against_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    victim_with_hits(&mut s);
    send_frame(
        &mut s,
        addr(2),
        101,
        Frame {
            paused: true,
            ..frame_at(ORIGIN)
        },
    );
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn pausing_on_and_off_does_not_forget_hits_already_judged() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    for _ in 0..7 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    send_frame(
        &mut s,
        addr(2),
        3,
        Frame {
            paused: true,
            ..frame_at(ORIGIN)
        },
    );
    s.advance(Duration::from_millis(1100));
    send_frame(&mut s, addr(2), 4, frame_at(ORIGIN));
    s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert_eq!(suspicions(&mut s), vec![(1, "god_mode")]);
}

#[test]
fn hits_from_a_world_the_victim_left_are_not_judged() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    victim_with_hits(&mut s);
    s.settle_hits(1, s.now());
    s.api().set_virtual_world(PlayerId(1), 7).expect("moved");
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    s.settle_quiet_hits(s.now() + Duration::from_secs(4));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_body_keeps_its_way_when_a_faster_limit_ends() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api()
        .set_special_action(PlayerId(0), crate::sdk::SpecialAction::Jetpack)
        .expect("jetpack");
    let at = |x: f32| [ORIGIN[0] + x, ORIGIN[1], ORIGIN[2]];
    let mut x = 0.0;
    let mut seq = 1;
    for _ in 0..3 {
        x += 5.0;
        send_frame(&mut s, addr(1), seq, frame_at(at(x)));
        seq += 1;
        s.advance(Duration::from_millis(200));
    }
    s.api()
        .set_special_action(PlayerId(0), crate::sdk::SpecialAction::None)
        .expect("off");
    for _ in 0..12 {
        x += 5.0;
        send_frame(&mut s, addr(1), seq, frame_at(at(x)));
        seq += 1;
        s.advance(Duration::from_millis(200));
    }
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_blow_before_a_warp_throws_nothing_after_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    s.note_blow(addr(1), s.now());
    s.api().teleport(PlayerId(0), ORIGIN, 0.0, 0).expect("moved");
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            hp: 50.0,
            ..frame_at(ORIGIN)
        },
    );
    send_frame(
        &mut s,
        addr(1),
        3,
        Frame {
            hp: 50.0,
            ..frame_at(ORIGIN)
        },
    );
    s.advance(Duration::from_millis(500));
    let far = [ORIGIN[0] + 25.0, ORIGIN[1], ORIGIN[2]];
    let sends = send_frame(
        &mut s,
        addr(1),
        4,
        Frame {
            hp: 50.0,
            ..frame_at(far)
        },
    );
    assert!(relayed_pos(&sends).expect("relayed")[0] < far[0]);
}

#[test]
fn a_vehicle_set_by_the_gamemode_or_frozen_owes_nothing_for_earlier_shots() {
    let shot_vehicle = |s: &mut Session| {
        let vid = infernus_at(s, ORIGIN);
        s.api()
            .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
            .expect("driver");
        for _ in 0..8 {
            s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
        }
        vid
    };
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = shot_vehicle(&mut s);
    s.api().set_vehicle_health(VehicleId(vid), 900.0).expect("set");
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty(), "frames of the old health are dropped");

    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = shot_vehicle(&mut s);
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("frozen");
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty(), "the gamemode holds it");
}

#[test]
fn a_dead_frame_moves_no_puppet() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    kill(&mut s, addr(2));
    let far = [ORIGIN[0] + 1000.0, ORIGIN[1], ORIGIN[2]];
    let sends = send_frame(
        &mut s,
        addr(2),
        3,
        Frame {
            alive: false,
            ..frame_at(far)
        },
    );
    if let Some(pos) = relayed_pos(&sends) {
        assert_eq!(pos, ORIGIN);
    }
}

#[test]
fn only_its_driver_can_cost_an_rc_by_a_shot() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let rc = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 441,
            pos: test_frame().pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("created")
        .0;
    s.api().set_remote_vehicle(PlayerId(0), rc).expect("give");
    let far = [test_frame().pos[0] + 2000.0, test_frame().pos[1], test_frame().pos[2]];
    s.api().set_vehicle_position(rc, far).expect("moved");
    assert_eq!(
        s.api().remote_vehicle(PlayerId(0)).map(|v| v.0),
        Some(rc.0),
        "nothing checks it without a frame"
    );
    s.handle(vshot(1, rc.0, &[GUN_RAY]), addr(9));
    s.handle(vshot(1, rc.0, &[GUN_RAY]), addr(2));
    assert_eq!(
        s.api().remote_vehicle(PlayerId(0)).map(|v| v.0),
        Some(rc.0),
        "a stranger's packet"
    );
    s.handle(vshot(1, rc.0, &[GUN_RAY]), addr(1));
    assert_eq!(s.api().remote_vehicle(PlayerId(0)).map(|v| v.0), None, "its own shot");
}

#[test]
fn a_rocket_takes_along_the_speed_its_aircraft_has_shown() {
    let accepted = |driven: bool| {
        let mut s = session();
        aircraft_pair(&mut s, 520, 0);
        let hydra = s
            .api()
            .player_vehicle(PlayerId(0))
            .map(|(v, seat)| (v.0, seat))
            .expect("flying")
            .0;
        let mut flying = driving_state(test_frame().pos);
        flying.move_speed = [5.0, 0.0, 0.0];
        vehicle_frame(&mut s, addr(1), hydra, flying);
        if driven {
            s.drive_vehicle_for_test(hydra, 100.0);
        }
        let sends = s.handle(
            Inbound::ProjectileCreate {
                event_id: 2,
                seen_event: 0,
                weapon: 19,
                origin: test_frame().pos,
                velocity: [2.2, 0.0, 0.0],
                forward: [1.0, 0.0, 0.0],
                from_vehicle: true,
                target: None,
            },
            addr(1),
        );
        sends.len() > 1
    };
    assert!(accepted(true), "it does fly that fast");
    assert!(!accepted(false), "it only says so");
}

#[test]
fn a_body_warped_into_a_seat_and_out_again_is_where_the_seat_was() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    let far = [ORIGIN[0] + 2000.0, ORIGIN[1], ORIGIN[2]];
    let vid = infernus_at(&mut s, far);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("seated");
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    send_frame(&mut s, addr(1), 2, frame_at(far));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, far);
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_frame_claiming_its_own_death_does_not_excuse_hanging_in_the_air() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let air = Frame {
        alive: false,
        on_ground: false,
        ..frame_at(ORIGIN)
    };
    send_frame(&mut s, addr(1), 1, air);
    s.advance(Duration::from_secs(5));
    send_frame(&mut s, addr(1), 2, air);
    assert_eq!(suspicions(&mut s), vec![(0, "fly")]);
}

#[test]
fn a_corpse_frame_on_its_way_pays_for_no_hit_of_the_new_life() {
    let spawn = session().api().spawn_point();
    let (mut s, _, _) = strict_pair(spawn.pos);
    send_frame(&mut s, addr(1), 1, frame_at(spawn.pos));
    s.grant_respawn_for_test(&addr(2), spawn);
    send_frame(
        &mut s,
        addr(2),
        2,
        Frame {
            alive: false,
            hp: 0.0,
            ..frame_at(spawn.pos)
        },
    );
    send_frame(&mut s, addr(2), 3, frame_at(spawn.pos));
    send_frame(&mut s, addr(2), 4, frame_at(spawn.pos));
    let ray = ([spawn.pos[0], spawn.pos[1] - 10.0, spawn.pos[2]], spawn.pos);
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ray);
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert_eq!(suspicions(&mut s), vec![(1, "god_mode")]);
}

#[test]
fn freezing_a_vehicle_clears_what_it_owed_even_if_it_is_let_go_at_once() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    for _ in 0..8 {
        s.note_vehicle_hit(vid, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("frozen");
    s.api().set_vehicle_frozen(VehicleId(vid), false).expect("let go");
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn one_frame_raises_every_class_it_breaks() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    let far = [ORIGIN[0] + 1000.0, ORIGIN[1], ORIGIN[2]];
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            hp: 150.0,
            ..frame_at(far)
        },
    );
    let raised = suspicions(&mut s);
    assert!(raised.contains(&(0, "teleport")), "{raised:?}");
    assert!(raised.contains(&(0, "god_mode")), "{raised:?}");
}

#[test]
fn an_rc_and_a_ray_past_the_body_owe_nothing() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let rc = vehicle_of(&mut s, 441, ORIGIN);
    s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    for _ in 0..8 {
        s.note_vehicle_hit(rc, 1, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty(), "an rc");

    let (mut s, _, _) = strict_pair(ORIGIN);
    let car = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(car), 0)
        .expect("driver");
    let beside = |x: f32| {
        (
            [ORIGIN[0] + x, ORIGIN[1] - 10.0, ORIGIN[2]],
            [ORIGIN[0] + x, ORIGIN[1], ORIGIN[2]],
        )
    };
    for _ in 0..8 {
        s.note_vehicle_hit(car, 1, 30, beside(3.0));
    }
    s.settle_quiet_hits(s.now() + Duration::from_secs(2));
    assert!(suspicions(&mut s).is_empty(), "three meters off its center");
}

#[test]
fn a_paused_victim_owes_no_loss() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(
        &mut s,
        addr(2),
        2,
        Frame {
            paused: true,
            ..frame_at(ORIGIN)
        },
    );
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([ORIGIN[0], ORIGIN[1] - 10.0, ORIGIN[2]], ORIGIN));
    }
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_blow_throws_a_body_only_for_what_it_lost() {
    let thrown = |lost: bool| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
        s.note_blow(addr(1), s.now());
        let hp = if lost { 50.0 } else { 100.0 };
        send_frame(&mut s, addr(1), 2, Frame { hp, ..frame_at(ORIGIN) });
        s.advance(Duration::from_millis(500));
        let far = [ORIGIN[0] + 25.0, ORIGIN[1], ORIGIN[2]];
        relayed_pos(&send_frame(&mut s, addr(1), 3, Frame { hp, ..frame_at(far) })).expect("relayed")[0]
    };
    assert_eq!(thrown(true), ORIGIN[0] + 25.0);
    assert!(thrown(false) < ORIGIN[0] + 25.0);
}

#[test]
fn weapons_in_rotation_share_one_pace() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let slow = Duration::from_secs(1);
    let taken = [33, 24, 25, 33, 24, 25, 33, 24, 25]
        .iter()
        .filter(|&&w| s.spend_fire_pace_for_test(&addr(1), w, slow))
        .count();
    assert!(taken <= 3, "{taken}");
    // The fastest real switch is not refused.
    let (mut s, _, _) = strict_pair(ORIGIN);
    assert!(s.spend_fire_pace_for_test(&addr(1), 33, slow));
    assert!(s.spend_fire_pace_for_test(&addr(1), 24, Duration::from_millis(100)));
}

#[test]
fn frames_flipping_the_held_weapon_reach_lua_at_a_players_pace() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api().give_weapon(PlayerId(0), 24, 100, false).expect("arm");
    let rev = s.player_weapon_rev_for_test(&addr(1));
    for seq in 1..200u32 {
        let weapon = if seq % 2 == 0 { 24 } else { 0 };
        send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                weapon,
                weapon_rev: rev,
                ..frame_at(test_frame().pos)
            },
        );
    }
    let switches = drain!(s, WeaponSwitch).len();
    assert!((1..=9).contains(&switches), "{switches} Lua calls");
}

#[test]
fn a_frozen_body_reaches_things_from_where_it_stands() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    // Its frames may wander within the allowance for a stopped sprint; pickups measure from where it stands.
    send_frame(&mut s, addr(1), 1, frame_at([107.0, 100.0, 20.0]));
    assert_eq!(s.accept_touch(addr(1), 1).unwrap(), ORIGIN);
}

#[test]
fn a_relayed_frame_has_a_weapon_state_and_a_unit_camera() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let sends = send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            state: 200,
            cam: [30.0, 40.0, 0.0],
            ..frame_at(ORIGIN)
        },
    );
    let frame = sends.iter().find_map(|snd| match snd.packet {
        Outbound::RemotePlayerSync { frame, .. } => Some(frame),
        _ => None,
    });
    let frame = frame.expect("relayed");
    assert_eq!(frame.state, 0);
    assert!((frame.cam[0] - 0.6).abs() < 1e-5 && (frame.cam[1] - 0.8).abs() < 1e-5);
}

#[test]
fn a_frame_of_a_car_carries_no_bike_or_aircraft_controls() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let mut st = driving_state(ORIGIN);
    (st.lean, st.pedal, st.yaw, st.rotor) = (1.0, 50.0, 1.0, 1.0);
    let sends = vehicle_frame_seq(&mut s, addr(1), vid, 1, st);
    let relayed = sends.iter().find_map(|snd| match snd.packet {
        Outbound::RemoteVehicleFrame { state, .. } => Some(state),
        _ => None,
    });
    let relayed = relayed.expect("relayed");
    assert_eq!(
        (relayed.lean, relayed.pedal, relayed.yaw, relayed.rotor),
        (0.0, 0.0, 0.0, 0.0)
    );
}

#[test]
fn a_projectile_leaves_at_the_game_speed_on_top_of_its_thrower() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().give_weapon(PlayerId(0), 16, 10, true).expect("grenades");
    let thrown = |s: &mut Session, event_id: u32, speed: f32| {
        s.handle(
            Inbound::ProjectileCreate {
                event_id,
                seen_event: 0,
                weapon: 16,
                origin: ORIGIN,
                velocity: [speed, 0.0, 0.0],
                forward: [1.0, 0.0, 0.0],
                from_vehicle: false,
                target: None,
            },
            addr(1),
        );
        s.advance(Duration::from_millis(310));
        !drain!(s, ProjectileCreate).is_empty()
    };
    assert!(!thrown(&mut s, 1, 3.0), "several times what an arm throws");
    assert!(thrown(&mut s, 2, 0.42), "as the game throws it");
}

#[test]
fn a_satchel_hurts_near_where_it_was_thrown() {
    let (mut s, a, _) = strict_pair(ORIGIN);
    s.api().give_weapon(PlayerId(0), 39, 2, true).expect("satchels");
    s.handle(
        Inbound::ProjectileCreate {
            event_id: 1,
            seen_event: 0,
            weapon: 39,
            origin: ORIGIN,
            velocity: [0.1, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            from_vehicle: false,
            target: None,
        },
        addr(1),
    );
    s.api().detonate_satchels(PlayerId(0)).expect("detonate");
    let far = [100.0, 300.0, 20.0];
    s.place_for_test(&addr(2), far);
    s.handle(report(1, 0, gen_of(a), 0, crate::protocol::WEAPON_EXPLOSION), addr(2));
    assert!(drain!(s, Damage).is_empty(), "named from far off");
    s.place_for_test(&addr(2), ORIGIN);
    s.handle(report(2, 0, gen_of(a), 0, crate::protocol::WEAPON_EXPLOSION), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn a_parked_vehicle_rams_nobody() {
    let mut s = session();
    let (atk, _) = ram_pair(&mut s, [8.0, 2.0, 3.0], [5.0, 2.0, 3.0], Some(0));
    s.advance(Duration::from_secs(2));
    s.handle(report(1, 0, gen_of(atk), 0, 49), addr(2));
    assert!(drain!(s, Damage).is_empty());
}

pub(super) fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

const KNIFE: u32 = 4;

#[test]
fn shots_and_refused_vehicle_entries_stay_within_the_log_budget_of_their_address() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

    // Counts what reaches the log at INFO and above.
    struct Count(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if *event.metadata().level() <= tracing::Level::INFO {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let count = Arc::new(AtomicUsize::new(0));
    // As the server logs: warnings that name their address pass its budget.
    let subscriber = tracing_subscriber::registry()
        .with(crate::log_limit::PeerLogLimit::default())
        .with(Count(count.clone()));
    tracing::subscriber::with_default(subscriber, || {
        for order in 1..=50 {
            s.advance(crate::weapons::MIN_SHOT_INTERVAL * 2);
            let _ = s.handle(shot(order, 24), addr(1));
            // No such vehicle: refused.
            let _ = request_enter(&mut s, addr(1), order, 999, 0);
        }
    });
    // A hundred packets: what reaches the log is the address's burst at most, not a line per packet.
    let logged = count.load(Ordering::Relaxed);
    assert!(logged <= 20, "{logged} lines");
}

#[test]
fn fast_fire_is_not_for_a_seated_shooter() {
    const CUT: Duration = Duration::from_millis(583);
    let (mut s, _, _) = strict_pair([1.0, 2.0, 3.0]);
    s.api().give_weapon(PlayerId(0), 24, 1000, true).expect("arm");
    s.api().set_glitch_allowed("fast_fire", true).expect("allow");
    let vid = infernus_at(&mut s, [1.0, 2.0, 3.0]);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("seat the shooter");
    let taken = deagle_shots_taken(&mut s, 1..41, CUT);
    assert!(taken < 36, "{taken} of 40");
}
