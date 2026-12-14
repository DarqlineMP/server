//! The shipped chat page: a library whose HUD page draws the chat in place of the client's (ADR 0123).

use super::{host_addr, start_shipped};
use crate::protocol::{HUD_FLAG_CHAT, Outbound, padded_text};
use crate::test_support::{Harness, connect, hello_of, nm_at};

#[test]
fn the_chat_page_announces_a_hud_page_that_draws_the_chat() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    start_shipped(&mut h, "chat_page");
    let sends = h.session.client_hello(&hello_of(nm_at(host_addr(2))), host_addr(2));
    let page = sends
        .iter()
        .find_map(|s| match &s.packet {
            Outbound::ResourceHud { name, page, flags, .. } => Some((
                padded_text(name).expect("a name").to_string(),
                padded_text(page).expect("a page").to_string(),
                *flags,
            )),
            _ => None,
        })
        .expect("the page is announced to a newcomer");
    assert_eq!(page, ("chat_page".into(), "ui/chat.html".into(), HUD_FLAG_CHAT));
}
