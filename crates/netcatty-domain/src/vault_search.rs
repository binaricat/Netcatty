//! Search the same independent host field groups as domain/searchMatcher.ts.
use crate::collation::js_whitespace;
use crate::models::Host;
use icu_normalizer::ComposingNormalizer;
use regex::Regex;
use std::sync::LazyLock;

pub static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"[[\s--\x{85}]\x{feff}\p{Pd}_/\\|.,，。;；:：!！?？()（）\[\]{}<>《》、"'`~·]+"#).unwrap()
});
pub static IPV4: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{1,3}(?:\.[0-9]{1,3})+$").unwrap());
static PROTOCOL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i-u)^proto:([a-z0-9:_-]+)$").unwrap());

pub fn normalized(text: &str) -> String {
    let mut normalized = ComposingNormalizer::new_nfkc().normalize(text);
    // ECMAScript treats a pasted BOM as whitespace, including between
    // search segments. Rust's trim and split_whitespace do not.
    if normalized.contains('\u{feff}') {
        normalized = normalized.replace('\u{feff}', " ").into();
    }
    normalized
        .trim_matches(js_whitespace)
        .replace(['‐', '‑', '‒', '–', '—', '―', '−', '﹘', '﹣', '－'], "-")
        .to_lowercase()
}
fn readings(text: &str) -> Option<(String, String)> {
    let (full, initials) = crate::pinyin::search_variants(text)?;
    Some((
        SEPARATORS.replace_all(&full, "").into_owned(),
        SEPARATORS.replace_all(&initials, "").into_owned(),
    ))
}

pub struct VaultSearch {
    protocols: Vec<String>,
    segments: Vec<String>,
    remainder: String,
    tokens: Vec<String>,
    compact: String,
}

impl VaultSearch {
    pub fn new(raw: &str) -> Self {
        let mut protocols = Vec::new();
        let mut terms = Vec::new();
        for term in raw
            .split(js_whitespace)
            .filter(|term| !term.is_empty())
        {
            if let Some(c) = PROTOCOL.captures(term) {
                protocols.push(c[1].to_ascii_lowercase());
            } else {
                terms.push(term);
            }
        }
        Self::from_terms(&terms.join(" "), protocols)
    }

    /// Host pickers treat protocol-looking text as an ordinary search term.
    pub fn for_picker(raw: &str) -> Self {
        Self::from_terms(raw, Vec::new())
    }

    fn from_terms(raw: &str, protocols: Vec<String>) -> Self {
        let remainder = normalized(raw);
        let segments = remainder.split(js_whitespace)
            .filter(|term| !term.is_empty()).map(str::to_owned).collect();
        let tokens = SEPARATORS
            .split(&remainder)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let compact = tokens.concat();
        Self {
            protocols,
            segments,
            remainder,
            tokens,
            compact,
        }
    }

    pub fn matches(&self, host: &Host) -> bool {
        let primary = host.protocol.as_ref().map(|p| p.as_str())
            .filter(|s| !s.is_empty()).unwrap_or("ssh");
        let allows_companion = || {
            !matches!(primary, "local" | "serial")
                && crate::plugin_connection::provider_id(host.protocol.as_ref()).is_none()
        };
        // Imported protocol strings may retain their original case. Electron
        // compares the three optional shell transports literally.
        if !self.protocols.iter().all(|p| match p.as_str() {
            "telnet" => primary == "telnet" || host.telnet_enabled == Some(true),
            "mosh" => primary == "mosh" || host.mosh_enabled == Some(true),
            "et" => primary == "et" || host.et_enabled == Some(true),
            "rdp" => primary.eq_ignore_ascii_case("rdp")
                || (host.rdp_config.as_ref().is_some_and(|c| c.enabled == Some(true))
                    && allows_companion()),
            "vnc" => primary.eq_ignore_ascii_case("vnc")
                || (host.vnc_config.as_ref().is_some_and(|c| c.enabled == Some(true))
                    && allows_companion()),
            _ => primary.eq_ignore_ascii_case(p),
        }) {
            return false;
        }
        self.matches_fields(&host.label, &host.hostname, host.group.as_deref(), &host.tags,
            &host.username, host.notes.as_deref())
    }

    pub fn matches_fields(&self, label: &str, hostname: &str, group: Option<&str>, tags: &[String],
        username: &str, notes: Option<&str>) -> bool {
        if self.segments.is_empty() {
            return true;
        }

        let address = normalized(hostname);
        if self
            .segments
            .iter()
            .all(|segment| address.contains(segment))
        {
            return true;
        }
        let human = std::iter::once(label)
            .chain(group)
            .chain(tags.iter().map(String::as_str))
            .map(normalized)
            .filter(|field| !field.is_empty())
            .collect::<Vec<_>>();
        if self.segments.iter().all(|segment| {
            human.iter().any(|field| {
                if field.contains(segment) {
                    return true;
                }
                if SEPARATORS.is_match(segment) {
                    return false;
                }
                SEPARATORS.replace_all(field, "").contains(segment)
                    || (segment.bytes().any(|b| b.is_ascii_alphabetic())
                        && readings(field).is_some_and(|(full, initials)| {
                            full.contains(segment) || initials.contains(segment)
                        }))
            })
        }) {
            return true;
        }

        let fields = [
            normalized(username),
            normalized(notes.unwrap_or("")),
        ];
        if IPV4.is_match(&self.remainder) {
            return fields.iter().any(|s| s.contains(&self.remainder));
        }
        if self.tokens.is_empty() {
            return false;
        }
        let haystack = fields
            .iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        if haystack.contains(&self.remainder)
            || SEPARATORS
                .replace_all(&haystack, "")
                .contains(&self.compact)
            || self.tokens.iter().all(|t| haystack.contains(t))
        {
            return true;
        }
        self.tokens
            .iter()
            .any(|t| t.bytes().any(|b| b.is_ascii_alphabetic()))
            && readings(&haystack).is_some_and(|(full, initials)| {
                self.tokens
                    .iter()
                    .all(|t| haystack.contains(t) || full.contains(t) || initials.contains(t))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_search_protocol_filters_follow_electron_for_imported_hosts() {
        for (protocol, token, expected) in [
            ("RDP", "rdp", true),
            ("VnC", "vnc", true),
            ("SSH", "ssh", true),
            ("", "ssh", true),
            ("SERIAL", "serial", true),
            ("TELNET", "telnet", false),
            ("local", "rdp", false),
            ("plugin:org.acme.Db", "rdp", false),
            ("plugin:unknown", "rdp", true),
        ] {
            let host: Host = serde_json::from_value(serde_json::json!({
                "id": "legacy", "label": "Prod", "hostname": "example.invalid",
                "protocol": protocol, "rdpConfig": {"enabled": protocol != "RDP"}
            })).unwrap();
            let query = VaultSearch::new(&format!("Prod PROTO:{token}"));
            assert_eq!(query.matches(&host), expected, "{protocol:?} {token}");
        }
    }

    #[test]
    fn vault_search_protocol_tokens_only_accept_ascii_before_normalization() {
        // JavaScript /[a-z]/i without the Unicode flag excludes long s and Kelvin sign.
        for label in ["proto:ſsh", "proto:K"] {
            let host: Host = serde_json::from_value(serde_json::json!({
                "id": "literal", "label": label, "hostname": "x", "protocol": "rdp"
            })).unwrap();
            assert!(VaultSearch::new(label).matches(&host));
        }
    }

    #[test]
    fn matches_results_from_the_electron_host_collection() {
        // Expected host IDs come from matchesVaultHostSearch in useVaultHostCollections.tsx.
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/vault-search.json")).unwrap();
        let hosts: Vec<Host> = serde_json::from_value(fixture["hosts"].clone()).unwrap();
        let cases: Vec<(String, Vec<String>)> =
            serde_json::from_value(fixture["cases"].clone()).unwrap();
        for (text, expected) in cases {
            let query = VaultSearch::new(&text);
            assert_eq!(
                hosts
                    .iter()
                    .filter(|h| query.matches(h))
                    .map(|h| &h.id)
                    .collect::<Vec<_>>(),
                expected.iter().collect::<Vec<_>>(),
                "{text}"
            );
        }
    }
}
