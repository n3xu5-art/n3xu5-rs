//! QUIC between two devices that know each other's certificate before they start: the hash of it is the name of the
//! device. No authority, no names, and nothing from a file of the system.

use std::sync::Arc;
use std::time::Duration;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

/// A connection that says nothing for this long is gone.
pub const SILENT: Duration = Duration::from_secs(30);

/// The certificate and the key of a device.
pub struct Identity {
    cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    pub fn new() -> Result<Identity, Failure> {
        let made = rcgen::generate_simple_self_signed(["n3xu5".to_string()])?;
        Ok(Identity {
            cert: made.cert.der().clone(),
            key: PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()),
        })
    }

    /// For a file: the certificate and the key, in hex.
    pub fn to_text(&self) -> String {
        let key = crate::hex(self.key.secret_pkcs8_der());
        format!("{}\n{key}\n", crate::hex(&self.cert))
    }

    pub fn from_text(text: &str) -> Option<Identity> {
        let (cert, key) = text.trim_end().split_once('\n')?;
        let bytes = |hex: &str| -> Option<Vec<u8>> {
            let pairs = hex.as_bytes().chunks(2);
            pairs
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
                .collect()
        };
        Some(Identity {
            cert: CertificateDer::from(bytes(cert)?),
            key: PrivatePkcs8KeyDer::from(bytes(key)?),
        })
    }

    /// The name of this device: the hash of its certificate.
    pub fn id(&self) -> String {
        crate::hash(&self.cert)
    }
}

// It has no protection against a quantum computer of the future. What goes over these connections is public.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The meeting point has thousands of connections, and each says one line: it keeps little memory for each.
fn transport(word: &[u8]) -> quinn::TransportConfig {
    let mut t = quinn::TransportConfig::default();
    t.max_idle_timeout(SILENT.try_into().ok())
        .keep_alive_interval(Some(Duration::from_secs(10)))
        // The first packet to a home is often lost, because its router opens a moment later.
        .initial_rtt(Duration::from_millis(100))
        .max_concurrent_bidi_streams(4_u8.into())
        .max_concurrent_uni_streams(0_u8.into())
        .datagram_receive_buffer_size(None);
    if word == crate::wire::MEET {
        t.max_concurrent_bidi_streams(1_u8.into())
            .stream_receive_window(4096_u16.into())
            .receive_window(4096_u16.into())
            .send_window(16 * 1024);
    }
    t
}

/// For a device that others connect to.
pub fn server(me: &Identity, word: &[u8]) -> Result<quinn::ServerConfig, Failure> {
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![me.cert.clone()], me.key.clone_key().into())?;
    tls.alpn_protocols = vec![word.to_vec()];
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    config
        .transport_config(Arc::new(transport(word)))
        .migration(false)
        .max_incoming(64);
    Ok(config)
}

/// To connect to the device with this name, and no other.
pub fn client(id: &str, word: &[u8]) -> Result<quinn::ClientConfig, Failure> {
    let mut tls = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(OnlyThis {
            id: id.to_string(),
            provider: provider(),
        }))
        .with_no_client_auth();
    tls.alpn_protocols = vec![word.to_vec()];
    let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    config.transport_config(Arc::new(transport(word)));
    Ok(config)
}

/// Believes one certificate. The other side must also show that it has the key of it.
#[derive(Debug)]
struct OnlyThis {
    id: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for OnlyThis {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if crate::hash(cert) == self.id {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("a different device".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let algorithms = &self.provider.signature_verification_algorithms;
        algorithms.supported_schemes()
    }
}

/// One line of JSON, at most [`crate::wire::LINE`] bytes, and the rest of what came with it.
pub async fn line<T: serde::de::DeserializeOwned>(
    from: &mut quinn::RecvStream,
    held: &mut Vec<u8>,
) -> Option<T> {
    loop {
        if let Some(end) = held.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = held.drain(..=end).collect();
            return serde_json::from_slice(&line).ok();
        }
        if held.len() >= crate::wire::LINE {
            return None;
        }
        let mut buf = [0; 512];
        let n = from.read(&mut buf).await.ok()??;
        held.extend_from_slice(&buf[..n]);
    }
}

pub async fn say(to: &mut quinn::SendStream, what: &impl serde::Serialize) -> Result<(), Failure> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    Ok(to.write_all(&line).await?)
}
