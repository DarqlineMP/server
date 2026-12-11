//! The packets a client sends: a payload of the hello or a packet frame. A packet that decodes survives its own
//! encoding, so the codec reads every field it writes. Encodings are compared, not packets: a packet whose section
//! checks its floats after the acknowledgement (`EntityEdit`) decodes with a NaN as sent.

#![no_main]

use dlmp_server::protocol::Inbound;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some(packet) = Inbound::decode(data) {
        let encoded = packet.encode();
        assert_eq!(
            Inbound::decode(&encoded).map(|again| again.encode()),
            Some(encoded),
            "a packet that does not survive its own encoding: {packet:?}"
        );
    }
});
