use super::*;

// --- grenade projectile sync: ProjectileCreate gameplay path -------------------------

#[test]
fn projectile_create_relays_and_acks_when_valid() {
    let mut s = session();
    thrower_pair(&mut s);
    let sends = s.handle(throw(1, 0.5), addr(1));
    // ServerAck to the sender's reliable stream + one RemoteProjectileCreate to the observer.
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 1 }));
    assert_eq!(sends[1].to, vec![addr(2)]);
    assert!(matches!(
        sends[1].packet,
        Outbound::RemoteProjectileCreate {
            id: 0,
            weapon: 16,
            velocity,
            ..
        } if velocity == [0.5, 0.0, 0.0]
    ));
    // Exactly one PlayerProjectileCreate surfaces to the gamemode and one grenade leaves the store.
    assert_eq!(
        drain!(s, ProjectileCreate),
        vec![PlayerProjectileCreate {
            player: PlayerId(0),
            weapon: 16,
            origin: [1.0, 2.0, 3.0],
            order: 1,
        }]
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(16).unwrap().total_ammo, 4);
}

// --- satchel detonation: SatchelDetonate request path ---------------------------------

#[test]
fn satchel_detonate_blows_the_owner_and_observer_copies_once_allowed() {
    // A spawned+alive player who threw a satchel only asks; once allowed, its own copy gets DetonateSatchels up to
    // the request's event and the observer RemoteSatchelDetonate (no ammo/position gate — detonation carries neither).
    let mut s = session();
    let tok = satchel_thrower_pair(&mut s); // thrower id 0 alive at addr(1), observer id 1 at addr(2), armed w/ 39
    let _throw = s.handle(throw_satchel(1), addr(1)); // arms the detonate latch (reliable event 1)
    let asked = s.handle(Inbound::SatchelDetonate { event_id: 2 }, addr(1));
    assert_eq!(asked.len(), 1, "the press only asks");
    assert!(matches!(asked[0].packet, Outbound::ServerAck { ack: 2 }));
    let requests = drain!(s, SatchelDetonation);
    assert_eq!(requests, vec![SatchelDetonateRequest { player: PlayerId(0) }]);
    let sends = s.api().resolve_satchel_detonation(requests[0], true);
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::DetonateSatchels { through_event: 2, .. }
    ));
    assert_eq!(sends[1].to, vec![addr(2)]);
    assert!(matches!(
        sends[1].packet,
        Outbound::RemoteSatchelDetonate { id: 0, player_token, .. } if player_token == gen_of(tok)
    ));
}

#[test]
fn satchel_detonate_rejects_dead_and_pre_spawn() {
    // A corpse cannot detonate: the reliable stream is still acked, but nothing is asked (lifecycle gate).
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    s.handle(
        Inbound::DeathReport {
            event_id: 2,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    let sends = detonate(&mut s, 3, addr(1), true);
    assert_eq!(sends.len(), 1, "acked only, no relay");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 3 }));
    // Its satchels went with the death (see `a_death_takes_the_satchels_back`), for the gamemode too.
    assert_eq!(
        s.api().detonate_satchels(PlayerId(0)),
        Err(ApiError::NoSatchels(PlayerId(0)))
    );
    assert_eq!(
        s.api().detonate_satchels(PlayerId(42)),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn satchel_detonate_requires_a_live_satchel() {
    // Detonation is tied to real satchels: without a thrown satchel nothing is asked; after a throw it detonates
    // and consumes the latch, so a second press without another throw is dropped.
    let mut s = session();
    satchel_thrower_pair(&mut s);
    let none = detonate(&mut s, 1, addr(1), true);
    assert_eq!(none.len(), 1, "no live satchel -> acked only");
    assert!(matches!(none[0].packet, Outbound::ServerAck { ack: 1 }));
    assert_eq!(
        s.api().detonate_satchels(PlayerId(0)),
        Err(ApiError::NoSatchels(PlayerId(0)))
    );
    let _throw = s.handle(throw_satchel(2), addr(1));
    let first = detonate(&mut s, 3, addr(1), true);
    assert_eq!(
        first.len(),
        3,
        "after a throw: ack + DetonateSatchels + RemoteSatchelDetonate"
    );
    let second = detonate(&mut s, 4, addr(1), true);
    assert_eq!(second.len(), 1, "latch consumed -> second detonate acked only");
    assert!(matches!(second[0].packet, Outbound::ServerAck { ack: 4 }));
}

#[test]
fn a_refused_detonation_keeps_the_satchels_and_presses_are_rate_limited() {
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    let refused = detonate(&mut s, 2, addr(1), false);
    assert_eq!(refused.len(), 1, "a refused press blows nothing up");
    // A press right after is spam: no second event for the handler.
    s.handle(Inbound::SatchelDetonate { event_id: 3 }, addr(1));
    assert!(drain!(s, SatchelDetonation).is_empty(), "within the request interval");
    // The satchel is still live, so the gamemode can still blow it up.
    let sends = s.api().detonate_satchels(PlayerId(0)).expect("still armed");
    assert!(matches!(
        sends[0].packet,
        Outbound::DetonateSatchels { through_event: 3, .. }
    ));
}

// The (recipient, from_event, through_event) of every DestroySatchels in `sends`.
fn destroyed(sends: &[Send]) -> Vec<(SocketAddr, u32, u32)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::DestroySatchels {
                from_event,
                through_event,
                ..
            } => Some((s.to[0], from_event, through_event)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_refused_satchel_throw_is_taken_back_from_its_thrower_only() {
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.api().take_weapon(PlayerId(0), 39).expect("take the satchels");
    let refused = s.handle(throw_satchel(1), addr(1));
    assert_eq!(destroyed(&refused), vec![(addr(1), 1, 1)], "no satchels in the store");
    assert!(
        !refused
            .iter()
            .any(|s| matches!(s.packet, Outbound::RemoteProjectileCreate { .. }))
    );
    // A refused grenade explodes on its own; nothing to take back.
    s.api().give_weapon(PlayerId(0), 16, 1, false).expect("give a grenade");
    let mut grenade = throw_satchel(2);
    if let Inbound::ProjectileCreate { weapon, origin, .. } = &mut grenade {
        *weapon = 16;
        *origin = [500.0, 0.0, 0.0]; // too far from the thrower
    }
    assert!(destroyed(&s.handle(grenade, addr(1))).is_empty());
    // An accepted satchel stays.
    s.api().give_weapon(PlayerId(0), 39, 1, false).expect("give a satchel");
    assert!(destroyed(&s.handle(throw_satchel(3), addr(1))).is_empty());
}

#[test]
fn a_death_takes_the_satchels_back() {
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    let death = |event_id| Inbound::DeathReport {
        event_id,
        weapon: 24,
        anim_group: 0,
        anim: 24,
    };
    // After a granted detonation the owner's copy has none left to take back.
    s.api().detonate_satchels(PlayerId(0)).expect("detonate");
    let detonated = s.handle(death(2), addr(1));
    assert!(
        detonated
            .iter()
            .any(|s| matches!(s.packet, Outbound::PlayerWasted { .. }))
    );
    assert!(destroyed(&detonated).is_empty());
    // Live ones go with the death, on the owner's stream after everything sent before it.
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    let died = s.handle(
        Inbound::DeathReport {
            event_id: 2,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    assert_eq!(destroyed(&died), vec![(addr(1), 0, 2)]);
    assert_eq!(
        s.api().detonate_satchels(PlayerId(0)),
        Err(ApiError::NoSatchels(PlayerId(0)))
    );
}

// The (recipient, event_id) of every ScopeChanged in `sends`.
fn scope_changes(sends: &[Send]) -> Vec<(SocketAddr, u32)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::ScopeChanged { event_id } => Some((s.to[0], event_id)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_throw_from_the_scope_left_is_refused_and_taken_back() {
    let mut s = session();
    satchel_thrower_pair(&mut s);
    let moved = s.api().set_virtual_world(PlayerId(0), 3).expect("move away");
    // The fence goes at every scope change, satchels out or not.
    let fences = scope_changes(&moved);
    assert_eq!(fences.len(), 1);
    assert_eq!(fences[0].0, addr(1));
    let fence = fences[0].1;
    // Thrown before the client received it: from the world it left.
    let stale = s.handle(throw_satchel_seen(1, fence - 1), addr(1));
    assert_eq!(destroyed(&stale), vec![(addr(1), 1, 1)]);
    assert!(
        !stale
            .iter()
            .any(|s| matches!(s.packet, Outbound::RemoteProjectileCreate { .. }))
    );
    assert_eq!(
        s.api().detonate_satchels(PlayerId(0)),
        Err(ApiError::NoSatchels(PlayerId(0)))
    );
    // An echo past what was sent is forged.
    let sent = s.sent_events(&addr(1));
    let forged = s.handle(throw_satchel_seen(2, sent + 1), addr(1));
    assert_eq!(destroyed(&forged), vec![(addr(1), 2, 2)]);
    // Thrown after it: in the new world.
    let fresh = s.handle(throw_satchel_seen(3, fence), addr(1));
    assert!(destroyed(&fresh).is_empty());
    assert!(s.api().detonate_satchels(PlayerId(0)).is_ok());
}

#[test]
fn leaving_the_world_signals_the_owner_and_ends_its_satchels() {
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    // A teleport within the same interior keeps them.
    let sp = s.api().spawn_point();
    let same = s
        .api()
        .teleport(PlayerId(0), test_frame().pos, 0.0, sp.interior)
        .expect("teleport");
    assert!(scope_changes(&same).is_empty());
    assert!(s.api().detonate_satchels(PlayerId(0)).is_ok(), "still out");
    s.advance(MIN_THROW_INTERVAL + Duration::from_millis(5));
    let seen = s.sent_events(&addr(1));
    s.handle(throw_satchel_seen(2, seen), addr(1));
    // The owner's copy drops them with the rest of the scope it left; the server ends them there.
    let moved = s.api().set_virtual_world(PlayerId(0), 3).expect("move away");
    assert_eq!(scope_changes(&moved).len(), 1);
    assert!(destroyed(&moved).is_empty());
    assert_eq!(
        s.api().detonate_satchels(PlayerId(0)),
        Err(ApiError::NoSatchels(PlayerId(0))),
        "no satchel left to blow up"
    );
    // Entering an interior signals it too, an interior teleport after the teleport.
    let indoor = s.api().teleport(PlayerId(0), test_frame().pos, 0.0, 4).expect("indoor");
    let teleport_at = indoor
        .iter()
        .position(|s| matches!(s.packet, Outbound::TeleportPlayer { .. }))
        .expect("teleport");
    let signal_at = indoor
        .iter()
        .position(|s| matches!(s.packet, Outbound::ScopeChanged { .. }))
        .expect("signal");
    assert!(teleport_at < signal_at);
}

#[test]
fn a_detonation_reaches_the_owner_even_while_nobody_sees_it() {
    // The owner's copy blows up up to its last handled event, whether or not anyone else is in its world.
    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.api()
        .set_virtual_world(PlayerId(1), 1)
        .expect("move the observer away");
    s.handle(throw_satchel(1), addr(1));
    s.handle(throw_satchel(2), addr(1));
    let sends = s.api().detonate_satchels(PlayerId(0)).expect("detonate");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::DetonateSatchels { through_event: 2, .. }
    ));
}

// --- server explosions ---------------------------------------------------------------------------------

#[test]
fn a_server_explosion_reaches_the_spawned_players_of_its_world_only() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let tok1 = join(&mut s, addr(2)).token; // id 1
    join(&mut s, addr(3)); // id 2
    s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(4)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(4),
    ); // id 3, still before its spawn
    s.api().set_virtual_world(PlayerId(1), 1).expect("move id 1 away");
    type Seen = (SocketAddr, u8, Option<(u32, u32)>); // recipient, type, creator
    let explosions = |sends: &[Send]| -> Vec<Seen> {
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::CreateExplosion { kind, creator, .. } => Some((s.to[0], kind, creator)),
                _ => None,
            })
            .collect()
    };
    let mut main = explosions(
        &s.api()
            .create_explosion([1.0, 2.0, 3.0], 2, EffectScope::default(), None)
            .expect("explode"),
    );
    main.sort_by_key(|e| e.0.port());
    assert_eq!(
        main,
        vec![(addr(1), 2, None), (addr(3), 2, None)],
        "the main world, spawned only"
    );
    // A creator's explosion is in its world unless told otherwise.
    let theirs = s
        .api()
        .create_explosion([1.0, 2.0, 3.0], 7, EffectScope::default(), Some(PlayerId(1)))
        .expect("explode");
    assert_eq!(explosions(&theirs), vec![(addr(2), 7, Some((1, gen_of(tok1))))]);
    // A field left out is still the creator's when the other is given.
    let only_interior = EffectScope {
        virtual_world: None,
        interior: Some(0),
    };
    let theirs = s
        .api()
        .create_explosion([1.0, 2.0, 3.0], 7, only_interior, Some(PlayerId(1)))
        .expect("the creator's world");
    assert_eq!(explosions(&theirs), vec![(addr(2), 7, Some((1, gen_of(tok1))))]);
    let other = WorldScope {
        virtual_world: 1,
        interior: 0,
        instance: 0,
    };
    assert_eq!(
        explosions(&s.api().create_explosion([0.0; 3], 0, other.into(), None).unwrap()).len(),
        1
    );
    assert_eq!(
        s.api()
            .create_explosion([0.0; 3], 0, WorldScope::default().into(), Some(PlayerId(1))),
        Err(ApiError::PlayerInOtherWorld(PlayerId(1)))
    );
    assert_eq!(
        s.api()
            .create_explosion([0.0; 3], 0, EffectScope::default(), Some(PlayerId(3))),
        Err(ApiError::PlayerNotSpawned(PlayerId(3)))
    );
    assert_eq!(
        s.api()
            .create_explosion([0.0; 3], 0, EffectScope::default(), Some(PlayerId(42))),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
    assert_eq!(
        s.api().create_explosion([0.0; 3], 13, EffectScope::default(), None),
        Err(ApiError::InvalidExplosionType(13))
    );
    assert_eq!(
        s.api()
            .create_explosion([f32::NAN, 0.0, 0.0], 0, EffectScope::default(), None),
        Err(ApiError::InvalidExplosionPosition)
    );
    assert_eq!(
        s.api()
            .create_explosion([0.0, 1.0e9, 0.0], 0, EffectScope::default(), None),
        Err(ApiError::InvalidExplosionPosition)
    );
    let bad_interior = WorldScope {
        virtual_world: 0,
        interior: -1,
        instance: 0,
    };
    assert_eq!(
        s.api().create_explosion([0.0; 3], 0, bad_interior.into(), None),
        Err(ApiError::InvalidInterior(-1))
    );
}

#[test]
fn a_server_explosion_credits_its_creator_with_the_blast_and_its_fire_near_it() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1); // both at [1, 2, 3]
    s.api()
        .create_explosion([200.0, 2.0, 3.0], 2, EffectScope::default(), Some(PlayerId(0)))
        .expect("far explosion");
    assert!(!area_report(&mut s, gen_of(atk), 1, 51), "too far from the victim");
    s.api()
        .create_explosion([3.0, 2.0, 3.0], 2, EffectScope::default(), None)
        .expect("nobody's explosion");
    assert!(
        !area_report(&mut s, gen_of(atk), 2, 51),
        "an explosion without creator credits nobody"
    );
    s.api()
        .create_explosion([3.0, 2.0, 3.0], 2, EffectScope::default(), Some(PlayerId(0)))
        .expect("near explosion");
    assert!(area_report(&mut s, gen_of(atk), 3, 51));
    assert!(area_report(&mut s, gen_of(atk), 4, 37), "its fire");
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 2);
    assert_eq!(damages[0].attacker, Some(PlayerId(0)));
    assert_eq!(damages[0].weapon, 51);
    assert_eq!(damages[1].weapon, 51, "fire from an explosion names the explosion");
}

#[test]
fn a_server_explosion_in_another_world_credits_nobody_here() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1);
    let other = WorldScope {
        virtual_world: 1,
        interior: 0,
        instance: 0,
    };
    s.api()
        .set_virtual_world(PlayerId(0), 1)
        .expect("move the creator away");
    s.api()
        .create_explosion([3.0, 2.0, 3.0], 2, other.into(), Some(PlayerId(0)))
        .expect("explosion in world 1");
    assert!(
        !area_report(&mut s, gen_of(atk), 1, 51),
        "the victim is in the main world"
    );
}

// --- server projectiles --------------------------------------------------------------------------------

fn gamemode_launch(weapon: u32, pos: [f32; 3], direction: Option<[f32; 3]>, speed: Option<f32>) -> ProjectileSpec {
    ProjectileSpec {
        weapon,
        pos,
        direction,
        speed,
        target: None,
    }
}

type Launched = (
    SocketAddr,
    u8,
    [f32; 3],
    [f32; 3],
    Option<(u32, u32)>,
    Option<(u32, u8)>,
);

// Recipient, weapon, velocity, orientation, creator and target of each CreateProjectile in `sends`.
fn launched(sends: &[Send]) -> Vec<Launched> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::CreateProjectile {
                weapon,
                velocity,
                forward,
                creator,
                target,
                ..
            } => Some((s.to[0], weapon, velocity, forward, creator, target)),
            _ => None,
        })
        .collect()
}

// A vehicle at `pos`, in the main world.
fn vehicle_at(s: &mut Session, pos: [f32; 3]) -> VehicleId {
    s.api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
}

#[test]
fn a_server_projectile_reaches_the_spawned_players_of_its_world_as_launched() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let tok1 = join(&mut s, addr(2)).token; // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move id 1 away");
    // A rocket starts at the game's launch speed, 20 m/s, along its unit direction.
    let rocket = gamemode_launch(19, [1.0, 2.0, 30.0], Some([0.0, 3.0, 0.0]), None);
    let sends = s
        .api()
        .create_projectile(rocket, EffectScope::default(), None)
        .expect("launch");
    assert_eq!(
        launched(&sends),
        vec![(addr(1), 19, [0.0, 0.4, 0.0], [0.0, 1.0, 0.0], None, None)]
    );
    // A grenade with no direction or speed drops where it is, and only a rocket is oriented.
    let grenade = gamemode_launch(16, [1.0, 2.0, 30.0], None, None);
    let sends = s
        .api()
        .create_projectile(grenade, EffectScope::default(), None)
        .expect("drop");
    assert_eq!(launched(&sends), vec![(addr(1), 16, [0.0; 3], [0.0; 3], None, None)]);
    let thrown = gamemode_launch(18, [1.0, 2.0, 30.0], Some([0.0, 0.0, -2.0]), Some(10.0));
    let sends = s
        .api()
        .create_projectile(thrown, EffectScope::default(), None)
        .expect("throw");
    assert_eq!(
        launched(&sends),
        vec![(addr(1), 18, [0.0, 0.0, -0.2], [0.0; 3], None, None)]
    );
    // A creator's projectile is in its world unless told otherwise.
    let sends = s
        .api()
        .create_projectile(grenade, EffectScope::default(), Some(PlayerId(1)))
        .expect("the creator's world");
    assert_eq!(
        launched(&sends),
        vec![(addr(2), 16, [0.0; 3], [0.0; 3], Some((1, gen_of(tok1))), None)]
    );
}

#[test]
fn a_server_projectile_is_refused_unless_the_game_launches_it_so() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let none = EffectScope::default();
    let pos = [1.0, 2.0, 30.0];
    let up = Some([0.0, 0.0, 1.0]);
    let car = vehicle_at(&mut s, pos);
    let mut api = s.api();
    assert_eq!(
        api.create_projectile(gamemode_launch(39, pos, None, None), none, None),
        Err(ApiError::InvalidProjectileType(39)),
        "a satchel goes off by its thrower's detonator only"
    );
    assert_eq!(
        api.create_projectile(gamemode_launch(24, pos, None, None), none, None),
        Err(ApiError::InvalidProjectileType(24))
    );
    assert_eq!(
        api.create_projectile(gamemode_launch(19, pos, None, None), none, None),
        Err(ApiError::InvalidProjectileDirection),
        "a rocket needs a direction"
    );
    assert_eq!(
        api.create_projectile(gamemode_launch(16, pos, Some([0.0; 3]), None), none, None),
        Err(ApiError::InvalidProjectileDirection)
    );
    assert_eq!(
        api.create_projectile(gamemode_launch(19, pos, up, Some(251.0)), none, None),
        Err(ApiError::InvalidProjectileSpeed(251.0))
    );
    assert_eq!(
        api.create_projectile(gamemode_launch(19, pos, up, Some(-1.0)), none, None),
        Err(ApiError::InvalidProjectileSpeed(-1.0))
    );
    assert_eq!(
        api.create_projectile(gamemode_launch(16, [f32::NAN, 0.0, 0.0], None, None), none, None),
        Err(ApiError::InvalidProjectilePosition)
    );
    let homing = |weapon, target| ProjectileSpec {
        target: Some(target),
        ..gamemode_launch(weapon, pos, up, None)
    };
    assert_eq!(
        api.create_projectile(homing(19, car), none, None),
        Err(ApiError::ProjectileTargetNotHoming(19))
    );
    assert_eq!(
        api.create_projectile(homing(20, VehicleId(999)), none, None),
        Err(ApiError::VehicleNotFound(VehicleId(999)))
    );
    let other = WorldScope {
        virtual_world: 1,
        interior: 0,
        instance: 0,
    };
    assert_eq!(
        api.create_projectile(homing(20, car), other.into(), None),
        Err(ApiError::TargetInOtherWorld(car))
    );
    assert!(api.create_projectile(homing(20, car), none, None).is_ok());
    assert_eq!(
        api.create_projectile(gamemode_launch(16, pos, None, None), other.into(), Some(PlayerId(0))),
        Err(ApiError::PlayerInOtherWorld(PlayerId(0)))
    );
}

#[test]
fn a_server_projectile_credits_its_creator_with_what_it_blows_up_near_its_flight() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1); // both at [1, 2, 3]
    // Nobody is credited with a projectile that has no creator: its damage is environmental.
    s.api()
        .create_projectile(
            gamemode_launch(16, [3.0, 2.0, 3.0], None, None),
            EffectScope::default(),
            None,
        )
        .expect("nobody's grenade");
    assert!(!area_report(&mut s, gen_of(atk), 1, 51));
    s.handle(env_report(2, 51), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 2, "environmental damage");
    // A grenade dropped 100 m away never reaches the victim.
    s.api()
        .create_projectile(
            gamemode_launch(16, [101.0, 2.0, 3.0], None, None),
            EffectScope::default(),
            Some(PlayerId(0)),
        )
        .expect("far grenade");
    assert!(!area_report(&mut s, gen_of(atk), 3, 51));
    // A rocket from 400 m at 250 m/s flies to it within its fuse.
    let rocket = gamemode_launch(19, [401.0, 2.0, 3.0], Some([-1.0, 0.0, 0.0]), Some(250.0));
    s.api()
        .create_projectile(rocket, EffectScope::default(), Some(PlayerId(0)))
        .expect("fast rocket");
    assert!(area_report(&mut s, gen_of(atk), 4, 51));
    assert!(area_report(&mut s, gen_of(atk), 5, 37), "its fire");
    let damages = drain!(s, Damage);
    let credited: Vec<_> = damages.iter().map(|d| (d.attacker, d.weapon)).collect();
    assert_eq!(
        credited,
        vec![(None, 51), (Some(PlayerId(0)), 19), (Some(PlayerId(0)), 19)],
        "the projectile's own weapon, the environment's cause without a creator"
    );
}

#[test]
fn a_server_heat_seeking_rocket_credits_its_creator_near_its_target_wherever_it_flew() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1);
    let car = vehicle_at(&mut s, test_frame().pos);
    let spec = ProjectileSpec {
        target: Some(car),
        ..gamemode_launch(20, [1001.0, 2.0, 3.0], Some([-1.0, 0.0, 0.0]), None)
    };
    s.api()
        .create_projectile(spec, EffectScope::default(), Some(PlayerId(0)))
        .expect("lock-on");
    assert!(area_report(&mut s, gen_of(atk), 1, 51));
    assert_eq!(drain!(s, Damage)[0].weapon, 20);
}

#[test]
fn a_server_bomb_credits_its_creator_in_the_column_below_its_launch() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1);
    s.api()
        .create_projectile(
            gamemode_launch(21, [201.0, 2.0, 800.0], None, None),
            EffectScope::default(),
            Some(PlayerId(0)),
        )
        .expect("a bomb beside the victim");
    assert!(!area_report(&mut s, gen_of(atk), 1, 51));
    s.api()
        .create_projectile(
            gamemode_launch(21, [1.0, 2.0, 800.0], None, None),
            EffectScope::default(),
            Some(PlayerId(0)),
        )
        .expect("a bomb above the victim");
    s.advance(Duration::from_secs(10));
    assert!(area_report(&mut s, gen_of(atk), 2, 51), "it falls for long");
    assert_eq!(drain!(s, Damage)[0].weapon, 21);
}

#[test]
fn a_server_projectile_that_does_not_hurt_leaves_no_cause() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1);
    for weapon in [17, 58] {
        s.api()
            .create_projectile(
                gamemode_launch(weapon, [3.0, 2.0, 3.0], None, None),
                EffectScope::default(),
                Some(PlayerId(0)),
            )
            .expect("launch");
    }
    assert!(!area_report(&mut s, gen_of(atk), 1, 51));
    assert!(!area_report(&mut s, gen_of(atk), 2, 37));
}

#[test]
fn a_server_fire_reaches_the_spawned_players_of_its_world_only() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let tok1 = join(&mut s, addr(2)).token; // id 1
    join(&mut s, addr(3)); // id 2
    s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(4)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(4),
    ); // id 3, still before its spawn
    s.api().set_virtual_world(PlayerId(1), 1).expect("move id 1 away");
    type Seen = (SocketAddr, f32, Option<(u32, u32)>); // recipient, size, creator
    let fires = |sends: &[Send]| -> Vec<Seen> {
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::CreateFire { size, creator, .. } => Some((s.to[0], size, creator)),
                _ => None,
            })
            .collect()
    };
    let mut main = fires(
        &s.api()
            .create_fire([1.0, 2.0, 3.0], 2.5, EffectScope::default(), None)
            .expect("fire"),
    );
    main.sort_by_key(|f| f.0.port());
    assert_eq!(
        main,
        vec![(addr(1), 2.5, None), (addr(3), 2.5, None)],
        "the main world, spawned only"
    );
    let theirs = s
        .api()
        .create_fire(
            [1.0, 2.0, 3.0],
            MIN_FIRE_SIZE,
            EffectScope::default(),
            Some(PlayerId(1)),
        )
        .expect("the creator's world");
    assert_eq!(fires(&theirs), vec![(addr(2), MIN_FIRE_SIZE, Some((1, gen_of(tok1))))]);
    assert_eq!(
        s.api()
            .create_fire([0.0; 3], 1.0, WorldScope::default().into(), Some(PlayerId(1))),
        Err(ApiError::PlayerInOtherWorld(PlayerId(1)))
    );
    assert_eq!(
        s.api()
            .create_fire([0.0; 3], 1.0, EffectScope::default(), Some(PlayerId(3))),
        Err(ApiError::PlayerNotSpawned(PlayerId(3)))
    );
    for size in [0.5, MAX_FIRE_SIZE + 0.5, f32::NAN] {
        assert!(matches!(
            s.api().create_fire([0.0; 3], size, EffectScope::default(), None),
            Err(ApiError::InvalidFireSize(_))
        ));
    }
    assert_eq!(
        s.api()
            .create_fire([f32::NAN, 0.0, 0.0], 1.0, EffectScope::default(), None),
        Err(ApiError::InvalidFirePosition)
    );
    assert_eq!(
        s.api()
            .create_fire([0.0, 0.0, 5000.0], 1.0, EffectScope::default(), None),
        Err(ApiError::InvalidFirePosition)
    );
    let bad_interior = WorldScope {
        virtual_world: 0,
        interior: 256,
        instance: 0,
    };
    assert_eq!(
        s.api().create_fire([0.0; 3], 1.0, bad_interior.into(), None),
        Err(ApiError::InvalidInterior(256))
    );
}

#[test]
fn a_server_fire_credits_its_creator_with_the_burns_near_it() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1); // both at [1, 2, 3]
    s.api()
        .create_fire([3.0, 2.0, 3.0], 1.0, EffectScope::default(), None)
        .expect("nobody's fire");
    assert!(
        !area_report(&mut s, gen_of(atk), 1, 37),
        "a fire without creator credits nobody"
    );
    assert!(!area_report(&mut s, gen_of(atk), 2, 51), "a fire is no blast");
    s.api()
        .create_fire([3.0, 2.0, 3.0], 1.0, EffectScope::default(), Some(PlayerId(0)))
        .expect("near fire");
    assert!(area_report(&mut s, gen_of(atk), 3, 37));
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1);
    assert_eq!(damages[0].attacker, Some(PlayerId(0)));
    assert_eq!(damages[0].weapon, 37);
}

#[test]
fn a_server_fire_in_another_world_credits_nobody_here() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 1);
    s.api()
        .set_virtual_world(PlayerId(0), 1)
        .expect("move the creator away");
    let other = WorldScope {
        virtual_world: 1,
        interior: 0,
        instance: 0,
    };
    s.api()
        .create_fire([3.0, 2.0, 3.0], 1.0, other.into(), Some(PlayerId(0)))
        .expect("fire in world 1");
    assert!(
        !area_report(&mut s, gen_of(atk), 1, 37),
        "the victim is in the main world"
    );
}

#[test]
fn extinguishing_reaches_the_spawned_players_of_its_world_only() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move id 1 away");
    let put_out = |sends: &[Send]| -> Vec<(SocketAddr, f32)> {
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::ExtinguishFire { radius, .. } => Some((s.to[0], radius)),
                _ => None,
            })
            .collect()
    };
    let main = s
        .api()
        .extinguish_fire([1.0, 2.0, 3.0], 5.0, EffectScope::default())
        .expect("extinguish");
    assert_eq!(put_out(&main), vec![(addr(1), 5.0)]);
    let other = WorldScope {
        virtual_world: 1,
        interior: 0,
        instance: 0,
    };
    let theirs = s
        .api()
        .extinguish_fire([1.0, 2.0, 3.0], MAX_EXTINGUISH_RADIUS, other.into())
        .expect("extinguish in world 1");
    assert_eq!(put_out(&theirs), vec![(addr(2), MAX_EXTINGUISH_RADIUS)]);
    for radius in [0.0, -1.0, MAX_EXTINGUISH_RADIUS + 1.0, f32::INFINITY] {
        assert!(matches!(
            s.api().extinguish_fire([0.0; 3], radius, EffectScope::default()),
            Err(ApiError::InvalidExtinguishRadius(_))
        ));
    }
    assert_eq!(
        s.api()
            .extinguish_fire([0.0, f32::NAN, 0.0], 1.0, EffectScope::default()),
        Err(ApiError::InvalidFirePosition)
    );
}

#[test]
fn fire_is_credited_to_a_firing_flamethrower_or_a_molotov() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 37, 500);
    let mut f = test_frame();
    f.weapon = 37;
    f.keys = 0;
    s.handle(Inbound::PlayerSync { seq: 2, frame: f }, addr(1));
    assert!(!area_report(&mut s, gen_of(atk), 1, 37), "held but not firing");
    f.keys = crate::protocol::KEY_FIRE;
    s.handle(Inbound::PlayerSync { seq: 3, frame: f }, addr(1));
    assert!(area_report(&mut s, gen_of(atk), 2, 37));
    assert_eq!(drain!(s, Damage)[0].weapon, 37);
    assert!(
        !area_report(&mut s, gen_of(atk), 3, 51),
        "a flamethrower explains fire, not an explosion"
    );

    s.api().give_weapon(PlayerId(0), 18, 5, false).expect("give molotovs");
    s.handle(launch(1, 18, [1.0, 2.0, 3.0]), addr(1));
    s.advance(fire_gap());
    assert!(area_report(&mut s, gen_of(atk), 4, 37));
    assert_eq!(drain!(s, Damage)[0].weapon, 18, "the newest cause wins");
}

// Clears the per-attacker fire report cadence.
fn fire_gap() -> Duration {
    Duration::from_millis(210)
}

#[test]
fn a_blast_is_spent_for_a_victim_once_its_hits_are_over() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 5);
    s.handle(throw(1, 0.5), addr(1));
    assert!(area_report(&mut s, gen_of(atk), 1, 51));
    assert!(area_report(&mut s, gen_of(atk), 2, 51), "one blast may hit twice");
    assert!(
        !area_report(&mut s, gen_of(atk), 3, 51),
        "a third hit exceeds the blast's budget"
    );
    s.advance(Duration::from_millis(310)); // throw cadence
    s.handle(throw(2, 0.5), addr(1));
    assert!(area_report(&mut s, gen_of(atk), 3, 51), "a new grenade is a new cause");
    s.advance(Duration::from_millis(1500));
    assert!(
        !area_report(&mut s, gen_of(atk), 4, 51),
        "the blast's hits on this victim are over"
    );
}

#[test]
fn fire_reports_from_one_attacker_are_rate_limited() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 18, 5);
    s.handle(launch(1, 18, [1.0, 2.0, 3.0]), addr(1));
    assert!(area_report(&mut s, gen_of(atk), 1, 37));
    assert!(
        !area_report(&mut s, gen_of(atk), 2, 37),
        "faster than the client's fire report interval"
    );

    // A second attacker in between does not reset the first one's interval.
    let other = join(&mut s, addr(3)).token; // id 2
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(3),
    );
    s.api()
        .give_weapon(PlayerId(2), 18, 5, false)
        .expect("arm the second attacker");
    s.handle(launch(1, 18, [1.0, 2.0, 3.0]), addr(3));
    s.handle(report(2, 2, gen_of(other), 0, 37), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 2);
    assert!(!area_report(&mut s, gen_of(atk), 3, 37), "A -> B -> A stays limited");

    // The lethal tick is sent at once and must be credited.
    s.handle(
        Inbound::DamageReport(DamageReportBody {
            damage_seq: 3,
            attacker_id: 0,
            attacker_token: gen_of(atk),
            shot_order: 0,
            weapon: 37,
            body_part: 3,
            requested_damage: 1.0,
            applied_hp_delta: -1.0,
            applied_armor_delta: 0.0,
            hp_after: 0.0,
            armor_after: 0.0,
            vital_rev: 0,
            attacker_kind: 0,
        }),
        addr(2),
    );
    assert_eq!(
        s.last_damage_seq(&addr(2)),
        3,
        "the lethal report bypasses the interval"
    );
    s.handle(
        Inbound::DamageReport(DamageReportBody {
            damage_seq: 4,
            attacker_id: 0,
            attacker_token: gen_of(atk),
            shot_order: 0,
            weapon: 37,
            body_part: 3,
            requested_damage: 1.0,
            applied_hp_delta: -1.0,
            applied_armor_delta: 0.0,
            hp_after: 0.0,
            armor_after: 0.0,
            vital_rev: 0,
            attacker_kind: 0,
        }),
        addr(2),
    );
    assert_eq!(s.last_damage_seq(&addr(2)), 3, "one lethal bypass per life");
}

#[test]
fn a_lethal_report_on_the_reliable_lane_names_the_killer() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 5);
    s.handle(throw(1, 0.5), addr(1));
    let lethal = |event_id: u32, seq: u32, hp_after: f32| Inbound::LethalDamageReport {
        event_id,
        report: DamageReportBody {
            damage_seq: seq,
            attacker_id: 0,
            attacker_token: gen_of(atk),
            shot_order: 0,
            weapon: 51,
            body_part: 3,
            requested_damage: 82.5,
            applied_hp_delta: -(75.0 - hp_after),
            applied_armor_delta: 0.0,
            hp_after,
            armor_after: 0.0,
            vital_rev: 0,
            attacker_kind: 0,
        },
    };
    let alive = s.handle(lethal(1, 1, 10.0), addr(2));
    assert_eq!(server_ack_to(&alive, addr(2)), Some(1));
    assert_eq!(
        s.last_damage_seq(&addr(2)),
        0,
        "a report that leaves the victim alive is not lethal"
    );

    let sends = s.handle(lethal(2, 2, 0.0), addr(2));
    assert_eq!(server_ack_to(&sends, addr(2)), Some(2));
    assert_eq!(drain!(s, Damage)[0].weapon, 16);
    s.handle(
        Inbound::DeathReport {
            event_id: 3,
            weapon: 51,
            anim_group: 0,
            anim: 0,
        },
        addr(2),
    );
    assert_eq!(drain!(s, Death)[0].killer, Some(PlayerId(0)));
}

#[test]
fn a_new_life_starts_without_the_fire_report_interval() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 18, 5);
    s.handle(launch(1, 18, [1.0, 2.0, 3.0]), addr(1));
    assert!(area_report(&mut s, gen_of(atk), 1, 37));
    kill(&mut s, addr(2));
    let point = s.api().spawn_point();
    s.api()
        .set_respawn(PlayerId(1), Duration::ZERO, point)
        .expect("known id");
    s.handle(Inbound::RespawnRequest, addr(2));
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: test_frame(),
        },
        addr(2),
    );
    assert!(
        area_report(&mut s, gen_of(atk), 2, 37),
        "the first fire hit of the new life is not limited by the old one"
    );
}

#[test]
fn spray_is_credited_to_a_spraying_attacker_in_range() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 41, 500);
    let spray_at = |s: &mut Session, seq: u32, keys: u32, pos: [f32; 3]| {
        let mut f = test_frame();
        f.pos = pos;
        f.weapon = 41;
        f.keys = keys;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
    };
    spray_at(&mut s, 2, 0, [1.0, 2.0, 3.0]);
    assert!(!area_report(&mut s, gen_of(atk), 1, 41), "held but not spraying");
    spray_at(&mut s, 3, crate::protocol::KEY_FIRE, [1.0, 2.0, 3.0]);
    assert!(
        !area_report(&mut s, gen_of(atk), 1, 42),
        "a spraycan is not an extinguisher"
    );
    assert!(area_report(&mut s, gen_of(atk), 1, 41));
    assert_eq!(drain!(s, Damage)[0].weapon, 41);

    // Spraying 40 units away explains nothing at the victim.
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 41, 500);
    let mut f = test_frame();
    f.pos = [41.0, 2.0, 3.0];
    f.weapon = 41;
    f.keys = crate::protocol::KEY_FIRE;
    s.handle(Inbound::PlayerSync { seq: 2, frame: f }, addr(1));
    assert!(!area_report(&mut s, gen_of(atk), 1, 41));
}

#[test]
fn a_moving_flamethrower_keeps_the_fire_it_left_behind_attributable() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 37, 500);
    let flame_at = |s: &mut Session, seq: u32, pos: [f32; 3]| {
        let mut f = test_frame();
        f.pos = pos;
        f.weapon = 37;
        f.keys = crate::protocol::KEY_FIRE;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
    };
    flame_at(&mut s, 2, [1.0, 2.0, 3.0]);
    flame_at(&mut s, 3, [300.0, 2.0, 3.0]);
    assert!(
        area_report(&mut s, gen_of(atk), 1, 37),
        "the victim burns where the attacker fired first"
    );
}

#[test]
fn an_area_cause_does_not_reach_another_world() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 5);
    s.handle(throw(1, 0.5), addr(1));
    s.api().set_virtual_world(PlayerId(1), 1).expect("move the victim");
    assert!(!area_report(&mut s, gen_of(atk), 1, 51));
    s.api().set_virtual_world(PlayerId(1), 0).expect("move the victim back");
    assert!(area_report(&mut s, gen_of(atk), 2, 51));
}

#[test]
fn projectile_create_rejects_non_projectile_weapon() {
    // weapon 24 is hitscan, not a grenade — dropped, but the reliable stream is still acked.
    let mut s = session();
    thrower_pair(&mut s);
    let bad = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 24,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.5, 0.0, 0.0],
        forward: [0.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    };
    let sends = s.handle(bad, addr(1));
    assert_eq!(sends.len(), 1);
    assert!(matches!(sends[0].packet, Outbound::ServerAck { .. }));
    assert!(drain!(s, ProjectileCreate).is_empty());
}

#[test]
fn projectile_create_relays_a_molotov() {
    // Molotov (18) is a relayed projectile family, same path as the grenade.
    let mut s = session();
    thrower_pair(&mut s); // holds grenades; give it molotovs too
    s.api().give_weapon(PlayerId(0), 18, 5, false).expect("give molotovs");
    let throw18 = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 18,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.3, 0.0, 0.0],
        forward: [0.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    };
    let sends = s.handle(throw18, addr(1));
    assert_eq!(sends.len(), 2, "ServerAck + RemoteProjectileCreate");
    assert!(matches!(
        sends[1].packet,
        Outbound::RemoteProjectileCreate { weapon: 18, .. }
    ));
    assert_eq!(
        drain!(s, ProjectileCreate),
        vec![PlayerProjectileCreate {
            player: PlayerId(0),
            weapon: 18,
            origin: [1.0, 2.0, 3.0],
            order: 1,
        }]
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(18).unwrap().total_ammo, 4);
}

#[test]
fn projectile_create_relays_a_teargas() {
    // Teargas (17) is a relayed projectile family, same path as the grenade/molotov.
    let mut s = session();
    thrower_pair(&mut s); // holds grenades; give it teargas too
    s.api().give_weapon(PlayerId(0), 17, 5, false).expect("give teargas");
    let throw17 = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 17,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.3, 0.0, 0.0],
        forward: [0.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    };
    let sends = s.handle(throw17, addr(1));
    assert_eq!(sends.len(), 2, "ServerAck + RemoteProjectileCreate");
    assert!(matches!(
        sends[1].packet,
        Outbound::RemoteProjectileCreate { weapon: 17, .. }
    ));
    assert_eq!(
        drain!(s, ProjectileCreate),
        vec![PlayerProjectileCreate {
            player: PlayerId(0),
            weapon: 17,
            origin: [1.0, 2.0, 3.0],
            order: 1,
        }]
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(17).unwrap().total_ammo, 4);
}

#[test]
fn projectile_create_relays_a_rocket_and_spends_launcher_ammo() {
    // A rocket (projectile 19) is fired from the launcher (35). The wire carries the projectile
    // id 19; the server resolves the backing launcher (35) for the ammo gate, so firing spends launcher ammo.
    let mut s = session();
    thrower_pair(&mut s);
    s.api()
        .give_weapon(PlayerId(0), 35, 5, false)
        .expect("give rocket launcher");
    let fire = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 19,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.4, 0.0, 0.0],
        forward: [0.6, -0.8, 0.0], // rocket aim orientation, relayed opaquely
        from_vehicle: false,
        target: None,
    };
    let sends = s.handle(fire, addr(1));
    assert_eq!(sends.len(), 2, "ServerAck + RemoteProjectileCreate");
    // The rocket's aim orientation is relayed verbatim alongside velocity.
    assert!(matches!(
        sends[1].packet,
        Outbound::RemoteProjectileCreate {
            weapon: 19,
            forward: [0.6, -0.8, 0.0],
            launcher: None,
            target: None,
            ..
        }
    ));
    assert_eq!(
        drain!(s, ProjectileCreate),
        vec![PlayerProjectileCreate {
            player: PlayerId(0),
            weapon: 19,
            origin: [1.0, 2.0, 3.0],
            order: 1,
        }]
    );
    // The launcher (35), not the projectile id (19), loses the round.
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(35).unwrap().total_ammo, 4);
}

#[test]
fn a_relayed_forward_is_a_unit_rocket_direction_or_zero() {
    assert_eq!(projectile_forward(19, [0.6, -0.8, 0.0]), [0.6, -0.8, 0.0]);
    assert_eq!(projectile_forward(19, [3.0, 4.0, 0.0]), [0.6, 0.8, 0.0]);
    assert_eq!(
        projectile_forward(20, [f32::MAX, f32::MAX, 0.0]),
        [0.70710677, 0.70710677, 0.0]
    );
    assert_eq!(projectile_forward(19, [1e-30, 0.0, 0.0]), [0.0; 3], "no direction");
    assert_eq!(
        projectile_forward(16, [1.0, 0.0, 0.0]),
        [0.0; 3],
        "a grenade is not oriented"
    );
}

#[test]
fn projectile_create_relays_a_rocket_from_the_heat_seek_launcher() {
    // A heat-seek launcher (36) fired WITHOUT a lock produces a plain rocket (projectile 19) - the
    // backing-weapon gate accepts 36 and spends its ammo.
    let mut s = session();
    thrower_pair(&mut s);
    s.api()
        .give_weapon(PlayerId(0), 36, 5, false)
        .expect("give heat-seek launcher");
    let fire = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 19,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.4, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    };
    let sends = s.handle(fire, addr(1));
    assert_eq!(sends.len(), 2, "ServerAck + RemoteProjectileCreate");
    // The heat-seek launcher (36) backs the plain rocket and loses the round.
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(36).unwrap().total_ammo, 4);
}

#[test]
fn projectile_create_rejects_a_rocket_without_a_launcher() {
    // Holding no launcher (35/36) in the heavy slot: the rocket's backing-weapon gate reports NotHeld.
    let mut s = session();
    thrower_pair(&mut s); // holds grenades only
    let fire = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 19,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.4, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    };
    let sends = s.handle(fire, addr(1));
    assert_eq!(sends.len(), 1, "ServerAck only - the rocket is dropped, not relayed");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { .. }));
    assert!(drain!(s, ProjectileCreate).is_empty());
}

#[test]
fn projectile_create_rejects_dead_and_pre_spawn_throwers() {
    // A corpse cannot throw and a pre-spawn player has no ped — both gate out before inventory (lifecycle first).
    let mut s = session();
    thrower_pair(&mut s);
    kill(&mut s, addr(1)); // DeathReport consumes event_id 1 on this connection
    let dead = s.handle(throw(2, 0.5), addr(1)); // so the throw is event_id 2
    assert_eq!(dead.len(), 1);
    assert!(
        matches!(dead[0].packet, Outbound::ServerAck { .. }),
        "dead thrower acked, not relayed"
    );

    // A registered-but-unspawned player (raw hello, no RequestSpawn) is dropped too.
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
    assert_eq!(s.handle(throw(1, 0.5), addr(3)).len(), 1, "pre-spawn thrower dropped");
    assert!(drain!(s, ProjectileCreate).is_empty());
}

#[test]
fn projectile_create_requires_inventory_backing() {
    // A throw must be backed by the server-owned store: no grenade held -> dropped; the last
    // grenade is accepted and drains the store; a dry throw is then dropped.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s); // holds 24, NOT 16
    assert_eq!(
        s.handle(throw(1, 0.5), addr(1)).len(),
        1,
        "no grenade held -> acked, dropped"
    );
    assert!(drain!(s, ProjectileCreate).is_empty());

    s.api()
        .give_weapon(PlayerId(0), 16, 1, false)
        .expect("give one grenade");
    assert_eq!(s.handle(throw(2, 0.5), addr(1)).len(), 2, "last grenade accepted");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(16).unwrap().total_ammo, 0);

    s.advance(Duration::from_millis(305)); // clear the throw cadence so no-ammo is the sole reason
    assert_eq!(s.handle(throw(3, 0.5), addr(1)).len(), 1, "dry -> dropped");
    assert_eq!(drain!(s, ProjectileCreate).len(), 1, "only the accepted throw surfaced");
}

#[test]
fn projectile_create_rejects_far_origin_and_out_of_range_velocity() {
    let mut s = session();
    thrower_pair(&mut s);
    let far = Inbound::ProjectileCreate {
        event_id: 1,
        seen_event: 0,
        weapon: 16,
        origin: [1000.0, 2.0, 3.0],
        velocity: [0.5, 0.0, 0.0],
        forward: [0.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    };
    assert_eq!(
        s.handle(far, addr(1)).len(),
        1,
        "an origin far from the thrower dropped"
    );
    assert_eq!(
        s.handle(throw(2, 6.0), addr(1)).len(),
        1,
        "speed beyond MAX_PROJECTILE_SPEED dropped"
    );
    assert!(drain!(s, ProjectileCreate).is_empty());
}

#[test]
fn projectile_create_rejects_throw_cadence() {
    // Coarse spam guard: two in-order throws inside MIN_THROW_INTERVAL -> the second is acked but dropped.
    let mut s = session();
    thrower_pair(&mut s);
    assert_eq!(s.handle(throw(1, 0.5), addr(1)).len(), 2, "first throw accepted");
    assert_eq!(
        s.handle(throw(2, 0.5), addr(1)).len(),
        1,
        "immediate next -> cadence dropped"
    );
    s.advance(Duration::from_millis(305));
    assert_eq!(s.handle(throw(3, 0.5), addr(1)).len(), 2, "cadence cleared -> accepted");
}

#[test]
fn projectile_create_dedup_and_gap_dont_double_apply() {
    // The reliable rx stream dedups: a duplicate/gap is re-acked but never re-delivered, so it neither relays,
    // re-surfaces an event, nor double-decrements ammo.
    let mut s = session();
    thrower_pair(&mut s); // 5 grenades
    assert_eq!(s.handle(throw(1, 0.5), addr(1)).len(), 2, "accepted");
    let dup = s.handle(throw(1, 0.5), addr(1));
    assert_eq!(dup.len(), 1);
    assert!(
        matches!(dup[0].packet, Outbound::ServerAck { .. }),
        "duplicate re-acked, not relayed"
    );
    let gap = s.handle(throw(3, 0.5), addr(1)); // event_id 2 expected -> 3 is a future gap
    assert_eq!(gap.len(), 1);
    assert!(
        matches!(gap[0].packet, Outbound::ServerAck { ack: 1 }),
        "gap acked with last contiguous id"
    );
    assert_eq!(drain!(s, ProjectileCreate).len(), 1, "only the in-order throw surfaced");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(16).unwrap().total_ammo, 4);
}

#[test]
fn frame_reconciles_weapon_store_under_the_rev_guard() {
    // ADR 0024: the owner's Frame moves the store only with the CURRENT rev echoed, only
    // DOWNWARD on ammo, and only within the inventory on armed.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let sync = |s: &mut Session, seq: u32, f: Frame| {
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
    };
    // Consume the connect spawn edge on a plain frame first (rev 0 == fresh store rev 0).
    sync(&mut s, 1, test_frame());
    s.api().give_weapon(PlayerId(0), 24, 100, true).expect("give"); // rev 1
    let view = |s: &mut Session| s.api().player(PlayerId(0)).unwrap();

    // A frame still echoing rev 0 (sent before the client applied the give) is IGNORED — the in-flight
    // grant race cannot drag the fresh store down.
    let mut f = test_frame();
    (f.weapon, f.clip, f.total, f.weapon_rev) = (24, 1, 2, 0);
    sync(&mut s, 2, f);
    assert_eq!(view(&mut s).weapon(24).unwrap().total_ammo, 100, "stale rev ignored");

    // The same observation with the CURRENT rev moves the ammo DOWN (the player spent it)...
    (f.clip, f.total, f.weapon_rev) = (5, 40, 1);
    sync(&mut s, 3, f);
    assert_eq!(view(&mut s).weapon(24).unwrap().total_ammo, 40);
    assert_eq!(view(&mut s).weapon(24).unwrap().clip_ammo, 5);

    // ...but never UP: refills are facade-only.
    f.total = 90;
    sync(&mut s, 4, f);
    assert_eq!(
        view(&mut s).weapon(24).unwrap().total_ammo,
        40,
        "upward observation ignored"
    );

    // Armed follows the observation only within the inventory: a weapon the store does not hold cannot be
    // self-granted through the frame; fists (0) always can.
    f.weapon = 28;
    sync(&mut s, 5, f);
    assert_eq!(view(&mut s).armed_weapon, 24, "not-held armed observation ignored");
    f.weapon = 0;
    sync(&mut s, 6, f);
    assert_eq!(view(&mut s).armed_weapon, 0, "fists observation accepted");
}

#[test]
fn a_relayed_frame_wields_and_fires_only_what_the_server_gave() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sync = |s: &mut Session, seq: u32, f: Frame| s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
    // A flamethrower fired without one: the others see the fists, without the ammo the frame made up.
    let mut f = test_frame();
    (f.weapon, f.clip, f.total, f.keys) = (37, 500, 500, KEY_FIRE);
    let relayed = relayed_frame(&sync(&mut s, 1, f));
    assert_eq!((relayed.weapon, relayed.clip, relayed.total), (0, 0, 0));

    // Given, it shows with the store's ammo; a rifle held but empty shows without its fire.
    s.api().give_weapon(PlayerId(0), 37, 50, true).expect("give"); // rev 1
    s.api().give_weapon(PlayerId(0), 31, 0, false).expect("give"); // rev 2
    (f.total, f.weapon_rev) = (9999, 2);
    let relayed = relayed_frame(&sync(&mut s, 2, f));
    assert_eq!((relayed.weapon, relayed.total), (37, 50), "store ammo, not the frame's");
    assert_ne!(relayed.keys & KEY_FIRE, 0, "a loaded flamethrower fires");
    f.weapon = 31;
    let relayed = relayed_frame(&sync(&mut s, 3, f));
    assert_eq!(relayed.weapon, 31);
    assert_eq!(relayed.keys & KEY_FIRE, 0, "an empty rifle does not");
}

#[test]
fn a_held_continuous_weapon_runs_dry_even_with_a_frozen_counter() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().give_weapon(PlayerId(0), 37, 20, true).expect("give"); // rev 1
    let mut f = test_frame();
    (f.weapon, f.clip, f.total, f.weapon_rev, f.keys) = (37, 20, 20, 1, KEY_FIRE);
    let mut seq = 0;
    let mut sync = |s: &mut Session, f: Frame| {
        seq += 1;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1))
    };
    let total = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().weapon(37).unwrap().total_ammo;
    sync(&mut s, f);
    // One second of fire spends the floor, though the frame still claims a full tank.
    for _ in 0..4 {
        s.advance(Duration::from_millis(250));
        sync(&mut s, f);
    }
    assert_eq!(total(&mut s), 10);
    // A frame interval longer than a lost release could hide counts only up to the step bound, and released fire
    // spends nothing.
    s.advance(Duration::from_secs(5));
    f.keys = 0;
    sync(&mut s, f);
    assert_eq!(total(&mut s), 8);
    s.advance(Duration::from_secs(5));
    sync(&mut s, f);
    assert_eq!(total(&mut s), 8, "nothing spent while released");
    // An honest frame below the floor wins.
    (f.keys, f.total) = (KEY_FIRE, 3);
    sync(&mut s, f);
    assert_eq!(total(&mut s), 3);
    // The floor counts from the give, so the spend the frame confessed is part of it: 2 s of fire empty the tank,
    // and the others stop seeing the flames.
    f.total = 20;
    let mut sends = Vec::new();
    for _ in 0..3 {
        s.advance(Duration::from_millis(250));
        sends = sync(&mut s, f);
    }
    assert_eq!(total(&mut s), 0);
    assert_eq!(relayed_frame(&sends).keys & KEY_FIRE, 0);
}

#[test]
fn a_cuffed_player_fires_no_continuous_weapon() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api().give_weapon(PlayerId(0), 37, 20, true).expect("give"); // rev 1
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Cuffed)
        .expect("cuffed");
    let mut f = test_frame();
    (f.weapon, f.clip, f.total, f.weapon_rev, f.keys) = (37, 20, 20, 1, KEY_FIRE);
    for seq in 1..=5 {
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
        s.advance(Duration::from_millis(250));
    }
    let total = s.api().player(PlayerId(0)).unwrap().weapon(37).unwrap().total_ammo;
    assert_eq!(total, 20, "no fire is spent or credited");
}

#[test]
fn a_confirmed_weapon_switch_surfaces_once_and_a_respawn_is_none() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let sync = |s: &mut Session, seq: u32, f: Frame| {
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
    };
    let switch = |previous, current| {
        vec![PlayerWeaponSwitch {
            player: PlayerId(0),
            previous,
            current,
        }]
    };
    sync(&mut s, 1, test_frame());
    s.api().give_weapon(PlayerId(0), 24, 100, false).expect("give"); // rev 1
    s.api().give_weapon(PlayerId(0), 31, 100, false).expect("give"); // rev 2

    // A frame from before the gives proves nothing.
    let mut f = test_frame();
    (f.weapon, f.clip, f.total, f.weapon_rev, f.yaw) = (24, 7, 100, 0, 90.0);
    sync(&mut s, 2, f);
    assert!(drain!(s, WeaponSwitch).is_empty(), "stale rev");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().heading, 90.0);

    f.weapon_rev = 2;
    sync(&mut s, 3, f);
    assert_eq!(drain!(s, WeaponSwitch), switch(0, 24));
    sync(&mut s, 4, f);
    assert!(drain!(s, WeaponSwitch).is_empty(), "holding it is no new switch");
    (f.weapon, f.clip) = (31, 50);
    sync(&mut s, 5, f);
    assert_eq!(drain!(s, WeaponSwitch), switch(24, 31));

    // A new life starts unarmed: its first frame is no switch.
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(1));
    let mut alive = test_frame();
    alive.weapon_rev = 2;
    sync(&mut s, 6, alive);
    assert!(drain!(s, WeaponSwitch).is_empty(), "respawn is no switch");
}

#[test]
fn respawn_grant_clears_the_weapon_store() {
    // Death KEEPS the store (the corpse holds its weapon); the respawn grant clears it — the
    // server mirror of the client's clear-in-revival — and the spawn-edge loadout then writes
    // onto the clean store.
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s); // holds 24
    kill(&mut s, addr(1));
    assert!(
        s.api().player(PlayerId(0)).unwrap().weapon(24).is_some(),
        "death keeps the corpse's inventory"
    );
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(!grant.is_empty(), "respawn granted");
    let v = s.api().player(PlayerId(0)).unwrap();
    assert!(v.weapons.iter().all(Option::is_none), "the grant cleared the store");
    assert_eq!(v.armed_weapon, 0);
}

#[test]
fn damage_report_accepted_when_correlated() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    let sends = s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert!(sends.is_empty()); // DamageReport is consumed, not relayed
    assert_eq!(s.last_damage_seq(&addr(2)), 1); // accepted -> seq advanced
}

#[test]
fn friendly_fire_off_refuses_every_damage_class_from_a_teammate() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    one_team(&mut s, &[0, 1], false);
    // Bullet, fists, gun-butt, blast, fire, spray, ram, run-over, vehicle guns: the group decides before the cause.
    for (seq, (weapon, order)) in [
        (24, 1),
        (0, 0),
        (24, 0),
        (51, 0),
        (37, 0),
        (41, 0),
        (49, 0),
        (50, 0),
        (52, 1),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            matches!(
                s.report_damage(addr(2), claim(seq as u32 + 1, gen_of(atk), weapon, order)),
                DamageOutcome::FriendlyFire
            ),
            "weapon {weapon}"
        );
    }
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "a refused report advances nothing");
}

#[test]
fn a_teammates_correlated_shot_surfaces_no_damage_and_no_killer() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    one_team(&mut s, &[0, 1], false);
    s.handle(shot(1, 24), addr(1));
    assert!(s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2)).is_empty());
    assert!(drain!(s, Damage).is_empty());
    assert_eq!(s.death_context(addr(2), 0, 0).killer, None);
}

#[test]
fn friendly_fire_on_another_team_or_no_team_credits_the_shot() {
    for setup in 0..3 {
        let mut s = session();
        let (atk, _) = combat_pair(&mut s);
        match setup {
            0 => {
                one_team(&mut s, &[0, 1], true);
            }
            1 => {
                one_team(&mut s, &[0], false);
                one_team(&mut s, &[1], false);
            }
            _ => {
                one_team(&mut s, &[0], false); // the victim has no team
            }
        }
        s.handle(shot(1, 24), addr(1));
        s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
        assert_eq!(drain!(s, Damage).len(), 1, "setup {setup}");
        assert_eq!(s.death_context(addr(2), 0, 0).killer, Some(0), "setup {setup}");
    }
}

#[test]
fn friendly_fire_turned_on_lets_teammates_hurt_each_other_again() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let team = one_team(&mut s, &[0, 1], false);
    s.api().set_team_friendly_fire(team, true).expect("on");
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn environmental_damage_ignores_the_team() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    one_team(&mut s, &[0, 1], false);
    s.handle(env_report(1, 54), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "a teammate's presence stops no fall");
}

#[test]
fn a_hit_taken_before_joining_the_team_names_no_killer_after() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert_eq!(s.death_context(addr(2), 0, 0).killer, Some(0));
    one_team(&mut s, &[0, 1], false);
    assert_eq!(s.death_context(addr(2), 0, 0).killer, None);
}

#[test]
fn a_stealth_kill_on_a_teammate_is_rejected_but_not_with_friendly_fire_on() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    let team = one_team(&mut s, &[0, 1], false);
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
    s.api().set_team_friendly_fire(team, true).expect("on");
    let sends = handle_stealth(&mut s, stealth_request(2, 1, gen_of(vic)), addr(1));
    assert!(
        sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemoteStealthKill { .. }))
    );
}

#[test]
fn a_teammates_vehicle_kill_kills_those_inside_with_no_killer() {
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
    assert_eq!(
        drain!(s, VehicleDeath)[0].killer,
        Some(PlayerId(0)),
        "the vehicle is not protected"
    );
    assert_eq!(driver_dies(&mut s).killer, None);
}

#[test]
fn a_team_change_raises_the_revision_only_when_a_group_changes() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    // The revision the observer's next `PlayerTraits` of player 0 carries, None when nothing changed.
    let rev = |s: &mut Session| {
        s.tick().iter().find_map(|sd| match sd.packet {
            Outbound::PlayerTraits { id: 0, relation, .. } if sd.to.contains(&addr(2)) => Some(relation.rev),
            _ => None,
        })
    };
    assert_eq!(rev(&mut s), None);
    let team = s.api().add_team("red", 0xFF0000, true).expect("team");
    s.api().set_player_team(PlayerId(0), Some(team)).expect("member");
    assert_eq!(rev(&mut s), None, "friendly fire on: no group, nothing changed");
    s.api().set_team_friendly_fire(team, false).expect("off");
    assert_eq!(rev(&mut s), Some(1));
    s.api().set_team_friendly_fire(team, false).expect("again");
    assert_eq!(rev(&mut s), None);
    s.api().remove_team(team).expect("remove");
    assert_eq!(rev(&mut s), Some(2));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().team, None);
    assert!(matches!(s.api().remove_team(team), Err(ApiError::TeamNotFound(_))));
}

#[test]
fn a_thrown_projectile_is_stamped_per_recipient() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.api().give_weapon(PlayerId(0), 16, 5, true).expect("grenades");
    one_team(&mut s, &[0, 1], false);
    let sends = s.handle(
        Inbound::ProjectileCreate {
            event_id: 1,
            seen_event: 0,
            weapon: 16,
            origin: [1.0, 2.0, 3.0],
            velocity: [0.1, 0.0, 0.0],
            forward: [0.0, 0.0, 0.0],
            from_vehicle: false,
            target: None,
        },
        addr(1),
    );
    let relation = sends.iter().find_map(|sd| match sd.packet {
        Outbound::RemoteProjectileCreate { relation, .. } => Some(relation),
        _ => None,
    });
    assert_eq!(relation, Some(crate::protocol::Relation { rev: 2, teammate: true }));
}

// Each `PlayerTraits` among `sends`: recipient, subject, teammate, revision and the subject's group.
fn relations(sends: &[Send]) -> Vec<(SocketAddr, u32, bool, u32, u32)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|sd| match sd.packet {
            Outbound::PlayerTraits {
                id, traits, relation, ..
            } => Some((sd.to[0], id, relation.teammate, relation.rev, traits.damage_group)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|&(to, id, ..)| (to.port(), id));
    out
}

#[test]
fn a_team_change_tells_each_viewer_its_relation_and_a_shot_stamps_its_own() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    join(&mut s, addr(3));
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(3),
    );
    s.tick();
    let team = one_team(&mut s, &[0, 1], false);
    // Two members: the first joined alone (rev 1), the second flipped the pair (rev 2). Each member's viewers learn its
    // group, and each member learns its relation to everyone it sees.
    let g = team.0;
    assert_eq!(
        relations(&s.tick()),
        vec![
            (addr(1), 1, true, 2, g),
            (addr(1), 2, false, 2, 0),
            (addr(2), 0, true, 2, g),
            (addr(2), 2, false, 2, 0),
            (addr(3), 0, false, 2, g),
            (addr(3), 1, false, 2, g),
        ]
    );
    let stamps = |sends: Vec<Send>| {
        let mut out: Vec<_> = sends
            .into_iter()
            .filter_map(|sd| match sd.packet {
                Outbound::RemoteWeaponShot { relation, .. } => Some((sd.to, relation.teammate, relation.rev)),
                _ => None,
            })
            .collect();
        out.sort_by_key(|(_, teammate, _)| !*teammate);
        out
    };
    assert_eq!(
        stamps(s.handle(shot(1, 24), addr(1))),
        vec![(vec![addr(2)], true, 2), (vec![addr(3)], false, 2)]
    );
    s.api().set_team_friendly_fire(team, true).expect("on");
    assert_eq!(
        relations(&s.tick()),
        vec![
            (addr(1), 1, false, 3, 0),
            (addr(1), 2, false, 3, 0),
            (addr(2), 0, false, 3, 0),
            (addr(2), 2, false, 3, 0),
            (addr(3), 0, false, 3, 0),
            (addr(3), 1, false, 3, 0),
        ]
    );
}

#[test]
fn a_team_change_reaches_the_viewers_of_a_silent_driver() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    let mut far = s.api().spawn_point().pos;
    far[0] += 150.0;
    sync_pos(&mut s, 2, addr(2), far);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    s.tick();
    let team = one_team(&mut s, &[0, 1], false);
    let relation = |sends: Vec<Send>| {
        sends.into_iter().find_map(|sd| match sd.packet {
            Outbound::PlayerTraits { id: 0, relation, .. } if sd.to.contains(&addr(2)) => {
                Some((relation.rev, relation.teammate))
            }
            _ => None,
        })
    };
    assert_eq!(relation(s.tick()), Some((2, true)), "no frame of the driver needed");
    s.api().set_team_friendly_fire(team, true).expect("on");
    assert_eq!(relation(s.tick()), Some((3, false)));
}

#[test]
fn a_server_effect_stamps_its_creators_relation_right_after_a_team_change() {
    let mut s = session();
    combat_pair(&mut s);
    let team = one_team(&mut s, &[0, 1], false);
    let stamp = |sends: Vec<Send>| {
        sends.into_iter().find_map(|sd| match sd.packet {
            Outbound::CreateExplosion { relation, .. } | Outbound::CreateFire { relation, .. }
                if sd.to == vec![addr(2)] =>
            {
                Some((relation.rev, relation.teammate))
            }
            _ => None,
        })
    };
    let explosion = |s: &mut Session, creator: Option<PlayerId>| {
        s.api()
            .create_explosion([1.0, 2.0, 3.0], 2, EffectScope::default(), creator)
            .expect("explode")
    };
    let fire = |s: &mut Session, creator: Option<PlayerId>| {
        s.api()
            .create_fire([1.0, 2.0, 3.0], 1.0, EffectScope::default(), creator)
            .expect("light")
    };
    assert_eq!(stamp(explosion(&mut s, Some(PlayerId(0)))), Some((2, true)));
    assert_eq!(stamp(fire(&mut s, Some(PlayerId(0)))), Some((2, true)));
    assert_eq!(stamp(explosion(&mut s, None)), Some((2, false)), "nobody's blast");
    // No frame of the creator comes between the change and the effect.
    s.api().set_player_team(PlayerId(1), None).expect("leave");
    assert_eq!(stamp(explosion(&mut s, Some(PlayerId(0)))), Some((3, false)));
    assert_eq!(stamp(fire(&mut s, Some(PlayerId(0)))), Some((3, false)));
    s.api().set_player_team(PlayerId(1), Some(team)).expect("back");
    assert_eq!(stamp(fire(&mut s, Some(PlayerId(0)))), Some((4, true)));
}

#[test]
fn the_relation_revision_wraps_past_its_last_value() {
    let mut s = session();
    combat_pair(&mut s);
    let team = one_team(&mut s, &[0, 1], false);
    s.set_damage_rev(u32::MAX);
    s.api().set_team_friendly_fire(team, true).expect("on");
    let rev = s
        .api()
        .create_fire([1.0, 2.0, 3.0], 1.0, EffectScope::default(), Some(PlayerId(0)))
        .expect("light")
        .into_iter()
        .find_map(|sd| match sd.packet {
            Outbound::CreateFire { relation, .. } => Some(relation.rev),
            _ => None,
        });
    assert_eq!(rev, Some(0));
}

#[test]
fn a_disconnect_leaves_the_team_and_a_reused_id_starts_teamless() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let team = one_team(&mut s, &[0, 1], false);
    assert_eq!(s.api().team_players(team), Some(vec![PlayerId(0), PlayerId(1)]));
    s.closed(addr(1));
    assert_eq!(s.api().team_players(team), Some(vec![PlayerId(1)]));
    join(&mut s, addr(3));
    let reused = s.api().player(PlayerId(0)).expect("id 0 is reused");
    assert_eq!(reused.team, None);
    assert_eq!(s.api().team_players(team), Some(vec![PlayerId(1)]));
}

#[test]
fn a_team_keeps_its_members_over_a_respawn_and_validates_its_fields() {
    let mut s = session();
    combat_pair(&mut s);
    let team = one_team(&mut s, &[0], false);
    assert!(matches!(s.api().add_team("", 0, true), Err(ApiError::InvalidTeam(_))));
    assert!(matches!(
        s.api().add_team(&"x".repeat(65), 0, true),
        Err(ApiError::InvalidTeam(_))
    ));
    assert!(matches!(
        s.api().add_team("a\nb", 0, true),
        Err(ApiError::InvalidTeam(_))
    ));
    assert!(matches!(
        s.api().add_team("red", 0x100_0000, true),
        Err(ApiError::InvalidTeam(_))
    ));
    assert!(matches!(
        s.api().set_team_color(team, 0x100_0000),
        Err(ApiError::InvalidTeam(_))
    ));
    assert!(matches!(s.api().set_team_name(team, ""), Err(ApiError::InvalidTeam(_))));
    assert!(matches!(
        s.api().set_player_team(PlayerId(42), Some(team)),
        Err(ApiError::PlayerNotFound(_))
    ));
    assert!(matches!(
        s.api().set_player_team(PlayerId(0), Some(crate::sdk::TeamId(99))),
        Err(ApiError::TeamNotFound(_))
    ));
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().team,
        Some(team),
        "a refused move changes nothing"
    );
    s.api().set_team_name(team, "blue").expect("name");
    s.api().set_team_color(team, 0x0000FF).expect("color");
    let view = s.api().team(team).expect("view");
    assert_eq!(
        (view.name.as_str(), view.color, view.friendly_fire),
        ("blue", 0x0000FF, false)
    );
}

#[test]
fn damage_report_rejected_without_matching_shot() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s); // attacker never shot
    assert!(s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 0); // rejected -> seq unchanged
}

#[test]
fn damage_report_rejected_on_stale_attacker_token() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    // Names a different attacker generation than the one that shot.
    assert!(
        s.handle(report(1, 0, gen_of(atk).wrapping_add(1), 1, 24), addr(2))
            .is_empty()
    );
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn damage_report_rejected_on_wrong_weapon() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    assert!(s.handle(report(1, 0, gen_of(atk), 1, 30), addr(2)).is_empty()); // weapon mismatch
    assert_eq!(s.last_damage_seq(&addr(2)), 0);
}

#[test]
fn damage_report_drops_stale_seq() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    assert!(s.handle(report(5, 0, gen_of(atk), 1, 24), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 5); // accepted seq 5
    // A stale seq (3) with otherwise-valid correlation is dropped by the idempotency guard, not the correlation.
    s.handle(report(3, 0, gen_of(atk), 1, 24), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 5); // unchanged -> stale seq dropped
}

#[test]
fn damage_report_credits_one_shot_once() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(7, 24), addr(1)); // one attacker shot, order 7
    assert!(s.handle(report(1, 0, gen_of(atk), 7, 24), addr(2)).is_empty());
    assert_eq!(s.last_damage_seq(&addr(2)), 1); // first report for that shot accepted
    // A second report for the SAME shot (same shot_order) with a NEW damage_seq must NOT double-count it.
    s.handle(report(2, 0, gen_of(atk), 7, 24), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1); // unchanged -> the shot was credited only once
}
