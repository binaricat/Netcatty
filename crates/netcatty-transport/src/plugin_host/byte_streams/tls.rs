//! TLS configuration and handshake helpers for plugin byte streams.
//! Uses `rustls` + `tokio-rustls` backed strictly by `aws-lc-rs` (zero `ring`).

use std::sync::{Arc, OnceLock};

use aws_lc_rs::digest;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use parking_lot::Mutex;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

#[derive(Debug, Clone, Default)]
pub struct TlsConnectOptions {
    pub servername: Option<String>,
    pub allow_self_signed: bool,
    pub ca_pem: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TlsUpgradeResult {
    pub upgraded: bool,
    pub authorized: bool,
    pub protocol: Option<String>,
    pub fingerprint256: Option<String>,
}

#[derive(Debug, Default)]
struct ObservedCert {
    fingerprint256: Option<String>,
    authorized: bool,
}

/// Parse one or more `-----BEGIN CERTIFICATE-----` PEM blocks into DER certificates
/// with caller-bounded limits.
pub fn parse_pem_certs(pem: &str) -> Result<Vec<CertificateDer<'static>>, &'static str> {
    parse_pem_certs_bounded(pem, 256 * 1024, 64)
}

fn parse_pem_certs_bounded(
    pem: &str,
    max_bytes: usize,
    max_certs: usize,
) -> Result<Vec<CertificateDer<'static>>, &'static str> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    if pem.len() > max_bytes {
        return Err("CA certificate bundle exceeds size limit");
    }
    let mut certs = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(BEGIN) {
        let after_begin = &rest[start + BEGIN.len()..];
        let Some(end) = after_begin.find(END) else {
            return Err("Invalid PEM certificate block");
        };
        let b64: String = after_begin[..end]
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let der = STANDARD
            .decode(&b64)
            .map_err(|_| "Invalid PEM certificate encoding")?;
        if der.is_empty() || der.len() > 64 * 1024 {
            return Err("Invalid PEM certificate size");
        }
        certs.push(CertificateDer::from(der));
        rest = &after_begin[end + END.len()..];
        if certs.len() > max_certs {
            return Err("Too many CA certificates");
        }
    }
    if certs.is_empty() {
        return Err("No PEM certificates found");
    }
    Ok(certs)
}

fn system_root_certs() -> &'static RootCertStore {
    static ROOTS: OnceLock<RootCertStore> = OnceLock::new();
    ROOTS.get_or_init(|| {
        let mut store = RootCertStore::empty();
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(env_path) = std::env::var("SSL_CERT_FILE") {
            if !env_path.is_empty() {
                candidates.push(env_path);
            }
        }
        candidates.extend(
            [
                "/etc/ssl/cert.pem",
                "/etc/ssl/certs/ca-certificates.crt",
                "/etc/pki/tls/certs/ca-bundle.crt",
                "/etc/ssl/ca-bundle.pem",
                "/etc/ssl/certs/ca-bundle.crt",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        for path in candidates {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(certs) = parse_pem_certs_bounded(&text, 2 * 1024 * 1024, 512) {
                    let (added, _) = store.add_parsable_certificates(certs);
                    if added > 0 {
                        break;
                    }
                }
            }
        }
        store
    })
}

fn sha256_fingerprint_colon(der: &[u8]) -> String {
    let hash = digest::digest(&digest::SHA256, der);
    hash.as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

#[derive(Debug)]
struct SelfSignedOrWebPkiVerifier {
    strict: Option<Arc<WebPkiServerVerifier>>,
    observed: Arc<Mutex<ObservedCert>>,
}

impl ServerCertVerifier for SelfSignedOrWebPkiVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let authorized = self.strict.as_ref().is_some_and(|v| {
            v.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
                .is_ok()
        });
        let mut obs = self.observed.lock();
        obs.fingerprint256 = Some(sha256_fingerprint_colon(end_entity.as_ref()));
        obs.authorized = authorized;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn build_client_config(
    opts: &TlsConnectOptions,
) -> Result<(Arc<ClientConfig>, Option<Arc<Mutex<ObservedCert>>>), &'static str> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = system_root_certs().clone();
    if let Some(ca_pem) = opts.ca_pem.as_deref().filter(|s| !s.trim().is_empty()) {
        let custom = parse_pem_certs(ca_pem)?;
        let (added, _) = roots.add_parsable_certificates(custom);
        if added == 0 {
            return Err("No valid CA certificates provided");
        }
    }
    let roots = Arc::new(roots);
    if opts.allow_self_signed {
        let strict = if !roots.is_empty() {
            WebPkiServerVerifier::builder_with_provider(roots, provider.clone())
                .build()
                .ok()
        } else {
            None
        };
        let observed = Arc::new(Mutex::new(ObservedCert::default()));
        let verifier = Arc::new(SelfSignedOrWebPkiVerifier {
            strict,
            observed: observed.clone(),
        });
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| "TLS configuration failed")?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        Ok((Arc::new(config), Some(observed)))
    } else {
        if roots.is_empty() {
            return Err("No trusted root CA certificates available");
        }
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| "TLS configuration failed")?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok((Arc::new(config), None))
    }
}

fn protocol_name(version: Option<rustls::ProtocolVersion>) -> Option<String> {
    match version {
        Some(rustls::ProtocolVersion::TLSv1_2) => Some("TLSv1.2".into()),
        Some(rustls::ProtocolVersion::TLSv1_3) => Some("TLSv1.3".into()),
        Some(other) => Some(format!("{other:?}")),
        None => None,
    }
}

/// Perform a TLS 1.2/1.3 client handshake over any `AsyncRead + AsyncWrite + Unpin` stream.
pub async fn connect_tls<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    default_host: &str,
    opts: &TlsConnectOptions,
) -> Result<(TlsStream<S>, TlsUpgradeResult), &'static str> {
    let (config, observed) = build_client_config(opts)?;
    let sni = opts
        .servername
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_host);
    let server_name =
        ServerName::try_from(sni.to_owned()).map_err(|_| "Invalid TLS servername")?;
    let connector = TlsConnector::from(config);
    let tls_stream = connector
        .connect(server_name, stream)
        .await
        .map_err(|_| "Byte stream TLS handshake failed")?;

    let (_, conn) = tls_stream.get_ref();
    let protocol = protocol_name(conn.protocol_version());
    let (authorized, fingerprint256) = if let Some(obs) = observed {
        let guard = obs.lock();
        (guard.authorized, guard.fingerprint256.clone())
    } else {
        let fp = conn
            .peer_certificates()
            .and_then(|certs| certs.first())
            .map(|c| sha256_fingerprint_colon(c.as_ref()));
        (true, fp)
    };

    Ok((
        tls_stream,
        TlsUpgradeResult {
            upgraded: true,
            authorized,
            protocol,
            fingerprint256,
        },
    ))
}
