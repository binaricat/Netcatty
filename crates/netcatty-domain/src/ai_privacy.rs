//! Read the original AI privacy settings before attempting a model request.
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AiPrivacyConfig {
    pub enabled: bool,
    pub redact_private_ips: bool,
    pub cidrs: Vec<String>,
    pub patterns: Vec<String>,
}

const INVALID: &str = "Invalid AI privacy configuration";

pub struct AiPrivacyRules {
    redact_private_ips: bool,
    networks: Vec<(u128, u128)>,
    patterns: Vec<Regex>,
}

fn address_bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(ip) => ip.to_ipv6_mapped().to_bits(),
        IpAddr::V6(ip) => ip.to_bits(),
    }
}

fn private_v4(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || first == 0
        || first >= 224
        || (first == 100 && (64..128).contains(&second))
}

impl AiPrivacyRules {
    pub fn patterns(&self) -> &[Regex] {
        &self.patterns
    }

    pub fn masks_ip(&self, address: IpAddr) -> bool {
        let private = match address.to_canonical() {
            IpAddr::V4(ip) => private_v4(ip),
            IpAddr::V6(ip) => {
                ip.is_unspecified()
                    || ip.is_loopback()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local()
                    || ip.is_multicast()
            }
        };
        let bits = address_bits(address);
        self.redact_private_ips
            || !private
            || self
                .networks
                .iter()
                .any(|&(network, mask)| bits & mask == network)
    }
}

impl AiPrivacyConfig {
    pub fn parse(value: Value) -> Result<Self, &'static str> {
        let value = if let Value::String(stored) = value {
            serde_json::from_str(&stored).map_err(|_| INVALID)?
        } else {
            value
        };
        // Serde also accepts positional arrays for structs. Saved policies must be objects.
        if !value.is_object() {
            return Err(INVALID);
        }
        let config = serde_json::from_value::<Self>(value).map_err(|_| INVALID)?;
        config.compile()?;
        Ok(config)
    }

    pub fn compile(&self) -> Result<AiPrivacyRules, &'static str> {
        for entries in [&self.cidrs, &self.patterns] {
            if entries.len() > 100
                || entries
                    .iter()
                    .any(|s| s.is_empty() || s.encode_utf16().count() > 1024)
            {
                return Err(INVALID);
            }
        }
        let mut networks = Vec::with_capacity(self.cidrs.len());
        for range in &self.cidrs {
            let (address, prefix) = range.split_once('/').ok_or(INVALID)?;
            let address: IpAddr = address.parse().map_err(|_| INVALID)?;
            let bits = prefix.parse::<u8>().map_err(|_| INVALID)?;
            if prefix != bits.to_string() || bits > if address.is_ipv4() { 32 } else { 128 } {
                return Err(INVALID);
            }
            let prefix = if address.is_ipv4() { bits + 96 } else { bits };
            let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
            networks.push((address_bits(address) & mask, mask));
        }
        let mut patterns = Vec::with_capacity(self.patterns.len());
        for pattern in &self.patterns {
            let re = RegexBuilder::new(pattern)
                .size_limit(1024 * 1024)
                .dfa_size_limit(256 * 1024)
                .build()
                .map_err(|_| INVALID)?;
            if re.is_match("") {
                return Err(INVALID);
            }
            patterns.push(re);
        }
        Ok(AiPrivacyRules {
            redact_private_ips: self.redact_private_ips,
            networks,
            patterns,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn additional_networks_mask_private_hosts_without_widening_prefixes() {
        let rules = AiPrivacyConfig {
            enabled: true,
            cidrs: vec!["10.4.1.9/23".into(), "fd12:3456::a/127".into()],
            ..Default::default()
        }
        .compile()
        .unwrap();
        for (ip, expected) in [
            ("10.3.255.255", false),
            ("10.4.0.0", true),
            ("10.4.1.255", true),
            ("10.4.2.0", false),
            ("::ffff:10.4.1.8", true),
            ("::ffff:a04:200", false),
            ("fd12:3456::9", false),
            ("fd12:3456::a", true),
            ("fd12:3456::b", true),
            ("fd12:3456::c", false),
            ("::", false),
            ("::1", false),
            ("fe80::2", false),
            ("100.64.0.0", false),
            ("100.127.255.255", false),
            ("100.128.0.0", true),
            ("172.31.255.255", false),
            ("172.32.0.0", true),
            ("2001:db8::1", true),
        ] {
            assert_eq!(rules.masks_ip(ip.parse().unwrap()), expected, "{ip}");
        }
    }

    #[test]
    fn extreme_prefixes_and_private_override_follow_the_reference() {
        for (cidr, ip, expected) in [
            ("0.0.0.0/0", "127.0.0.1", true),
            ("0.0.0.0/0", "::1", false),
            ("::/0", "::1", true),
            ("::/0", "10.0.0.1", true),
            ("192.168.0.1/32", "192.168.0.2", false),
            ("::ffff:10.1.2.3/128", "10.1.2.3", true),
            ("::1/128", "::1", true),
            ("::1/128", "::", false),
        ] {
            let mut config = AiPrivacyConfig {
                enabled: true,
                cidrs: vec![cidr.into()],
                ..Default::default()
            };
            let ip = ip.parse().unwrap();
            assert_eq!(config.compile().unwrap().masks_ip(ip), expected, "{cidr}");
            config.redact_private_ips = true;
            assert!(config.compile().unwrap().masks_ip(ip));
        }
    }
    #[test]
    fn saved_privacy_requires_all_fields_in_both_storage_formats() {
        let full = json!({"enabled":true,"redactPrivateIps":true,"cidrs":["10.0.0.0/8"],"patterns":["region-[a-z]+"]});
        for value in [full.clone(), json!(full.to_string())] {
            assert_eq!(
                serde_json::to_value(AiPrivacyConfig::parse(value).unwrap()).unwrap(),
                full
            );
        }
        for key in full.as_object().unwrap().keys() {
            let mut partial = full.clone();
            partial.as_object_mut().unwrap().remove(key);
            for value in [partial.clone(), json!(partial.to_string())] {
                assert_eq!(AiPrivacyConfig::parse(value), Err(INVALID), "missing {key}");
            }
        }
        for invalid in [
            json!({}),
            json!({"enabled":false}),
            json!([false, false, [], []]),
            Value::Null,
        ] {
            assert_eq!(AiPrivacyConfig::parse(invalid), Err(INVALID));
        }
    }

    #[test]
    fn invalid_rules_are_rejected_even_when_disabled() {
        for (key, value) in [
            ("extra", json!(false)),
            ("enabled", json!("no")),
            ("cidrs", json!(["192.0.2.1/33"])),
            ("cidrs", json!(["192.0.2.1/024"])),
            ("patterns", json!(["a*"])),
            ("patterns", json!(["(?=secret)"])),
            ("patterns", json!(vec!["test"; 101])),
        ] {
            let mut invalid = serde_json::to_value(AiPrivacyConfig::default()).unwrap();
            invalid[key] = value;
            assert!(AiPrivacyConfig::parse(invalid).is_err());
        }
    }
}
