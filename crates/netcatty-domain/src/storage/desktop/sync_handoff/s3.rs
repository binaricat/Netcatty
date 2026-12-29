use super::*;
use crate::models::S3Config;

pub(super) fn load(data: &Desktop, receipts: &Value, draft: &Value) -> Option<S3Config> {
    let raw = data.db.read(Keys::PROVIDER_S3).ok()??;
    // Fresh imports pin the entire sealed row. RC3 only saved the destination;
    // 2.0.0 predates drafts and requires the parent loader's imported host match.
    if !receipts["s3"].is_null() {
        if receipts["s3"] != json!(backup_codec::digest(raw.as_bytes())) {
            return None;
        }
    } else if !receipts["drafts"].is_null() && receipts["drafts"]["s3"] != *draft {
        return None;
    }
    let row = serde_json::from_str(&raw).ok()?;
    restore(&row, draft, |encoded| open_secret(data, encoded))
}

fn restore(
    row: &Value,
    draft: &Value,
    open: impl Fn(&str) -> Option<Zeroizing<String>>,
) -> Option<S3Config> {
    let mut cfg: S3Config = serde_json::from_value(row["config"].clone()).ok()?;
    let prefix = cfg
        .prefix
        .as_deref()
        .unwrap_or_default()
        .trim()
        .trim_matches('/');
    let key = if prefix.is_empty() {
        "netcatty-vault.json".to_owned()
    } else {
        format!("{prefix}/netcatty-vault.json")
    };
    // Electron seals individual fields, not the account or object name. Check
    // the adapter's identity and the filtered draft before opening either field.
    if row["provider"] != "s3"
        || !matches!(
            row["status"].as_str(),
            Some("connected" | "syncing" | "error")
        )
        || row["account"]["id"] != format!("{}@{}", cfg.bucket, cfg.endpoint)
        || row["account"]["name"] != format!("{} ({})", cfg.bucket, cfg.region)
        || row["resourceId"] != key
        || draft["endpoint"] != cfg.endpoint
        || draft["bucket"] != cfg.bucket
        || draft["region"] != cfg.region
        || draft["prefix"].as_str() != cfg.prefix.as_deref()
        || cfg.endpoint.contains('\\')
        || [&cfg.endpoint, &cfg.bucket, &cfg.region, &cfg.access_key_id]
            .iter()
            .any(|s| {
                s.is_empty()
                    || s.trim() != *s
                    || s.contains(char::is_control)
                    || s.starts_with("enc:")
            })
    {
        return None;
    }
    let decrypt = |field: &str| {
        let encoded = field.strip_prefix("enc:v1:")?;
        let value = open(encoded)?;
        (!value.is_empty() && !value.starts_with("enc:")).then(|| value.to_string())
    };
    cfg.secret_access_key = decrypt(&cfg.secret_access_key)?;
    if let Some(token) = &cfg.session_token {
        cfg.session_token = Some(decrypt(token)?);
    }
    Some(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s3_preserves_temporary_credentials_only_for_the_original_object() {
        let draft = json!({"endpoint":"https://store.invalid:9443","bucket":"vaults","region":"local","prefix":" /lab/ ","forcePathStyle":true});
        let mut row = json!({"provider":"s3","status":"syncing","config":draft,
            "account":{"id":"vaults@https://store.invalid:9443","name":"vaults (local)"},
            "resourceId":"lab/netcatty-vault.json"});
        row["config"]["accessKeyId"] = json!("fixture");
        row["config"]["secretAccessKey"] = json!("enc:v1:key");
        row["config"]["allowInsecure"] = json!(true);
        let read = |row: &Value| {
            restore(row, &draft, |s| match s {
                "key" => Some(Zeroizing::new(" secret ".into())),
                "token" => Some(Zeroizing::new("session".into())),
                _ => None,
            })
        };
        assert!(read(&row).unwrap().session_token.is_none());
        row["config"]["sessionToken"] = json!("enc:v1:token");
        let cfg = read(&row).unwrap();
        assert_eq!(cfg.session_token.as_deref(), Some("session"));
        assert_eq!(cfg.secret_access_key, " secret ");
        assert_eq!(cfg.allow_insecure, Some(true));
        for (path, value) in [
            ("/status", "disconnected"),
            ("/account/id", "another"),
            ("/resourceId", "other"),
            ("/config/endpoint", "https://other.invalid"),
            ("/config/sessionToken", "enc:v1:lost"),
            ("/config/secretAccessKey", "plain"),
        ] {
            let mut changed = row.clone();
            *changed.pointer_mut(path).unwrap() = json!(value);
            assert!(read(&changed).is_none(), "{path}");
        }
    }
}
