//! A sync extension owns storage, never the vault, its key or the merge strategy.
//! Both sync engines hand this adapter the same already-encrypted Electron envelope.

use super::*;
use crate::plugin_host::{
    DefaultPluginHostService, HostProvider, PluginSyncObject, PluginSyncSession,
};
use base64::{engine::general_purpose::STANDARD, read::DecoderReader, Engine};
use netcatty_domain::models::{is_plugin_cloud_provider_id, SyncConstants};
use std::sync::Arc;
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

const KEY: &str = SyncConstants::SYNC_FILE_NAME;

pub struct PluginSyncProvider {
    host: Arc<DefaultPluginHostService>,
    item: HostProvider,
    configuration: Value,
    credential: Option<Value>,
    expected_account: Option<String>,
    // For legacy pull/push and delete. Checked writes always use the validator of
    // the exact read that produced the outgoing merge, even after another pull.
    last: AsyncMutex<Option<WebDavCondition>>,
}

struct Connected {
    session: PluginSyncSession,
    stop: CancellationToken,
    account: Value,
    capabilities: Value,
    target: String,
}

fn invalid(message: &str) -> TransportError {
    TransportError::Protocol(message.into())
}

// Compare every byte with a fresh serialization. The original buffer is
// moved to the worker, so a large read-back never needs a second copy.
struct MatchBytes<'a>(&'a [u8]);

impl std::io::Write for MatchBytes<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .strip_prefix(bytes)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn matches_file(bytes: &[u8], file: &SyncedFile) -> bool {
    let mut expected = MatchBytes(bytes);
    serde_json::to_writer(&mut expected, file).is_ok() && expected.0.is_empty()
}

// Catch accidental plaintext at the last boundary before sending. Authentication
// and decryption belong to the existing sync engine. Avoid allocating a second
// vault-sized buffer just to check the ciphertext encoding.
fn check_envelope(file: &SyncedFile) -> Result<(), TransportError> {
    let meta = &file.meta;
    if meta.algorithm != SyncConstants::ALGORITHM
        || meta.kdf != SyncConstants::KDF_PBKDF2
        || STANDARD.decode_slice(&meta.iv, &mut [0; SyncConstants::GCM_IV_LENGTH])
            != Ok(SyncConstants::GCM_IV_LENGTH)
        || STANDARD.decode_slice(&meta.salt, &mut [0; SyncConstants::SALT_LENGTH])
            != Ok(SyncConstants::SALT_LENGTH)
        || !matches!(
            std::io::copy(
                &mut DecoderReader::new(file.payload.as_bytes(), &STANDARD),
                &mut std::io::sink()
            ),
            Ok(n) if n > (SyncConstants::GCM_TAG_BITS / 8) as u64
        )
    {
        return Err(invalid("Expected an encrypted sync file"));
    }
    Ok(())
}

impl PluginSyncProvider {
    pub fn new(
        host: Arc<DefaultPluginHostService>,
        provider: HostProvider,
        configuration: Value,
        credential: Option<Value>,
    ) -> Result<Self, TransportError> {
        if provider.kind != "sync"
            || !is_plugin_cloud_provider_id(&provider.provider_id)
            || !netcatty_domain::plugin_sync::valid_sync_configuration(
                &configuration,
                provider.configuration_schema.as_ref(),
            )
            || credential.as_ref().is_some_and(|reference| {
                !netcatty_domain::plugin_sync::valid_durable_reference(reference)
            })
        {
            return Err(invalid("Invalid plugin sync provider"));
        }
        Ok(Self {
            host,
            item: provider,
            configuration,
            credential,
            expected_account: None,
            last: AsyncMutex::new(None),
        })
    }

    /// Reopening a saved connection must never silently switch vaults when
    /// credentials, account defaults or the plugin runtime have changed.
    pub fn with_expected_account(mut self, id: String) -> Self {
        self.expected_account = Some(id);
        self
    }

    async fn session(&self, stop: &CancellationToken) -> Result<PluginSyncSession, TransportError> {
        tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TransportError::Cancelled),
            result = self.host.sync_session(&self.item) => result,
        }
    }

    // Rebind before each operation, like Electron's rebindSession. The session
    // pins one authorized worker across connect, the write and its full re-read.
    async fn open(&self) -> Result<Connected, TransportError> {
        let stop = self.host.provider_changes();
        let session = self.session(&stop).await?;
        let account = session
            .connect(self.configuration.clone(), self.credential.clone(), &stop)
            .await?;
        if self
            .expected_account
            .as_deref()
            .is_some_and(|expected| expected.is_empty() || account["id"].as_str() != Some(expected))
        {
            return Err(TransportError::Auth(
                "Plugin sync account changed. Reconnect the provider.".into(),
            ));
        }
        let capabilities = session.get_capabilities(&stop).await?;
        let identity = serde_json::to_vec(&(
            &self.item.plugin_id,
            &self.item.provider_id,
            &self.configuration,
            &self.credential,
            &account["id"],
            &capabilities["conditionalWrites"],
        ))
        .map_err(|_| invalid("Invalid plugin sync identity"))?;
        Ok(Connected {
            session,
            stop,
            account,
            capabilities,
            target: format!("plugin:{:x}", Sha256::digest(identity)),
        })
    }

    pub async fn connect(&self) -> Result<Value, TransportError> {
        Ok(self.open().await?.account)
    }

    pub async fn disconnect(&self) -> Result<(), TransportError> {
        let mut last = self.last.lock().await;
        *last = None;
        let stop = self.host.provider_changes();
        self.session(&stop).await?.disconnect(&stop).await
    }

    async fn write(
        &self,
        file: &SyncedFile,
        checked: Option<&WebDavCondition>,
    ) -> Result<String, TransportError> {
        check_envelope(file)?;
        let mut last = self.last.lock().await;
        let remote = self.open().await?;
        let caps = &remote.capabilities;
        let max = caps["maxObjectBytes"]
            .as_u64()
            .unwrap_or(u64::MAX)
            .min(PluginSyncSession::MAX_OBJECT_BYTES as u64) as usize;
        if file.payload.len() >= max || caps["maxObjects"].as_u64() == Some(0) {
            return Err(invalid("Encrypted sync file exceeds plugin storage limits"));
        }
        let mut bytes = Vec::with_capacity((file.payload.len() + 1024).min(max));
        serde_json::to_writer(&mut bytes, file)
            .map_err(|_| invalid("Cannot encode encrypted sync file"))?;
        if bytes.len() > max {
            return Err(invalid("Encrypted sync file exceeds plugin storage limits"));
        }
        let condition = checked.or(last.as_ref());
        // For a provider without atomic conditional writes we can still reject
        // changes since the reviewed read. An intervening write after this
        // preflight can only be prevented by the provider's own CAS support.
        let preflight;
        let condition = match condition {
            Some(condition) if remote.conditional() => condition,
            _ => {
                preflight = remote.read().await?.1;
                if condition.is_some_and(|expected| expected != &preflight) {
                    return Err(TransportError::CloudConflict(412));
                }
                &preflight
            }
        };
        let expected = if remote.conditional() {
            Some(remote.revision(condition)?)
        } else {
            None
        };
        let result = remote
            .session
            .write_object(KEY, bytes, expected, false, &remote.stop)
            .await?;
        let mut verified = remote
            .object()
            .await?
            .filter(|object| matches_file(&object.bytes, file))
            .ok_or_else(|| invalid("Plugin sync write verification failed"))?;
        if let Some(revision) = result["revision"].as_str().filter(|s| !s.is_empty()) {
            verified.revision = Some(revision.into());
        }
        *last = Some(remote.condition(Some(&verified)));
        Ok(KEY.into())
    }
}

impl Connected {
    fn conditional(&self) -> bool {
        self.capabilities["conditionalWrites"] == true
    }

    async fn object(&self) -> Result<Option<PluginSyncObject>, TransportError> {
        self.session.read_object(KEY, false, &self.stop).await
    }

    fn condition(&self, object: Option<&PluginSyncObject>) -> WebDavCondition {
        let mut target = self.target.clone();
        let existing = object.map(|obj| {
            if !self.conditional() {
                target.push_str(&format!(":{:x}", Sha256::digest(&obj.bytes)));
            }
            (obj.revision.clone().unwrap_or_default(), obj.bytes.len())
        });
        WebDavCondition::http(target, existing)
    }

    fn revision<'a>(
        &self,
        condition: &'a WebDavCondition,
    ) -> Result<Option<&'a str>, TransportError> {
        if condition.target != self.target || condition.gist_revision.is_some() {
            return Err(TransportError::CloudConflict(412));
        }
        match &condition.existing {
            None => Ok(None),
            Some((revision, _)) if !revision.is_empty() => Ok(Some(revision)),
            Some(_) => Err(invalid(
                "Conditional plugin sync requires a remote revision",
            )),
        }
    }

    async fn read(&self) -> Result<(Option<SyncedFile>, WebDavCondition), TransportError> {
        let object = self.object().await?;
        let file = object
            .as_ref()
            .map(|object| {
                serde_json::from_slice(&object.bytes)
                    .map_err(|_| invalid("Invalid encrypted sync object"))
            })
            .transpose()?;
        Ok((file, self.condition(object.as_ref())))
    }
}

#[async_trait]
impl CloudSyncService for PluginSyncProvider {
    fn provider(&self) -> CloudProviderKind {
        CloudProviderKind::Plugin
    }

    fn plugin_provider_id(&self) -> Option<&str> {
        Some(&self.item.provider_id)
    }

    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError> {
        let remote = self.open().await?;
        let account = remote
            .session
            .get_account(&remote.stop)
            .await?
            .filter(|account| account["id"] == remote.account["id"])
            .ok_or_else(|| invalid("Plugin sync account changed during connection"))?;
        Ok(ProviderAccountInfo {
            provider: self.provider(),
            account_name: ["name", "email", "id"]
                .iter()
                .find_map(|field| account[*field].as_str().filter(|s| !s.is_empty()))
                .map(str::to_owned),
            endpoint: None,
        })
    }

    async fn pull(&self) -> Result<Option<SyncedFile>, TransportError> {
        Ok(self.pull_for_write().await?.0)
    }

    async fn pull_for_write(
        &self,
    ) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        let mut last = self.last.lock().await;
        let (file, condition) = self.open().await?.read().await?;
        *last = Some(condition.clone());
        Ok((file, Some(condition)))
    }

    async fn push_checked(
        &self,
        file: &SyncedFile,
        condition: Option<&WebDavCondition>,
    ) -> Result<String, TransportError> {
        let condition =
            condition.ok_or_else(|| invalid("Read the plugin sync file before writing"))?;
        self.write(file, Some(condition)).await
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError> {
        self.write(file, None).await
    }

    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError> {
        let remote = self.open().await?;
        Ok(remote
            .object()
            .await?
            .into_iter()
            .map(|object| CloudSyncObjectInfo {
                id: KEY.into(),
                name: KEY.into(),
                etag: object.revision,
                size: Some(object.bytes.len() as u64),
                updated_at: None,
            })
            .collect())
    }

    async fn delete(&self, resource_id: &str) -> Result<(), TransportError> {
        if resource_id != KEY {
            return Err(invalid("Invalid plugin sync object key"));
        }
        let mut last = self.last.lock().await;
        let remote = self.open().await?;
        let current = remote.object().await?;
        let condition = remote.condition(current.as_ref());
        if last.as_ref().is_some_and(|expected| expected != &condition) {
            return Err(TransportError::CloudConflict(412));
        }
        if let Some(object) = current {
            let revision = if remote.conditional() {
                remote.revision(&condition)?
            } else {
                object.revision.as_deref()
            };
            remote
                .session
                .delete_object(KEY, revision, &remote.stop)
                .await?;
        }
        *last = Some(remote.condition(None));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
