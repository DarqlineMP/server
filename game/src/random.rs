//! The randomness of the handshake: the OS source, or, with the `test-support` feature, fixed bytes that make a
//! handshake repeatable for the known-answer vectors and the fuzz targets.

use snow::Builder;
use snow::params::NoiseParams;
use snow::resolvers::{BoxedCryptoResolver, DefaultResolver, FallbackResolver, RingResolver};

/// Where a handshake draws its random bytes: nonces, padding lengths, keys and cookie secrets, and the Noise ephemeral
/// key.
#[derive(Clone)]
pub struct Random(Source);

#[derive(Clone)]
enum Source {
    Os,
    #[cfg(feature = "test-support")]
    Fixed(std::sync::Arc<std::sync::Mutex<fixed::Stream>>),
}

impl Random {
    pub(crate) const OS: Random = Random(Source::Os);

    /// A source that yields `bytes` in order, then zeros.
    #[cfg(feature = "test-support")]
    pub fn fixed(bytes: Vec<u8>) -> Random {
        Random(Source::Fixed(std::sync::Arc::new(std::sync::Mutex::new(
            fixed::Stream { bytes, next: 0 },
        ))))
    }

    /// The fixed bytes not drawn yet; 0 for the OS source.
    #[cfg(feature = "test-support")]
    pub fn remaining(&self) -> usize {
        match &self.0 {
            Source::Os => 0,
            Source::Fixed(stream) => stream.lock().expect("the fixed random bytes").remaining(),
        }
    }

    pub(crate) fn fill(&self, buf: &mut [u8]) {
        match &self.0 {
            Source::Os => getrandom::fill(buf).expect("the OS random source"),
            #[cfg(feature = "test-support")]
            Source::Fixed(stream) => stream.lock().expect("the fixed random bytes").fill(buf),
        }
    }

    /// A random length in `min..=max`, from 4 bytes read as a little-endian u32.
    pub(crate) fn between(&self, min: usize, max: usize) -> usize {
        if max <= min {
            return min;
        }
        let mut bytes = [0u8; 4];
        self.fill(&mut bytes);
        min + u32::from_le_bytes(bytes) as usize % (max - min + 1)
    }

    /// A Noise builder whose ephemeral key comes from this source.
    pub(crate) fn noise(&self, params: NoiseParams) -> Builder<'static> {
        match &self.0 {
            Source::Os => Builder::with_resolver(params, primitives()),
            #[cfg(feature = "test-support")]
            Source::Fixed(_) => fixed::builder(self.clone(), params),
        }
    }
}

// The AEAD from ring (ADR 0066); X25519 and BLAKE2s, which ring lacks, from the default resolver. Ring also gives the
// OS random bytes.
fn primitives() -> BoxedCryptoResolver {
    Box::new(FallbackResolver::new(Box::new(RingResolver), Box::new(DefaultResolver)))
}

#[cfg(feature = "test-support")]
mod fixed {
    use snow::Builder;
    use snow::params::{CipherChoice, DHChoice, HashChoice, NoiseParams};
    use snow::resolvers::{CryptoResolver, FallbackResolver};
    use snow::types::{Cipher, Dh, Hash};

    pub(super) struct Stream {
        pub(super) bytes: Vec<u8>,
        pub(super) next: usize,
    }

    impl Stream {
        pub(super) fn remaining(&self) -> usize {
            self.bytes.len().saturating_sub(self.next)
        }

        pub(super) fn fill(&mut self, buf: &mut [u8]) {
            for byte in buf {
                *byte = self.bytes.get(self.next).copied().unwrap_or(0);
                self.next = self.next.saturating_add(1);
            }
        }
    }

    // Gives Noise the source's bytes; the primitives stay the connection's.
    struct Rng(super::Random);

    impl snow::types::Random for Rng {
        fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), snow::Error> {
            self.0.fill(dest);
            Ok(())
        }
    }

    struct RngOnly(super::Random);

    impl CryptoResolver for RngOnly {
        fn resolve_rng(&self) -> Option<Box<dyn snow::types::Random>> {
            Some(Box::new(Rng(self.0.clone())))
        }

        fn resolve_dh(&self, _: &DHChoice) -> Option<Box<dyn Dh>> {
            None
        }

        fn resolve_hash(&self, _: &HashChoice) -> Option<Box<dyn Hash>> {
            None
        }

        fn resolve_cipher(&self, _: &CipherChoice) -> Option<Box<dyn Cipher>> {
            None
        }
    }

    pub(super) fn builder(random: super::Random, params: NoiseParams) -> Builder<'static> {
        Builder::with_resolver(
            params,
            Box::new(FallbackResolver::new(Box::new(RngOnly(random)), super::primitives())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_lengths_stay_in_range() {
        for _ in 0..200 {
            let len = Random::OS.between(10, 13);
            assert!((10..=13).contains(&len));
        }
        assert_eq!(Random::OS.between(5, 5), 5);
        assert_eq!(Random::OS.between(9, 5), 9);
    }
}
