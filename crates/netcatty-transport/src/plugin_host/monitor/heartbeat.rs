//! Monitor heartbeat ends at protocol identification, before desktop login.
use super::*;
use crate::remote_desktop::{parse_x224_connection_confirm, X224NegotiationOutcome};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

async fn banner(stream: &mut TcpStream, protocol: &str) -> Result<String, &'static str> {
    let incomplete = "Incomplete protocol response";
    match protocol {
        "vnc" => {
            let mut buf = [0; 12];
            stream.read_exact(&mut buf).await.map_err(|_| incomplete)?;
            if !buf.starts_with(b"RFB ")
                || buf[7] != b'.'
                || buf[11] != b'\n'
                || !buf[4..7].iter().chain(&buf[8..11]).all(u8::is_ascii_digit)
            {
                return Err("Invalid VNC/RFB protocol banner");
            }
            let version = |part: &[u8]| {
                part.iter()
                    .fold(0u16, |v, digit| v * 10 + u16::from(*digit - b'0'))
            };
            Ok(format!(
                "RFB {}.{}",
                version(&buf[4..7]),
                version(&buf[8..11])
            ))
        }
        "rdp" => {
            let negotiate = [3, 0, 0, 19, 14, 224, 0, 0, 0, 0, 0, 1, 0, 8, 0, 3, 0, 0, 0];
            stream.write_all(&negotiate).await.map_err(|_| incomplete)?;
            let invalid = "Invalid RDP negotiation packet";
            let mut packet = [0; 260];
            stream
                .read_exact(&mut packet[..5])
                .await
                .map_err(|_| incomplete)?;
            let size = usize::from(u16::from_be_bytes([packet[2], packet[3]]));
            if packet[1] != 0 || size != usize::from(packet[4]) + 5 || (size != 11 && size < 19) {
                return Err(invalid);
            }
            stream
                .read_exact(&mut packet[5..size])
                .await
                .map_err(|_| incomplete)?;
            if size >= 19 && (!matches!(packet[11], 2 | 3) || packet[13..15] != [8, 0]) {
                return Err(invalid);
            }
            let name = match parse_x224_connection_confirm(&packet[..size]).map_err(|_| invalid)? {
                X224NegotiationOutcome::StandardRdpImplicit
                | X224NegotiationOutcome::SelectedProtocol(0) => "Standard RDP",
                X224NegotiationOutcome::SelectedProtocol(1) => "TLS",
                X224NegotiationOutcome::SelectedProtocol(2) => "NLA / CredSSP",
                X224NegotiationOutcome::SelectedProtocol(4) => "RDSTLS",
                X224NegotiationOutcome::SelectedProtocol(8) => "NLA / CredSSP Extended",
                X224NegotiationOutcome::SelectedProtocol(_) => return Err(invalid),
                X224NegotiationOutcome::FailureCode(_) => return Err("RDP negotiation refused"),
            };
            Ok(format!("RDP ({name})"))
        }
        "ssh" => {
            let mut bytes = [0; 200];
            let mut n = 0;
            while n < bytes.len() {
                let count = stream.read(&mut bytes[n..]).await.map_err(|_| incomplete)?;
                if count == 0 {
                    break;
                }
                n += count;
                if bytes[..n].contains(&b'\n') {
                    break;
                }
            }
            if !bytes[..n].starts_with(b"SSH-") {
                return Err(incomplete);
            }
            Ok(String::from_utf8_lossy(&bytes[..n])
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned())
        }
        _ => Err("Unsupported protocol"),
    }
}

/// Check a selected endpoint only. Neither the address nor port comes from JS.
pub async fn probe(
    host: String,
    port: u16,
    protocol: &'static str,
    ms: u64,
    cancel: CancellationToken,
) -> Result<Value, &'static str> {
    if !matches!(protocol, "ssh" | "rdp" | "vnc") {
        return Err("Unsupported protocol");
    }
    let started = Instant::now();
    let attempt = async {
        let mut stream = tokio::time::timeout(
            Duration::from_millis(ms.min(10_000)),
            TcpStream::connect((host.as_str(), port)),
        )
        .await
        .map_err(|_| "Connection timed out")?
        .map_err(|_| "Connection failed")?;
        let elapsed = started.elapsed().as_millis() as u64;
        let budget = ms.min(if protocol == "ssh" { 1500 } else { 3000 });
        let detail =
            tokio::time::timeout(Duration::from_millis(budget), banner(&mut stream, protocol))
                .await
                .unwrap_or(Err("Protocol handshake timed out"));
        Ok::<_, &'static str>((elapsed, detail))
    };
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err("Cancelled"),
        value = attempt => value,
    };
    let mut out = json!({"reachable":result.is_ok(), "protocol":protocol,"port":port,
        "rttMs":result.as_ref().ok().map(|v|v.0), "bannerVerified":false,
        "checkedAt":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64});
    match result {
        Ok((_, Ok(detail))) => {
            out["bannerVerified"] = json!(true);
            out["bannerDetail"] = json!(detail);
        }
        Ok((_, Err(_))) if protocol == "ssh" => {}
        Ok((_, Err(error))) | Err(error) => out["error"] = json!(error),
    }
    Ok(out)
}
