use super::*;

/// Kept only for the duration of a single explicit Managed Sync file choice.
/// The picker and commit are separated by background parsing and progress UI.
pub(crate) struct ManagedSelection {
    pub(super) path: PathBuf,
    pub(super) canonical: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl ManagedSelection {
    pub(crate) fn read(path: &Path) -> Result<Self, DomainError> {
        if !path.is_absolute() || !fs::symlink_metadata(path).map_err(io_error)?.is_file() {
            return Err(io_error("Select a regular SSH config file"));
        }
        let canonical = path.canonicalize().map_err(io_error)?;
        let bytes = fs::read(&canonical).map_err(io_error)?;
        Ok(Self {
            path: path.to_owned(),
            canonical,
            bytes,
        })
    }

    pub(crate) fn text(&self) -> String {
        decode_config(&self.bytes)
    }

    pub(super) fn verify(&self) -> Result<(), DomainError> {
        if self.path.canonicalize().map_err(io_error)? != self.canonical
            || !fs::symlink_metadata(&self.path)
                .map_err(io_error)?
                .is_file()
            || !fs::symlink_metadata(&self.canonical)
                .map_err(io_error)?
                .is_file()
            || fs::read(&self.canonical).map_err(io_error)? != self.bytes
        {
            return Err(io_error(
                "The selected SSH config changed during import. Select it again.",
            ));
        }
        Ok(())
    }

    /// The local registry alone grants access. Never register a path provided
    /// by the vault: it must be the path just picked, or its canonical spelling.
    pub(super) fn reselect(
        &self,
        payload: &SyncPayload,
        registry: &mut Registry,
        root: &Path,
    ) -> Result<Option<String>, DomainError> {
        let Some(rows) = payload
            .extras
            .get("managedSources")
            .and_then(|v| v.as_array())
        else {
            return Ok(None);
        };
        let mut matches = rows.iter().filter(|r| {
            r["filePath"]
                .as_str()
                .is_some_and(|p| Path::new(p) == self.path || Path::new(p) == self.canonical)
        });
        let Some(row) = matches.next() else {
            return Ok(None);
        };
        let id = row["id"].as_str().unwrap_or_default();
        let group = row["groupName"].as_str().unwrap_or_default();
        if id.is_empty()
            || group.is_empty()
            || row["type"] != "ssh_config"
            || matches.next().is_some()
            || rows.iter().filter(|r| r["id"] == id).count() != 1
        {
            return Err(io_error(
                "The selected file has an invalid or ambiguous managed source.",
            ));
        }
        if registry.contains_key(id) || registry.values().any(|e| e.path == self.canonical) {
            return Err(io_error("This SSH config is already managed"));
        }
        let hosts: Vec<_> = payload
            .hosts
            .iter()
            .filter(|h| h.managed_source_id.as_deref() == Some(id))
            .cloned()
            .collect();
        let text = self.text();
        let projection = serialize_ssh_hosts(&hosts, &payload.hosts)?;
        if hosts.is_empty()
            || projection.trim().is_empty()
            || encode_config(&text, &self.bytes) != self.bytes
            || !netcatty_domain::importers::matches_managed_ssh_projection(&text, &projection)
        {
            return Err(io_error("The SSH config does not match its managed group. No file was changed. Review the file and group before retrying."));
        }
        self.verify()?;
        registry.insert(
            id.into(),
            RegisteredFile {
                path: self.canonical.clone(),
                claim: PathBuf::from(row["filePath"].as_str().unwrap()),
                saved: digest(projection.as_bytes()),
                initial: Some(digest(&self.bytes)),
            },
        );
        save_registry(root, registry)?;
        Ok(Some(group.into()))
    }
}

impl RegisteredFile {
    pub(super) fn verify_target(&self) -> Result<(), DomainError> {
        if self.claim.canonicalize().map_err(io_error)? != self.path
            || !fs::symlink_metadata(&self.claim)
                .map_err(io_error)?
                .is_file()
        {
            return Err(io_error(
                "The managed SSH path no longer points to the selected file.",
            ));
        }
        Ok(())
    }
}
