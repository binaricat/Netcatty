use crate::ai::{MCP_IPV4, MCP_IPV6, MCP_SECRET};
use netcatty_domain::ai_privacy::{AiPrivacyConfig, AiPrivacyRules};
use regex::Regex;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::LazyLock;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_RANGES: usize = 100_000;
const MAX_SEARCH_BYTES: usize = 64 * 1024 * 1024;
const MASK: &str = "[REDACTED]";
const IP: &str = "[REDACTED_IP]";
const SECRET: &str = "[REDACTED_SECRET]";
pub(crate) static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Fa-f0-9:.]+(?:%[A-Za-z0-9_.-]+)?").unwrap());

pub(super) struct Policy {
    pub(super) config: AiPrivacyConfig,
    rules: Option<AiPrivacyRules>,
}

impl Policy {
    pub(super) fn new(config: AiPrivacyConfig) -> Self {
        let Ok(rules) = config.compile() else {
            return Self::invalid();
        };
        Self {
            config,
            rules: Some(rules),
        }
    }

    pub(super) fn invalid() -> Self {
        Self {
            config: AiPrivacyConfig {
                enabled: true,
                ..Default::default()
            },
            rules: None,
        }
    }

    pub(super) fn is_current(&self, config: &AiPrivacyConfig) -> bool {
        self.rules.is_some() && self.config == *config
    }

    pub(super) fn redact(&self, text: &str) -> Option<String> {
        let rules = self.rules.as_ref()?;
        if !self.config.enabled {
            return Some(text.to_owned());
        }
        if text.len() > MAX_BYTES {
            return None;
        }
        let mut ranges = Vec::new();
        let mut add = |start, end, mask| {
            if ranges.len() >= MAX_RANGES {
                return None;
            }
            ranges.push((start, end, mask));
            Some(())
        };
        for (re, mask) in [(&*MCP_SECRET, SECRET), (&*MCP_IPV4, IP), (&*MCP_IPV6, IP)] {
            for m in re.find_iter(text) {
                add(m.start(), m.end(), mask)?;
            }
        }
        for m in ADDRESS.find_iter(text) {
            if let Some((address, len)) = parse_address(m.as_str(), &text[m.end()..]) {
                let host = &m.as_str()[..len];
                if address.is_ipv4()
                    && (text[..m.start()].ends_with(identifier)
                        || text[m.start() + len..].starts_with(identifier))
                {
                    continue;
                }
                if rules.masks_ip(address)
                    || (address.is_ipv6() && (MCP_IPV4.is_match(host) || MCP_IPV6.is_match(host)))
                {
                    add(m.start(), m.start() + len, IP)?;
                }
            }
        }
        let mut budget = MAX_SEARCH_BYTES;
        for pattern in rules.patterns() {
            let mut start = 0;
            for m in pattern.find_iter(text) {
                budget = budget.checked_sub(text.len() - start)?;
                start = m.end();
                if !m.is_empty() {
                    add(m.start(), m.end(), MASK)?;
                }
            }
            budget = budget.checked_sub(text.len() - start)?;
        }

        ranges.sort_unstable();
        let mut output = String::with_capacity(text.len());
        let mut cursor = 0;
        let mut ranges = ranges.into_iter().peekable();
        while let Some((start, mut end, mut mask)) = ranges.next() {
            while let Some((_, next_end, next_mask)) = ranges.next_if(|next| next.0 < end) {
                end = end.max(next_end);
                if mask != next_mask {
                    mask = MASK;
                }
            }
            output.push_str(&text[cursor..start]);
            output.push_str(mask);
            cursor = end;
        }
        output.push_str(&text[cursor..]);
        Some(output)
    }
}

fn identifier(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(crate) fn parse_address(candidate: &str, trailing: &str) -> Option<(IpAddr, usize)> {
    if !candidate.contains(':') && !candidate.contains('.') {
        return None;
    }
    let parse = |s: &str| {
        if let Some((ip, _)) = s.split_once('%') {
            ip.parse::<Ipv6Addr>().ok().map(IpAddr::V6)
        } else {
            s.parse::<IpAddr>().ok()
        }
    };
    if let Some(ip) = parse(candidate) {
        return Some((ip, candidate.len()));
    }
    let value = candidate.trim_end_matches(['.', ':']);
    if candidate[value.len()..].starts_with("::") {
        let host = &candidate[..value.len() + 2];
        if let Some(ip) = parse(host) {
            return Some((ip, host.len()));
        }
    }
    if let Some(ip) = parse(value) {
        return Some((ip, value.len()));
    }
    if let Some((host, _)) = value.split_once(':') {
        if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
            return Some((IpAddr::V4(ip), host.len()));
        }
    }
    let (host, port) = value.rsplit_once('.')?;
    if port.parse::<u16>().ok()?.to_string() != port || trailing.starts_with(identifier) {
        return None;
    }
    parse(host).map(|ip| (ip, host.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(private: bool, cidrs: &[&str], patterns: &[&str]) -> Policy {
        Policy::new(AiPrivacyConfig {
            enabled: true,
            redact_private_ips: private,
            cidrs: cidrs.iter().map(|s| s.to_string()).collect(),
            patterns: patterns.iter().map(|s| s.to_string()).collect(),
        })
    }

    #[test]
    fn regexes_match_original_text_across_lines_and_overlap_without_rewriting_masks() {
        let p = policy(
            false,
            &[],
            &[
                r"fixture-[0-9]+",
                r"BEGIN[\s\S]*?END",
                "abc",
                "cde",
                "REDACTED",
                r"address=192\.0\.2\.1",
                "Bearer",
                "sk-",
            ],
        );
        let input = "猫 fixture-42 fixture-x fixture-[0-9]+ abcde BEGIN\ninside\nEND";
        assert_eq!(
            p.redact(input).unwrap(),
            "猫 [REDACTED] fixture-x fixture-[0-9]+ [REDACTED] [REDACTED]"
        );
        assert_eq!(
            p.redact("address=192.0.2.1 Bearer fixture-value sk-synthetic1234")
                .unwrap(),
            "[REDACTED] [REDACTED] [REDACTED]"
        );
    }

    #[test]
    fn private_switch_and_cidrs_cover_scopes_mapped_hosts_and_public_ipv6() {
        let p = policy(false, &["fd12:3456::/32", "10.4.0.0/16"], &[]);
        assert_eq!(
            p.redact("fd12:3456::1 fd12:3457::1 ::ffff:a04:1 ::ffff:a05:1")
                .unwrap(),
            "[REDACTED_IP] fd12:3457::1 [REDACTED_IP] [REDACTED_IP]"
        );
        assert_eq!(
            p.redact("中10.4.1.8 中10.5.1.8 中10.4.0.1:22 2001:db8::.")
                .unwrap(),
            "中[REDACTED_IP] 中10.5.1.8 中[REDACTED_IP]:22 [REDACTED_IP]."
        );
        assert_eq!(
            p.redact("x10.4.0.1 10.4.0.1z").unwrap(),
            "x10.4.0.1 10.4.0.1z"
        );
        assert_eq!(
            p.redact("[2001:db8::1]:443 2001:db8::2.443: fe80::2%en0 ::1")
                .unwrap(),
            "[[REDACTED_IP]]:443 [REDACTED_IP].443: fe80::2%en0 ::1"
        );
        let all = policy(true, &[], &[]);
        assert_eq!(
            all.redact("[fe80::1%en0] ::1 fd12:3457::1 ::ffff:10.5.1.8")
                .unwrap(),
            "[[REDACTED_IP]] [REDACTED_IP] [REDACTED_IP] [REDACTED_IP]"
        );
    }

    #[test]
    fn mandatory_masks_survive_private_opt_out() {
        let p = policy(false, &[], &[]);
        assert_eq!(
            p.redact("10.1.2.3:22 fd00:12:34:56:78:90:ab:cd Bearer fixture-value")
                .unwrap(),
            "[REDACTED_IP] [REDACTED_IP] [REDACTED_SECRET]"
        );
        assert_eq!(
            p.redact("sk-synthetic1234 ghp_synthetic1234").unwrap(),
            "[REDACTED_SECRET] [REDACTED_SECRET]"
        );
    }

    #[test]
    fn invalid_or_over_budget_matching_never_returns_input() {
        for invalid in [
            Policy::invalid(),
            policy(false, &["::/129"], &[]),
            policy(false, &[], &["a*"]),
            policy(false, &[], &["(?=fixture)"]),
            policy(false, &[], &["(x{1000}){1000}"]),
        ] {
            assert!(invalid.redact("fixture").is_none());
        }
        let p = policy(false, &[], &["x"]);
        assert!(p.redact(&"x".repeat(20_000)).is_none());
        assert!(p.redact(&"y".repeat(MAX_BYTES + 1)).is_none());
        assert!(policy(true, &[], &[])
            .redact(&"::1 ".repeat(MAX_RANGES + 1))
            .is_none());
    }
}
