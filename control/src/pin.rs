//! TLS of the control channel as its client sees it: TLS 1.3 only, and the one certificate it takes is the one whose key
//! is the server identity the caller pinned. No name, date or chain is checked: the pin is the trust.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error, SignatureScheme};

use crate::wire::BINDING_LEN;

/// The application protocol both ends must agree on in the TLS handshake.
pub const ALPN: &[u8] = b"darqlinemp-control";

/// The server name a client sends. Nothing is checked against it; it only has to be a valid name.
pub const SERVER_NAME: &str = "darqlinemp.invalid";

/// The label of the TLS exporter value that names one connection to both of its ends.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-DarqlineMP-control";

/// What a player's credential signs to open the channel, before the server key and the connection's exporter value.
pub const PROOF_CONTEXT: &[u8] = b"DarqlineMP control\0";

pub const SERVER_KEY_LEN: usize = 32;

// SubjectPublicKeyInfo of an Ed25519 key (RFC 8410): this prefix, then the 32 key bytes.
const ED25519_SPKI_PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];

/// The message a player's credential signs for the connection whose exporter value is `binding`.
pub fn proof_message(server_key: &[u8; SERVER_KEY_LEN], binding: &[u8; BINDING_LEN]) -> Vec<u8> {
    [PROOF_CONTEXT, server_key, binding].concat()
}

/// The exporter value of an established connection.
pub fn binding<D>(conn: &rustls::ConnectionCommon<D>) -> Result<[u8; BINDING_LEN], Error> {
    conn.export_keying_material([0u8; BINDING_LEN], EXPORTER_LABEL, None)
}

/// The crypto provider of the channel on both ends.
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Debug)]
struct PinnedKey {
    spki: [u8; ED25519_SPKI_PREFIX.len() + SERVER_KEY_LEN],
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedKey {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let spki = ParsedCertificate::try_from(end_entity)?.subject_public_key_info();
        if spki.as_ref() != self.spki {
            return Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("the control channel is TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

/// A client config that completes a handshake only with the holder of `server_key`.
pub fn client_config(server_key: &[u8; SERVER_KEY_LEN]) -> Result<ClientConfig, Error> {
    let provider = provider();
    let mut spki = [0u8; ED25519_SPKI_PREFIX.len() + SERVER_KEY_LEN];
    spki[..ED25519_SPKI_PREFIX.len()].copy_from_slice(&ED25519_SPKI_PREFIX);
    spki[ED25519_SPKI_PREFIX.len()..].copy_from_slice(server_key);
    let verifier = PinnedKey {
        spki,
        algorithms: provider.signature_verification_algorithms,
    };
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![ALPN.to_vec()];
    // A resumed session would skip the certificate, and the exporter value is what a proof signs: every connection
    // does the full handshake.
    config.resumption = rustls::client::Resumption::disabled();
    Ok(config)
}
