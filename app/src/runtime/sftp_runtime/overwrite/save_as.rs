//! Native Save As has no conflict dialog after the picker. Keep the confirmed
//! destination intact until publication, including on cold retry.
use super::*;
use std::fs::File;
mod publication;
pub(in crate::runtime::sftp_runtime) use publication::reconcile;

#[derive(Clone)]
pub(super) struct SaveAs {
    pub(super) logical: String,
    file: Arc<File>,
    nonce: String,
    staged: PathBuf,
}

fn changed() -> TransportError {
    TransportError::Io(
        "The download destination or partial file changed. Choose Save As again.".into(),
    )
}

fn physical(path: &str) -> Result<PathBuf, TransportError> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(changed());
    }
    match path.symlink_metadata() {
        Ok(_) => Ok(path.canonicalize()?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(path
            .parent()
            .ok_or_else(changed)?
            .canonicalize()?
            .join(path.file_name().ok_or_else(changed)?)),
        Err(e) => Err(e.into()),
    }
}

fn path_string(path: &Path) -> Result<String, TransportError> {
    path.to_str().map(str::to_owned).ok_or_else(changed)
}

impl SaveAs {
    fn open(
        logical: &str,
        target: &Path,
        prior: Option<&str>,
    ) -> Result<(Self, String, Option<LocalIdentity>), TransportError> {
        let nonce = match prior {
            None => uuid::Uuid::new_v4().simple().to_string(),
            Some(id) => {
                let nonce = id
                    .strip_prefix("saveas-v2-")
                    .and_then(|v| v.split_once('-'))
                    .ok_or_else(changed)?
                    .0;
                if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(changed());
                }
                nonce.to_string()
            }
        };
        let staged = target.with_file_name(format!(".netcatty-download-{nonce}.part"));
        if prior.is_some() {
            LocalIdentity::capture(&staged)?;
        }
        let mut opts = File::options();
        opts.read(true).write(true).create_new(prior.is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = Arc::new(opts.open(&staged)?);
        let save = Self {
            logical: logical.into(),
            file,
            nonce,
            staged,
        };
        match save.identity(target) {
            Ok((id, original)) if prior.is_none_or(|old| old == id) => Ok((save, id, original)),
            _ => {
                if prior.is_none() {
                    save.discard();
                }
                Err(changed())
            }
        }
    }

    // The opaque task ID survives the transfer-center JSON round trip. Bind it
    // to both names, the *original* identity and the partial's stable file ID.
    // Its length and mtime may legitimately advance between progress events.
    fn identity(&self, target: &Path) -> Result<(String, Option<LocalIdentity>), TransportError> {
        if physical(&self.logical)? != target {
            return Err(changed());
        }
        let original = match LocalIdentity::capture(target) {
            Ok(meta) => Some(meta),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let key = LocalIdentity::stage_key(&self.file, &self.staged)?;
        let bytes =
            serde_json::to_vec(&(&self.logical, target, &original, key)).map_err(|_| changed())?;
        Ok((
            format!("saveas-v2-{}-{:x}", self.nonce, Sha256::digest(bytes)),
            original,
        ))
    }

    pub(super) fn check_destination(&self, expected: &str) -> Result<(), TransportError> {
        if physical(&self.logical)? != Path::new(expected) {
            return Err(changed());
        }
        self.check_stage()
    }
    pub(super) fn check_stage(&self) -> Result<(), TransportError> {
        LocalIdentity::stage_key(&self.file, &self.staged)?;
        Ok(())
    }
    pub(super) async fn flush_and_verify(
        &self,
        id: &str,
        modified_ms: Option<i64>,
        mode: Option<u32>,
    ) -> Result<(), TransportError> {
        let save = self.clone();
        let expected = id.to_string();
        tokio::task::spawn_blocking(move || {
            if save.identity(&physical(&save.logical)?)?.0 != expected {
                return Err(changed());
            }
            if let Some(time) = modified_ms.filter(|v| *v > 0).and_then(|ms| {
                std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_millis(ms as u64))
            }) {
                let _ = save.file.set_modified(time);
            }
            #[cfg(unix)]
            if let Some(mode) = mode {
                use std::os::unix::fs::PermissionsExt;
                save.file
                    .set_permissions(std::fs::Permissions::from_mode(mode & 0o7777))?;
            }
            #[cfg(not(unix))]
            let _ = mode;
            save.file.sync_all()?;
            Ok(())
        })
        .await
        .map_err(|e| TransportError::Io(e.to_string()))?
    }

    fn discard(&self) {
        if LocalIdentity::stage_key(&self.file, &self.staged).is_ok() {
            let _ = std::fs::remove_file(&self.staged);
        }
    }
}

pub(in crate::runtime::sftp_runtime) fn discard_interrupted(id: &str, target: &str) {
    if let Ok(path) = physical(target) {
        if let Ok((save, ..)) = SaveAs::open(target, &path, Some(id)) {
            save.discard();
        }
    }
}

impl Replacement {
    pub(in crate::runtime::sftp_runtime) fn save_as_file(&self) -> Option<Arc<File>> {
        self.save_as.as_ref().map(|save| save.file.clone())
    }
}

impl LiveSftpController {
    pub(crate) async fn save_as_download(
        &self,
        source_fs: &str,
        source_path: &str,
        target: &str,
        label: &str,
        resume: Option<(&str, Option<&TransferCheckpoint>)>,
    ) -> Result<TransferProgress, TransportError> {
        let local = self.session(LOCAL_FS_KEY)?;
        let path = physical(target)?;
        let final_path = path_string(&path)?;
        let key = format!(
            "overwrite:{}:{}",
            self.endpoint_identity(LOCAL_FS_KEY),
            final_path
        );
        let _destination = DestinationGuard::acquire(key.clone())?;
        let _guard = self
            .history
            .as_ref()
            .map(|h| h.acquire_task(&key))
            .transpose()?;
        let (save, id, local_original) = SaveAs::open(target, &path, resume.map(|r| r.0))?;
        let result = async {
            if source_fs == LOCAL_FS_KEY {
                let source = LocalIdentity::capture(&Path::new(source_path).canonicalize()?)?;
                if local_original.as_ref() == Some(&source) {
                    return Err(TransportError::Protocol(
                        "Source and destination are the same file".into(),
                    ));
                }
            }
            let original = if local_original.is_some() {
                Some(local.lstat(&final_path).await?)
            } else {
                None
            };
            let mut checkpoint = resume.and_then(|(_, cp)| cp).cloned();
            if let Some(cp) = &mut checkpoint {
                let length = save.file.metadata()?.len();
                if cp.dest_path != target {
                    return Err(changed());
                }
                // A crash can leave more or fewer bytes than in the last event.
                // The transport re-reads the entire prefix before appending.
                cp.offset = length;
            }
            let plan = Replacement {
                directory_stage: None,
                id: id.clone(),
                source_label: label.into(),
                target_label: "Local".into(),
                save_as: Some(save.clone()),
                destination: ReplacementTarget {
                    state: Default::default(),
                    staged: path_string(&save.staged)?,
                    backup: path_string(
                        &path.with_file_name(format!(".netcatty-backup-{}.bak", save.nonce)),
                    )?,
                    final_path,
                    original,
                    local_original,
                    directory: false,
                    unlink_before_replace: false,
                },
                children: Default::default(),
            };
            self.transfer_file_in_folder(
                id.clone(),
                source_fs,
                LOCAL_FS_KEY,
                source_path,
                &plan.destination.staged,
                label,
                "Local",
                checkpoint.as_ref().filter(|cp| cp.offset > 0),
                None,
                None,
                Some(&plan),
            )
            .await
        }
        .await;
        if (matches!(result, Err(TransportError::Cancelled)) && !self.window_closed.is_cancelled())
            || (result.is_err()
                && resume.is_none()
                && !self.active_transfers.read().contains_key(&id))
        {
            save.discard();
        }
        result
    }
}
