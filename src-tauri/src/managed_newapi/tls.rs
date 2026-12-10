//! Loopback TLS identity and certificate pinning for the managed sidecar.
//!
//! Clasho generates a fresh self-signed ECDSA certificate for `127.0.0.1` per
//! instance generation. The client side trusts exactly that certificate by its
//! SHA-256 digest; no system trust store and no hostname-based PKI validation
//! is involved. A certificate from any other instance fails the pin check.

use std::{net::IpAddr, sync::Arc};

use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, SanType};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub(crate) enum TlsError {
    Generation(String),
    Configuration(String),
}

impl std::fmt::Display for TlsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Generation(message) | Self::Configuration(message) => {
                formatter.write_str(message)
            }
        }
    }
}

impl std::error::Error for TlsError {}

pub(crate) struct TlsIdentity {
    pub cert_der: Vec<u8>,
    pub key_pkcs8: Vec<u8>,
    pub cert_pem: String,
    pub key_pem: String,
    pub cert_sha256: [u8; 32],
}

pub(crate) fn generate_loopback_identity() -> Result<TlsIdentity, TlsError> {
    let key_pair = KeyPair::generate().map_err(|error| TlsError::Generation(error.to_string()))?;
    let mut params = CertificateParams::new(Vec::<String>::new())
        .map_err(|error| TlsError::Generation(error.to_string()))?;
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "clasho-managed-newapi");
    params.distinguished_name = name;
    params
        .subject_alt_names
        .push(SanType::IpAddress(IpAddr::from([127, 0, 0, 1])));
    let certificate = params
        .self_signed(&key_pair)
        .map_err(|error| TlsError::Generation(error.to_string()))?;
    let cert_der = certificate.der().to_vec();
    let cert_sha256: [u8; 32] = Sha256::digest(&cert_der).into();
    Ok(TlsIdentity {
        cert_der,
        key_pkcs8: key_pair.serialize_der(),
        cert_pem: certificate.pem(),
        key_pem: key_pair.serialize_pem(),
        cert_sha256,
    })
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub(crate) fn server_config(identity: &TlsIdentity) -> Result<rustls::ServerConfig, TlsError> {
    rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|error| TlsError::Configuration(error.to_string()))?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(identity.cert_der.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_pkcs8.clone())),
        )
        .map_err(|error| TlsError::Configuration(error.to_string()))
}

/// Client configuration whose only trusted certificate is the one whose SHA-256
/// digest equals `pin_sha256`. Handshake signatures are still verified with the
/// presented certificate, so pinning does not disable proof of key possession.
pub(crate) fn client_config(pin_sha256: [u8; 32]) -> Result<rustls::ClientConfig, TlsError> {
    Ok(rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|error| TlsError::Configuration(error.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedCertificate { pin_sha256 }))
        .with_no_client_auth())
}

#[derive(Debug)]
struct PinnedCertificate {
    pin_sha256: [u8; 32],
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if digest == self.pin_sha256 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "loopback certificate does not match the pinned digest".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            certificate,
            signature,
            &provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            certificate,
            signature,
            &provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    fn pin_handshake(server: &TlsIdentity, pin: [u8; 32]) -> io::Result<Vec<u8>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async move {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let address = listener.local_addr()?;
            let acceptor = TlsAcceptor::from(Arc::new(server_config_for_test(server)));
            let connector = TlsConnector::from(Arc::new(client_config(pin).unwrap()));
            let accept = tokio::spawn(async move {
                let (stream, _) = listener.accept().await?;
                let mut stream = acceptor.accept(stream).await?;
                let mut buffer = [0u8; 5];
                stream.read_exact(&mut buffer).await?;
                stream.write_all(b"ready").await?;
                stream.flush().await?;
                stream.shutdown().await?;
                Ok::<[u8; 5], io::Error>(buffer)
            });
            let stream = TcpStream::connect(address).await?;
            let name = ServerName::try_from("127.0.0.1").unwrap();
            let mut stream = match connector.connect(name, stream).await {
                Ok(stream) => stream,
                Err(error) => {
                    accept.abort();
                    return Err(error);
                }
            };
            stream.write_all(b"probe").await?;
            let mut reply = Vec::new();
            stream.read_to_end(&mut reply).await?;
            let received = accept.await.unwrap()?;
            assert_eq!(&received, b"probe");
            Ok(reply)
        })
    }

    fn server_config_for_test(identity: &TlsIdentity) -> rustls::ServerConfig {
        server_config(identity).unwrap()
    }

    #[test]
    fn generated_identity_is_pinnable_and_serves_tls() {
        let identity = generate_loopback_identity().unwrap();
        assert!(identity.cert_pem.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(identity.key_pem.starts_with("-----BEGIN PRIVATE KEY-----"));
        assert_eq!(
            identity.cert_sha256,
            Sha256::digest(&identity.cert_der).as_slice()
        );
        let reply = pin_handshake(&identity, identity.cert_sha256).unwrap();
        assert_eq!(reply, b"ready");
    }

    #[test]
    fn a_certificate_from_another_instance_is_rejected() {
        let server = generate_loopback_identity().unwrap();
        let other = generate_loopback_identity().unwrap();
        assert_ne!(server.cert_sha256, other.cert_sha256);
        let error = pin_handshake(&server, other.cert_sha256).unwrap_err();
        let message = format!("{error:?}");
        assert!(
            message.contains("pinned") || message.contains("certificate"),
            "{message}"
        );
    }

    #[test]
    fn server_and_client_configs_build_only_from_the_pin() {
        let identity = generate_loopback_identity().unwrap();
        assert!(server_config(&identity).is_ok());
        assert!(client_config(identity.cert_sha256).is_ok());
    }
}
