use super::*;

pub(super) fn stat_if_present(path: &Path) -> std::io::Result<Option<Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn undo_promotion(
    destination: &Path,
    name: &str,
    entries: &[(String, FileIdentity)],
    copied_sizes: Option<&HashMap<String, u64>>,
    stage_dir: Option<&Path>,
) {
    let mut removable: Vec<(&str, PathBuf, &FileIdentity)> = Vec::new();
    let mut directories: HashSet<&str> = HashSet::from(["."]);
    for (relative, expected) in entries {
        if relative != name && !relative.starts_with(&format!("{name}/")) {
            continue;
        }
        if !directories.contains(posix_dirname(relative)) {
            continue;
        }
        let full = destination.join(relative);
        let Ok(Some(actual_meta)) = stat_if_present(&full) else {
            continue;
        };
        let actual = FileIdentity::from_meta(&actual_meta);
        if !actual.same_inode(expected) {
            continue;
        }
        if actual.is_dir {
            directories.insert(relative.as_str());
        } else if actual.mtime != expected.mtime || actual.size != expected.size {
            continue;
        }
        removable.push((relative.as_str(), full, expected));
    }

    for (relative, full, expected) in removable.into_iter().rev() {
        let Ok(Some(actual_meta)) = stat_if_present(&full) else {
            continue;
        };
        let actual = FileIdentity::from_meta(&actual_meta);
        if !actual.same_inode(expected) {
            continue;
        }
        if actual.is_dir {
            let _ = std::fs::remove_dir(&full);
        } else if actual.mtime == expected.mtime && actual.size == expected.size {
            let can_remove = match (copied_sizes, stage_dir) {
                (Some(sizes), Some(stage)) if actual.is_file => {
                    verify_copied_prefix(&full, &stage.join(relative), sizes.get(relative).copied(), &actual)
                }
                _ => true,
            };
            if can_remove {
                let _ = std::fs::remove_file(&full);
            }
        }
    }
}

pub(super) fn verify_copied_prefix(
    target_path: &Path,
    source_path: &Path,
    expected_len: Option<u64>,
    expected_id: &FileIdentity,
) -> bool {
    let Some(length) = expected_len else {
        return false;
    };
    if expected_id.size != length {
        return false;
    }
    let mut target_opts = OpenOptions::new();
    target_opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        target_opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let Ok(mut target) = target_opts.open(target_path) else {
        return false;
    };
    let Ok(before_meta) = target.metadata() else {
        return false;
    };
    let before = FileIdentity::from_meta(&before_meta);
    if !before.same_inode(expected_id) || before.size != length || before.mtime != expected_id.mtime {
        return false;
    }
    let Ok(mut source) = File::open(source_path) else {
        return false;
    };
    let mut expected_buf = vec![0u8; 64 * 1024];
    let mut observed_buf = vec![0u8; 64 * 1024];
    let mut remaining = length;
    while remaining > 0 {
        let chunk = (remaining as usize).min(expected_buf.len());
        if source.read_exact(&mut expected_buf[..chunk]).is_err()
            || target.read_exact(&mut observed_buf[..chunk]).is_err()
            || expected_buf[..chunk] != observed_buf[..chunk]
        {
            return false;
        }
        remaining -= chunk as u64;
    }
    let Ok(after_meta) = target.metadata() else {
        return false;
    };
    let after = FileIdentity::from_meta(&after_meta);
    let Ok(Some(cur_meta)) = stat_if_present(target_path) else {
        return false;
    };
    let current = FileIdentity::from_meta(&cur_meta);
    current.same_inode(&before)
        && current.size == length
        && current.mtime == before.mtime
        && after.size == length
        && after.mtime == before.mtime
}

/// Publish validated staged entries into `destination_dir` atomically
/// (`packedDownload.cjs:365-531`).
pub async fn publish_packed_archive(
    stage_dir: &Path,
    destination_dir: &Path,
    selected_names: &[String],
    manifest: Option<PackedStagedManifest>,
    cancel: CancellationToken,
) -> Result<PackedPublishOutcome, TransportError> {
    let stage = stage_dir.to_path_buf();
    let dest = destination_dir.to_path_buf();
    let names = selected_names.to_vec();
    tokio::task::spawn_blocking(move || {
        publish_packed_archive_sync(&stage, &dest, &names, manifest, &cancel)
    })
    .await
    .map_err(|e| TransportError::Io(e.to_string()))?
}

pub(super) fn is_conflict_errno(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::AlreadyExists || err.raw_os_error() == Some(39) // ENOTEMPTY on Linux; macOS 66 handled below
        || matches!(err.raw_os_error(), Some(66 | 17))
}

pub(super) fn is_unsupported_publish_errno(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::Unsupported
        || matches!(err.raw_os_error(), Some(18 | 45 | 95 | 38)) // EXDEV / EOPNOTSUPP / ENOTSUP / ENOSYS
}

pub(super) fn publish_packed_archive_sync(
    stage_dir: &Path,
    destination_dir: &Path,
    names: &[String],
    manifest: Option<PackedStagedManifest>,
    cancel: &CancellationToken,
) -> Result<PackedPublishOutcome, TransportError> {
    let dest_meta = std::fs::symlink_metadata(destination_dir)?;
    let stage_meta = std::fs::symlink_metadata(stage_dir)?;
    let same_dev = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            stage_meta.dev() == dest_meta.dev()
        }
        #[cfg(not(unix))]
        {
            let _ = (&dest_meta, &stage_meta);
            false
        }
    };

    if !same_dev {
        return publish_across_filesystems_sync(stage_dir, destination_dir, names, cancel);
    }

    struct ReservedRoot<'a> {
        from: PathBuf,
        to: PathBuf,
        name: &'a str,
        directory: bool,
        reserved: FileIdentity,
        promoted: bool,
    }

    let mut published: Vec<ReservedRoot<'_>> = Vec::new();
    let result: std::io::Result<()> = (|| {
        for name in names {
            if cancel.is_cancelled() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "cancelled",
                ));
            }
            let from = stage_dir.join(name);
            let to = destination_dir.join(name);
            let src_meta = std::fs::symlink_metadata(&from)?;
            if src_meta.is_dir() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    std::fs::DirBuilder::new().mode(0o700).create(&to)?;
                }
                #[cfg(not(unix))]
                std::fs::create_dir(&to)?;
                let reserved = FileIdentity::from_meta(&std::fs::symlink_metadata(&to)?);
                published.push(ReservedRoot {
                    from,
                    to,
                    name,
                    directory: true,
                    reserved,
                    promoted: false,
                });
            } else {
                std::fs::hard_link(&from, &to)?;
                published.push(ReservedRoot {
                    from,
                    to,
                    name,
                    directory: false,
                    reserved: FileIdentity::from_meta(&src_meta),
                    promoted: false,
                });
            }
        }
        if cancel.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        for item in published.iter_mut().filter(|i| i.directory) {
            let actual = FileIdentity::from_meta(&std::fs::symlink_metadata(&item.to)?);
            if !actual.same_inode(&item.reserved) {
                return Err(std::io::Error::other(
                    "Download target changed before publication",
                ));
            }
            std::fs::rename(&item.from, &item.to)?;
            item.promoted = true;
        }
        Ok(())
    })();

    match result {
        Ok(()) => Ok(PackedPublishOutcome::Completed),
        Err(err) => {
            let manifest_entries = manifest.as_ref().map(|m| m.entries.as_slice()).unwrap_or(&[]);
            for item in published.iter().rev() {
                if item.promoted {
                    undo_promotion(destination_dir, item.name, manifest_entries, None, None);
                } else if let Ok(Some(actual_meta)) = stat_if_present(&item.to) {
                    let actual = FileIdentity::from_meta(&actual_meta);
                    if actual.same_inode(&item.reserved) {
                        if item.directory {
                            let _ = std::fs::remove_dir(&item.to);
                        } else if actual.size == item.reserved.size
                            && actual.mtime == item.reserved.mtime
                        {
                            let _ = std::fs::remove_file(&item.to);
                        }
                    }
                }
            }
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if is_conflict_errno(&err) {
                return Ok(PackedPublishOutcome::Conflict);
            }
            if is_unsupported_publish_errno(&err) {
                return Ok(PackedPublishOutcome::Unsupported);
            }
            Err(err.into())
        }
    }
}

// write_all hides a successfully written prefix if the next write fails.
// Rollback may remove a partial file only when its exact prefix is ours.
pub(super) fn write_tracked_chunk(
    file: &mut impl Write,
    mut bytes: &[u8],
    copied: &mut u64,
    cancel: &CancellationToken,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    while !bytes.is_empty() {
        if cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Interrupted, "cancelled"));
        }
        match file.write(bytes) {
            Ok(0) => return Err(Error::new(ErrorKind::WriteZero, "Unable to write packed download")),
            Ok(n) => {
                *copied += n as u64;
                bytes = &bytes[n..];
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) fn publish_across_filesystems_sync(
    stage_dir: &Path,
    destination_dir: &Path,
    names: &[String],
    cancel: &CancellationToken,
) -> Result<PackedPublishOutcome, TransportError> {
    let dest_identity = FileIdentity::from_meta(&std::fs::symlink_metadata(destination_dir)?);
    let mut installed_vec: Vec<(String, FileIdentity)> = Vec::new();
    let mut installed_map: HashMap<String, FileIdentity> = HashMap::new();
    let mut reserved_files: HashMap<String, File> = HashMap::new();
    let mut copied_sizes: HashMap<String, u64> = HashMap::new();

    let verify_parent =
        |relative: &str, installed_map: &HashMap<String, FileIdentity>| -> std::io::Result<()> {
            let mut parent = posix_dirname(relative);
            while parent != "." {
                let expected = installed_map.get(parent);
                let actual = stat_if_present(&destination_dir.join(parent))?
                    .map(|m| FileIdentity::from_meta(&m));
                if !expected.zip(actual).is_some_and(|(e, a)| {
                    e.is_dir && a.is_dir && a.same_inode(e)
                }) {
                    return Err(std::io::Error::other(
                        "Download target changed during publication",
                    ));
                }
                parent = posix_dirname(parent);
            }
            let current_dest = stat_if_present(destination_dir)?
                .map(|m| FileIdentity::from_meta(&m));
            if !current_dest.is_some_and(|a| a.same_inode(&dest_identity)) {
                return Err(std::io::Error::other(
                    "Download destination changed during publication",
                ));
            }
            Ok(())
        };

    let create_entry = |relative: &str,
                        source_meta: &Metadata,
                        installed_vec: &mut Vec<(String, FileIdentity)>,
                        installed_map: &mut HashMap<String, FileIdentity>,
                        reserved_files: &mut HashMap<String, File>,
                        copied_sizes: &mut HashMap<String, u64>|
     -> std::io::Result<()> {
        if cancel.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        verify_parent(relative, installed_map)?;
        let to = destination_dir.join(relative);
        if source_meta.is_dir() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new().mode(0o700).create(&to)?;
            }
            #[cfg(not(unix))]
            std::fs::create_dir(&to)?;
            let id = FileIdentity::from_meta(&std::fs::symlink_metadata(&to)?);
            installed_map.insert(relative.to_string(), id);
            installed_vec.push((relative.to_string(), id));
        } else if source_meta.file_type().is_symlink() {
            #[cfg(unix)]
            {
                let link_target = std::fs::read_link(stage_dir.join(relative))?;
                std::os::unix::fs::symlink(link_target, &to)?;
                let id = FileIdentity::from_meta(&std::fs::symlink_metadata(&to)?);
                installed_map.insert(relative.to_string(), id);
                installed_vec.push((relative.to_string(), id));
            }
            #[cfg(not(unix))]
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "Cross-filesystem symlinks unsupported",
                ));
            }
        } else if source_meta.is_file() {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
                opts.mode(source_meta.mode() & 0o777);
            }
            let handle = opts.open(&to)?;
            let id = FileIdentity::from_meta(&handle.metadata()?);
            installed_map.insert(relative.to_string(), id);
            installed_vec.push((relative.to_string(), id));
            reserved_files.insert(relative.to_string(), handle);
            copied_sizes.insert(relative.to_string(), 0);
        } else {
            return Err(std::io::Error::other("Unsupported staged file type"));
        }
        Ok(())
    };

    #[allow(clippy::too_many_arguments)]
    pub(super) fn copy_recursive(
        stage_dir: &Path,
        destination_dir: &Path,
        relative: &str,
        already_reserved: bool,
        cancel: &CancellationToken,
        verify_parent: &dyn Fn(&str, &HashMap<String, FileIdentity>) -> std::io::Result<()>,
        create_entry: &dyn Fn(
            &str,
            &Metadata,
            &mut Vec<(String, FileIdentity)>,
            &mut HashMap<String, FileIdentity>,
            &mut HashMap<String, File>,
            &mut HashMap<String, u64>,
        ) -> std::io::Result<()>,
        installed_vec: &mut Vec<(String, FileIdentity)>,
        installed_map: &mut HashMap<String, FileIdentity>,
        reserved_files: &mut HashMap<String, File>,
        copied_sizes: &mut HashMap<String, u64>,
    ) -> std::io::Result<()> {
        if cancel.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        verify_parent(relative, installed_map)?;
        let from = stage_dir.join(relative);
        let to = destination_dir.join(relative);
        let source_meta = std::fs::symlink_metadata(&from)?;
        if !already_reserved {
            create_entry(
                relative,
                &source_meta,
                installed_vec,
                installed_map,
                reserved_files,
                copied_sizes,
            )?;
        }
        let actual_to = stat_if_present(&to)?.map(|m| FileIdentity::from_meta(&m));
        if !actual_to
            .zip(installed_map.get(relative).copied())
            .is_some_and(|(a, e)| a.same_inode(&e))
        {
            return Err(std::io::Error::other(
                "Download target changed during publication",
            ));
        }
        if source_meta.is_dir() {
            for child in std::fs::read_dir(&from)? {
                let child = child?;
                let name = child.file_name().to_string_lossy().into_owned();
                copy_recursive(
                    stage_dir,
                    destination_dir,
                    &format!("{relative}/{name}"),
                    false,
                    cancel,
                    verify_parent,
                    create_entry,
                    installed_vec,
                    installed_map,
                    reserved_files,
                    copied_sizes,
                )?;
            }
        } else if source_meta.is_file() {
            let mut handle = reserved_files
                .remove(relative)
                .ok_or_else(|| std::io::Error::other("Missing reserved file handle"))?;
            let copy_res: std::io::Result<()> = (|| {
                let copied = copied_sizes.get_mut(relative)
                    .ok_or_else(|| std::io::Error::other("Missing reserved file size"))?;
                let mut src = File::open(&from)?;
                let mut buf = [0u8; 64 * 1024];
                loop {
                    if cancel.is_cancelled() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "cancelled",
                        ));
                    }
                    let n = src.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    write_tracked_chunk(&mut handle, &buf[..n], copied, cancel)?;
                }
                handle.flush()?;
                if let Ok(mtime) = source_meta.modified() {
                    let mut times = std::fs::FileTimes::new().set_modified(mtime);
                    if let Ok(atime) = source_meta.accessed() {
                        times = times.set_accessed(atime);
                    }
                    let _ = handle.set_times(times);
                }
                Ok(())
            })();
            let final_id = FileIdentity::from_meta(&handle.metadata()?);
            installed_map.insert(relative.to_string(), final_id);
            drop(handle);
            copy_res?;
            let after_to = stat_if_present(&to)?.map(|m| FileIdentity::from_meta(&m));
            if !after_to.is_some_and(|a| a.same_inode(&final_id)) {
                return Err(std::io::Error::other(
                    "Download target changed during publication",
                ));
            }
        }
        Ok(())
    }

    let op_res: std::io::Result<()> = (|| {
        for name in names {
            let src_meta = std::fs::symlink_metadata(stage_dir.join(name))?;
            create_entry(
                name,
                &src_meta,
                &mut installed_vec,
                &mut installed_map,
                &mut reserved_files,
                &mut copied_sizes,
            )?;
        }
        for name in names {
            copy_recursive(
                stage_dir,
                destination_dir,
                name,
                true,
                cancel,
                &verify_parent,
                &create_entry,
                &mut installed_vec,
                &mut installed_map,
                &mut reserved_files,
                &mut copied_sizes,
            )?;
        }
        if cancel.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        Ok(())
    })();

    match op_res {
        Ok(()) => Ok(PackedPublishOutcome::Completed),
        Err(err) => {
            for (relative, handle) in reserved_files.drain() {
                if let Ok(meta) = handle.metadata() {
                    let id = FileIdentity::from_meta(&meta);
                    installed_map.insert(relative, id);
                }
                drop(handle);
            }
            // Refresh rollback identities once, without scanning all previous
            // entries after each successful file in a large tree.
            for (relative, id) in &mut installed_vec {
                *id = installed_map[relative.as_str()];
            }
            for name in names.iter().rev() {
                undo_promotion(
                    destination_dir,
                    name,
                    &installed_vec,
                    Some(&copied_sizes),
                    Some(stage_dir),
                );
            }
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if is_conflict_errno(&err) {
                return Ok(PackedPublishOutcome::Conflict);
            }
            if is_unsupported_publish_errno(&err) {
                return Ok(PackedPublishOutcome::Unsupported);
            }
            Err(err.into())
        }
    }
}

