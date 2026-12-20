use super::*;

#[test]
fn set_driveby_interval_validates_and_broadcasts_to_all() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    assert_eq!(s.api().driveby_interval(29), None, "the on-foot rate by default");
    assert_eq!(s.api().driveby_interval(34), None);

    let sends = s.api().set_driveby_interval(29, Some(50)).expect("valid interval");
    assert_eq!(sends.len(), 2, "DriveByIntervals goes to every connected client");
    let mut want = [DRIVEBY_ON_FOOT; DRIVEBY_WEAPON_COUNT];
    want[7] = 50;
    for send in &sends {
        assert!(matches!(send.packet, Outbound::DriveByIntervals { intervals, .. } if intervals == want));
    }
    assert_eq!(s.api().driveby_interval(29), Some(50));
    s.api().set_driveby_interval(29, None).expect("reset");
    assert_eq!(s.api().driveby_interval(29), None);

    // No drive-by weapon / out-of-range interval: typed errors, nothing changes or goes out.
    for w in [0, 21, 34, 38] {
        assert_eq!(
            s.api().set_driveby_interval(w, Some(100)),
            Err(ApiError::InvalidDriveByWeapon(w))
        );
    }
    let low = u32::from(MIN_DRIVEBY_INTERVAL_MS) - 1;
    let high = u32::from(MAX_DRIVEBY_INTERVAL_MS) + 1;
    for ms in [0, low, high, u32::MAX] {
        assert_eq!(
            s.api().set_driveby_interval(24, Some(ms)),
            Err(ApiError::InvalidDriveByInterval(ms))
        );
    }
    assert_eq!(s.api().driveby_interval(24), None);
}

#[test]
fn set_damage_multiplier_validates_and_broadcasts_to_all() {
    use crate::protocol::{DAMAGE_MULTIPLIER_COUNT, DAMAGE_MULTIPLIER_WEAPONS};
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    assert_eq!(s.api().damage_multiplier(51), Some(1.0), "the game's own by default");
    assert_eq!(
        s.api().damage_multiplier(24),
        None,
        "a hitscan weapon has its damage property instead"
    );

    let sends = s.api().set_damage_multiplier(9, Some(2.5)).expect("valid multiplier");
    assert_eq!(sends.len(), 2, "DamageMultipliers goes to every connected client");
    let mut want = [1.0; DAMAGE_MULTIPLIER_COUNT];
    want[DAMAGE_MULTIPLIER_WEAPONS.iter().position(|&w| w == 9).unwrap()] = 2.5;
    for send in &sends {
        assert!(matches!(send.packet, Outbound::DamageMultipliers { multipliers, .. } if multipliers == want));
    }
    assert_eq!(s.api().damage_multiplier(9), Some(2.5));
    s.api().set_damage_multiplier(9, Some(0.0)).expect("no damage");
    assert_eq!(s.api().damage_multiplier(9), Some(0.0));
    s.api().set_damage_multiplier(9, None).expect("reset");
    assert_eq!(s.api().damage_multiplier(9), Some(1.0));

    // A weapon without a multiplier / a value out of range: typed errors, nothing changes or goes out.
    for w in [16, 22, 34, 38, 39, 47, 53] {
        assert_eq!(
            s.api().set_damage_multiplier(w, Some(2.0)),
            Err(ApiError::NoDamageMultiplier(w))
        );
    }
    for m in [-0.1, 10.5, f32::INFINITY] {
        assert_eq!(
            s.api().set_damage_multiplier(37, Some(m)),
            Err(ApiError::InvalidDamageMultiplier(m))
        );
    }
    assert!(s.api().set_damage_multiplier(37, Some(f32::NAN)).is_err());
    assert_eq!(s.api().damage_multiplier(37), Some(1.0));
}

#[test]
fn give_weapon_validates_and_targets_the_owner() {
    // Recipient-implicit weapon give on the player's own reliable lane (event_id 2 after the join
    // PlayerSkills push at event_id 1). The named verb over the internal `Grant` delivery primitive.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().give_weapon(PlayerId(0), 24, 200, true).expect("valid give");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(
        send.packet,
        Outbound::GiveWeapon {
            event_id: 2,
            weapon_type: 24,
            ammo: 200,
            set_as_current: true,
            rev: 1, // the first inventory mutation of this connection
        }
    );
    // The give committed the server-owned store — slot data + armed weapon read back.
    let v = s.api().player(PlayerId(0)).expect("player exists");
    assert_eq!(
        v.weapon(24),
        Some(WeaponSlot {
            weapon_type: 24,
            total_ammo: 200,
            clip_ammo: 7, // seeded from the classic deagle clip size
        })
    );
    assert_eq!((v.armed_weapon, v.armed_slot()), (24, Some(2)));

    // A give WITHOUT set_as_current stocks the inventory but leaves the held weapon untouched.
    let send = s.api().give_weapon(PlayerId(0), 31, 60, false).expect("valid give");
    assert!(matches!(
        send.packet,
        Outbound::GiveWeapon {
            set_as_current: false,
            rev: 2,
            ..
        }
    ));
    let v = s.api().player(PlayerId(0)).expect("player exists");
    assert_eq!(v.weapon(31).map(|w| w.total_ammo), Some(60));
    assert_eq!(v.armed_weapon, 24, "armed weapon unchanged by a hold-give");

    // A give into an OCCUPIED slot replaces it whole, ammo included (native GiveWeapon semantics):
    // 22 (colt45) shares slot 2 with the held 24.
    s.api().give_weapon(PlayerId(0), 22, 30, false).expect("replace give");
    let v = s.api().player(PlayerId(0)).expect("player exists");
    assert_eq!(v.weapon(24), None, "the deagle was evicted by the slot-2 replace");
    assert_eq!(v.weapon(22).map(|w| w.total_ammo), Some(30));

    // Re-giving the SAME weapon ADDS ammo (native GiveWeapon), not a replace: 22 already holds 30 -> 50.
    s.api()
        .give_weapon(PlayerId(0), 22, 20, false)
        .expect("same-weapon give");
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().weapon(22).map(|w| w.total_ammo),
        Some(50)
    );

    // A different shotgun into the shared slot carries the total over (100 + 100 = 200), matching the client's pooled
    // ammo.
    s.api().give_weapon(PlayerId(0), 25, 100, false).expect("shotgun give");
    s.api().give_weapon(PlayerId(0), 26, 100, false).expect("sawn-off give");
    let v = s.api().player(PlayerId(0)).expect("player exists");
    assert_eq!(v.weapon(25), None, "the shotgun was displaced by the sawn-off");
    assert_eq!(v.weapon(26).map(|w| w.total_ammo), Some(200), "slot-3 ammo pooled");

    // Weapon type 0 and unknown id are typed errors (no panic, no send).
    assert_eq!(
        s.api().give_weapon(PlayerId(0), 0, 0, true),
        Err(ApiError::InvalidWeapon(0))
    );
    // An out-of-range (bogus-but-positive) id is rejected too — the gate keeps it off the client's weapon-info
    // table indexing (an out-of-range index is an OOB read of game memory).
    assert_eq!(
        s.api().give_weapon(PlayerId(0), MAX_WEAPON_TYPE + 1, 1, true),
        Err(ApiError::InvalidWeapon(MAX_WEAPON_TYPE + 1))
    );
    // The 19..=21 gap (rocket / heat-seeking rocket / freefall bomb) is in range but not a holdable ped weapon.
    for w in [19, 20, 21] {
        assert_eq!(
            s.api().give_weapon(PlayerId(0), w, 1, true),
            Err(ApiError::InvalidWeapon(w))
        );
    }
    // Over-cap ammo is rejected (kept inside the native int contract).
    assert_eq!(
        s.api().give_weapon(PlayerId(0), 24, MAX_WEAPON_AMMO + 1, true),
        Err(ApiError::InvalidAmmo(MAX_WEAPON_AMMO + 1))
    );
    assert_eq!(
        s.api().give_weapon(PlayerId(42), 24, 1, true),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn weapon_inventory_actions_validate_and_target_the_owner() {
    // Inventory mutations go to the player's own lane (event_id 2 after the join skills push), share the give validation
    // (set-armed also allows fists) and commit the store after the enqueue.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    // Stock the store so the mutations below act on real slots (event_id 2, rev 1).
    s.api().give_weapon(PlayerId(0), 24, 200, true).expect("give");

    // take_weapon: valid id -> recipient-implicit TakeWeapon to the owner; the store drops the weapon and
    // the armed weapon falls back to fists (the client-side behavior the store mirrors).
    let send = s.api().take_weapon(PlayerId(0), 24).expect("valid take");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(
        send.packet,
        Outbound::TakeWeapon {
            event_id: 2,
            weapon_type: 24,
            rev: 2,
        }
    );
    let v = s.api().player(PlayerId(0)).unwrap();
    assert_eq!((v.weapon(24), v.armed_weapon), (None, 0));

    // set_ammo: valid -> SetWeaponAmmo with the total (+ the unset clip sentinel); on a re-given weapon
    // the store mirrors the new total and clamps the stored clip under it.
    s.api().give_weapon(PlayerId(0), 24, 200, true).expect("re-give"); // event 4, rev 3
    assert_eq!(
        s.api().set_ammo(PlayerId(0), 24, 500, None).expect("valid ammo").packet,
        Outbound::SetWeaponAmmo {
            event_id: 2,
            weapon_type: 24,
            ammo: 500,
            clip: AMMO_CLIP_UNSET,
            rev: 4,
        }
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(24).unwrap().total_ammo, 500);
    // ... and an EXPLICIT clip rides the wire and the store.
    assert_eq!(
        s.api()
            .set_ammo(PlayerId(0), 24, 500, Some(3))
            .expect("explicit clip")
            .packet,
        Outbound::SetWeaponAmmo {
            event_id: 2,
            weapon_type: 24,
            ammo: 500,
            clip: 3,
            rev: 5,
        }
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(24).unwrap().clip_ammo, 3);
    // clear_weapons: ClearWeapons (no validation needed); the store empties.
    assert_eq!(
        s.api().clear_weapons(PlayerId(0)).expect("clear").packet,
        Outbound::ClearWeapons { event_id: 2, rev: 6 }
    );
    assert!(s.api().player(PlayerId(0)).unwrap().weapons.iter().all(Option::is_none));
    // set_armed: a held weapon by type; arming a weapon NOT in the store is relayed (the client no-ops)
    // but does not move the stored armed weapon.
    assert_eq!(
        s.api().set_armed_weapon(PlayerId(0), 24).expect("armed").packet,
        Outbound::SetArmedWeapon {
            event_id: 2,
            weapon_type: 24,
            rev: 7,
        }
    );
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().armed_weapon,
        0,
        "not held -> no-op"
    );
    // set_armed ALSO accepts 0 (fists / holster) — wider than give/take/set-ammo, which reject 0.
    assert_eq!(
        s.api().set_armed_weapon(PlayerId(0), 0).expect("fists").packet,
        Outbound::SetArmedWeapon {
            event_id: 2,
            weapon_type: 0,
            rev: 8,
        }
    );

    // Shared validation: take/set-ammo reject 0, the 19..=21 gap, and out-of-range, like give.
    assert_eq!(s.api().take_weapon(PlayerId(0), 0), Err(ApiError::InvalidWeapon(0)));
    assert_eq!(
        s.api().set_ammo(PlayerId(0), 0, 1, None),
        Err(ApiError::InvalidWeapon(0))
    );
    for w in [19, 20, 21, MAX_WEAPON_TYPE + 1] {
        assert_eq!(s.api().take_weapon(PlayerId(0), w), Err(ApiError::InvalidWeapon(w)));
        assert_eq!(
            s.api().set_armed_weapon(PlayerId(0), w),
            Err(ApiError::InvalidWeapon(w))
        );
    }
    // set_ammo over-cap ammo is rejected like give; an over-total or sentinel-valued clip too.
    assert_eq!(
        s.api().set_ammo(PlayerId(0), 24, MAX_WEAPON_AMMO + 1, None),
        Err(ApiError::InvalidAmmo(MAX_WEAPON_AMMO + 1))
    );
    assert_eq!(
        s.api().set_ammo(PlayerId(0), 24, 10, Some(11)),
        Err(ApiError::InvalidClipAmmo(11))
    );
    assert_eq!(
        s.api().set_ammo(PlayerId(0), 24, 500, Some(AMMO_CLIP_UNSET)),
        Err(ApiError::InvalidClipAmmo(AMMO_CLIP_UNSET))
    );
    // Unknown id is a typed error on every verb (no panic, no send).
    assert_eq!(
        s.api().take_weapon(PlayerId(42), 24),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
    assert_eq!(
        s.api().clear_weapons(PlayerId(42)),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn set_weapon_skill_mutates_and_rebroadcasts_the_snapshot() {
    // The skill setter validates, stores and re-broadcasts the snapshot to everyone; kept across respawn.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1

    let sends = s.api().set_weapon_skill(PlayerId(0), 2, 500).expect("valid set");
    assert_eq!(sends.len(), 2, "snapshot re-broadcast to every client");
    for send in &sends {
        match send.packet {
            Outbound::PlayerSkills { id, skills, .. } => {
                assert_eq!(id, 0);
                assert_eq!(skills[2], 500, "the mutated slot rides the snapshot");
                assert_eq!(skills[0], 0, "other slots keep the neutral server floor");
            }
            _ => panic!("expected PlayerSkills"),
        }
    }
    // Readback surfaces the stored value (PlayerView.skills).
    assert_eq!(s.api().player(PlayerId(0)).unwrap().skills[2], 500);

    // Typed validation errors: index and value ranges, unknown player.
    assert_eq!(
        s.api().set_weapon_skill(PlayerId(0), 11, 0),
        Err(ApiError::InvalidSkillIndex(11))
    );
    assert_eq!(
        s.api().set_weapon_skill(PlayerId(0), 0, 1001),
        Err(ApiError::InvalidSkillValue(1001))
    );
    assert_eq!(
        s.api().set_weapon_skill(PlayerId(42), 0, 0),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn weapon_info_names_weapons_projectiles_and_causes_of_damage_and_gives_the_slot_of_a_weapon() {
    let info = |w: u32| weapon_info(w).map(|i| (i.name, i.slot));
    assert_eq!(info(31), Some(("M4", Some(5))));
    assert_eq!(info(24), Some(("Desert Eagle", Some(2))));
    assert_eq!(info(40), Some(("Detonator", Some(12))));
    assert_eq!(info(46), Some(("Parachute", Some(11))));
    assert_eq!(info(0), Some(("Fist", None)), "nobody is given the fist");
    assert_eq!(info(19), Some(("Rocket", None)));
    assert_eq!(info(51), Some(("Explosion", None)));
    assert_eq!(info(54), Some(("Fall", None)));
    for w in [47, 48, 52, 55, u32::MAX] {
        assert_eq!(info(w), None, "{w}");
    }
}

#[test]
fn every_weapon_a_player_is_given_is_found_by_its_name_and_only_those_are_found() {
    for w in (1..=MAX_WEAPON_TYPE).filter(|&w| crate::protocol::is_valid_weapon_type(w)) {
        let info = weapon_info(w).expect("named");
        assert!(info.slot.is_some(), "{w} has a slot");
        assert_eq!(find_weapon(info.name), Ok(w), "{}", info.name);
    }
    assert_eq!(find_weapon("ak-47"), Ok(30));
    assert_eq!(find_weapon("dildo"), Ok(11), "the whole name before the Purple Dildo");
    // The rocket (19) is a projectile: "rocket" is part of the launcher's name only.
    assert_eq!(find_weapon("rocket"), Ok(35));
    assert_eq!(
        find_weapon("explosion"),
        Err(FindError::NoMatch(FindTarget::Weapon, "explosion".into()))
    );
    assert_eq!(
        find_weapon("0"),
        Err(FindError::NoSuchNumber(FindTarget::Weapon, "0".into()))
    );
    // Text without a letter is no name, so a mistyped number is not part of "M4".
    assert_eq!(
        find_weapon("4."),
        Err(FindError::NoMatch(FindTarget::Weapon, "4.".into()))
    );
    assert_eq!(
        find_weapon("goggles").expect_err("ambiguous").to_string(),
        "'goggles' matches 2 weapons: Night Vision Goggles (44), Thermal Goggles (45)"
    );
}

#[test]
fn the_weapon_catalog_shows_the_names_of_the_server() {
    // Every weapon `give_weapon` accepts, once.
    let shown = catalog_names("weapon");
    let mut listed: Vec<u32> = shown.iter().map(|&(weapon, _)| weapon).collect();
    listed.sort_unstable();
    let givable: Vec<u32> = (0..=MAX_WEAPON_TYPE)
        .filter(|&w| crate::protocol::is_valid_weapon_type(w))
        .collect();
    assert_eq!(listed, givable);
    for (weapon, name) in shown {
        assert_eq!(crate::weapons::name(weapon), Some(name.as_str()), "weapon {weapon}");
    }
}
