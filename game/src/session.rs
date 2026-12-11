//! An established connection: the protection of its datagrams in both directions. A datagram is its masked packet
//! number followed by the Noise ciphertext of the frame byte and the payload; the packet number is the nonce.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use aes::Aes256;
use aes::cipher::{BlockCipherEncrypt, KeyInit};
use snow::StatelessTransportState;

use crate::{BINDING_LEN, Frame, MAX_DATAGRAM_LEN, OVERHEAD};

pub(crate) const PACKET_NUMBER_LEN: usize = 8;
pub(crate) const TAG_LEN: usize = 16;
/// The ciphertext bytes the packet number mask is computed from: always there, as every frame has its byte and tag.
const SAMPLE_LEN: usize = 16;
/// Packet numbers a receiver remembers below the highest one it accepted.
pub(crate) const WINDOW: u64 = 1024;
pub(crate) const MASK_KEY_LEN: usize = 32;
/// Datagrams one key seals at most: the confidentiality bound of AES-GCM for packets of at most 2^11 bytes (RFC 9001
/// Appendix B.1.1). It counts seals, also of datagrams the socket did not send.
pub const SEAL_LIMIT: u64 = 1 << 28;
/// A side closes its connection once it has sealed this many datagrams: the rest of `SEAL_LIMIT` is room for the close
/// and its repeats.
pub const CLOSE_AT: u64 = SEAL_LIMIT - (1 << 16);

/// Both directions of an established connection and its binding.
pub struct Connection {
    pub sealer: Sealer,
    pub opener: Opener,
    pub binding: [u8; BINDING_LEN],
}

impl Connection {
    pub(crate) fn new(
        noise: StatelessTransportState,
        send_mask: [u8; MASK_KEY_LEN],
        receive_mask: [u8; MASK_KEY_LEN],
        binding: [u8; BINDING_LEN],
    ) -> Connection {
        let noise = Arc::new(noise);
        Connection {
            sealer: Sealer {
                noise: noise.clone(),
                mask: mask_cipher(&send_mask),
                next: AtomicU64::new(0),
            },
            opener: Opener {
                noise,
                mask: mask_cipher(&receive_mask),
                window: ReplayWindow::default(),
            },
            binding,
        }
    }
}

/// The sending direction. Any thread may seal: packet numbers are taken atomically.
pub struct Sealer {
    noise: Arc<StatelessTransportState>,
    mask: Aes256,
    next: AtomicU64,
}

impl Sealer {
    /// One datagram carrying `frame` with `payload`; None when the payload is longer than `MAX_DATAGRAM_LEN` or the
    /// key has sealed `SEAL_LIMIT` datagrams.
    pub fn seal(&self, frame: Frame, payload: &[u8]) -> Option<Vec<u8>> {
        if payload.len() > MAX_DATAGRAM_LEN {
            return None;
        }
        let mut plain = Vec::with_capacity(1 + payload.len());
        plain.push(frame as u8);
        plain.extend_from_slice(payload);
        self.seal_plain(&plain)
    }

    /// One datagram carrying `plain` where the frame byte and the payload go: what a peer holding the keys can send.
    pub(crate) fn seal_plain(&self, plain: &[u8]) -> Option<Vec<u8>> {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        if number >= SEAL_LIMIT {
            return None;
        }
        let mut datagram = vec![0u8; PACKET_NUMBER_LEN + plain.len() + TAG_LEN];
        let written = self
            .noise
            .write_message(number, plain, &mut datagram[PACKET_NUMBER_LEN..])
            .ok()?;
        datagram.truncate(PACKET_NUMBER_LEN + written);
        let mask = number_mask(&self.mask, &datagram[PACKET_NUMBER_LEN..]);
        for (byte, (n, m)) in datagram.iter_mut().zip(number.to_be_bytes().iter().zip(mask)) {
            *byte = n ^ m;
        }
        Some(datagram)
    }

    /// Whether this end must close the connection now: it has sealed `CLOSE_AT` datagrams.
    pub fn spent(&self) -> bool {
        self.next.load(Ordering::Relaxed) >= CLOSE_AT
    }

    /// Makes `number` the next packet number, so a test reaches the seal limit without sealing up to it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn skip_to(&self, number: u64) {
        self.next.store(number, Ordering::Relaxed);
    }
}

/// The receiving direction, with its replay window.
pub struct Opener {
    noise: Arc<StatelessTransportState>,
    mask: Aes256,
    window: ReplayWindow,
}

impl Opener {
    /// The frame and the payload of a datagram of this connection; None for a datagram that does not authenticate,
    /// one already received or one too old to tell.
    pub fn open(&mut self, datagram: &[u8]) -> Option<(Frame, Vec<u8>)> {
        if datagram.len() < OVERHEAD {
            return None;
        }
        let (masked, sealed) = datagram.split_at(PACKET_NUMBER_LEN);
        let mask = number_mask(&self.mask, sealed);
        let mut number = [0u8; PACKET_NUMBER_LEN];
        for (byte, (n, m)) in number.iter_mut().zip(masked.iter().zip(mask)) {
            *byte = n ^ m;
        }
        let number = u64::from_be_bytes(number);
        if !self.window.is_fresh(number) {
            return None;
        }
        let mut plain = vec![0u8; sealed.len()];
        let len = self.noise.read_message(number, sealed, &mut plain).ok()?;
        // Only a datagram that authenticated moves the window: a forged number must not push real ones out.
        self.window.accept(number);
        let frame = Frame::from_byte(*plain.first()?)?;
        plain.truncate(len);
        plain.remove(0);
        Some((frame, plain))
    }
}

pub(crate) fn mask_cipher(key: &[u8; MASK_KEY_LEN]) -> Aes256 {
    Aes256::new(key.into())
}

/// The packet number mask of a datagram whose ciphertext, after the packet number, is `sealed`: the first bytes of
/// one AES-256 block of its first `SAMPLE_LEN` bytes, as QUIC's header protection.
pub(crate) fn number_mask(cipher: &Aes256, sealed: &[u8]) -> [u8; PACKET_NUMBER_LEN] {
    let mut block: [u8; SAMPLE_LEN] = sealed[..SAMPLE_LEN].try_into().expect("a ciphertext sample");
    cipher.encrypt_block((&mut block).into());
    let mut mask = [0u8; PACKET_NUMBER_LEN];
    mask.copy_from_slice(&block[..PACKET_NUMBER_LEN]);
    mask
}

/// The packet numbers a receiver takes: every one above the highest it accepted, and those it has not accepted among
/// the `WINDOW` numbers up to that one. `u64::MAX` is never taken: Noise reserves it, so no datagram authenticates under
/// it.
#[derive(Default)]
pub struct ReplayWindow {
    // The highest accepted number plus one; 0 before the first.
    next: u64,
    // One bit per number of the window, at `number % WINDOW`.
    seen: [u64; (WINDOW / 64) as usize],
}

impl ReplayWindow {
    pub fn is_fresh(&self, number: u64) -> bool {
        if number == u64::MAX {
            return false;
        }
        if number >= self.next {
            return true;
        }
        self.next - 1 - number < WINDOW && !self.bit(number)
    }

    /// Remembers a fresh `number`.
    pub fn accept(&mut self, number: u64) {
        if number == u64::MAX {
            return;
        }
        if number >= self.next {
            // The slots of the numbers the window now moves past start empty.
            if number - self.next >= WINDOW {
                self.seen = Default::default();
            } else {
                for n in self.next..=number {
                    self.set(n, false);
                }
            }
            self.next = number + 1;
        }
        self.set(number, true);
    }

    fn bit(&self, number: u64) -> bool {
        let slot = number % WINDOW;
        self.seen[(slot / 64) as usize] & (1 << (slot % 64)) != 0
    }

    fn set(&mut self, number: u64, value: bool) {
        let slot = number % WINDOW;
        let word = &mut self.seen[(slot / 64) as usize];
        if value {
            *word |= 1 << (slot % 64);
        } else {
            *word &= !(1 << (slot % 64));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_takes_each_number_once() {
        let mut window = ReplayWindow::default();
        for n in [0, 2, 1, 5, 3] {
            assert!(window.is_fresh(n));
            window.accept(n);
            assert!(!window.is_fresh(n));
        }
        assert!(window.is_fresh(4));
    }

    #[test]
    fn the_window_forgets_numbers_too_old_to_tell() {
        let mut window = ReplayWindow::default();
        window.accept(10);
        window.accept(10 + WINDOW);
        assert!(!window.is_fresh(10), "below the window");
        assert!(window.is_fresh(11), "inside the window and never seen");
        window.accept(10 + 3 * WINDOW);
        assert!(!window.is_fresh(10 + WINDOW), "fell out of the window");
        assert!(window.is_fresh(10 + 3 * WINDOW - 1));
    }

    // Accepting it would wrap the highest number to 0 and take every old number again.
    #[test]
    fn the_last_noise_nonce_is_never_fresh() {
        let mut window = ReplayWindow::default();
        window.accept(u64::MAX - 1);
        assert!(!window.is_fresh(u64::MAX));
        window.accept(u64::MAX);
        assert!(!window.is_fresh(u64::MAX - 1));
        assert!(!window.is_fresh(0));
    }

    #[test]
    fn a_slot_reused_by_a_newer_number_starts_unseen() {
        let mut window = ReplayWindow::default();
        window.accept(5);
        window.accept(5 + WINDOW - 1);
        assert!(window.is_fresh(5 + WINDOW), "a newer number in 5's old slot");
        window.accept(5 + WINDOW);
        assert!(!window.is_fresh(5));
    }
}
