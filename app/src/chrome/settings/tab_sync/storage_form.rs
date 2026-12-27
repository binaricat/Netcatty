use super::*;
use netcatty_domain::models::WebDavAuthType;

// Only controls without an InputState need a separate draft. An abandoned
// configuration must not change how the saved account authenticates.
#[derive(Default)]
pub(in crate::chrome::settings) struct StorageDraft {
    pub(super) auth: Option<WebDavAuthType>,
    pub(super) webdav_insecure: Option<bool>,
    pub(super) s3_insecure: Option<bool>,
    pub(super) path_style: Option<bool>,
}

impl StorageDraft {
    pub(super) fn apply(&self, id: &str, creds: &mut SyncProviderCredentials) {
        match id {
            "webdav" => {
                creds.webdav_auth = self.auth.unwrap_or(creds.webdav_auth);
                creds.webdav_allow_insecure =
                    self.webdav_insecure.unwrap_or(creds.webdav_allow_insecure);
            }
            "s3" => {
                creds.s3_allow_insecure = self.s3_insecure.unwrap_or(creds.s3_allow_insecure);
                creds.s3_force_path_style = self.path_style.unwrap_or(creds.s3_force_path_style);
            }
            _ => {}
        }
    }
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn clear_storage_form(&mut self, index: usize, cx: &mut App) {
        let Some(provider) = self.state.sync_providers.get_mut(index) else {
            return;
        };
        let draft = &mut self.state.storage_draft;
        match provider.id.as_str() {
            "webdav" => {
                draft.auth = None;
                draft.webdav_insecure = None;
            }
            "s3" => {
                draft.path_style = None;
                draft.s3_insecure = None;
            }
            _ => return,
        }
        provider.expanded = false;
        provider.last_error = None;
        UiInputRegistry::remove_prefix(
            self.input_owner,
            &format!("settings.sync.{}.", provider.id),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn storage_auth_required_fields_and_draft_isolation() {
        let saved = SyncProviderCredentials {
            webdav_url: "https://example.invalid/dav".into(),
            webdav_username: "user".into(),
            ..Default::default()
        };
        let mut creds = saved.clone();
        assert!(build_sync_provider_config("webdav", &creds).is_err());
        StorageDraft {
            auth: Some(WebDavAuthType::Digest),
            webdav_insecure: Some(true),
            ..Default::default()
        }
        .apply("webdav", &mut creds);
        assert_eq!(saved.webdav_auth, WebDavAuthType::Basic);
        assert!(!saved.webdav_allow_insecure);
        assert!(build_sync_provider_config("webdav", &creds).is_err());
        creds.webdav_password = " secret ".into();
        assert!(matches!(
            build_sync_provider_config("webdav", &creds),
            Ok(crate::runtime::sync_runtime::SyncProviderConfig::WebDav {
                digest: true,
                allow_insecure: true,
                token: None,
                ..
            })
        ));
        creds.webdav_auth = WebDavAuthType::Token;
        assert!(build_sync_provider_config("webdav", &creds).is_err());
        creds.webdav_token = "token".into();
        assert!(matches!(
            build_sync_provider_config("webdav", &creds),
            Ok(crate::runtime::sync_runtime::SyncProviderConfig::WebDav {
                digest: false,
                username: None,
                password: None,
                ..
            })
        ));
        creds.s3_endpoint = "example.invalid".into();
        creds.s3_access_key = "id".into();
        creds.s3_secret_key = "secret".into();
        creds.s3_bucket = "test".into();
        assert!(build_sync_provider_config("s3", &creds).is_err());
        creds.s3_region = "region".into();
        assert!(build_sync_provider_config("s3", &creds).is_ok());
    }
}
