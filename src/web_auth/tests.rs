//! JWT checks of the auth sites: signed by the named provider, for this server, in date, nothing else.

use ed25519_dalek::{Signer, SigningKey};

use super::{Provider, Rejection, base64url_decode, base64url_encode, new_ticket, ticket_eq, verify};

const SERVER: &str = "f035c826b3016634e3cf2a95c478cc1c924241df1a1d534223ab6edf603ae49a";
const NOW: u64 = 1_800_000_000;

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn provider(id: &str, seed: u8) -> Provider {
    Provider::new(
        id,
        "https://auth.example.com",
        &base64url_encode(key(seed).verifying_key().as_bytes()),
    )
    .expect("provider")
}

// A compact JWT of `header` and `claims`, signed by `seed`.
fn jwt(header: &str, claims: &str, seed: u8) -> String {
    let signed = format!(
        "{}.{}",
        base64url_encode(header.as_bytes()),
        base64url_encode(claims.as_bytes())
    );
    let signature = key(seed).sign(signed.as_bytes());
    format!("{signed}.{}", base64url_encode(&signature.to_bytes()))
}

fn claims(aud: &str, exp: u64) -> String {
    format!(r#"{{"iss":"site","aud":{aud},"sub":"user-7","nonce":"ticket-1","exp":{exp},"iat":{NOW}}}"#)
}

const HEADER: &str = r#"{"alg":"EdDSA","typ":"JWT"}"#;

#[test]
fn a_jwt_of_the_named_provider_for_this_server_passes() {
    let providers = [provider("other", 2), provider("site", 1)];
    let token = jwt(HEADER, &claims(&format!("\"{SERVER}\""), NOW + 60), 1);
    let ok = verify(&token, &providers, SERVER, NOW).expect("valid");
    assert_eq!(
        (ok.provider, ok.subject.as_str(), ok.nonce.as_str()),
        (1, "user-7", "ticket-1")
    );
    let list = jwt(HEADER, &claims(&format!("[\"x\",\"{SERVER}\"]"), NOW + 60), 1);
    assert!(verify(&list, &providers, SERVER, NOW).is_ok(), "aud may be a list");
}

#[test]
fn a_forged_foreign_or_bent_jwt_is_invalid() {
    let providers = [provider("site", 1)];
    let aud = format!("\"{SERVER}\"");
    let cases = [
        ("another key", jwt(HEADER, &claims(&aud, NOW + 60), 9)),
        ("alg none", jwt(r#"{"alg":"none"}"#, &claims(&aud, NOW + 60), 1)),
        ("alg HS256", jwt(r#"{"alg":"HS256"}"#, &claims(&aud, NOW + 60), 1)),
        (
            "crit",
            jwt(r#"{"alg":"EdDSA","crit":["x"]}"#, &claims(&aud, NOW + 60), 1),
        ),
        (
            "unknown issuer",
            jwt(HEADER, &claims(&aud, NOW + 60).replace("\"site\"", "\"nope\""), 1),
        ),
        (
            "no subject",
            jwt(HEADER, &claims(&aud, NOW + 60).replace("\"sub\":\"user-7\",", ""), 1),
        ),
        ("exp too far", jwt(HEADER, &claims(&aud, NOW + 601), 1)),
        (
            "nbf not an integer",
            jwt(
                HEADER,
                &claims(&aud, NOW + 60).replace("\"iat\"", "\"nbf\":\"0\",\"iat\""),
                1,
            ),
        ),
        ("not json", jwt(HEADER, "nope", 1)),
        ("two parts", "a.b".to_string()),
    ];
    for (what, token) in cases {
        assert_eq!(
            verify(&token, &providers, SERVER, NOW),
            Err(Rejection::Invalid),
            "{what}"
        );
    }
    // A payload changed after signing.
    let token = jwt(HEADER, &claims(&aud, NOW + 60), 1);
    let mut parts: Vec<&str> = token.split('.').collect();
    let changed = base64url_encode(claims(&aud, NOW + 60).replace("user-7", "admin").as_bytes());
    parts[1] = &changed;
    assert_eq!(
        verify(&parts.join("."), &providers, SERVER, NOW),
        Err(Rejection::Invalid)
    );
}

#[test]
fn another_servers_or_an_old_jwt_is_refused_by_name() {
    let providers = [provider("site", 1)];
    let other = jwt(HEADER, &claims("\"another-server\"", NOW + 60), 1);
    assert_eq!(verify(&other, &providers, SERVER, NOW), Err(Rejection::Audience));
    let old = jwt(HEADER, &claims(&format!("\"{SERVER}\""), NOW), 1);
    assert_eq!(verify(&old, &providers, SERVER, NOW), Err(Rejection::Expired));
    let early = jwt(
        HEADER,
        &claims(&format!("\"{SERVER}\""), NOW + 60).replace("\"iat\"", &format!("\"nbf\":{},\"iat\"", NOW + 30)),
        1,
    );
    assert_eq!(verify(&early, &providers, SERVER, NOW), Err(Rejection::Expired));
}

#[test]
fn a_provider_entry_is_checked() {
    let key = base64url_encode(key(1).verifying_key().as_bytes());
    assert!(Provider::new("site", "https://auth.example.com:8443", &key).is_ok());
    assert!(Provider::new("site", "http://127.0.0.1:8080", &key).is_ok());
    for (id, origin, public_key) in [
        ("Site", "https://auth.example.com", key.as_str()),
        ("site", "http://auth.example.com", key.as_str()),
        ("site", "https://auth.example.com/login", key.as_str()),
        ("site", "https://Auth.example.com", key.as_str()),
        ("site", "https://192.168.1.1", key.as_str()),
        ("site", "https://intranet", key.as_str()),
        ("site", "https://svc.localhost", key.as_str()),
        ("site", "https://localhost:8443", key.as_str()),
        ("site", "https://auth.example.com:443", key.as_str()),
        ("site", "http://127.0.0.1:80", key.as_str()),
        ("site", "https://auth.example.com", "short"),
    ] {
        assert!(
            Provider::new(id, origin, public_key).is_err(),
            "{id} {origin} {public_key}"
        );
    }
}

#[test]
fn base64url_round_trips_strictly_and_tickets_differ() {
    for len in 0..40 {
        let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
        assert_eq!(base64url_decode(&base64url_encode(&bytes)), Some(bytes));
    }
    assert_eq!(base64url_decode("QQ=="), None, "no padding");
    assert_eq!(base64url_decode("QR"), None, "stray low bits");
    assert_eq!(base64url_decode("Q+"), None, "the other alphabet");
    let (a, b) = (new_ticket().expect("ticket"), new_ticket().expect("ticket"));
    assert_eq!(a.len(), 43);
    assert!(!ticket_eq(&a, &b) && ticket_eq(&a, &a.clone()));
}
