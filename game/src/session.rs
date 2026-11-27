//! An established connection: the protection of its datagrams in both directions. A datagram is its masked packet
//! number followed by the Noise ciphertext of the frame byte and the payload; the packet number is the nonce.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use blake2::Blake2sMac256;
use blake2::digest::{KeyInit, Mac};
use snow::StatelessTransportState;

use crate::{BINDING_LEN, Frame, MAX_DATAGRAM_LEN, OVERHEAD};

pub(crate) const PACKET_NUMBER_LEN: usize = 8;
pub(crate) const TAG_LEN: usize = 16;
/// The ciphertext bytes the packet number mask is computed from: always there, as every frame has its byte and tag.
const SAMPLE_LEN: usize = 16;
/// Packet numbers a receiver remembers below the highest one it accepted.
const WINDOW: u64 = 1024;
pub(crate) const MASK_KEY_LEN: usize = 32;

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
                mask: send_mask,
                next: AtomicU64::new(0),
            },
            opener: Opener {
                noise,
                mask: receive_mask,
                window: ReplayWindow::default(),
            },
            binding,
        }
    }
}

/// The sending direction. Any thread may seal: packet numbers are taken atomically.
pub struct Sealer {
    noise: Arc<StatelessTransportState>,
    mask: [u8; MASK_KEY_LEN],
    next: AtomicU64,
}

impl Sealer {
    /// One datagram carrying `frame` with `payload`; None when the payload is longer than `MAX_DATAGRAM_LEN`.
    pub fn seal(&self, frame: Frame, payload: &[u8]) -> Option<Vec<u8>> {
        if payload.len() > MAX_DATAGRAM_LEN {
            return None;
        }
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let mut plain = Vec::with_capacity(1 + payload.len());
        plain.push(frame as u8);
        plain.extend_from_slice(payload);
        let mut datagram = vec![0u8; OVERHEAD + payload.len()];
        let written = self
            .noise
            .write_message(number, &plain, &mut datagram[PACKET_NUMBER_LEN..])
            .ok()?;
        datagram.truncate(PACKET_NUMBER_LEN + written);
        let mask = number_mask(&self.mask, &datagram[PACKET_NUMBER_LEN..]);
        for (byte, (n, m)) in datagram.iter_mut().zip(number.to_be_bytes().iter().zip(mask)) {
            *byte = n ^ m;
        }
        Some(datagram)
    }
}

/// The receiving direction, with its replay window.
pub struct Opener {
    noise: Arc<StatelessTransportState>,
    mask: [u8; MASK_KEY_LEN],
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

fn number_mask(key: &[u8; MASK_KEY_LEN], sealed: &[u8]) -> [u8; PACKET_NUMBER_LEN] {
    let mut mac = <Blake2sMac256 as KeyInit>::new_from_slice(key).expect("a 32-byte BLAKE2s key");
    mac.update(&sealed[..SAMPLE_LEN]);
    let out = mac.finalize().into_bytes();
    let mut mask = [0u8; PACKET_NUMBER_LEN];
    mask.copy_from_slice(&out[..PACKET_NUMBER_LEN]);
    mask
}

/// The packet numbers a receiver has accepted: every one above the highest, and those of the last `WINDOW` below it
/// that it has not seen.
#[derive(Default)]
pub struct ReplayWindow {
    // The highest accepted number plus one; 0 before the first.
    next: u64,
    // One bit per number of the window, at `number % WINDOW`.
    seen: [u64; (WINDOW / 64) as usize],
}

impl ReplayWindow {
    pub fn is_fresh(&self, number: u64) -> bool {
        if number >= self.next {
            return true;
        }
        self.next - 1 - number < WINDOW && !self.bit(number)
    }

    pub fn accept(&mut self, number: u64) {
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
