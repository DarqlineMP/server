//! The server query request, read on the game port before anything else: only a request of the full length gives a
//! nonce, and the nonce is the request's own.

#![no_main]

use dlmp_server::protocol::{NONCE_LEN, QUERY_REQUEST_LEN, read_query_request};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some(nonce) = read_query_request(data) {
        assert!(data.len() >= QUERY_REQUEST_LEN);
        assert_eq!(nonce[..], data[6..6 + NONCE_LEN]);
    }
});
