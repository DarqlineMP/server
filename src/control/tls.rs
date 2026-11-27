//! TLS of the control channel on the server: TLS 1.3 only, with one self-signed certificate whose key is the server
//! identity. A client pins that key, so the certificate's names and dates mean nothing.

use dlmp_control::pin;
use rcgen::{CertificateParams, KeyPair};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::version::TLS13;

use crate::identity::Identity;

/// The channel's TLS config for the holder of `identity`.
pub fn server_config(identity: &Identity) -> Result<ServerConfig, String> {
    let key = PrivatePkcs8KeyDer::from(identity.pkcs8().to_vec());
    let pair = KeyPair::try_from(&key).map_err(|e| format!("the identity key as a TLS key: {e}"))?;
    let certificate = CertificateParams::new(vec![pin::SERVER_NAME.to_string()])
        .and_then(|params| params.self_signed(&pair))
        .map_err(|e| format!("the control channel certificate: {e}"))?;
    let mut config = ServerConfig::builder_with_provider(pin::provider())
        .with_protocol_versions(&[&TLS13])
        .map_err(|e| format!("TLS 1.3: {e}"))?
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], PrivateKeyDer::Pkcs8(key))
        .map_err(|e| format!("the control channel certificate: {e}"))?;
    config.alpn_protocols = vec![pin::ALPN.to_vec()];
    // No resumption: every connection proves the identity key again and gets an exporter value of its own.
    config.send_tls13_tickets = 0;
    Ok(config)
}
