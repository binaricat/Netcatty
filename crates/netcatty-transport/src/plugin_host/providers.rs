//! Manifest-discovered extensions. The host owns file selection and commits.
//! Providers receive a bounded sample and a stream, never a host path.
mod authentication;
mod connection;
#[cfg(test)]
mod security_tests;
mod sync;
pub(crate) mod terminal;
mod validation;
pub use sync::{PluginSyncObject, PluginSyncSession};

pub type HostImporter = HostProvider;
use super::{package::invalid, *};
use base64::{engine::general_purpose::STANDARD, Engine};
use netcatty_domain::plugin_permission_panel::declared_permissions;
use parking_lot::Mutex;
use std::io::{Read, Seek};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostProvider {
    pub kind: String,
    pub configuration_schema: Option<Value>,
    pub plugin_id: String,
    pub plugin_name: String,
    pub provider_id: String,
    pub title: String,
    version: String,
    digest: String,
    generation: u64,
}

pub(super) fn check_declarations(m: &Value) -> Result<(), TransportError> {
    let owner = m["id"].as_str().unwrap_or_default();
    let mut ids = HashSet::new();
    let permissions = declared_permissions(&m["permissions"]);
    for row in m["contributes"]["providers"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let id = row["id"].as_str().unwrap_or_default();
        if !placement::owned(owner, id) || !ids.insert(id) {
            return Err(invalid("Invalid or duplicate provider declaration"));
        }
        if row.get("configurationSchema").is_some_and(|schema| {
            !netcatty_domain::plugin_connection::valid_configuration_schema(schema)
        }) {
            return Err(invalid("Invalid provider configuration schema"));
        }
        let kind = row["kind"].as_str().unwrap_or_default();
        let is_browser = m["main"]["browser"].is_string();
        if terminal::is_interceptor_kind(kind) {
            if is_browser {
                return Err(TransportError::Unsupported(
                    "Raw terminal interceptor providers are unsupported for browser plugins".into(),
                ));
            }
            continue;
        }
        if let Some((_, required_permissions)) = provider_kind_permissions(kind) {
            for &permission in required_permissions {
                if !permissions.contains_key(permission) {
                    return Err(invalid(format!("Missing {permission} permission")));
                }
            }
        }
    }
    Ok(())
}

fn provider_kind(kind: &str) -> Option<(&'static str, &'static str)> {
    provider_kind_permissions(kind).map(|(canonical, perms)| (canonical, perms[0]))
}

pub(super) fn provider_kind_permissions(
    kind: &str,
) -> Option<(&'static str, &'static [&'static str])> {
    match kind {
        "importer" => Some(("importer", &["provider.importer"])),
        "connection" => Some(("connection", &["provider.connection"])),
        "authentication" => Some(("authentication", &["provider.authentication"])),
        "sync" => Some(("sync", &["provider.sync"])),
        _ => terminal::TerminalProviderKind::from_browser_kind(kind)
            .map(|tk| (tk.as_str(), tk.required_permissions())),
    }
}

impl DefaultPluginHostService {
    pub fn provider_changes(&self) -> CancellationToken {
        self.invalidated.read().child_token()
    }

    pub fn importers(&self, locale: &str) -> Result<Vec<HostImporter>, TransportError> {
        self.providers("importer", locale)
    }

    pub fn providers(&self, kind: &str, locale: &str) -> Result<Vec<HostProvider>, TransportError> {
        if terminal::is_interceptor_kind(kind) {
            return Err(TransportError::Unsupported(
                "Raw terminal interceptor providers are unsupported for browser plugins".into(),
            ));
        }
        let (kind, _) = provider_kind(kind).ok_or_else(|| invalid("Unsupported provider kind"))?;
        self.list_providers(&[kind], locale)
    }

    /// List enabled browser-allowed terminal providers ordered by `preferred_provider_ids`,
    /// then `(plugin_id, provider_id)`, capped to `MAX_TERMINAL_PROVIDERS_PER_REQUEST`.
    #[allow(dead_code)]
    pub(crate) fn list_terminal_providers(
        &self,
        kind: &str,
        locale: &str,
        preferred_provider_ids: &[String],
    ) -> Result<Vec<HostProvider>, TransportError> {
        let parsed = terminal::TerminalProviderKind::parse(kind)?;
        let mut items = self.list_providers(&[parsed.as_str()], locale)?;
        terminal::sort_providers_by_priority(&mut items, preferred_provider_ids)?;
        items.truncate(terminal::MAX_TERMINAL_PROVIDERS_PER_REQUEST);
        Ok(items)
    }

    pub fn connection_providers(&self, locale: &str) -> Result<Vec<HostProvider>, TransportError> {
        self.list_providers(&["connection", "authentication"], locale)
    }

    fn list_providers(
        &self,
        kinds: &[&str],
        locale: &str,
    ) -> Result<Vec<HostProvider>, TransportError> {
        let (generation, locked) = *self.generation.read();
        if locked {
            return Ok(vec![]);
        }
        let mut items = Vec::new();
        for (s, digest) in store::Store::open(&self.plugins_root)?.list()? {
            if !s.enabled || s.extras.get("runtime") != Some(&json!("browser")) {
                continue;
            }
            let name = s
                .extras
                .get("displayName")
                .and_then(|x| label(x, locale))
                .unwrap_or(&s.name);
            for row in s
                .extras
                .get("declaredProviders")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let kind = row["kind"].as_str().unwrap_or_default();
                if !kinds.contains(&kind) {
                    continue;
                }
                let id = row["id"].as_str().unwrap_or_default();
                if !placement::owned(&s.id, id) {
                    continue;
                }
                items.push(HostProvider {
                    kind: kind.to_owned(),
                    configuration_schema: row.get("configurationSchema").cloned(),
                    plugin_id: s.id.clone(),
                    plugin_name: name.to_owned(),
                    provider_id: id.to_owned(),
                    title: label(&row["label"], locale).unwrap_or(id).to_owned(),
                    version: s.version.clone(),
                    digest: digest.clone(),
                    generation,
                });
            }
        }
        items.sort_by(|a, b| {
            a.title
                .cmp(&b.title)
                .then(a.provider_id.cmp(&b.provider_id))
        });
        Ok(items)
    }

    pub fn importer_current(&self, item: &HostImporter) -> bool {
        *self.generation.read() == (item.generation, false)
    }

    pub fn importer_invalidation(&self, item: &HostImporter) -> Option<CancellationToken> {
        let generation = self.generation.read();
        (*generation == (item.generation, false)).then(|| self.invalidated.read().child_token())
    }

    fn provider_session(
        &self,
        item: &HostProvider,
        expected: &str,
    ) -> Result<qjs::provider::Session, TransportError> {
        let (kind, permission) = provider_kind(expected)
            .filter(|(kind, _)| item.kind == *kind)
            .ok_or_else(|| invalid("Mismatched provider kind"))?;
        let owner = &item.plugin_id;
        if !self.importer_current(item)
            || !store::Store::open(&self.plugins_root)?.active_generation(
                owner,
                &item.version,
                &item.digest,
            )?
        {
            return Err(TransportError::Cancelled);
        }
        let root = self.runtime_root(owner)?;
        if root.file_name().and_then(|x| x.to_str()) != Some(&item.digest) {
            return Err(TransportError::Cancelled);
        }
        let manifest: Value = serde_json::from_slice(&package::read_bounded(
            &root.join("netcatty.plugin.json"),
            1 << 20,
        )?)
        .map_err(invalid)?;
        package::check_view_api(&manifest)?;
        if kind == "sync"
            && !manifest["contributes"]["providers"]
                .as_array()
                .is_some_and(|rows| {
                    rows.iter().any(|row| {
                        row["id"] == item.provider_id
                            && row["kind"] == kind
                            && row.get("configurationSchema") == item.configuration_schema.as_ref()
                    })
                })
        {
            return Err(invalid("Sync provider declaration changed"));
        }
        let guard = self.generation.read();
        if *guard != (item.generation, false) {
            return Err(TransportError::Cancelled);
        }
        self.workers
            .provider_session(owner, root, manifest, &item.provider_id, kind, permission)
    }

    /// Call off the UI thread. Each preview pins one worker across detect and
    /// parse. Dropping the future revokes both streams even for a shared worker.
    pub async fn preview_import(
        &self,
        item: HostImporter,
        path: PathBuf,
        stop: CancellationToken,
        progress: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Result<Vec<Value>, TransportError> {
        let _permit = self
            .command_slots
            .try_acquire()
            .map_err(|_| invalid("Too many pending plugin requests"))?;
        let invalidated = self
            .importer_invalidation(&item)
            .ok_or(TransportError::Cancelled)?;
        if stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let name = path
            .file_name()
            .and_then(|x| x.to_str())
            .filter(|x| x.len() <= 1024)
            .ok_or_else(|| invalid("Invalid file name"))?;
        let (stream, sample) = ImportStream::open(&path, name, progress)?;
        let session = self.provider_session(&item, "importer")?;
        let preview = async {
            validation::detect(&session.invoke("detect", sample, None, &stop).await?)?;
            let op = uuid::Uuid::new_v4();
            let payload = json!({"fileName":name,"operationId":format!("importer:{op}"),
                "inputStreamId":format!("input-{op}"),"outputStreamId":format!("output-{op}"),"windowBytes":262144});
            let streams = Arc::new(Mutex::new(stream));
            let reply = session
                .invoke("parse", payload, Some(streams.clone()), &stop)
                .await?;
            if stop.is_cancelled() || !self.importer_current(&item) {
                return Err(TransportError::Cancelled);
            }
            let stream = Arc::try_unwrap(streams)
                .map_err(|_| invalid("Importer still reading"))?
                .into_inner();
            stream.finish(&reply)
        };
        tokio::select! {
            biased;
            _=invalidated.cancelled()=>Err(TransportError::Cancelled),
            result=preview=>result,
        }
    }
}

struct ImportStream {
    file: std::fs::File,
    length: u64,
    modified: Option<std::time::SystemTime>,
    remaining: u64,
    ended: bool,
    output: validation::Output,
}
impl ImportStream {
    fn open(
        path: &Path,
        name: &str,
        progress: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Result<(Self, Value), TransportError> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let mut file = options.open(path)?;
        let meta = file.metadata()?;
        let length = meta.len();
        if !meta.is_file() || !(1..=validation::MAX_INPUT as u64).contains(&length) {
            return Err(invalid("Invalid importer input file or size"));
        }
        let mut detect = json!({"fileName":name,"sample":{"encoding":"base64","data":""}});
        let max = (validation::SAMPLE - detect.to_string().len()) / 4 * 3;
        let mut bytes = vec![0; max.min(length as usize)];
        file.read_exact(&mut bytes)?;
        file.rewind()?;
        detect["sample"]["data"] = Value::String(STANDARD.encode(bytes));
        Ok((
            Self {
                file,
                length,
                remaining: length,
                modified: meta.modified().ok(),
                ended: false,
                output: validation::Output::new(progress),
            },
            detect,
        ))
    }
    fn unchanged(&self) -> Result<(), TransportError> {
        let meta = self.file.metadata()?;
        if self.length != meta.len() || self.modified != meta.modified().ok() {
            return Err(invalid("File changed during import"));
        }
        Ok(())
    }

    fn finish(self, result: &Value) -> Result<Vec<Value>, TransportError> {
        self.unchanged()?;
        if !self.ended || self.remaining > 0 {
            return Err(invalid("Incomplete import"));
        }
        self.output.finish(result)
    }
}
impl qjs::provider::Streams for ImportStream {
    fn read(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        if self.remaining == 0 {
            return Ok(None);
        }
        let mut chunk = vec![0; self.remaining.min(65536) as usize];
        self.file.read_exact(&mut chunk)?;
        // A file might be replaced in-place during a permission prompt.
        // Check again before disclosing this chunk, including the first one.
        self.unchanged()?;
        self.remaining -= chunk.len() as u64;
        Ok(Some(chunk))
    }
    fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.ended {
            return Err(invalid("Output stream closed"));
        }
        self.output.write(bytes)
    }
    fn end(&mut self) -> Result<(), TransportError> {
        self.ended = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
