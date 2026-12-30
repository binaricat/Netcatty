//! SOCKS5 CONNECT negotiation. Bound each idle interval without consuming any
//! application bytes coalesced with the request.
use super::TransportError;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

pub(super) async fn handshake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    cancel: &CancellationToken,
    idle: Duration,
) -> Result<(String, u16), TransportError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(TransportError::Cancelled),
        result = negotiate(stream, idle) => result,
    }
}

async fn read<S: AsyncRead + Unpin>(
    stream: &mut S,
    mut bytes: &mut [u8],
    idle: Duration,
) -> Result<(), TransportError> {
    while !bytes.is_empty() {
        let count = tokio::time::timeout(idle, stream.read(bytes))
            .await
            .map_err(|_| TransportError::Timeout("SOCKS5 handshake".into()))??;
        if count == 0 {
            return Err(TransportError::Protocol(
                "Incomplete SOCKS5 handshake".into(),
            ));
        }
        bytes = &mut bytes[count..];
    }
    Ok(())
}

async fn reject<S: AsyncWrite + Unpin>(stream: &mut S, code: u8) -> TransportError {
    let _ = stream.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await;
    TransportError::Protocol(format!("Invalid SOCKS5 CONNECT request ({code})"))
}

async fn negotiate<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    idle: Duration,
) -> Result<(String, u16), TransportError> {
    let mut greeting = [0; 2];
    read(stream, &mut greeting, idle).await?;
    if greeting[0] != 5 || greeting[1] == 0 {
        return Err(TransportError::Protocol("Invalid SOCKS5 greeting".into()));
    }
    let mut methods = vec![0; greeting[1] as usize];
    read(stream, &mut methods, idle).await?;
    if !methods.contains(&0) {
        let _ = stream.write_all(&[5, 0xff]).await;
        return Err(TransportError::Auth("SOCKS5 client requires auth".into()));
    }
    stream.write_all(&[5, 0]).await?;
    let mut req = [0; 4];
    read(stream, &mut req, idle).await?;
    if req[0] != 5 || req[2] != 0 {
        return Err(reject(stream, 1).await);
    }
    if req[1] != 1 {
        return Err(reject(stream, 7).await);
    }
    let host = match req[3] {
        1 => {
            let mut addr = [0; 4];
            read(stream, &mut addr, idle).await?;
            Ipv4Addr::from(addr).to_string()
        }
        3 => {
            let mut len = [0];
            read(stream, &mut len, idle).await?;
            if len[0] == 0 {
                return Err(reject(stream, 8).await);
            }
            let mut domain = vec![0; len[0] as usize];
            read(stream, &mut domain, idle).await?;
            String::from_utf8_lossy(&domain).into_owned()
        }
        4 => {
            let mut addr = [0; 16];
            read(stream, &mut addr, idle).await?;
            Ipv6Addr::from(addr).to_string()
        }
        _ => return Err(reject(stream, 8).await),
    };
    let mut port = [0; 2];
    read(stream, &mut port, idle).await?;
    let port = u16::from_be_bytes(port);
    if port == 0 {
        return Err(reject(stream, 8).await);
    }
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_invalid_requests_with_matching_reply_codes() {
        for (request, code) in [
            (&[5, 1, 1, 1][..], 1),
            (&[5, 2, 0, 1][..], 7),
            (&[5, 1, 0, 3, 0][..], 8),
            (&[5, 1, 0, 1, 127, 0, 0, 1, 0, 0][..], 8),
        ] {
            let (mut client, mut server) = tokio::io::duplex(64);
            client.write_all(&[5, 1, 0]).await.unwrap();
            client.write_all(request).await.unwrap();
            let result = handshake(
                &mut server,
                &CancellationToken::new(),
                Duration::from_secs(1),
            )
            .await;
            assert!(matches!(result, Err(TransportError::Protocol(_))));
            drop(server);
            let mut response = Vec::new();
            client.read_to_end(&mut response).await.unwrap();
            assert_eq!(response, [5, 0, 5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
        }
    }

    #[tokio::test]
    async fn stops_idle_and_cancelled_handshakes() {
        let (_client, mut server) = tokio::io::duplex(64);
        let token = CancellationToken::new();
        assert!(matches!(
            handshake(&mut server, &token, Duration::from_millis(5)).await,
            Err(TransportError::Timeout(_))
        ));
        token.cancel();
        assert!(matches!(
            handshake(&mut server, &token, Duration::from_secs(15)).await,
            Err(TransportError::Cancelled)
        ));
    }

    #[tokio::test]
    async fn preserves_coalesced_application_bytes() {
        let (mut client, mut server) = tokio::io::duplex(64);
        client
            .write_all(&[5, 1, 0, 5, 1, 0, 3, 1, b'a', 0, 22, 42])
            .await
            .unwrap();
        let target = handshake(
            &mut server,
            &CancellationToken::new(),
            Duration::from_secs(1),
        )
        .await
        .unwrap();
        assert_eq!(target, ("a".into(), 22));
        assert_eq!(server.read_u8().await.unwrap(), 42);
    }
}
