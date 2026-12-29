//! VNC encrypted security negotiation: VeNCrypt (`19`, X509 `260..=262` & `256`) + TLS/TOFU gate,
//! and Apple ARD (`30`, macOS Screen Sharing DH + MD5 + AES-128-ECB).

use std::sync::Arc;
use std::time::Duration;

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use num_bigint::BigUint;
use parking_lot::Mutex;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsConnector;
use uuid::Uuid;
use x509_cert::der::Decode;
use zeroize::Zeroizing;

use super::{read_rfb_string, vnc_des_encrypt_challenge, DesktopIo, RdpFingerprintVerifier};
use crate::types::{RemoteDesktopEvent, TransportError, VncConfig};

#[path = "vnc_ra2.rs"]
pub(crate) mod vnc_ra2;

pub(crate) const SEC_NONE: u8 = 1;
pub(crate) const SEC_VNC_AUTH: u8 = 2;
pub(crate) const SEC_RA2: u8 = 5;
pub(crate) const SEC_RA2_NE: u8 = 6;
pub(crate) const SEC_VENCRYPT: u8 = 19;
pub(crate) const SEC_APPLE_ARD: u8 = 30;
pub(crate) const SEC_RA2_256: u8 = 129;
pub(crate) const SEC_RA2_NE_256: u8 = 130;

pub(crate) const VENCRYPT_NONE: u32 = SEC_NONE as u32;
pub(crate) const VENCRYPT_VNC_AUTH: u32 = SEC_VNC_AUTH as u32;
pub(crate) const VENCRYPT_PLAIN: u32 = 256;
pub(crate) const VENCRYPT_TLS_NONE: u32 = 257;
pub(crate) const VENCRYPT_TLS_VNC: u32 = 258;
pub(crate) const VENCRYPT_TLS_PLAIN: u32 = 259;
pub(crate) const VENCRYPT_X509_NONE: u32 = 260;
pub(crate) const VENCRYPT_X509_VNC: u32 = 261;
pub(crate) const VENCRYPT_X509_PLAIN: u32 = 262;

pub(crate) const VENCRYPT_ANON_DH_UNSUPPORTED: &str =
    "VNC server only offers anonymous-DH VeNCrypt subtypes (TLSNone/TLSVnc/TLSPlain), which are unsupported by TLS";

pub(crate) fn is_vencrypt_anon_dh_error(err: &TransportError) -> bool {
    matches!(err, TransportError::Unsupported(msg) if msg == VENCRYPT_ANON_DH_UNSUPPORTED)
}

/// Select the preferred RFB 3.7/3.8 security type, prioritizing encrypted types
/// (VeNCrypt `19`, RealVNC RA2 `129/5/130/6`, Apple ARD `30`) ahead of plaintext
/// VncAuth (`2`) and None (`1`) (`11d3-033`, Electron `buildPreferredVncSecurity`).
pub(crate) fn select_vnc_security_type(
    types: &[u8],
    has_password: bool,
) -> Result<u8, TransportError> {
    if types.contains(&SEC_VENCRYPT) {
        return Ok(SEC_VENCRYPT);
    }
    for candidate in [SEC_RA2_256, SEC_RA2, SEC_RA2_NE_256, SEC_RA2_NE] {
        if types.contains(&candidate) {
            return Ok(candidate);
        }
    }
    // Electron prefers Apple authentication even before the user enters
    // credentials. Let authenticate_ard request them instead of choosing None.
    if types.contains(&SEC_APPLE_ARD) {
        return Ok(SEC_APPLE_ARD);
    }
    if types.contains(&SEC_VNC_AUTH) && (has_password || !types.contains(&SEC_NONE)) {
        return Ok(SEC_VNC_AUTH);
    }
    if types.contains(&SEC_NONE) {
        return Ok(SEC_NONE);
    }
    if types.contains(&SEC_VNC_AUTH) {
        return Ok(SEC_VNC_AUTH);
    }
    Err(TransportError::Unsupported(format!(
        "no supported VNC security type offered: {types:?}"
    )))
}

/// Select the preferred VeNCrypt 0.2 subtype.
/// Filters out anonymous-DH subtypes `257..=259` (`TLSNone`/`TLSVnc`/`TLSPlain`), which are
/// unsupported by `rustls` (matching Electron BoringSSL).
pub(crate) fn select_vencrypt_subtype(
    subtypes: &[u32],
    has_username: bool,
    has_password: bool,
) -> Result<u32, TransportError> {
    let order: &[u32] = match (has_username, has_password) {
        (true, true) => &[
            VENCRYPT_X509_PLAIN,
            VENCRYPT_X509_VNC,
            VENCRYPT_X509_NONE,
            VENCRYPT_PLAIN,
            VENCRYPT_VNC_AUTH,
            VENCRYPT_NONE,
        ],
        (true, false) => &[
            VENCRYPT_X509_PLAIN,
            VENCRYPT_X509_VNC,
            VENCRYPT_X509_NONE,
            VENCRYPT_PLAIN,
            VENCRYPT_NONE,
            VENCRYPT_VNC_AUTH,
        ],
        (false, true) => &[
            VENCRYPT_X509_VNC,
            VENCRYPT_X509_PLAIN,
            VENCRYPT_X509_NONE,
            VENCRYPT_PLAIN,
            VENCRYPT_VNC_AUTH,
            VENCRYPT_NONE,
        ],
        (false, false) => &[
            VENCRYPT_X509_NONE,
            VENCRYPT_X509_VNC,
            VENCRYPT_X509_PLAIN,
            VENCRYPT_NONE,
            VENCRYPT_VNC_AUTH,
        ],
    };

    for &candidate in order {
        if subtypes.contains(&candidate) {
            return Ok(candidate);
        }
    }

    if subtypes
        .iter()
        .any(|s| matches!(*s, VENCRYPT_TLS_NONE | VENCRYPT_TLS_VNC | VENCRYPT_TLS_PLAIN))
    {
        return Err(TransportError::Unsupported(
            VENCRYPT_ANON_DH_UNSUPPORTED.into(),
        ));
    }

    Err(TransportError::Unsupported(format!(
        "no supported VeNCrypt subtype offered: {subtypes:?}"
    )))
}

pub(crate) async fn read_rfb_security_result(
    stream: &mut Box<dyn DesktopIo>,
    negotiated_minor: u32,
    io_timeout: Duration,
) -> Result<(), TransportError> {
    let mut res = [0u8; 4];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut res))
        .await
        .map_err(|_| TransportError::Timeout("VNC security result timed out".into()))??;
    if u32::from_be_bytes(res) != 0 {
        let reason = if negotiated_minor >= 8 {
            tokio::time::timeout(io_timeout, read_rfb_string(stream))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default()
        } else {
            "authentication rejected".into()
        };
        return Err(TransportError::DesktopAuth(format!("VNC auth failed: {reason}")));
    }
    Ok(())
}

/// Complete VeNCrypt (`19`) 0.2 negotiation, TLS upgrade, interactive TOFU certificate prompt
/// (before sending any credentials or `ClientInit`), and post-TLS auth.
pub(crate) async fn negotiate_vencrypt(
    mut stream: Box<dyn DesktopIo>,
    config: &VncConfig,
    negotiated_minor: u32,
    progress: &Option<async_channel::Sender<RemoteDesktopEvent>>,
    io_timeout: Duration,
) -> Result<(Box<dyn DesktopIo>, &'static str), TransportError> {
    let stage = |msg: &str| {
        if let Some(s) = progress {
            let _ = s.try_send(RemoteDesktopEvent::Stage(msg.into()));
        }
    };

    // 1. Version exchange (0.2)
    let mut ver = [0u8; 2];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut ver))
        .await
        .map_err(|_| TransportError::Timeout("VeNCrypt version exchange timed out".into()))??;
    if ver[0] != 0 || ver[1] < 2 {
        return Err(TransportError::Unsupported(format!(
            "unsupported VeNCrypt version {}.{}",
            ver[0], ver[1]
        )));
    }
    tokio::time::timeout(io_timeout, async {
        stream.write_all(&[0u8, 2u8]).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| TransportError::Timeout("VeNCrypt version write timed out".into()))??;

    let mut status = [0u8; 1];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut status))
        .await
        .map_err(|_| TransportError::Timeout("VeNCrypt version ack timed out".into()))??;
    if status[0] != 0 {
        return Err(TransportError::Protocol(
            "VeNCrypt version 0.2 rejected by server".into(),
        ));
    }

    // 2. Subtype list
    let mut n_buf = [0u8; 1];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut n_buf))
        .await
        .map_err(|_| TransportError::Timeout("VeNCrypt subtype count timed out".into()))??;
    let n = n_buf[0] as usize;
    if n == 0 || n > 64 {
        return Err(TransportError::Protocol(format!(
            "invalid VeNCrypt subtype count: {n}"
        )));
    }
    let mut raw_subtypes = vec![0u8; n * 4];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut raw_subtypes))
        .await
        .map_err(|_| TransportError::Timeout("VeNCrypt subtypes read timed out".into()))??;
    let subtypes: Vec<u32> = raw_subtypes
        .chunks_exact(4)
        .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
        .collect();

    let has_username = config.username.as_deref().is_some_and(|u| !u.is_empty());
    let has_password = config.password.as_deref().is_some_and(|p| !p.is_empty());
    let selected = select_vencrypt_subtype(&subtypes, has_username, has_password)?;

    tokio::time::timeout(io_timeout, async {
        stream.write_all(&selected.to_be_bytes()).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| TransportError::Timeout("VeNCrypt subtype write timed out".into()))??;

    // Standard RFB subtypes (1=None, 2=VncAuth) do not send a VeNCrypt subtype ack
    // byte or upgrade to TLS; they proceed directly to standard RFB authentication.
    if !matches!(selected, VENCRYPT_NONE | VENCRYPT_VNC_AUTH) {
        let mut ack = [0u8; 1];
        tokio::time::timeout(io_timeout, stream.read_exact(&mut ack))
            .await
            .map_err(|_| TransportError::Timeout("VeNCrypt subtype ack timed out".into()))??;
        if ack[0] != 1 {
            return Err(TransportError::Auth(format!(
                "VeNCrypt subtype {selected} rejected by server"
            )));
        }
    }

    // 3. TLS Upgrade + TOFU certificate gate for X509 subtypes (260, 261, 262)
    let needs_tls = matches!(
        selected,
        VENCRYPT_X509_NONE | VENCRYPT_X509_VNC | VENCRYPT_X509_PLAIN
    );
    if needs_tls {
        stage("Establishing VNC TLS");
        let captured = Arc::new(Mutex::new(None));
        let tls_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|e| TransportError::Protocol(format!("VNC TLS config failed: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(RdpFingerprintVerifier {
            captured_sha256: captured.clone(),
        }))
        .with_no_client_auth();

        let host_clean = config.hostname.trim_matches(['[', ']']).to_owned();
        let server_name = ServerName::try_from(host_clean).map_err(|_| {
            TransportError::Protocol(format!("invalid VNC TLS server name: {}", config.hostname))
        })?;

        let tls_stream = tokio::time::timeout(
            io_timeout,
            TlsConnector::from(Arc::new(tls_cfg)).connect(server_name, stream),
        )
        .await
        .map_err(|_| TransportError::Timeout("VNC TLS handshake timed out".into()))?
        .map_err(|e| TransportError::Connect(format!("VNC TLS handshake failed: {e}")))?;

        let subject = tls_stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|certs| certs.first())
            .and_then(|der| x509_cert::Certificate::from_der(der.as_ref()).ok())
            .map(|cert| cert.tbs_certificate.subject.to_string())
            .unwrap_or_else(|| config.hostname.clone());

        if !config.accept_invalid_certs {
            let (_, fingerprint_sha256) = captured.lock().clone().ok_or_else(|| {
                TransportError::Protocol("Missing VNC certificate fingerprint".into())
            })?;
            let Some(prompts) = progress else {
                return Err(TransportError::HostKeyRejected(format!(
                    "VNC certificate requires approval ({fingerprint_sha256})"
                )));
            };
            let (reply, answer) = async_channel::bounded(1);
            prompts
                .send(RemoteDesktopEvent::CertificatePrompt {
                    subject,
                    fingerprint_sha256,
                    respond: reply,
                })
                .await
                .map_err(|_| TransportError::Cancelled)?;
            // Do NOT wrap user certificate approval in io_timeout.
            if !answer.recv().await.unwrap_or(false) {
                return Err(TransportError::HostKeyRejected(
                    "VNC server certificate rejected".into(),
                ));
            }
        }

        stream = Box::new(tls_stream);
    }

    // 4. Post-TLS (or Plain / standard RFB) authentication
    stage("Authenticating VNC session");
    let label = match selected {
        VENCRYPT_NONE => {
            if negotiated_minor >= 8 {
                read_rfb_security_result(&mut stream, negotiated_minor, io_timeout).await?;
            }
            "VeNCrypt None"
        }
        VENCRYPT_X509_NONE => {
            read_rfb_security_result(&mut stream, negotiated_minor, io_timeout).await?;
            "VeNCrypt X509None"
        }
        VENCRYPT_X509_VNC | VENCRYPT_VNC_AUTH => {
            let mut challenge = [0u8; 16];
            tokio::time::timeout(io_timeout, stream.read_exact(&mut challenge))
                .await
                .map_err(|_| TransportError::Timeout("VNC challenge timed out".into()))??;
            let password = config.password.as_deref().unwrap_or("");
            let response = vnc_des_encrypt_challenge(password.as_bytes(), &challenge);
            tokio::time::timeout(io_timeout, async {
                stream.write_all(&response).await?;
                stream.flush().await
            })
            .await
            .map_err(|_| TransportError::Timeout("VNC challenge write timed out".into()))??;
            read_rfb_security_result(&mut stream, negotiated_minor, io_timeout).await?;
            if selected == VENCRYPT_X509_VNC {
                "VeNCrypt X509Vnc"
            } else {
                "VeNCrypt VNCAuth"
            }
        }
        VENCRYPT_X509_PLAIN | VENCRYPT_PLAIN => {
            let user = config.username.as_deref().unwrap_or("").as_bytes();
            let pass = config.password.as_deref().unwrap_or("").as_bytes();
            let mut payload = Vec::with_capacity(8 + user.len() + pass.len());
            payload.extend_from_slice(&(user.len() as u32).to_be_bytes());
            payload.extend_from_slice(&(pass.len() as u32).to_be_bytes());
            payload.extend_from_slice(user);
            payload.extend_from_slice(pass);
            let payload = Zeroizing::new(payload);
            tokio::time::timeout(io_timeout, async {
                stream.write_all(&payload).await?;
                stream.flush().await
            })
            .await
            .map_err(|_| TransportError::Timeout("VeNCrypt Plain auth write timed out".into()))??;
            read_rfb_security_result(&mut stream, negotiated_minor, io_timeout).await?;
            if selected == VENCRYPT_X509_PLAIN {
                "VeNCrypt X509Plain"
            } else {
                "VeNCrypt Plain"
            }
        }
        other => {
            return Err(TransportError::Unsupported(format!(
                "unsupported VeNCrypt subtype: {other}"
            )));
        }
    };

    Ok((stream, label))
}

fn fill_csprng_bytes(out: &mut [u8]) {
    let mut offset = 0;
    while offset < out.len() {
        let bytes = *Uuid::new_v4().as_bytes();
        let take = (out.len() - offset).min(bytes.len());
        out[offset..offset + take].copy_from_slice(&bytes[..take]);
        offset += take;
    }
}

fn left_pad_be(raw: &[u8], len: usize) -> Vec<u8> {
    if raw.len() >= len {
        return raw[raw.len() - len..].to_vec();
    }
    let mut out = vec![0u8; len];
    out[len - raw.len()..].copy_from_slice(raw);
    out
}

/// Pure Apple ARD (`30`) DH + MD5 + AES-128-ECB response builder.
/// Returns `(ciphertext_128, client_pub_key_len)`.
pub(crate) fn ard_compute_response(
    generator: u16,
    prime: &[u8],
    peer_pub: &[u8],
    username: &str,
    password: &str,
    client_priv: &[u8],
    pad_bytes: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), TransportError> {
    let key_len = prime.len();
    if !(16..=512).contains(&key_len) || peer_pub.len() != key_len || generator < 2 {
        return Err(TransportError::Protocol(format!(
            "invalid Apple ARD DH parameters (generator={generator}, key_len={key_len})"
        )));
    }
    let p = BigUint::from_bytes_be(prime);
    if p <= BigUint::from(1u8) {
        return Err(TransportError::Protocol("invalid Apple ARD DH prime".into()));
    }
    let g = BigUint::from(generator);
    let a_pub = BigUint::from_bytes_be(peer_pub);
    let b_priv = BigUint::from_bytes_be(client_priv);

    let client_pub = left_pad_be(&g.modpow(&b_priv, &p).to_bytes_be(), key_len);
    let shared_secret = Zeroizing::new(left_pad_be(&a_pub.modpow(&b_priv, &p).to_bytes_be(), key_len));
    let aes_key = Zeroizing::new(md5::compute(&*shared_secret).0);

    let mut block = Zeroizing::new([0u8; 128]);
    let fill_slot = |slot: &mut [u8], text: &str, pad: &[u8]| {
        let bytes = text.as_bytes();
        let n = bytes.len().min(63);
        slot[..n].copy_from_slice(&bytes[..n]);
        slot[n] = 0;
        let rem = &mut slot[n + 1..];
        for (i, b) in rem.iter_mut().enumerate() {
            *b = if pad.is_empty() { 0 } else { pad[i % pad.len()] };
        }
    };
    let (pad_u, pad_p) = if pad_bytes.len() >= 128 {
        (&pad_bytes[..64], &pad_bytes[64..128])
    } else {
        (pad_bytes, pad_bytes)
    };
    fill_slot(&mut block[..64], username, pad_u);
    fill_slot(&mut block[64..128], password, pad_p);

    let cipher = Aes128::new_from_slice(&*aes_key)
        .map_err(|e| TransportError::Protocol(format!("ARD AES key init failed: {e}")))?;
    let mut ciphertext = block.to_vec();
    for chunk in ciphertext.chunks_exact_mut(16) {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }

    Ok((ciphertext, client_pub))
}

/// Complete Apple ARD (`30`, macOS Screen Sharing) authentication.
pub(crate) async fn authenticate_ard(
    stream: &mut Box<dyn DesktopIo>,
    config: &VncConfig,
    negotiated_minor: u32,
    io_timeout: Duration,
) -> Result<&'static str, TransportError> {
    let username = config.username.as_deref().unwrap_or("");
    let password = config.password.as_deref().unwrap_or("");
    if username.is_empty() && password.is_empty() {
        return Err(TransportError::DesktopAuth(
            "Apple ARD requires username and password".into(),
        ));
    }

    let mut hdr = [0u8; 4];
    tokio::time::timeout(io_timeout, stream.read_exact(&mut hdr))
        .await
        .map_err(|_| TransportError::Timeout("Apple ARD header timed out".into()))??;
    let generator = u16::from_be_bytes([hdr[0], hdr[1]]);
    let key_len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
    if !(16..=512).contains(&key_len) || generator < 2 {
        return Err(TransportError::Protocol(format!(
            "invalid Apple ARD DH header (generator={generator}, key_len={key_len})"
        )));
    }

    let mut prime = vec![0u8; key_len];
    let mut peer_pub = vec![0u8; key_len];
    tokio::time::timeout(io_timeout, async {
        stream.read_exact(&mut prime).await?;
        stream.read_exact(&mut peer_pub).await
    })
    .await
    .map_err(|_| TransportError::Timeout("Apple ARD DH parameters timed out".into()))??;

    let mut client_priv = Zeroizing::new(vec![0u8; key_len]);
    fill_csprng_bytes(&mut client_priv);
    if client_priv.iter().all(|&b| b == 0) {
        client_priv[key_len - 1] = 1;
    }
    let mut pad_bytes = [0u8; 128];
    fill_csprng_bytes(&mut pad_bytes);

    let (ciphertext, client_pub) = ard_compute_response(
        generator,
        &prime,
        &peer_pub,
        username,
        password,
        &client_priv,
        &pad_bytes,
    )?;

    tokio::time::timeout(io_timeout, async {
        stream.write_all(&ciphertext).await?;
        stream.write_all(&client_pub).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| TransportError::Timeout("Apple ARD auth write timed out".into()))??;

    read_rfb_security_result(stream, negotiated_minor, io_timeout).await?;
    Ok("Apple ARD")
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockDecrypt;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;

    use crate::remote_desktop::{DesktopRoute, VncSession};
    use crate::traits::RemoteDesktopSession;

    // Self-signed ECDSA P-256 test certificate (/CN=vnc-test.local) and PKCS#8 key.
    const TEST_CERT_B64: &str = "MIIBijCCAS+gAwIBAgIUME6/So0d8bclEppocAyOnvD9uEYwCgYIKoZIzj0EAwIwGTEXMBUGA1UEAwwOdm5jLXRlc3QubG9jYWwwIBcNMjYxMjE3MDIxOTMwWhgPMjEyNjExMjMwMjE5MzBaMBkxFzAVBgNVBAMMDnZuYy10ZXN0LmxvY2FsMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE8s91WHIxmrFv3uNCrXnoFxKhbadmvzFMxuj/VnRavAr0iRiEqN9oZ4i7JN33KnxeYRdnVS1bZFcj4Y+HM/xagqNTMFEwHQYDVR0OBBYEFHahQu4xIxNzNmGxSGOF3+TKG/SAMB8GA1UdIwQYMBaAFHahQu4xIxNzNmGxSGOF3+TKG/SAMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSQAwRgIhAIfvUelpjzIaSGjA3R50wjKrai99M+x0zBWdRP+doZeXAiEAuZuxja0UDE0eX0cR6zmtk6JEqFZ52Ux9RgAPEUKf884=";
    const TEST_KEY_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg2JPCEqpSc6Qy+HRKdJBV3gLBaFiT53oI+5FPm5wbD/6hRANCAATyz3VYcjGasW/e40KteegXEqFtp2a/MUzG6P9WdFq8CvSJGISo32hniLsk3fcqfF5hF2dVLVtkVyPhj4cz/FqC";

    fn test_tls_acceptor() -> TlsAcceptor {
        let cert = CertificateDer::from(STANDARD.decode(TEST_CERT_B64).unwrap());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            STANDARD.decode(TEST_KEY_B64).unwrap(),
        ));
        let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
        TlsAcceptor::from(Arc::new(cfg))
    }

    async fn finish_rfb_server_init(
        stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    ) {
        let mut client_init = [0u8; 1];
        stream.read_exact(&mut client_init).await.unwrap();
        let mut init = Vec::new();
        init.extend_from_slice(&640u16.to_be_bytes());
        init.extend_from_slice(&480u16.to_be_bytes());
        init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]);
        let name = b"vnc-test";
        init.extend_from_slice(&(name.len() as u32).to_be_bytes());
        init.extend_from_slice(name);
        stream.write_all(&init).await.unwrap();
        stream.flush().await.unwrap();
    }

    #[test]
    fn vnc_security_priority_prefers_vencrypt_and_ard_over_plaintext() {
        assert_eq!(select_vnc_security_type(&[1, 2, 19], false).unwrap(), SEC_VENCRYPT);
        assert_eq!(select_vnc_security_type(&[1, 2, 30], true).unwrap(), SEC_APPLE_ARD);
        assert_eq!(select_vnc_security_type(&[1, 2], true).unwrap(), SEC_VNC_AUTH);
        assert_eq!(select_vnc_security_type(&[1, 2], false).unwrap(), SEC_NONE);

        for offer in [&[1, 30][..], &[30, 1], &[2, 30, 1]] {
            assert_eq!(select_vnc_security_type(offer, false).unwrap(), SEC_APPLE_ARD);
        }
        assert_eq!(select_vnc_security_type(&[1], false).unwrap(), SEC_NONE);
        assert_eq!(select_vnc_security_type(&[30, 19, 1], false).unwrap(), SEC_VENCRYPT);
        // RA2 variants are preferred ahead of Apple ARD and plaintext VNCAuth/None (`11d3-033`).
        assert_eq!(select_vnc_security_type(&[1, 2, 5, 30], true).unwrap(), SEC_RA2);
        assert_eq!(select_vnc_security_type(&[5, 129, 6, 130, 2], true).unwrap(), SEC_RA2_256);
        assert_eq!(select_vnc_security_type(&[6, 130, 30, 2], true).unwrap(), SEC_RA2_NE_256);
        assert_eq!(select_vnc_security_type(&[6, 30, 2, 1], false).unwrap(), SEC_RA2_NE);
        assert_eq!(select_vnc_security_type(&[19, 129, 5, 30, 2, 1], true).unwrap(), SEC_VENCRYPT);

        // Anonymous-DH subtypes 257..=259 must be skipped in favor of X509 subtypes.
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_TLS_VNC, VENCRYPT_X509_VNC], false, true).unwrap(),
            VENCRYPT_X509_VNC
        );
        assert_eq!(
            select_vencrypt_subtype(
                &[VENCRYPT_X509_NONE, VENCRYPT_X509_VNC, VENCRYPT_X509_PLAIN],
                true,
                true
            )
            .unwrap(),
            VENCRYPT_X509_PLAIN
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_X509_NONE, VENCRYPT_X509_VNC], false, false)
                .unwrap(),
            VENCRYPT_X509_NONE
        );
        let anon_err = select_vencrypt_subtype(&[VENCRYPT_TLS_NONE, VENCRYPT_TLS_VNC], false, true)
            .unwrap_err();
        assert!(matches!(anon_err, TransportError::Unsupported(_)));
    }

    #[tokio::test]
    async fn vnc_vencrypt_x509_vnc_accepts_after_tofu_prompt_and_completes_handshake() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = test_tls_acceptor();
        let challenge = [0x42u8; 16];
        let expected_resp = vnc_des_encrypt_challenge(b"secret", &challenge);

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            tcp.write_all(b"RFB 003.008\n").await.unwrap();
            let mut cv = [0u8; 12];
            tcp.read_exact(&mut cv).await.unwrap();
            // Offer VncAuth (2) and VeNCrypt (19)
            tcp.write_all(&[2, SEC_VNC_AUTH, SEC_VENCRYPT]).await.unwrap();
            let mut chosen = [0u8; 1];
            tcp.read_exact(&mut chosen).await.unwrap();
            assert_eq!(chosen[0], SEC_VENCRYPT);

            // VeNCrypt 0.2
            tcp.write_all(&[0, 2]).await.unwrap();
            let mut cver = [0u8; 2];
            tcp.read_exact(&mut cver).await.unwrap();
            assert_eq!(cver, [0, 2]);
            tcp.write_all(&[0]).await.unwrap(); // version OK

            // Offer anon TLSVnc (258) and X509Vnc (261)
            let mut sub_pkt = vec![2u8];
            sub_pkt.extend_from_slice(&VENCRYPT_TLS_VNC.to_be_bytes());
            sub_pkt.extend_from_slice(&VENCRYPT_X509_VNC.to_be_bytes());
            tcp.write_all(&sub_pkt).await.unwrap();
            let mut chosen_sub = [0u8; 4];
            tcp.read_exact(&mut chosen_sub).await.unwrap();
            assert_eq!(u32::from_be_bytes(chosen_sub), VENCRYPT_X509_VNC);
            tcp.write_all(&[1]).await.unwrap(); // subtype ack

            let mut tls = acceptor.accept(tcp).await.unwrap();
            tls.write_all(&challenge).await.unwrap();
            let mut resp = [0u8; 16];
            tls.read_exact(&mut resp).await.unwrap();
            assert_eq!(resp, expected_resp);
            tls.write_all(&0u32.to_be_bytes()).await.unwrap();
            finish_rfb_server_init(&mut tls).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        });

        let (tx, rx) = async_channel::bounded(16);
        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            password: Some("secret".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let connect_fut = VncSession::connect_over(cfg, Some(tx), DesktopRoute::Direct);
        let approve_fut = async {
            loop {
                if let Ok(RemoteDesktopEvent::CertificatePrompt {
                    subject,
                    fingerprint_sha256,
                    respond,
                }) = rx.recv().await
                {
                    assert!(subject.contains("vnc-test.local"), "subject={subject}");
                    assert!(fingerprint_sha256.starts_with("SHA256:"));
                    respond.send(true).await.unwrap();
                    break;
                }
            }
        };

        let (session, ()) = tokio::join!(connect_fut, approve_fut);
        let session = session.unwrap();
        assert_eq!(session.security_label(), Some("VeNCrypt X509Vnc"));
        assert_eq!(session.dimensions(), (640, 480));
        let _ = session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_vencrypt_x509_plain_rejects_cert_before_sending_credentials() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = test_tls_acceptor();

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            tcp.write_all(b"RFB 003.008\n").await.unwrap();
            let mut cv = [0u8; 12];
            tcp.read_exact(&mut cv).await.unwrap();
            tcp.write_all(&[1, SEC_VENCRYPT]).await.unwrap();
            let mut chosen = [0u8; 1];
            tcp.read_exact(&mut chosen).await.unwrap();
            tcp.write_all(&[0, 2]).await.unwrap();
            let mut cver = [0u8; 2];
            tcp.read_exact(&mut cver).await.unwrap();
            tcp.write_all(&[0]).await.unwrap();
            let mut sub_pkt = vec![1u8];
            sub_pkt.extend_from_slice(&VENCRYPT_X509_PLAIN.to_be_bytes());
            tcp.write_all(&sub_pkt).await.unwrap();
            let mut chosen_sub = [0u8; 4];
            tcp.read_exact(&mut chosen_sub).await.unwrap();
            assert_eq!(u32::from_be_bytes(chosen_sub), VENCRYPT_X509_PLAIN);
            tcp.write_all(&[1]).await.unwrap();

            let mut tls = acceptor.accept(tcp).await.unwrap();
            let mut leaked = Vec::new();
            let _ = tls.read_to_end(&mut leaked).await;
            assert!(
                leaked.is_empty(),
                "client must send 0 credential bytes when certificate is rejected, got {} bytes",
                leaked.len()
            );
        });

        let (tx, rx) = async_channel::bounded(16);
        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: Some("alice".into()),
            password: Some("top-secret".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let connect_fut = VncSession::connect_over(cfg, Some(tx), DesktopRoute::Direct);
        let reject_fut = async {
            loop {
                if let Ok(RemoteDesktopEvent::CertificatePrompt { respond, .. }) = rx.recv().await {
                    respond.send(false).await.unwrap();
                    break;
                }
            }
        };

        let (res, ()) = tokio::join!(connect_fut, reject_fut);
        assert!(matches!(res, Err(TransportError::HostKeyRejected(_))));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_vencrypt_x509_none_gates_cert_before_client_init() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = test_tls_acceptor();

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            tcp.write_all(b"RFB 003.008\n").await.unwrap();
            let mut cv = [0u8; 12];
            tcp.read_exact(&mut cv).await.unwrap();
            tcp.write_all(&[1, SEC_VENCRYPT]).await.unwrap();
            let mut chosen = [0u8; 1];
            tcp.read_exact(&mut chosen).await.unwrap();
            tcp.write_all(&[0, 2]).await.unwrap();
            let mut cver = [0u8; 2];
            tcp.read_exact(&mut cver).await.unwrap();
            tcp.write_all(&[0]).await.unwrap();
            let mut sub_pkt = vec![1u8];
            sub_pkt.extend_from_slice(&VENCRYPT_X509_NONE.to_be_bytes());
            tcp.write_all(&sub_pkt).await.unwrap();
            let mut chosen_sub = [0u8; 4];
            tcp.read_exact(&mut chosen_sub).await.unwrap();
            assert_eq!(u32::from_be_bytes(chosen_sub), VENCRYPT_X509_NONE);
            tcp.write_all(&[1]).await.unwrap();

            let mut tls = acceptor.accept(tcp).await.unwrap();
            let mut leaked = Vec::new();
            let _ = tls.read_to_end(&mut leaked).await;
            assert!(leaked.is_empty(), "must not send ClientInit on cert reject");
        });

        let (tx, rx) = async_channel::bounded(16);
        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let connect_fut = VncSession::connect_over(cfg, Some(tx), DesktopRoute::Direct);
        let reject_fut = async {
            loop {
                if let Ok(RemoteDesktopEvent::CertificatePrompt { respond, .. }) = rx.recv().await {
                    respond.send(false).await.unwrap();
                    break;
                }
            }
        };

        let (res, ()) = tokio::join!(connect_fut, reject_fut);
        assert!(matches!(res, Err(TransportError::HostKeyRejected(_))));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_ard_dh_aes128_ecb_handshake_succeeds() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        // 16-byte safe-ish test DH prime & server keypair
        let prime_bytes: [u8; 16] = [
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            0xff, 0x61,
        ];
        let generator: u16 = 5;
        let server_priv = BigUint::from(0x1234_5678_9abc_def1u64);
        let p = BigUint::from_bytes_be(&prime_bytes);
        let g = BigUint::from(generator);
        let server_pub = left_pad_be(&g.modpow(&server_priv, &p).to_bytes_be(), 16);

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            tcp.write_all(b"RFB 003.889\n").await.unwrap();
            let mut cv = [0u8; 12];
            tcp.read_exact(&mut cv).await.unwrap();
            // Offer Apple ARD (30) and VncAuth (2)
            tcp.write_all(&[2, SEC_APPLE_ARD, SEC_VNC_AUTH]).await.unwrap();
            let mut chosen = [0u8; 1];
            tcp.read_exact(&mut chosen).await.unwrap();
            assert_eq!(chosen[0], SEC_APPLE_ARD);

            // Send ARD DH params: generator(2) + key_len(2) + prime(16) + server_pub(16)
            let mut pkt = Vec::new();
            pkt.extend_from_slice(&generator.to_be_bytes());
            pkt.extend_from_slice(&16u16.to_be_bytes());
            pkt.extend_from_slice(&prime_bytes);
            pkt.extend_from_slice(&server_pub);
            tcp.write_all(&pkt).await.unwrap();

            // Receive 128-byte ciphertext + 16-byte client_pub
            let mut ct = [0u8; 128];
            let mut client_pub = [0u8; 16];
            tcp.read_exact(&mut ct).await.unwrap();
            tcp.read_exact(&mut client_pub).await.unwrap();

            let c_pub_big = BigUint::from_bytes_be(&client_pub);
            let shared = left_pad_be(&c_pub_big.modpow(&server_priv, &p).to_bytes_be(), 16);
            let aes_key = md5::compute(&shared).0;
            let cipher = Aes128::new_from_slice(&aes_key).unwrap();
            for chunk in ct.chunks_exact_mut(16) {
                cipher.decrypt_block(GenericArray::from_mut_slice(chunk));
            }
            let user_end = ct[..64].iter().position(|&b| b == 0).unwrap();
            let pass_end = ct[64..128].iter().position(|&b| b == 0).unwrap();
            assert_eq!(&ct[..user_end], b"mac-admin");
            assert_eq!(&ct[64..64 + pass_end], b"ard-pass-123");

            tcp.write_all(&0u32.to_be_bytes()).await.unwrap();
            finish_rfb_server_init(&mut tcp).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        });

        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: Some("mac-admin".into()),
            password: Some("ard-pass-123".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let session = VncSession::connect(cfg).await.unwrap();
        assert_eq!(session.security_label(), Some("Apple ARD"));
        assert_eq!(session.dimensions(), (640, 480));
        let _ = session.close().await;
        server.await.unwrap();
    }

    #[test]
    fn vencrypt_subtype_selection_supports_standard_rfb_and_prioritizes_x509() {
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_TLS_VNC, VENCRYPT_VNC_AUTH], false, true).unwrap(),
            VENCRYPT_VNC_AUTH
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_TLS_VNC, VENCRYPT_VNC_AUTH], false, false).unwrap(),
            VENCRYPT_VNC_AUTH
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_TLS_NONE, VENCRYPT_NONE], false, false).unwrap(),
            VENCRYPT_NONE
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_TLS_NONE, VENCRYPT_NONE], false, true).unwrap(),
            VENCRYPT_NONE
        );

        // Standard RFB 2 vs 1 matches top-level select_vnc_security_type preference.
        let both_standard = [VENCRYPT_TLS_VNC, VENCRYPT_VNC_AUTH, VENCRYPT_NONE];
        assert_eq!(
            select_vencrypt_subtype(&both_standard, false, true).unwrap(),
            VENCRYPT_VNC_AUTH
        );
        assert_eq!(
            select_vencrypt_subtype(&both_standard, false, false).unwrap(),
            VENCRYPT_NONE
        );
        assert_eq!(
            select_vencrypt_subtype(&both_standard, true, false).unwrap(),
            VENCRYPT_NONE
        );
        assert_eq!(
            select_vencrypt_subtype(&both_standard, true, true).unwrap(),
            VENCRYPT_VNC_AUTH
        );

        // X509 encrypted subtypes remain prioritized ahead of plaintext (256, 2, 1).
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_VNC_AUTH, VENCRYPT_X509_VNC], false, true).unwrap(),
            VENCRYPT_X509_VNC
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_NONE, VENCRYPT_X509_NONE], false, false).unwrap(),
            VENCRYPT_X509_NONE
        );
        assert_eq!(
            select_vencrypt_subtype(
                &[VENCRYPT_NONE, VENCRYPT_VNC_AUTH, VENCRYPT_PLAIN, VENCRYPT_X509_PLAIN],
                true,
                true
            )
            .unwrap(),
            VENCRYPT_X509_PLAIN
        );

        // Existing relative behavior of VENCRYPT_PLAIN (256) is preserved.
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_VNC_AUTH, VENCRYPT_PLAIN], true, true).unwrap(),
            VENCRYPT_PLAIN
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_VNC_AUTH, VENCRYPT_PLAIN], false, true).unwrap(),
            VENCRYPT_PLAIN
        );
        assert_eq!(
            select_vencrypt_subtype(&[VENCRYPT_VNC_AUTH, VENCRYPT_PLAIN], false, false).unwrap(),
            VENCRYPT_VNC_AUTH
        );
        let plain_no_creds = select_vencrypt_subtype(&[VENCRYPT_PLAIN], false, false).unwrap_err();
        assert!(matches!(plain_no_creds, TransportError::Unsupported(_)));
        assert!(!is_vencrypt_anon_dh_error(&plain_no_creds));

        let anon_only = select_vencrypt_subtype(&[VENCRYPT_TLS_VNC], false, true).unwrap_err();
        assert!(is_vencrypt_anon_dh_error(&anon_only));
    }

    async fn serve_vencrypt_subtypes(
        tcp: &mut tokio::net::TcpStream,
        rfb_banner: &[u8; 12],
        top_level: &[u8],
        subtypes: &[u32],
    ) {
        tcp.write_all(rfb_banner).await.unwrap();
        let mut cv = [0u8; 12];
        tcp.read_exact(&mut cv).await.unwrap();

        let mut sec_pkt = Vec::with_capacity(1 + top_level.len());
        sec_pkt.push(top_level.len() as u8);
        sec_pkt.extend_from_slice(top_level);
        tcp.write_all(&sec_pkt).await.unwrap();

        let mut chosen = [0u8; 1];
        tcp.read_exact(&mut chosen).await.unwrap();
        assert_eq!(chosen[0], SEC_VENCRYPT);

        tcp.write_all(&[0, 2]).await.unwrap();
        let mut cver = [0u8; 2];
        tcp.read_exact(&mut cver).await.unwrap();
        assert_eq!(cver, [0, 2]);
        tcp.write_all(&[0]).await.unwrap();

        let mut sub_pkt = Vec::with_capacity(1 + subtypes.len() * 4);
        sub_pkt.push(subtypes.len() as u8);
        for &sub in subtypes {
            sub_pkt.extend_from_slice(&sub.to_be_bytes());
        }
        tcp.write_all(&sub_pkt).await.unwrap();
    }

    #[tokio::test]
    async fn vnc_vencrypt_standard_vnc_auth_subtype_completes_without_ack_or_tls() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let challenge = [0x37u8; 16];
        let expected_resp = vnc_des_encrypt_challenge(b"vnc-pass", &challenge);

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            serve_vencrypt_subtypes(
                &mut tcp,
                b"RFB 003.008\n",
                &[SEC_VENCRYPT],
                &[VENCRYPT_TLS_VNC, VENCRYPT_VNC_AUTH],
            )
            .await;

            let mut chosen_sub = [0u8; 4];
            tcp.read_exact(&mut chosen_sub).await.unwrap();
            assert_eq!(u32::from_be_bytes(chosen_sub), VENCRYPT_VNC_AUTH);

            // Standard RFB VncAuth inside VeNCrypt 0.2: no 1-byte ack, no TLS upgrade.
            tcp.write_all(&challenge).await.unwrap();
            let mut resp = [0u8; 16];
            tcp.read_exact(&mut resp).await.unwrap();
            assert_eq!(resp, expected_resp);
            tcp.write_all(&0u32.to_be_bytes()).await.unwrap();
            finish_rfb_server_init(&mut tcp).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        });

        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            password: Some("vnc-pass".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let session = VncSession::connect(cfg).await.unwrap();
        let label = session.security_label().unwrap();
        assert_eq!(label, "VeNCrypt VNCAuth");
        assert!(!label.starts_with("VeNCrypt X509"));
        assert_eq!(session.dimensions(), (640, 480));
        let _ = session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_vencrypt_standard_none_subtype_completes_for_rfb_38_and_37() {
        for (banner, send_security_result) in [(b"RFB 003.008\n", true), (b"RFB 003.007\n", false)] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();

            let server = tokio::spawn(async move {
                let (mut tcp, _) = listener.accept().await.unwrap();
                serve_vencrypt_subtypes(
                    &mut tcp,
                    banner,
                    &[SEC_VENCRYPT],
                    &[VENCRYPT_TLS_NONE, VENCRYPT_NONE],
                )
                .await;

                let mut chosen_sub = [0u8; 4];
                tcp.read_exact(&mut chosen_sub).await.unwrap();
                assert_eq!(u32::from_be_bytes(chosen_sub), VENCRYPT_NONE);

                // Standard RFB None inside VeNCrypt 0.2: no 1-byte ack, no TLS upgrade;
                // SecurityResult is sent only on RFB 3.8+.
                if send_security_result {
                    tcp.write_all(&0u32.to_be_bytes()).await.unwrap();
                }
                finish_rfb_server_init(&mut tcp).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            });

            let cfg = VncConfig {
                hostname: "127.0.0.1".into(),
                port,
                connect_timeout_secs: 5,
                ..Default::default()
            };
            let session = VncSession::connect(cfg).await.unwrap();
            let label = session.security_label().unwrap();
            assert_eq!(label, "VeNCrypt None");
            assert!(!label.starts_with("VeNCrypt X509"));
            assert_eq!(session.dimensions(), (640, 480));
            let _ = session.close().await;
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn vnc_vencrypt_anon_dh_only_without_alternative_returns_unsupported() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            serve_vencrypt_subtypes(
                &mut tcp,
                b"RFB 003.008\n",
                &[SEC_VENCRYPT],
                &[VENCRYPT_TLS_VNC],
            )
            .await;

            let mut leaked = Vec::new();
            let _ = tcp.read_to_end(&mut leaked).await;
            assert!(leaked.is_empty(), "client must not send subtype or credentials");
        });

        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            password: Some("secret".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let err = VncSession::connect(cfg).await.err().unwrap();
        assert!(is_vencrypt_anon_dh_error(&err), "unexpected error: {err:?}");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_vencrypt_anon_dh_only_retries_once_without_vencrypt_when_fallback_exists() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let challenge = [0x5au8; 16];
        let expected_resp = vnc_des_encrypt_challenge(b"fallback-pass", &challenge);

        let server = tokio::spawn(async move {
            // Attempt 1: server offers [VeNCrypt, VncAuth]; inside VeNCrypt only anon-DH 258.
            let (mut tcp1, _) = listener.accept().await.unwrap();
            serve_vencrypt_subtypes(
                &mut tcp1,
                b"RFB 003.008\n",
                &[SEC_VENCRYPT, SEC_VNC_AUTH],
                &[VENCRYPT_TLS_VNC],
            )
            .await;
            let mut leaked = Vec::new();
            let _ = tcp1.read_to_end(&mut leaked).await;
            assert!(leaked.is_empty(), "attempt 1 must abort before sending subtype/credentials");

            // Attempt 2: client retries once excluding SEC_VENCRYPT and picks SEC_VNC_AUTH.
            let (mut tcp2, _) = listener.accept().await.unwrap();
            tcp2.write_all(b"RFB 003.008\n").await.unwrap();
            let mut cv = [0u8; 12];
            tcp2.read_exact(&mut cv).await.unwrap();
            tcp2.write_all(&[2, SEC_VENCRYPT, SEC_VNC_AUTH]).await.unwrap();
            let mut chosen = [0u8; 1];
            tcp2.read_exact(&mut chosen).await.unwrap();
            assert_eq!(chosen[0], SEC_VNC_AUTH);

            tcp2.write_all(&challenge).await.unwrap();
            let mut resp = [0u8; 16];
            tcp2.read_exact(&mut resp).await.unwrap();
            assert_eq!(resp, expected_resp);
            tcp2.write_all(&0u32.to_be_bytes()).await.unwrap();
            finish_rfb_server_init(&mut tcp2).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        });

        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            password: Some("fallback-pass".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let session = VncSession::connect(cfg).await.unwrap();
        assert_eq!(session.security_label(), Some("VNCAuth"));
        assert_eq!(session.dimensions(), (640, 480));
        let _ = session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_vencrypt_cert_rejection_does_not_fallback_to_plaintext() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = test_tls_acceptor();

        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            serve_vencrypt_subtypes(
                &mut tcp,
                b"RFB 003.008\n",
                &[SEC_VENCRYPT, SEC_VNC_AUTH],
                &[VENCRYPT_X509_VNC],
            )
            .await;
            let mut chosen_sub = [0u8; 4];
            tcp.read_exact(&mut chosen_sub).await.unwrap();
            assert_eq!(u32::from_be_bytes(chosen_sub), VENCRYPT_X509_VNC);
            tcp.write_all(&[1]).await.unwrap();

            let mut tls = acceptor.accept(tcp).await.unwrap();
            let mut leaked = Vec::new();
            let _ = tls.read_to_end(&mut leaked).await;
            assert!(leaked.is_empty());

            // Confirm no second fallback connection is opened after certificate rejection.
            assert!(
                tokio::time::timeout(Duration::from_millis(100), listener.accept())
                    .await
                    .is_err(),
                "must not redial plaintext fallback after certificate rejection"
            );
        });

        let (tx, rx) = async_channel::bounded(16);
        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            password: Some("secret".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let connect_fut = VncSession::connect_over(cfg, Some(tx), DesktopRoute::Direct);
        let reject_fut = async {
            loop {
                if let Ok(RemoteDesktopEvent::CertificatePrompt { respond, .. }) = rx.recv().await {
                    respond.send(false).await.unwrap();
                    break;
                }
            }
        };

        let (res, ()) = tokio::join!(connect_fut, reject_fut);
        assert!(matches!(res, Err(TransportError::HostKeyRejected(_))));
        server.await.unwrap();
    }
}
