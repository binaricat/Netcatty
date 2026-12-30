//! Extract the signed macOS distribution without treating ZIP-provided links
//! as filesystem destinations. Only the Squirrel framework's fixed aliases
//! are supported; the enclosing installer still verifies the whole bundle.
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, Read, Seek},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

const FRAMEWORK: &str = "Netcatty.app/Contents/Frameworks/Squirrel.framework";
const ALIASES: [(&str, &str, &str, bool); 3] = [
    ("Versions/Current", "A", "Versions/A", true),
    (
        "Resources",
        "Versions/Current/Resources",
        "Versions/A/Resources",
        true,
    ),
    (
        "Squirrel",
        "Versions/Current/Squirrel",
        "Versions/A/Squirrel",
        false,
    ),
];
const MAX_SIZE: u64 = 4 << 30;

fn unsafe_archive() -> io::Error {
    io::Error::other("Unsafe GPUI archive")
}

struct Item {
    index: usize,
    path: PathBuf,
    directory: bool,
    size: u64,
    mode: u32,
}

pub(super) fn extract<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, root: &Path) -> io::Result<()> {
    if zip.len() > 100_000 {
        return Err(unsafe_archive());
    }
    let framework = Path::new(FRAMEWORK);
    let alias_paths = ALIASES.map(|(name, _, _, _)| framework.join(name));
    let alias_keys = alias_paths
        .each_ref()
        .map(|p| p.to_string_lossy().to_ascii_lowercase());
    let mut aliases = [false; 3];
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut total = 0u64;

    // Preflight every path, including aliases, before writing any entry.
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(io::Error::other)?;
        let is_link = entry.is_symlink();
        let directory = entry.is_dir();
        let name = entry.name().strip_suffix('/').unwrap_or(entry.name());
        if name.contains(['\\', '\0'])
            || name
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
            || (entry.name().ends_with('/') != directory)
            || entry.enclosed_name().as_deref() != Some(Path::new(name))
            || !Path::new(name).starts_with("Netcatty.app")
            || (name == "Netcatty.app" && !directory)
        {
            return Err(unsafe_archive());
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            return Err(unsafe_archive());
        }
        total = total.checked_add(entry.size()).ok_or_else(unsafe_archive)?;
        if total > MAX_SIZE {
            return Err(unsafe_archive());
        }
        let mode = entry
            .unix_mode()
            .unwrap_or(if directory { 0o755 } else { 0o644 });
        let kind = mode & 0o170000;
        let expected = if is_link {
            0o120000
        } else if directory {
            0o040000
        } else {
            0o100000
        };
        if (kind != 0 && kind != expected) || (mode & 0o7000 != 0) {
            return Err(unsafe_archive());
        }
        if is_link {
            let alias = alias_paths
                .iter()
                .position(|p| p == Path::new(name))
                .ok_or_else(unsafe_archive)?;
            let target = ALIASES[alias].1.as_bytes();
            if entry.size() != target.len() as u64 {
                return Err(unsafe_archive());
            }
            let mut actual = Vec::new();
            (&mut entry)
                .take(target.len() as u64 + 1)
                .read_to_end(&mut actual)?;
            if actual != target {
                return Err(unsafe_archive());
            }
            aliases[alias] = true;
            continue;
        }
        // No regular entry may occupy an alias or descend through one.
        if alias_keys.iter().any(|alias| {
            key == *alias
                || key
                    .strip_prefix(alias)
                    .is_some_and(|rest| rest.starts_with('/'))
        }) {
            return Err(unsafe_archive());
        }
        if directory && entry.size() != 0 {
            return Err(unsafe_archive());
        }
        items.push(Item {
            index,
            path: PathBuf::from(name),
            directory,
            size: entry.size(),
            mode,
        });
    }
    if aliases.iter().any(|present| *present) && !aliases.iter().all(|present| *present) {
        return Err(unsafe_archive());
    }

    // Root is a caller-owned, newly-created private directory. Never create
    // links until all paths and regular files have been materialized.
    for item in &items {
        let path = root.join(&item.path);
        if item.directory {
            fs::create_dir_all(&path)?;
        } else {
            fs::create_dir_all(path.parent().ok_or_else(unsafe_archive)?)?;
            let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
            let entry = zip.by_index(item.index).map_err(io::Error::other)?;
            if io::copy(&mut entry.take(item.size + 1), &mut file)? != item.size {
                return Err(unsafe_archive());
            }
            file.set_permissions(fs::Permissions::from_mode(item.mode & 0o777))?;
        }
    }

    if aliases[0] {
        for (_, _, real, directory) in ALIASES {
            let target = root.join(framework).join(real);
            let metadata = target.symlink_metadata().map_err(|_| unsafe_archive())?;
            if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
                return Err(unsafe_archive());
            }
        }
        for (alias, relative, real, _) in ALIASES {
            let alias = root.join(framework).join(alias);
            let target = root.join(framework).join(real);
            symlink(relative, &alias).map_err(|_| unsafe_archive())?;
            if alias.canonicalize()? != target.canonicalize()? {
                return Err(unsafe_archive());
            }
        }
    }
    // Preserve explicit directory modes only after all children exist.
    for item in items.iter().rev().filter(|item| item.directory) {
        fs::set_permissions(
            root.join(&item.path),
            fs::Permissions::from_mode(item.mode & 0o777),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn fixture(links: &[(&str, &str)], files: &[&str]) -> zip::ZipArchive<Cursor<Vec<u8>>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().unix_permissions(0o755);
        // Intentionally list links before regular files.
        for (name, target) in links {
            writer.add_symlink(*name, *target, opts).unwrap();
        }
        for name in files {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(b"payload").unwrap();
        }
        zip::ZipArchive::new(writer.finish().unwrap()).unwrap()
    }

    const LINKS: [(&str, &str); 3] = [
        (
            "Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/Current",
            "A",
        ),
        (
            "Netcatty.app/Contents/Frameworks/Squirrel.framework/Resources",
            "Versions/Current/Resources",
        ),
        (
            "Netcatty.app/Contents/Frameworks/Squirrel.framework/Squirrel",
            "Versions/Current/Squirrel",
        ),
    ];
    const FILES: [&str; 2] = [
        "Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Squirrel",
        "Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt",
    ];

    #[test]
    fn accepts_only_complete_framework_aliases_after_files() {
        let stage = tempfile::tempdir().unwrap();
        extract(&mut fixture(&LINKS, &FILES), stage.path()).unwrap();
        for (name, target) in LINKS {
            assert_eq!(
                fs::read_link(stage.path().join(name)).unwrap(),
                Path::new(target)
            );
        }
        let helper = stage.path().join(FRAMEWORK).join("Resources/ShipIt");
        assert_eq!(fs::read(&helper).unwrap(), b"payload");
        assert_eq!(
            helper.metadata().unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[test]
    fn accepts_symlink_free_bundle() {
        let stage = tempfile::tempdir().unwrap();
        extract(&mut fixture(&[], &FILES), stage.path()).unwrap();
        assert_eq!(fs::read(stage.path().join(FILES[0])).unwrap(), b"payload");
    }

    #[test]
    fn rejects_unapproved_partial_and_altered_aliases() {
        let stage = tempfile::tempdir().unwrap();
        for links in [
            vec![LINKS[0]],
            vec![("Netcatty.app/evil", "/tmp")],
            vec![(LINKS[0].0, "/"), LINKS[1], LINKS[2]],
            vec![(LINKS[0].0, ".."), LINKS[1], LINKS[2]],
            vec![LINKS[0], LINKS[1], (LINKS[2].0, "Versions/Current/ShipIt")],
        ] {
            assert!(extract(&mut fixture(&links, &FILES), stage.path()).is_err());
            assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn rejects_files_through_aliases_and_missing_real_targets() {
        let stage = tempfile::tempdir().unwrap();
        for bad in [
            "Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/Current/evil",
            "Netcatty.app/Contents/Frameworks/Squirrel.framework/resources/evil",
        ] {
            let files = [FILES[0], FILES[1], bad];
            assert!(extract(&mut fixture(&LINKS, &files), stage.path()).is_err());
            assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
        }
        assert!(extract(&mut fixture(&LINKS, &FILES[..1]), stage.path()).is_err());
        assert!(!stage.path().join(LINKS[0].0).exists());
    }

    #[test]
    fn rejects_traversal_and_case_collisions_before_writing() {
        let stage = tempfile::tempdir().unwrap();
        for names in [
            vec!["Netcatty.app/../escape"],
            vec!["Netcatty.app/./escape"],
            vec!["Netcatty.app//escape"],
            vec!["Netcatty.app/Contents\\escape"],
            vec!["other/escape"],
            vec!["Netcatty.app/a", "Netcatty.app/A"],
        ] {
            assert!(extract(&mut fixture(&[], &names), stage.path()).is_err());
            assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
        }
    }
}
