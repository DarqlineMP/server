use super::*;
use crate::session::Carriage;

fn send(to: SocketAddr, packet: Outbound) -> Send {
    Send::one(to, packet)
}

#[test]
fn a_recipients_events_of_one_bundle_travel_as_one_datagram_in_place_of_the_first() {
    let skills = Outbound::ScopeChanged { event_id: 4 };
    let row = Outbound::ActionRemove {
        event_id: 4,
        action_id: 2,
    };
    let other = Outbound::ScopeChanged { event_id: 9 };
    let ack = Outbound::ServerAck { ack: 3 };
    let sends = [
        send(addr(1), skills.clone()),
        send(addr(2), other.clone()),
        Send {
            to: vec![addr(1), addr(2)],
            packet: ack.clone(),
        },
        send(addr(1), row.clone()),
    ];
    assert_eq!(
        datagrams(&sends),
        vec![
            Datagram {
                bytes: Outbound::encode_bundle(4, &[skills.encode(), row.encode()]),
                to: vec![addr(1)],
                carriage: Carriage::Datagram,
            },
            Datagram {
                bytes: other.encode(),
                to: vec![addr(2)],
                carriage: Carriage::Datagram,
            },
            Datagram {
                bytes: ack.encode(),
                to: vec![addr(1), addr(2)],
                carriage: Carriage::Datagram,
            },
        ]
    );
}

#[test]
fn the_events_of_one_step_share_a_bundle_and_the_next_step_opens_another() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let first = s.api().set_wanted(PlayerId(0), 1).expect("room");
    let second = s.api().set_money(PlayerId(0), 10).expect("room");
    assert_eq!(first.packet.event_id(), second.packet.event_id());
    let bundle = datagrams(&[first.clone(), second]);
    assert_eq!(bundle.len(), 1);
    assert_eq!(Outbound::decode_datagram(&bundle[0].bytes).map(|p| p.len()), Some(2));

    s.advance(Duration::from_millis(1));
    let next = s.api().set_wanted(PlayerId(0), 2).expect("room");
    assert_eq!(next.packet.event_id(), first.packet.event_id().map(|id| id + 1));
}

#[test]
fn a_bundle_handed_to_the_wire_takes_no_later_event_of_its_step() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let first = s.api().set_wanted(PlayerId(0), 1).expect("room");
    s.seal_reliable();
    let later = s.api().set_money(PlayerId(0), 10).expect("room");
    assert_eq!(later.packet.event_id(), first.packet.event_id().map(|id| id + 1));
}

#[test]
fn a_bundle_is_resent_whole_as_one_datagram() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let first = s.api().set_wanted(PlayerId(0), 1).expect("room");
    let second = s.api().set_money(PlayerId(0), 10).expect("room");
    s.advance(RELIABLE_RTO_MIN);
    let resent: Vec<Send> = s
        .reliable_tick()
        .into_iter()
        .filter(|r| r.packet.event_id() == first.packet.event_id())
        .collect();
    assert_eq!(resent, vec![first.clone(), second.clone()]);
    assert_eq!(datagrams(&resent), datagrams(&[first, second]));
}
