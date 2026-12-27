use super::*;
pub use netcatty_domain::storage::provider_fields::*;

#[cfg(test)]
struct EditorSecrets(std::sync::Arc<dyn SecretStore>);
#[cfg(test)]
impl Global for EditorSecrets {}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn use_provider_test_store(cx: &mut App, store: std::sync::Arc<dyn SecretStore>) {
        cx.set_global(EditorSecrets(store));
    }

    pub(crate) fn use_memory_provider_secrets(cx: &mut App) {
        cx.set_global(EditorSecrets(std::sync::Arc::new(
            netcatty_domain::storage::MemorySecretStore::default(),
        )));
    }
}

pub(super) fn editor_credential_store(_cx: &App) -> std::sync::Arc<dyn SecretStore> {
    #[cfg(test)]
    if let Some(fixture) = _cx.try_global::<EditorSecrets>() {
        return fixture.0.clone();
    }
    default_credential_store()
}

pub(crate) fn default_credential_store() -> std::sync::Arc<dyn SecretStore> {
    let native = std::sync::Arc::new(netcatty_domain::storage::ProfileSecrets::current("ai"));
    #[cfg(target_os="macos")]
    if let Ok(store) = netcatty_domain::FileVaultStore::default_isolated() {
        return store.vault_secrets(native);
    }
    native
}

pub fn encrypt_secret_field(plaintext: &str) -> Result<String, String> {
    let store = default_credential_store();
    encrypt_secret_field_with_store(plaintext, store.as_ref())
}

pub fn decrypt_secret_field(stored: &str) -> DecryptFieldOutcome {
    let store = default_credential_store();
    decrypt_secret_field_with_store(stored, store.as_ref())
}

// ============================================================================
// Custom HTTP Headers Validation & Encryption (`providerHeaderCredentials.ts`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderRow {
    pub name: String,
    pub value: String,
}

pub(super) fn is_rfc_header_token(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                        | b'-'
                )
        })
}

pub(super) fn is_valid_header_value(value: &str) -> bool {
    value
        .chars()
        .all(|c| c == '\t' || (('\x20'..='\x7e').contains(&c)) || (('\u{80}'..='\u{ff}').contains(&c)))
}

/// Port of `infrastructure/ai/providerHeaderCredentials.ts:parseProviderHeaderRows`.
pub fn parse_provider_header_rows(rows: &[HeaderRow]) -> Result<BTreeMap<String, String>, String> {
    let mut entries = BTreeMap::new();
    let mut seen_lower = HashSet::new();
    for row in rows {
        if row.name.is_empty() && row.value.is_empty() {
            continue;
        }
        let name = row.name.trim();
        let lower = name.to_ascii_lowercase();
        if !is_rfc_header_token(name)
            || !is_valid_header_value(&row.value)
            || matches!(lower.as_str(), "content-length" | "transfer-encoding")
            || seen_lower.contains(&lower)
        {
            return Err("Invalid or duplicate HTTP header".to_string());
        }
        seen_lower.insert(lower);
        entries.insert(name.to_string(), row.value.clone());
    }
    Ok(entries)
}

/// Port of `infrastructure/ai/providerHeaderCredentials.ts:encryptProviderHeaders`.
/// Refuses plaintext fallback: every non-empty header value MUST seal with `enc:v1:`.
pub fn encrypt_provider_headers_with_store(
    headers: &BTreeMap<String, String>,
    store: &dyn SecretStore,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (name, value) in headers {
        if value.is_empty() {
            out.insert(name.clone(), String::new());
            continue;
        }
        let encrypted = encrypt_secret_field_with_store(value, store)?;
        if !encrypted.starts_with(CREDENTIAL_ENC_PREFIX) || encrypted == *value {
            return Err("Secure header storage is unavailable".to_string());
        }
        out.insert(name.clone(), encrypted);
    }
    Ok(out)
}

/// Port of `infrastructure/ai/providerHeaderCredentials.ts:decryptProviderHeaders`.
pub fn decrypt_provider_headers_with_store(
    headers: &BTreeMap<String, String>,
    store: &dyn SecretStore,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (name, value) in headers {
        let outcome = decrypt_secret_field_with_store(value, store);
        if outcome.unread {
            return Err("Unable to decrypt custom HTTP headers".to_string());
        }
        out.insert(name.clone(), outcome.value.unwrap_or_default());
    }
    Ok(out)
}

// ============================================================================
// Official 16-Provider Catalog & Presets (`domain/aiProviderCatalog.ts`,
// `infrastructure/ai/types.ts`, `opencodeGo.ts`, `ollamaCompatBaseUrl.ts`)
// ============================================================================
