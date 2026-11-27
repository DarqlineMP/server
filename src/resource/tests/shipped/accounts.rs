//! The shipped `accounts` resource as the auth resource: the device credential is the account, across reconnects and a
//! restart of the server.

use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;

use super::super::super::StartSpec;
use super::super::ResourceId;
use super::super::auth_runtime::{credential_hello, hello, hello_packet, kick_reason, secret_of};
use super::super::storage_runtime::{settle, with_storage};
use super::{host_addr, start_shipped};
use crate::event_dispatch;
use crate::protocol::Outbound;
use crate::sdk::PlayerId;
use crate::session::Send;
use crate::storage::Completion;
use crate::test_support::{Harness, TempDir};

struct Server {
    h: Harness,
    answers: UnboundedReceiver<Completion>,
    accounts: ResourceId,
}

// A server whose auth resource is `accounts`, storing in `dir`.
fn server(dir: &Path) -> Server {
    let (mut h, answers) = with_storage(dir);
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some("accounts".into()));
    let accounts = start_shipped(&mut h, "accounts");
    Server { h, answers, accounts }
}

impl Server {
    // A device `seed` signs in as `name` from peer `n`; the sends of the hello and of the storage answer.
    fn sign_in(&mut self, n: u8, name: &str, seed: u8) -> Vec<Send> {
        let a = host_addr(n);
        let packet = credential_hello(&self.h.session, a, name, seed, [n; 32]);
        let mut sends = hello_packet(&mut self.h, a, packet);
        sends.extend(settle(&mut self.h, &mut self.answers));
        sends
    }

    fn account_id(&self, player: u32) -> Option<i64> {
        self.h
            .host
            .vm_of(self.accounts)
            .expect("accounts runs")
            .load(format!("return account_id({player})"))
            .eval()
            .expect("account_id")
    }

    fn leave(&mut self, n: u8, sends: &[Send]) {
        secret_of(sends);
        super::super::auth_runtime::closed(&mut self.h, host_addr(n));
    }
}

// A gameplay resource keyed by account: it logs the account of each player it hears of.
fn consumer(s: &mut Server) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let script = r#"
        local accounts = dlmp.import("accounts")
        dlmp.add_event_handler("player_connect", dlmp.root, function(p)
            probe(p:name() .. " " .. tostring(accounts.account_id(p:id())))
        end)
    "#;
    let spec = StartSpec {
        dependencies: vec!["accounts".into()],
        ..StartSpec::default()
    };
    s.h.run_in_dispatch(|h| {
        h.start_resource_with("gangs", vec![("server.lua".into(), script.into())], spec, |lua| {
            let l = probe_log.clone();
            let probe = lua
                .create_function(move |_, t: String| {
                    l.borrow_mut().push(t);
                    Ok(())
                })
                .expect("probe");
            lua.globals().set("probe", probe).expect("set probe");
        })
    })
    .0
    .expect("the consumer starts");
    log
}

fn accepted(sends: &[Send]) -> bool {
    sends.iter().any(|s| matches!(s.packet, Outbound::AuthAccepted { .. }))
}

#[test]
fn a_device_gets_its_account_back_after_a_restart_and_another_device_its_own() {
    let dir = TempDir::new("accounts");
    {
        let mut s = server(&dir.0);
        let gangs = consumer(&mut s);
        let neo = s.sign_in(1, "neo", 1);
        assert!(accepted(&neo), "the storage answer accepts the device");
        assert!(s.h.session.api().player(PlayerId(0)).is_some());
        assert_eq!(s.account_id(0), Some(1));
        let trinity = s.sign_in(2, "trinity", 2);
        assert!(accepted(&trinity));
        assert_eq!(s.account_id(1), Some(2), "another device, another account");
        assert_eq!(
            *gangs.borrow(),
            ["neo 1", "trinity 2"],
            "player_connect already sees the account"
        );
        s.leave(1, &neo);
        assert_eq!(s.account_id(0), None, "a departed player has no account");
    }
    let mut s = server(&dir.0);
    let back = s.sign_in(3, "neo-renamed", 1);
    assert!(accepted(&back));
    assert_eq!(
        s.account_id(0),
        Some(1),
        "the same device is the same account, whatever its nick"
    );
    assert!(accepted(&s.sign_in(4, "morpheus", 3)));
    assert_eq!(s.account_id(1), Some(3), "a sign-in of a known device spends no id");
}

#[test]
fn two_first_sign_ins_of_one_device_share_one_account() {
    let dir = TempDir::new("accounts-race");
    let mut s = server(&dir.0);
    let mut sends = Vec::new();
    for (n, name) in [(1, "neo"), (2, "neo-2")] {
        let a = host_addr(n);
        let packet = credential_hello(&s.h.session, a, name, 1, [n; 32]);
        sends.extend(hello_packet(&mut s.h, a, packet));
    }
    // Both lookups answer in one batch, as the server loop collects them, before either callback asks to create.
    let mut batch = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while batch.len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        match s.answers.try_recv() {
            Ok(done) => batch.push(done),
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    sends.extend(event_dispatch::after_storage(&mut s.h.session, &mut s.h.host, batch));
    sends.extend(settle(&mut s.h, &mut s.answers));
    let accepts = sends
        .iter()
        .filter(|send| matches!(send.packet, Outbound::AuthAccepted { .. }))
        .count();
    assert_eq!(accepts, 2, "neither sign-in is turned away");
    assert_eq!((s.account_id(0), s.account_id(1)), (Some(1), Some(1)));
    assert!(accepted(&s.sign_in(3, "trinity", 2)));
    assert_eq!(s.account_id(2), Some(2), "the race spent no id");
}

#[test]
fn a_connection_without_a_credential_is_turned_away() {
    let dir = TempDir::new("accounts-guest");
    let mut s = server(&dir.0);
    let a = host_addr(1);
    let sends = hello(&mut s.h, a, "nolauncher");
    assert_eq!(
        kick_reason(&sends, a).as_deref(),
        Some("Join through the DarqlineMP launcher to keep a profile here.")
    );
    assert!(s.h.session.api().players().is_empty());
    assert_eq!(s.h.host.storage_pending(), 0, "nothing was asked of the storage");
}
