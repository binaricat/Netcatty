//! Address syntax and client configuration shared by desktop import and MCP settings.
//! Resolving a zone to a local network interface belongs to the transport.
use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Literal<'a> {
    pub ip: IpAddr,
    pub zone: Option<&'a str>,
}

pub fn literal(value: &str) -> Option<Literal<'_>> {
    let (address, zone) = match value.split_once('%') {
        Some((address, zone))
            if !zone.is_empty()
                && zone
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".:-".contains(&b)) =>
        {
            (address, Some(zone))
        }
        Some(_) => return None,
        None => (value, None),
    };
    let ip: IpAddr = address.parse().ok()?;
    if zone.is_some() && (!ip.is_ipv6() || ip.is_unspecified()) {
        return None;
    }
    Some(Literal { ip, zone })
}

pub fn client_literal(value: &str) -> Option<Literal<'_>> {
    literal(value).filter(|v| !v.ip.is_unspecified() && !v.ip.is_multicast())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn snippet(kind: &str, url: &str, token: &str) -> String {
    let quoted = |s: &str| serde_json::Value::String(s.to_owned()).to_string();
    match kind {
        "url" => url.into(),
        "token" => token.into(),
        "toml" => format!("[mcp_servers.netcatty-http]\nurl = {}\nbearer_token_env_var = \"NETCATTY_MCP_BEARER_TOKEN\"", quoted(url)),
        "env" => format!("export NETCATTY_MCP_BEARER_TOKEN={}", shell_quote(token)),
        "claude" => format!("claude mcp add --transport http netcatty-http {} --header {}", shell_quote(url),shell_quote(&format!("Authorization: Bearer {token}"))),
        "json" => format!(r#"{{
  "mcpServers": {{
    "netcatty-http": {{
      "type": "http",
      "url": {},
      "headers": {{
        "Authorization": {}
      }}
    }}
  }}
}}"#, quoted(url), quoted(&format!("Bearer {token}"))),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipv6_zones_are_literal_only_and_never_scope_a_wildcard() {
        for value in [
            "fe80::1%en0",
            "fe80::a%3",
            "FE80::1%eth0.100",
            "::ffff:127.0.0.1",
            "1:2:3:4:5:6:192.0.2.1",
        ] {
            assert!(client_literal(value).is_some(), "{value}");
        }
        for value in [
            "127.0.0.1%lo0",
            "127.000.0.1",
            "localhost",
            "fe80::1%",
            "fe80::1%a%b",
            "fe80::1%bad/name",
            "::%lo0",
            "[::1]",
            "::ffff:127.00.0.1",
        ] {
            assert!(literal(value).is_none(), "{value}");
        }
        for value in ["::", "0.0.0.0", "ff02::1%en0"] {
            assert!(client_literal(value).is_none());
        }
    }
    #[test]
    fn copied_configs_quote_values_and_keep_the_codex_secret_out_of_toml() {
        let url = "http://[fe80::1%en0]:47391/mcp";
        let token = "a'b";
        assert_eq!(
            snippet("env", url, token),
            r#"export NETCATTY_MCP_BEARER_TOKEN='a'\''b'"#
        );
        assert_eq!(
            snippet("claude", url, token),
            r#"claude mcp add --transport http netcatty-http 'http://[fe80::1%en0]:47391/mcp' --header 'Authorization: Bearer a'\''b'"#
        );
        let json: serde_json::Value = serde_json::from_str(&snippet("json", url, token)).unwrap();
        assert_eq!(
            json["mcpServers"]["netcatty-http"]["headers"]["Authorization"],
            "Bearer a'b"
        );
        assert!(!snippet("toml", url, token).contains(token));
        assert!(snippet("toml", url, token).contains("NETCATTY_MCP_BEARER_TOKEN"));
    }
}
