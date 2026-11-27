//! Web auth end to end (ADR 0055): the auth resource's view on a connection in PreAuth with the auth sites it may reach,
//! a ticket, the JWT a site signs for it, and what the resource hears of each assertion.

use std::cell::RefCell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::Duration;

use ed25519_dalek::{Signer, SigningKey};

use super::ResourceId;
use super::auth_runtime::{hello, packet, secret_of};
use crate::protocol::{AUTH_ASSERTION_LEN, Inbound, Outbound, VIEW_STATUS_READY, view_origins};
use crate::sdk::PlayerId;
use crate::session::Send;
use crate::test_support::{Harness, addr};
use crate::web_auth::{Provider, base64url_encode};

const ORIGIN: &str = "https://auth.example.com";

// The auth resource: a login view for every waiting connection, a ticket of the site, the identity decides.
const AUTH_SCRIPT: &str = r#"
    tickets = {}
    local function ask(p)
        local grant = assert(p:web_auth("site", function(provider, subject)
            probe(p:id() .. " " .. tostring(provider) .. " " .. tostring(subject))
            if provider then
                p:accept()
            else
                ask(p) -- a spent ticket: the page gets a new one
            end
        end))
        assert(grant.origin == "https://auth.example.com")
        tickets[p:id()] = grant.ticket
    end
    dlmp.add_event_handler("player_auth", dlmp.root, function(p)
        assert(p:open_view({ entry = "index.html" }, {
            on_ready = function(v) probe("ready " .. tostring(v:player())) end,
        }))
        ask(p)
        local ok, err = p:web_auth("nowhere", function() end)
        probe(tostring(ok) .. " " .. err)
    end)
"#;

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

struct World {
    h: Harness,
    auth: ResourceId,
    log: Rc<RefCell<Vec<String>>>,
}

fn world() -> World {
    let mut h = Harness::new();
    h.session.set_auth(Some(Duration::from_secs(120)));
    let public = base64url_encode(key().verifying_key().as_bytes());
    h.session
        .set_auth_providers(vec![Provider::new("site", ORIGIN, &public).expect("provider")]);
    h.host.set_auth_resource(Some("auth".into()));
    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let auth = {
        h.run_in_dispatch(|h| {
            h.start_resource_with_files(
                "auth",
                vec![("server.lua".into(), AUTH_SCRIPT.into())],
                vec![("index.html".into(), b"<html></html>".to_vec())],
                |lua| {
                    let l = probe_log.clone();
                    let probe = lua
                        .create_function(move |_, s: String| {
                            l.borrow_mut().push(s);
                            Ok(())
                        })
                        .expect("probe");
                    lua.globals().set("probe", probe).expect("set probe");
                },
            )
        })
        .0
        .expect("auth starts")
    };
    World { h, auth, log }
}

impl World {
    fn ticket(&self, id: u32) -> String {
        self.h
            .host
            .vm_of(self.auth)
            .expect("vm")
            .load(format!("return tickets[{id}]"))
            .eval()
            .expect("ticket")
    }

    // A JWT of the site for `aud` with `nonce`, good for `ttl` seconds.
    fn jwt(&self, aud: &str, nonce: &str, ttl: i64) -> String {
        let header = base64url_encode(br#"{"alg":"EdDSA","typ":"JWT"}"#);
        let exp = self.h.session.unix_now() as i64 + ttl;
        let claims = format!(r#"{{"iss":"site","aud":"{aud}","sub":"user-7","nonce":"{nonce}","exp":{exp}}}"#);
        let signed = format!("{header}.{}", base64url_encode(claims.as_bytes()));
        let signature = key().sign(signed.as_bytes());
        format!("{signed}.{}", base64url_encode(&signature.to_bytes()))
    }

    fn audience(&self) -> String {
        self.h.session.identity().public_key_hex()
    }

    fn assert_jwt(&mut self, a: SocketAddr, event_id: u32, jwt: &str) -> Vec<Send> {
        let mut field = [0u8; AUTH_ASSERTION_LEN];
        field[..jwt.len()].copy_from_slice(jwt.as_bytes());
        let assertion = Inbound::AuthAssertion {
            event_id,
            len: jwt.len() as u16,
            jwt: field,
        };
        packet(&mut self.h, a, assertion)
    }
}

fn view_open(sends: &[Send]) -> Option<(u32, Vec<String>)> {
    sends.iter().find_map(|s| match &s.packet {
        Outbound::ViewOpen { view_id, origins, .. } => Some((
            *view_id,
            view_origins(origins)?.into_iter().map(str::to_string).collect(),
        )),
        _ => None,
    })
}

#[test]
fn a_waiting_connection_gets_the_login_view_with_the_sites_and_signs_in_by_its_ticket() {
    let mut w = world();
    let a = addr(1);
    let sends = hello(&mut w.h, a, "neo");
    secret_of(&sends);
    let manifest = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::ResourceFiles { .. }));
    let (view, origins) = view_open(&sends).expect("the login view opens in PreAuth");
    assert!(manifest.is_some(), "its files are announced to the waiting connection");
    assert_eq!(origins, [ORIGIN]);
    assert!(w.h.session.api().player(PlayerId(0)).is_none());
    assert_eq!(
        w.log.borrow().as_slice(),
        ["nil the server config names no such auth provider"]
    );

    let ready = Inbound::ViewStatus {
        event_id: 1,
        view_id: view,
        status: VIEW_STATUS_READY,
    };
    packet(&mut w.h, a, ready);
    assert_eq!(
        w.log.borrow().last().map(String::as_str),
        Some("ready nil"),
        "no player yet"
    );

    let jwt = w.jwt(&w.audience(), &w.ticket(0), 60);
    let sends = w.assert_jwt(a, 2, &jwt);
    assert_eq!(w.log.borrow().last().map(String::as_str), Some("0 site user-7"));
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::AuthAccepted { .. })));
    assert!(
        w.h.session.api().player(PlayerId(0)).is_some(),
        "the identity let it in"
    );

    // The same JWT from another connection names a ticket that is not its own.
    let b = addr(2);
    secret_of(&hello(&mut w.h, b, "trinity"));
    w.assert_jwt(b, 1, &jwt);
    assert_eq!(w.log.borrow().last().map(String::as_str), Some("1 nil ticket"));
    assert!(w.h.session.api().player(PlayerId(1)).is_none());
}

#[test]
fn a_jwt_for_another_server_out_of_date_or_forged_lets_nobody_in() {
    let mut w = world();
    let a = addr(1);
    secret_of(&hello(&mut w.h, a, "neo"));
    let mut event = 0;
    // Two seconds apart: a login form, not a flood.
    let mut send = |w: &mut World, jwt: String| {
        event += 1;
        w.h.session.advance(Duration::from_secs(2));
        w.assert_jwt(a, event, &jwt);
        w.log.borrow().last().cloned().unwrap_or_default()
    };
    let other = w.jwt("another-server", &w.ticket(0), 60);
    assert_eq!(send(&mut w, other), "0 nil audience");
    let old = w.jwt(&w.audience(), &w.ticket(0), -1);
    assert_eq!(send(&mut w, old), "0 nil expired");
    let mut forged = w.jwt(&w.audience(), &w.ticket(0), 60);
    // Another valid base64url character in the signature's last place: other signature bits, the same encoding rules.
    let last = forged.pop();
    forged.push(if last == Some('A') { 'E' } else { 'A' });
    assert_eq!(send(&mut w, forged), "0 nil invalid");
    // A ticket spent by a bad attempt is no good afterwards either; the fresh one is.
    let stale = w.jwt(&w.audience(), "an-old-ticket", 60);
    assert_eq!(send(&mut w, stale), "0 nil ticket");
    assert!(w.h.session.api().player(PlayerId(0)).is_none());
    let good = w.jwt(&w.audience(), &w.ticket(0), 60);
    assert_eq!(send(&mut w, good), "0 site user-7");
    assert!(w.h.session.api().player(PlayerId(0)).is_some());
}

#[test]
fn a_player_cannot_send_an_assertion() {
    let mut w = world();
    let a = addr(1);
    secret_of(&hello(&mut w.h, a, "neo"));
    let jwt = w.jwt(&w.audience(), &w.ticket(0), 60);
    w.assert_jwt(a, 1, &jwt);
    assert!(w.h.session.api().player(PlayerId(0)).is_some());
    let before = w.log.borrow().len();
    let jwt = w.jwt(&w.audience(), "whatever", 60);
    w.assert_jwt(a, 2, &jwt);
    assert_eq!(w.log.borrow().len(), before, "dropped before any resource hears of it");
}
