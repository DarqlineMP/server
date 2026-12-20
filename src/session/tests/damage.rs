use super::*;

// --- knife stealth kill: StealthKillRequest validation ---------------------------------

#[test]
fn stealth_kill_accepted_from_behind_broadcasts_to_both_parties() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    // ServerAck to the requester + RemoteStealthKill to BOTH clients (the attacker needs the confirmation
    // before it plays anything, the victim needs the half that kills its ped).
    assert_eq!(sends.len(), 3);
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 1 }));
    let mut targets: Vec<SocketAddr> = Vec::new();
    for sd in &sends[1..] {
        assert!(matches!(
            sd.packet,
            Outbound::RemoteStealthKill {
                attacker_id: 0,
                victim_id: 1,
                ..
            }
        ));
        targets.extend(sd.to.iter().copied());
    }
    targets.sort();
    assert_eq!(targets, vec![addr(1), addr(2)]);
}

#[test]
fn stealth_kill_attributes_the_kill_to_the_attacker() {
    // The death arrives ~2s later on the ordinary death path, so the accepted kill must carry its own
    // attribution: the gamemode then sees killer = attacker / weapon = knife without any new wire field.
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24, // pose weapon = what the KILLER held at the final blow; the gate must not need it
            anim_group: 87,
            anim: 352,
        },
        addr(2),
    );
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].player, PlayerId(1));
    assert_eq!(deaths[0].killer, Some(PlayerId(0)));
    assert_eq!(deaths[0].weapon, 4);
}

#[test]
fn a_hit_during_the_stealth_window_does_not_steal_the_kill() {
    // The victim stays alive for the ~2s the killing animation runs, so ordinary damage can still land on it.
    // That hit must not take the credit for a kill the server had already decided.
    let mut s = session();
    let (atk, vic) = stealth_pair(&mut s);
    handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    s.handle(report(1, 0, gen_of(atk), 0, 0), addr(2)); // a punch lands mid-animation (weapon 0, part 3)
    drain!(s, Damage);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 31, // a non-knife pose weapon: the anim group, not the weapon, identifies the kill
            anim_group: 87,
            anim: 352,
        },
        addr(2),
    );
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].killer, Some(PlayerId(0)));
    assert_eq!(deaths[0].weapon, 4, "the stealth kill, not the punch, is the kill");
    assert_eq!(deaths[0].body_part, 9);
}

#[test]
fn a_non_stealth_death_inside_the_window_is_not_the_stealth_kill() {
    // The kill was accepted but its presentation never started, and the victim - still alive - died of
    // something else while the reserve was open. The die pose says which death this is, so the reserve alone
    // must not turn a drowning into a knife kill.
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54, // a fall pose, not the stealth one
            anim_group: 0,
            anim: 17,
        },
        addr(2),
    );
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].killer, None, "no killer: the stealth kill did not happen");
    assert_eq!(deaths[0].weapon, 54);
}

#[test]
fn an_expired_stealth_kill_attributes_no_later_death() {
    // A confirmed kill that never completed (lost presentation, aborted animation) must not sit on the victim
    // as a killer for the rest of its life: once the window lapses the ordinary last-damager rule applies,
    // and with no damage at all the death is unattributed.
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    s.advance(STEALTH_KILL_VICTIM_WINDOW);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 34,
            anim_group: 0,
            anim: 15,
        },
        addr(2),
    );
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].killer, None);
    assert_eq!(deaths[0].weapon, 34, "falls back to the death pose weapon");
}

#[test]
fn stealth_kill_rejects_from_the_front_and_the_side() {
    // Facing the victim (or standing beside it) is not a stealth kill: the dot product against the victim's
    // forward must be strictly positive.
    for pos in [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]] {
        let mut s = session();
        let (_, vic) = stealth_pair(&mut s);
        s.handle(
            Inbound::PlayerSync {
                seq: 2,
                frame: stealth_frame(pos, 0.0),
            },
            addr(1),
        );
        let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
        assert_rejected(&sends, addr(1), 1);
    }
}

#[test]
fn stealth_kill_rejects_out_of_range() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: stealth_frame([0.0, -3.0, 0.0], 0.0), // behind, but past the 2.5 reach
        },
        addr(1),
    );
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
}

#[test]
fn stealth_kill_rejects_without_the_knife_in_hand() {
    // Owning a knife is not enough - it must be the armed weapon, because the native path is a knife-only
    // melee branch.
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.api()
        .give_weapon(PlayerId(0), 24, 10, true)
        .expect("swap to a pistol");
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
}

#[test]
fn stealth_kill_rejects_a_running_victim() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: Frame {
                move_state: 6,
                ..stealth_frame([0.0, 0.0, 0.0], 0.0)
            },
        },
        addr(2),
    );
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
}

#[test]
fn stealth_kill_rejects_a_ducking_victim() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: Frame {
                ducked: true,
                ..stealth_frame([0.0, 0.0, 0.0], 0.0)
            },
        },
        addr(2),
    );
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
}

#[test]
fn stealth_kill_rejects_a_dead_target() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 15,
        },
        addr(2),
    );
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
}

#[test]
fn stealth_kill_rejects_a_different_world_scope() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.api().set_virtual_world(PlayerId(1), 7).expect("move the victim away");
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
}

#[test]
fn stealth_kill_rejects_a_stale_target_token_and_self_target() {
    let mut s = session();
    let (atk, vic) = stealth_pair(&mut s);
    // A request that raced an id reuse carries the previous occupant's generation.
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic).wrapping_add(1)), addr(1));
    assert_rejected(&sends, addr(1), 1);
    // Suicide by stealth kill is not a thing.
    let sends = handle_stealth(&mut s, stealth_request(2, 0, gen_of(atk)), addr(1));
    assert_rejected(&sends, addr(1), 2);
}

#[test]
fn stealth_kill_rejects_a_duplicate_and_a_second_kill_on_the_same_victim() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    let first = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_eq!(first.len(), 3, "the first request is accepted");
    // A retransmit of the same reliable event is acked but not re-applied.
    let dup = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&dup, addr(1), 1);
    // A fresh event is refused too: the victim is already doomed (its killing animation is still running)
    // and the attacker is inside its cadence window.
    let again = handle_stealth(&mut s, stealth_request(2, 1, gen_of(vic)), addr(1));
    assert_rejected(&again, addr(1), 2);
}

#[test]
fn the_victim_of_a_stealth_kill_takes_no_teleport_while_it_dies() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    assert_eq!(
        handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1)).len(),
        3,
        "accepted"
    );
    // Counted dead before its report: the teleport would cut its killing animation short.
    assert_eq!(
        s.api().teleport(PlayerId(1), [10.0, 10.0, 3.0], 0.0, 0),
        Err(ApiError::PlayerNotAlive(PlayerId(1)))
    );
}

#[test]
fn stealth_kill_rejects_a_sender_without_a_session() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    assert!(handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(9)).is_empty());
}

// --- damage event + death attribution (ADR 0029) ------------------------------------

#[test]
fn accepted_damage_surfaces_a_player_damage_event() {
    // An accepted DamageReport surfaces exactly one PlayerDamage with the validated attacker, weapon, body
    // part and total hp+armor loss (report(): hp -25, armor 0, body_part 3).
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1, "one accepted damage surfaces one event");
    assert_eq!(
        damages[0],
        PlayerDamage {
            victim: PlayerId(1),
            attacker: Some(PlayerId(0)),
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 3,
            amount: 25.0,
        }
    );
}

#[test]
fn rejected_damage_surfaces_no_player_damage_event() {
    // A report without a matching shot is rejected -> no event (the exit criterion: rejected/stale surfaces
    // nothing to Lua).
    let mut s = session();
    let (atk, _) = combat_pair(&mut s); // attacker never shot
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert!(drain!(s, Damage).is_empty(), "a rejected report surfaces nothing");
}

#[test]
fn hitscan_damage_rejected_on_self_attribution() {
    // A victim cannot credit ITSELF. A hitscan report naming the reporter as its own
    // attacker is rejected before correlation, so it stamps no last_damage and surfaces no player_damage
    // (the hitscan path's correlate_shot would otherwise match the reporter's own recent shot).
    let mut s = session();
    let (atk, _vic) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1)); // the reporter (id 0) really did shoot
    let sends = s.handle(report(1, 0, gen_of(atk), 1, 24), addr(1)); // victim id 0, attacker id 0 -> self
    assert!(sends.is_empty());
    assert_eq!(s.last_damage_seq(&addr(1)), 0, "a self-report is not accepted");
    assert!(drain!(s, Damage).is_empty(), "self-attribution surfaces no event");
    assert_eq!(s.death_context(addr(1), 55, 0).killer, None, "no self-killer stamped");
}

#[test]
fn damage_report_with_non_positive_loss_is_dropped() {
    // A correlated report that applied no loss (0 or a heal) is not damage. It is dropped
    // before attribution, so it neither surfaces player_damage nor stamps last_damage (a future killer).
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    let zero_loss = Inbound::DamageReport(DamageReportBody {
        damage_seq: 1,
        attacker_id: 0,
        attacker_token: gen_of(atk),
        shot_order: 1,
        weapon: 24,
        body_part: 3,
        requested_damage: 0.0,
        applied_hp_delta: 0.0,    // no HP lost
        applied_armor_delta: 0.0, // no armor lost
        hp_after: 100.0,
        armor_after: 0.0,
        vital_rev: 0,
        attacker_kind: 0,
    });
    assert!(s.handle(zero_loss, addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "a no-loss report is not accepted");
    assert!(drain!(s, Damage).is_empty(), "no event for a no-loss report");
    assert_eq!(
        s.death_context(addr(2), 55, 0).killer,
        None,
        "a no-loss report does not become a killer"
    );
}

#[test]
fn death_is_attributed_to_the_last_damager() {
    // killer/weapon/body_part come from the victim's last accepted damage, NOT the
    // DeathReport pose: the pose weapon here is 0 but the join weapon 24 must win.
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    join(&mut s, addr(3)); // a recipient so the death broadcast is well-formed
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2)); // last_damage = {id 0, weapon 24, part 3}
    drain!(s, Damage);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 0, // pose weapon; must be overridden by the last-damage weapon
            anim_group: 0,
            anim: 0,
        },
        addr(2),
    );
    assert_eq!(
        drain!(s, Death),
        vec![PlayerDeath {
            player: PlayerId(1),
            killer: Some(PlayerId(0)),
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 3,
        }]
    );
}

#[test]
fn death_has_no_killer_when_attacker_departed() {
    // last_damage pins the attacker generation (id + token). If the attacker leaves before the death
    // commits, the killer resolves to None and the weapon falls back to the DeathReport pose (24).
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    join(&mut s, addr(3)); // recipient
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    drain!(s, Damage);
    s.closed(addr(1)); // attacker leaves
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(2),
    );
    assert_eq!(
        drain!(s, Death),
        vec![PlayerDeath {
            player: PlayerId(1),
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: 24, // pose fallback
            body_part: 0,
        }]
    );
}

#[test]
fn environmental_damage_surfaces_player_damage_without_attacker() {
    let mut s = session();
    join(&mut s, addr(1));
    assert!(s.handle(env_report(1, 54), addr(1)).is_empty());
    assert_eq!(
        drain!(s, Damage),
        vec![PlayerDamage {
            victim: PlayerId(0),
            attacker: None,
            actor: None,
            world_weapon: None,
            weapon: 54,
            body_part: 3,
            amount: 25.0,
        }]
    );
    assert_eq!(s.last_damage_seq(&addr(1)), 1);
}

#[test]
fn environmental_damage_needs_a_known_cause_no_attacker_fields_and_a_live_victim() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(env_report(1, 24), addr(1)); // a gun is no environmental cause
    let Inbound::DamageReport(body) = env_report(2, 54) else {
        unreachable!()
    };
    s.handle(
        Inbound::DamageReport(DamageReportBody {
            attacker_token: 7,
            ..body
        }),
        addr(1),
    );
    s.handle(
        Inbound::DamageReport(DamageReportBody { shot_order: 1, ..body }),
        addr(1),
    );
    assert!(drain!(s, Damage).is_empty());
    assert_eq!(s.last_damage_seq(&addr(1)), 0, "nothing accepted");

    kill(&mut s, addr(1));
    s.handle(env_report(3, 54), addr(1));
    assert!(drain!(s, Damage).is_empty(), "a corpse takes no damage");
}

#[test]
fn environmental_damage_is_rate_limited_per_cause_and_deduped_by_seq() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(env_report(1, 53), addr(1));
    s.handle(env_report(1, 54), addr(1)); // replayed seq
    s.handle(env_report(2, 53), addr(1)); // the same cause again within its interval
    assert_eq!(drain!(s, Damage).len(), 1);
    s.handle(env_report(3, 54), addr(1)); // another cause
    assert_eq!(drain!(s, Damage)[0].weapon, 54);

    // The first lethal report of a life is not held to the interval.
    let Inbound::DamageReport(body) = env_report(4, 53) else {
        unreachable!()
    };
    let lethal = |seq: u32| {
        Inbound::DamageReport(DamageReportBody {
            damage_seq: seq,
            hp_after: 0.0,
            ..body
        })
    };
    s.handle(lethal(4), addr(1));
    assert_eq!(drain!(s, Damage).len(), 1);
    s.handle(lethal(5), addr(1));
    assert!(drain!(s, Damage).is_empty(), "one lethal bypass per life");
}

#[test]
fn environmental_damage_last_leaves_the_death_without_a_killer() {
    // The killing blow names the killer, so a fall after a shot is nobody's kill and its cause is the
    // weapon; a shot after the fall names the shooter again.
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    s.handle(env_report(2, 54), addr(2));
    let ctx = s.death_context(addr(2), 0, 0);
    assert_eq!((ctx.killer, ctx.weapon, ctx.body_part), (None, 54, 3));

    s.advance(shot_gap());
    s.handle(shot(2, 24), addr(1));
    s.handle(report(3, 0, gen_of(atk), 2, 24), addr(2));
    assert_eq!(s.death_context(addr(2), 0, 0).killer, Some(0));
}

#[test]
fn respawn_clears_last_damage_attribution() {
    // last_damage lives one life: the respawn grant clears it, so the join no longer attributes a killer
    // even though the same attacker killed the previous life.
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2)); // last_damage stamped
    drain!(s, Damage);
    // Before respawn the join attributes the kill to attacker id 0.
    assert_eq!(s.death_context(addr(2), 0, 0).killer, Some(0));
    // The victim dies then respawns after the respawn time; the grant clears last_damage.
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(2),
    );
    drain!(s, Death);
    s.advance(MIN_RESPAWN_TIME);
    assert!(
        !s.handle(Inbound::RespawnRequest, addr(2)).is_empty(),
        "respawn granted"
    );
    // After the grant: no killer, weapon falls back to the pose (55).
    let ctx = s.death_context(addr(2), 55, 0);
    assert_eq!(ctx.killer, None, "respawn cleared the attribution");
    assert_eq!(ctx.weapon, 55, "unattributed death uses the pose weapon");
}

// --- melee DamageReport: validated by proximity/inventory/cadence, NOT WeaponShot correlation ---

#[test]
fn melee_damage_accepted_in_range_holding_weapon() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s); // attacker synced at [1,2,3]
    sync_victim_close(&mut s); // victim next to the attacker -> within reach
    arm_melee(&mut s, 4); // knife
    // No WeaponShot from the attacker: a melee report (shot_order = 0) is validated by proximity + inventory.
    let sends = s.handle(report(1, 0, gen_of(atk), 0, 4), addr(2));
    assert!(sends.is_empty()); // DamageReport is consumed, not relayed
    assert_eq!(s.last_damage_seq(&addr(2)), 1); // accepted without any shot correlation
}

#[test]
fn a_frozen_player_is_not_credited_with_a_melee_hit() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    s.handle(report(1, 0, gen_of(atk), 0, 0), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "a frozen player throws no punch");
    s.api().set_frozen(PlayerId(0), false).expect("unfreeze");
    s.handle(report(2, 0, gen_of(atk), 0, 0), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 2, "let go, it can again");
}

#[test]
fn a_cuffed_player_is_not_credited_with_a_melee_hit() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Cuffed)
        .expect("cuffed");
    s.handle(report(1, 0, gen_of(atk), 0, 0), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "cuffed hands throw no punch");
}

#[test]
fn melee_damage_accepted_with_fists() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    // Fists (weapon 0) are always "held" — no inventory entry required.
    s.handle(report(1, 0, gen_of(atk), 0, 0), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1);
}

#[test]
fn melee_damage_accepted_with_gift_weapon() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    arm_melee(&mut s, 14); // flower — a gift-slot weapon (slot 10), same close-range damage path
    s.handle(report(1, 0, gen_of(atk), 0, 14), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1);
}

#[test]
fn melee_damage_rejected_when_weapon_not_held() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s); // attacker holds 24 (hitscan) only — no knife in the store
    sync_victim_close(&mut s); // in reach, so the ONLY failing gate is the missing melee weapon
    assert!(s.handle(report(1, 0, gen_of(atk), 0, 4), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn melee_damage_rejected_on_nonzero_shot_order() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    arm_melee(&mut s, 4);
    // Otherwise valid, but a melee report MUST carry shot_order = 0 (wire contract) — a nonzero order is
    // rejected fail-closed rather than silently ignored.
    assert!(s.handle(report(1, 0, gen_of(atk), 1, 4), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn melee_damage_rejected_on_self_attribution() {
    let mut s = session();
    let (_atk, vic) = combat_pair(&mut s); // victim is id 1 (addr 2)
    // The victim names ITSELF as the attacker with fists (which skip the inventory gate, and self-distance is
    // 0) — an impossible melee cause, rejected regardless of proximity/inventory.
    assert!(s.handle(report(1, 1, gen_of(vic), 0, 0), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn melee_damage_rejected_out_of_range() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    arm_melee(&mut s, 4);
    // Move the victim far from the attacker ([1,2,3]) so the proximity gate rejects the melee claim.
    let mut f = test_frame();
    f.pos = [100.0, 0.0, 0.0];
    s.handle(Inbound::PlayerSync { seq: 1, frame: f }, addr(2));
    assert!(s.handle(report(1, 0, gen_of(atk), 0, 4), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn melee_damage_rejected_on_stale_attacker_token() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    arm_melee(&mut s, 4);
    // Names a different attacker generation than the live one.
    assert!(
        s.handle(report(1, 0, gen_of(atk).wrapping_add(1), 0, 4), addr(2))
            .is_empty()
    );
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn melee_damage_cadence_rejects_spam() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    arm_melee(&mut s, 4);
    s.handle(report(1, 0, gen_of(atk), 0, 4), addr(2)); // first hit credited
    assert_eq!(s.last_damage_seq(&addr(2)), 1);
    // A second DISTINCT-seq hit immediately after is inside MELEE_MIN_INTERVAL -> rejected before commit, so
    // the victim's damage seq does not advance (the coarse spam guard).
    s.handle(report(2, 0, gen_of(atk), 0, 4), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1);
}

#[test]
fn gun_butt_hitscan_weapon_reported_as_melee() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s); // attacker holds 24 (deagle), synced at [1,2,3]
    sync_victim_close(&mut s);
    // A point-blank gun-butt/pistol-whip: hitscan weapon id (24) but shot_order 0 (no bullet fired). No
    // WeaponShot exists; the server validates it as close-range melee (attacker holds 24, in reach) and
    // credits it — so the bash is attributed instead of rejected.
    s.handle(report(1, 0, gen_of(atk), 0, 24), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1);
}

#[test]
fn gun_butt_rejected_out_of_range() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    // Victim far from the attacker -> a hitscan-id order-0 report (gun-butt) fails the melee proximity gate,
    // so a spoofed "point-blank bash" from across the map is rejected.
    let mut f = test_frame();
    f.pos = [100.0, 0.0, 0.0];
    s.handle(Inbound::PlayerSync { seq: 1, frame: f }, addr(2));
    assert!(s.handle(report(1, 0, gen_of(atk), 0, 24), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn parachute_melee_reported_as_close_range() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    arm_melee(&mut s, 46); // parachute (slot 11) — the one held item whose point-blank bash deals melee damage
    // No ranged primary: the engine attributes the bash to the item id (46), no bullet -> validated on the melee
    // path.
    s.handle(report(1, 0, gen_of(atk), 0, 46), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1);
}
