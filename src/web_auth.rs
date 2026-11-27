//! Web auth (ADR 0055): the auth sites the config names, the one-time ticket of a connection in PreAuth and the check of
//! the JWT a site signs for it. Only the core reads a JWT; the auth resource gets the provider id and the subject.

use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{Map, Value};

use crate::protocol::{MAX_VIEW_ORIGINS, web_origin_str_ok};

pub const MAX_PROVIDERS: usize = MAX_VIEW_ORIGINS;
pub const MAX_PROVIDER_ID_LEN: usize = 31;
pub const MAX_SUBJECT_LEN: usize = 128;
/// The farthest `exp` a JWT may name from now: a short proof of a login, not a session.
pub const MAX_ASSERTION_LIFETIME_SECS: u64 = 600;
/// Random bytes of a ticket; its text is their base64url, 43 characters.
const TICKET_BYTES: usize = 32;

/// An auth site: its id is the JWT's `iss`, its origin what the view may `fetch`, its key what signs the JWT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub origin: String,
    key: VerifyingKey,
}

impl Provider {
    /// Checks one `[[auth.providers]]` entry; `public_key` is the Ed25519 key as base64url (a JWK's `x`).
    pub fn new(id: &str, origin: &str, public_key: &str) -> Result<Provider, String> {
        if !provider_id_ok(id) {
            return Err(format!("provider id '{id}' must be [a-z0-9_-], 1..31 bytes"));
        }
        if !web_origin_str_ok(origin) {
            return Err(format!(
                "provider '{id}': origin '{origin}' must be https://<host>[:port], or http:// on 127.0.0.1 or localhost, \
                 with no path, at most 63 bytes"
            ));
        }
        let bytes: [u8; 32] = base64url_decode(public_key)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| format!("provider '{id}': public_key must be a 32-byte Ed25519 key in base64url"))?;
        let key = VerifyingKey::from_bytes(&bytes)
            .map_err(|_| format!("provider '{id}': public_key is not a valid Ed25519 key"))?;
        Ok(Provider {
            id: id.to_string(),
            origin: origin.to_string(),
            key,
        })
    }
}

pub fn provider_id_ok(id: &str) -> bool {
    (1..=MAX_PROVIDER_ID_LEN).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Why an assertion let nobody in; the auth resource reads the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// Not a JWT of a configured provider with a valid signature and the required claims.
    Invalid,
    /// Signed for another game server.
    Audience,
    /// Not for this connection's current ticket, or the ticket is spent.
    Ticket,
    /// Out of date.
    Expired,
}

impl Rejection {
    pub fn as_str(self) -> &'static str {
        match self {
            Rejection::Invalid => "invalid",
            Rejection::Audience => "audience",
            Rejection::Ticket => "ticket",
            Rejection::Expired => "expired",
        }
    }
}

/// What a signed, in-date JWT says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    /// Index in the providers the JWT was checked against.
    pub provider: usize,
    pub subject: String,
    pub nonce: String,
}

/// Checks `jwt` against `providers` for the game server `audience` at `now` (unix seconds): the signature of the
/// provider its `iss` names, then `aud`, `sub`, `nonce` and `exp`. The ticket is the caller's to match.
pub fn verify(jwt: &str, providers: &[Provider], audience: &str, now: u64) -> Result<Claims, Rejection> {
    let mut parts = jwt.split('.');
    let (Some(header), Some(payload), Some(signature), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Rejection::Invalid);
    };
    let header = json_object(header)?;
    // Only EdDSA: the key type is the config's, never the token's choice; extensions the server does not know refuse.
    if header.get("alg").and_then(Value::as_str) != Some("EdDSA") || header.contains_key("crit") {
        return Err(Rejection::Invalid);
    }
    let claims = json_object(payload)?;
    let issuer = claims.get("iss").and_then(Value::as_str).ok_or(Rejection::Invalid)?;
    let provider = providers
        .iter()
        .position(|p| p.id == issuer)
        .ok_or(Rejection::Invalid)?;
    let signature: [u8; 64] = base64url_decode(signature)
        .and_then(|b| b.try_into().ok())
        .ok_or(Rejection::Invalid)?;
    let signed = &jwt[..header_len(jwt)];
    providers[provider]
        .key
        .verify_strict(signed.as_bytes(), &Signature::from_bytes(&signature))
        .map_err(|_| Rejection::Invalid)?;

    let for_us = match claims.get("aud") {
        Some(Value::String(aud)) => aud == audience,
        Some(Value::Array(list)) => list.iter().any(|a| a.as_str() == Some(audience)),
        _ => false,
    };
    if !for_us {
        return Err(Rejection::Audience);
    }
    let subject = claims.get("sub").and_then(Value::as_str).ok_or(Rejection::Invalid)?;
    if !(1..=MAX_SUBJECT_LEN).contains(&subject.len()) || subject.chars().any(char::is_control) {
        return Err(Rejection::Invalid);
    }
    let nonce = claims.get("nonce").and_then(Value::as_str).ok_or(Rejection::Invalid)?;
    let exp = claims.get("exp").and_then(Value::as_u64).ok_or(Rejection::Invalid)?;
    if exp <= now {
        return Err(Rejection::Expired);
    }
    if exp > now + MAX_ASSERTION_LIFETIME_SECS {
        return Err(Rejection::Invalid);
    }
    if let Some(nbf) = claims.get("nbf")
        && nbf.as_u64().ok_or(Rejection::Invalid)? > now
    {
        return Err(Rejection::Expired);
    }
    Ok(Claims {
        provider,
        subject: subject.to_string(),
        nonce: nonce.to_string(),
    })
}

/// A fresh ticket: 32 random bytes as base64url. None without OS randomness.
pub fn new_ticket() -> Option<String> {
    let mut bytes = [0u8; TICKET_BYTES];
    getrandom::fill(&mut bytes).ok()?;
    Some(base64url_encode(&bytes))
}

/// Whether two tickets are equal, in time that does not depend on where they differ.
pub fn ticket_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// The signed part: header and payload with the dot between them.
fn header_len(jwt: &str) -> usize {
    jwt.rfind('.').unwrap_or(0)
}

fn json_object(part: &str) -> Result<Map<String, Value>, Rejection> {
    let bytes = base64url_decode(part).ok_or(Rejection::Invalid)?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(Rejection::Invalid),
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding.
pub fn base64url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | u32::from(b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    out
}

/// Base64url without padding, strictly: no `=`, no other alphabet, no stray low bits in the last character.
pub fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.as_bytes().chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let v = ALPHABET.iter().position(|&a| a == c)? as u32;
            n |= v << (18 - 6 * i);
        }
        let bytes = chunk.len() - 1;
        let unused = n & ((1u32 << (24 - 8 * bytes)) - 1);
        if unused != 0 {
            return None;
        }
        for i in 0..bytes {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
