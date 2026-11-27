//! The seal of the handshake datagrams. Its key comes from the server's public identity key, so it hides nothing from
//! someone who knows the server; it only makes every byte random to a middlebox that does not (ADR 0066).

use blake2::{Blake2s256, Digest};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};

use crate::IDENTITY_LEN;

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

/// What the seal adds to a message's body: the nonce, the kind byte and the tag.
pub(crate) const OVERHEAD: usize = NONCE_LEN + 1 + TAG_LEN;

pub(crate) struct Mask(XChaCha20Poly1305);

impl Mask {
    pub(crate) fn new(identity: &[u8; IDENTITY_LEN]) -> Mask {
        let key = Blake2s256::new()
            .chain_update(b"DarqlineMP game mask\0")
            .chain_update(identity)
            .finalize();
        Mask(XChaCha20Poly1305::new(&key))
    }

    /// A datagram of `len` bytes, or the shortest one, carrying `kind` and `body`; zeros pad it inside the seal.
    pub(crate) fn seal(&self, kind: u8, body: &[u8], len: usize) -> Vec<u8> {
        let len = len.max(OVERHEAD + body.len());
        let mut plain = Vec::with_capacity(len - NONCE_LEN - TAG_LEN);
        plain.push(kind);
        plain.extend_from_slice(body);
        plain.resize(len - NONCE_LEN - TAG_LEN, 0);
        let mut nonce = [0u8; NONCE_LEN];
        random(&mut nonce);
        let sealed = self
            .0
            .encrypt(XNonce::from_slice(&nonce), plain.as_slice())
            .expect("a message within the AEAD's limits");
        let mut datagram = Vec::with_capacity(len);
        datagram.extend_from_slice(&nonce);
        datagram.extend_from_slice(&sealed);
        datagram
    }

    /// The kind and the padded body of a sealed datagram; None for anything else.
    pub(crate) fn open(&self, datagram: &[u8]) -> Option<(u8, Vec<u8>)> {
        if datagram.len() < OVERHEAD {
            return None;
        }
        let (nonce, sealed) = datagram.split_at(NONCE_LEN);
        let mut plain = self.0.decrypt(XNonce::from_slice(nonce), sealed).ok()?;
        let kind = plain.remove(0);
        Some((kind, plain))
    }
}

pub(crate) fn random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("the OS random source");
}

/// A random length in `min..=max`.
pub(crate) fn random_len(min: usize, max: usize) -> usize {
    if max <= min {
        return min;
    }
    let mut bytes = [0u8; 4];
    random(&mut bytes);
    min + u32::from_le_bytes(bytes) as usize % (max - min + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_message_opens_with_the_same_key_only() {
        let mask = Mask::new(&[7; IDENTITY_LEN]);
        let datagram = mask.seal(3, b"body", 100);
        assert_eq!(datagram.len(), 100);
        let (kind, body) = mask.open(&datagram).expect("opens");
        assert_eq!(kind, 3);
        assert_eq!(&body[..4], b"body");
        assert!(body[4..].iter().all(|&b| b == 0));
        assert!(Mask::new(&[8; IDENTITY_LEN]).open(&datagram).is_none());
    }

    #[test]
    fn a_modified_datagram_does_not_open() {
        let mask = Mask::new(&[7; IDENTITY_LEN]);
        let mut datagram = mask.seal(1, b"x", 0);
        assert_eq!(datagram.len(), OVERHEAD + 1);
        let last = datagram.len() - 1;
        datagram[last] ^= 1;
        assert!(mask.open(&datagram).is_none());
    }

    #[test]
    fn two_seals_of_one_message_share_no_bytes_in_place() {
        let mask = Mask::new(&[7; IDENTITY_LEN]);
        let (a, b) = (mask.seal(1, b"same", 64), mask.seal(1, b"same", 64));
        assert_ne!(a[..NONCE_LEN], b[..NONCE_LEN]);
        assert_ne!(a[NONCE_LEN..], b[NONCE_LEN..]);
    }

    #[test]
    fn random_lengths_stay_in_range() {
        for _ in 0..200 {
            let len = random_len(10, 13);
            assert!((10..=13).contains(&len));
        }
        assert_eq!(random_len(5, 5), 5);
        assert_eq!(random_len(9, 5), 9);
    }
}
