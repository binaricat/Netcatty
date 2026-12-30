use super::*;
use dns_parser::{Builder, Packet, QueryClass, QueryType, RData, ResponseCode};
use std::net::{IpAddr, Ipv4Addr};

fn answer(bytes: &[u8], id: u16, host: &str) -> Option<Ipv4Addr> {
    let packet = Packet::parse(bytes).ok()?;
    let header = &packet.header;
    let [question] = packet.questions.as_slice() else {
        return None;
    };
    if header.query
        || header.id != id
        || header.truncated
        || header.response_code != ResponseCode::NoError
        || question.qtype != QueryType::A
        || question.qclass != QueryClass::IN
        || !question.qname.to_string().eq_ignore_ascii_case(host)
    {
        return None;
    }
    let mut name = host.to_owned();
    for _ in 0..=8 {
        let record = packet
            .answers
            .iter()
            .find(|r| r.name.to_string().eq_ignore_ascii_case(&name))?;
        match &record.data {
            RData::A(a) => return Some(a.0),
            RData::CNAME(c) => name = c.0.to_string(),
            _ => return None,
        }
    }
    None
}

pub(super) async fn resolve(net: &Net, servers: &[SocketAddr], host: &str) -> Result<Ipv4Addr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(ip) => Ok(ip),
            _ => Err(failure("only IPv4 destinations are supported")),
        };
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.len() > 253
        || !host.is_ascii()
        || host.split('.').any(|p| p.is_empty() || p.len() >= 63)
    {
        return Err(failure("invalid destination name"));
    }
    let id = uuid::Uuid::new_v4().as_u128() as u16;
    let mut builder = Builder::new_query(id, true);
    builder.add_question(host, false, QueryType::A, QueryClass::IN);
    let query = builder
        .build()
        .map_err(|_| failure("invalid DNS question"))?;
    let mut buf = [0; 4096];
    for server in servers.iter().filter(|s| s.is_ipv4()) {
        let socket = net
            .udp_bind((Ipv4Addr::UNSPECIFIED, 0).into())
            .await
            .map_err(|_| failure("DNS socket unavailable"))?;
        if socket.send_to(&query, *server).await.is_err() {
            continue;
        }
        let reply = async {
            while let Ok((len, source)) = socket.recv_from(&mut buf).await {
                if source == *server {
                    return answer(&buf[..len], id, host);
                }
            }
            None
        };
        if let Ok(Some(ip)) = timeout(Duration::from_secs(3), reply).await {
            return Ok(ip);
        }
    }
    Err(failure(
        "no VPN DNS answer; check the pushed DNS servers or use an IPv4 address",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accept_answers_to_the_current_question() {
        let response = b"\x12\x34\x81\x80\0\x01\0\x01\0\0\0\0\x03dev\x03vpn\0\0\x01\0\x01\xc0\x0c\0\x01\0\x01\0\0\0\x3c\0\x04\x0a\0\0\x07";
        assert_eq!(
            answer(response, 0x1234, "Dev.VPN"),
            Some(Ipv4Addr::new(10, 0, 0, 7))
        );
        assert_eq!(answer(response, 0x1234, "wrong.vpn"), None);
        assert_eq!(answer(response, 0x1235, "dev.vpn"), None);
        assert_eq!(answer(&response[..20], 0x1234, "dev.vpn"), None);
    }
}
