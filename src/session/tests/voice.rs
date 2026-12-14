//! Voice chat over the game connection: what the session tells each player on the reliable lane and the routes it
//! leaves for the relay.

use std::time::Duration;

use super::*;
use crate::protocol::{MAX_VOICE_OCCLUSION, VoiceChannel};
use crate::sdk::ChannelSound;
use crate::test_support::{TEST_BINDING, hello_of, join_on_foot};
use crate::voice::{Route, RouteChange};

fn voice_session() -> Session {
    let mut s = session();
    s.set_voice(true);
    s
}

// The voice packets of `sends` for `to`, in order.
fn voice_packets(sends: &[Send], to: SocketAddr) -> Vec<Outbound> {
    sends
        .iter()
        .filter(|send| send.to == vec![to])
        .filter(|send| {
            matches!(
                send.packet,
                Outbound::VoicePolicy { .. } | Outbound::VoiceChannels { .. }
            )
        })
        .map(|send| send.packet.clone())
        .collect()
}

// The route each address ends with after `changes`, None for one removed.
fn routes(changes: Vec<RouteChange>) -> HashMap<SocketAddr, Option<Route>> {
    let mut routes = HashMap::new();
    for change in changes {
        match change {
            RouteChange::Set(addr, route) => routes.insert(addr, Some(route)),
            RouteChange::Remove(peer) => routes.insert(peer.addr, None),
        };
    }
    routes
}

fn policy(packets: &[Outbound]) -> Option<bool> {
    packets.iter().find_map(|p| match p {
        Outbound::VoicePolicy { may_transmit, .. } => Some(*may_transmit),
        _ => None,
    })
}

#[test]
fn server_hello_says_whether_the_server_relays_voice() {
    for enabled in [true, false] {
        let mut s = session();
        s.set_voice(enabled);
        let sends = s.client_hello(&hello_of(nm_at(addr(1))), addr(1));
        assert!(
            matches!(sends[0].packet, Outbound::ServerHello { voice, .. } if voice == enabled),
            "{enabled}"
        );
    }
}

#[test]
fn a_joined_player_learns_its_policy_and_channels_on_the_reliable_lane() {
    let mut s = voice_session();
    let a = join_on_foot(&mut s, addr(1));
    let b = join_on_foot(&mut s, addr(2));
    let sends = s.voice_pass();
    assert_eq!(policy(&voice_packets(&sends, addr(1))), Some(true));
    assert_eq!(policy(&voice_packets(&sends, addr(2))), Some(true));
    // Every joined connection may transmit, named by its address and binding; nobody speaks, so no route has listeners.
    let joined = routes(s.take_voice_routes());
    let route = joined[&addr(1)].as_ref().expect("may transmit");
    assert_eq!((route.binding, route.player_id), (TEST_BINDING, a.id.0));
    assert!(joined[&addr(2)].as_ref().is_some_and(|r| r.targets.is_none()));
    // The relay holds a frame of player 1 for listeners; the pass of new speakers picks them.
    let token = s.player_token(a.id.0).expect("joined");
    s.voice_waiting(vec![(a.id.0, token)]);
    assert!(s.voice_new_speakers().is_empty());
    let picked = routes(s.take_voice_routes());
    assert_eq!(picked.len(), 1);
    let targets = picked[&addr(1)]
        .as_ref()
        .and_then(|r| r.targets.as_ref())
        .expect("listeners");
    let near: Vec<SocketAddr> = targets
        .nearby
        .as_ref()
        .expect("may talk")
        .iter()
        .map(|p| p.addr)
        .collect();
    assert_eq!(near, [addr(2)]);
    // Nothing changed, nothing is told again.
    assert!(voice_packets(&s.voice_pass(), addr(1)).is_empty());

    // A game mode's mute reaches its player alone, and the relay takes its voice no more.
    s.api().set_voice_muted(a.id, true).expect("connected");
    let sends = s.voice_pass();
    assert_eq!(policy(&voice_packets(&sends, addr(1))), Some(false));
    assert!(voice_packets(&sends, addr(2)).is_empty());
    assert_eq!(routes(s.take_voice_routes()).get(&addr(1)), Some(&None));

    // A channel reaches its member as a list of the channels it is in.
    let team = s
        .api()
        .add_voice_channel("Team", false, false, ChannelSound::Radio)
        .expect("valid");
    s.api().add_voice_channel_player(team, b.id).expect("room");
    let sends = s.voice_pass();
    let team_only = vec![VoiceChannel {
        id: team.0,
        sound: ChannelSound::Radio,
        name: "Team".into(),
    }];
    assert!(matches!(
        &voice_packets(&sends, addr(2))[..],
        [Outbound::VoiceChannels { channels, .. }] if *channels == team_only
    ));
    s.api().remove_voice_channel(team).expect("there");
    let sends = s.voice_pass();
    assert!(matches!(
        &voice_packets(&sends, addr(2))[..],
        [Outbound::VoiceChannels { channels, .. }] if channels.is_empty()
    ));
}

#[test]
fn every_policy_carries_the_occlusion_of_the_config() {
    let occlusion = |packets: &[Outbound]| {
        packets.iter().find_map(|p| match p {
            Outbound::VoicePolicy { occlusion, .. } => Some(*occlusion),
            _ => None,
        })
    };
    let mut s = voice_session();
    s.set_voice_occlusion(80);
    let a = join_on_foot(&mut s, addr(1));
    assert_eq!(occlusion(&voice_packets(&s.voice_pass(), addr(1))), Some(80));
    // A mute tells the policy again, with the same occlusion.
    s.api().set_voice_muted(a.id, true).expect("connected");
    assert_eq!(occlusion(&voice_packets(&s.voice_pass(), addr(1))), Some(80));
    // Off is 0, and nothing above full strength reaches the wire.
    let mut off = voice_session();
    off.set_voice_occlusion(0);
    join_on_foot(&mut off, addr(1));
    assert_eq!(occlusion(&voice_packets(&off.voice_pass(), addr(1))), Some(0));
    let mut over = voice_session();
    over.set_voice_occlusion(200);
    join_on_foot(&mut over, addr(1));
    assert_eq!(
        occlusion(&voice_packets(&over.voice_pass(), addr(1))),
        Some(MAX_VOICE_OCCLUSION)
    );
}

#[test]
fn a_player_in_pre_auth_is_not_in_voice() {
    let mut s = voice_session();
    s.set_auth(Some(Duration::from_secs(30)));
    let sends = s.client_hello(&hello_of(nm_at(addr(1))), addr(1));
    assert!(matches!(
        sends[0].packet,
        Outbound::ServerHello {
            auth_pending: true,
            voice: true,
            ..
        }
    ));
    assert!(voice_packets(&s.voice_pass(), addr(1)).is_empty());
    assert!(s.take_voice_routes().is_empty());
}

#[test]
fn a_server_without_voice_tells_nothing_and_routes_nothing() {
    let mut s = session();
    s.set_voice(false);
    join_on_foot(&mut s, addr(1));
    join_on_foot(&mut s, addr(2));
    assert!(s.voice_pass().is_empty());
    assert!(s.take_voice_routes().is_empty());
}

#[test]
fn a_player_who_leaves_loses_its_route_and_its_speech_without_an_edge() {
    let mut s = voice_session();
    let a = join_on_foot(&mut s, addr(1));
    join_on_foot(&mut s, addr(2));
    s.voice_pass();
    s.take_voice_routes();
    let token = s.player_token(a.id.0).expect("joined");
    s.voice_talking(vec![(a.id.0, token)]);
    assert_eq!(s.api().voice_speaking(a.id), Some(true));
    s.closed(addr(1));
    s.voice_pass();
    assert_eq!(routes(s.take_voice_routes()).get(&addr(1)), Some(&None));
    assert!(!s.voice.plane.speaking((a.id.0, token)));
}
