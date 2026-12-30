//! Per-host Schannel compatibility for older RDP servers. TLS 1.2+ only.
//! Windows must validate the chain and name before Netcatty's fingerprint check.
use super::{TransportError, legacy_tls};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_native_tls::{TlsConnector, TlsStream};

fn tls_error(err: native_tls::Error) -> TransportError {
    TransportError::Protocol(format!("RDP Windows TLS: {err}"))
}

pub(super) async fn connect<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    host: &str,
) -> Result<(TlsStream<S>, Vec<u8>), TransportError> {
    let name = legacy_tls::rustls_server_name(host)?;
    let mut builder = native_tls::TlsConnector::builder();
    builder
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .use_sni(matches!(name, rustls::pki_types::ServerName::DnsName(_)));
    let connector = TlsConnector::from(builder.build().map_err(tls_error)?);
    let tls = connector
        .connect(&name.to_str(), stream)
        .await
        .map_err(tls_error)?;
    let der = tls
        .get_ref()
        .peer_certificate()
        .map_err(tls_error)?
        .ok_or_else(|| TransportError::Protocol("Missing RDP server certificate".into()))?
        .to_der()
        .map_err(tls_error)?;
    Ok((tls, der))
}
