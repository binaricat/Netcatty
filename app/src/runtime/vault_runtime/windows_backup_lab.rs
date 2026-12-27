use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::process::Stdio;

const BINARY: &str = r"C:\Lab\vault-tests.exe";

fn valid_request(phase: &str, binary: &Path, digest: &str) -> bool {
    matches!(phase, "seed" | "missing" | "wrong" | "restore" | "reopen")
        && binary.as_os_str() == BINARY
        && digest.len() == 64
        && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

fn plain_entry(path: &Path) -> std::io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_attributes() & 0x400 != 0 {
        return Err(std::io::Error::other("unexpected reparse point"));
    }
    Ok(metadata.is_dir())
}

fn check_tree(root: &Path) -> std::io::Result<()> {
    if !plain_entry(root)? {
        return Err(std::io::Error::other("expected a directory"));
    }
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if plain_entry(&path)? {
            check_tree(&path)?;
        }
    }
    Ok(())
}

#[test]
fn lab_rejects_invalid_arguments_without_opening_a_vault() {
    let hash = "a".repeat(64);
    for phase in ["seed", "missing", "wrong", "restore", "reopen"] {
        assert!(valid_request(phase, Path::new(BINARY), &hash));
    }
    for phase in ["", "delete", "seed ", "RESTORE"] {
        assert!(!valid_request(phase, Path::new(BINARY), &hash));
    }
    for path in [
        r"\\server\share\vault-tests.exe",
        r"\\?\C:\Lab\vault-tests.exe",
        r"C:\Lab\..\Lab\vault-tests.exe",
        r"C:\Lab\other.exe",
        r"vault-tests.exe",
        r"D:\Lab\vault-tests.exe",
    ] {
        assert!(!valid_request("seed", Path::new(path), &hash));
    }
    assert!(!valid_request("seed", Path::new(BINARY), &"g".repeat(64)));
    assert!(!valid_request("seed", Path::new(BINARY), "abcd"));
}

#[test]
fn lab_rejects_nested_junction_without_opening_a_vault() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("run");
    let profile = root.join("profile");
    let target = temp.path().join("outside");
    fs::create_dir_all(&profile).unwrap();
    fs::create_dir(&target).unwrap();
    check_tree(&root).unwrap();
    let link = profile.join("credentials");
    assert!(Command::new(r"C:\Windows\System32\cmd.exe")
        .current_dir(temp.path())
        .args([
            "/D",
            "/C",
            "mklink",
            "/J",
            r"run\profile\credentials",
            "outside"
        ])
        .status()
        .unwrap()
        .success());
    assert!(check_tree(&root).is_err());
    assert!(check_tree(&link).is_err());
    fs::remove_dir(link).unwrap();
}

// The ignored test also checks the guest when invoked without the driver.
fn powershell(script: &str) -> Command {
    let mut cmd = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    cmd
}

fn escrow(input: &[u8], protect: bool) -> Vec<u8> {
    let mut child = powershell(concat!(
        include_str!("../../../../scripts/test-lab/windows-backup-guest.ps1"),
        "\nInvoke-LabEscrow"
    ))
    .env("NC_ESCROW", if protect { "seal" } else { "open" })
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success() && !output.stdout.is_empty());
    output.stdout
}

#[test]
#[ignore = "requires scripts/test-lab/windows-backup-dpapi.ps1 in a disposable offline VM"]
fn offline_backup_slots() {
    let id = Uuid::parse_str(&std::env::var("NC_BACKUP_LAB_ID").unwrap()).unwrap();
    let phase = std::env::var("NC_BACKUP_LAB_PHASE").unwrap();
    let digest = std::env::var("NC_BACKUP_LAB_SHA256").unwrap();
    let exe = std::env::current_exe().unwrap();
    assert!(valid_request(&phase, &exe, &digest));
    assert!(powershell(include_str!(
        "../../../../scripts/test-lab/windows-backup-guest.ps1"
    ))
    .status()
    .unwrap()
    .success());
    assert!(plain_entry(Path::new(r"C:\")).unwrap());
    assert!(plain_entry(Path::new(r"C:\Lab")).unwrap());
    assert!(!plain_entry(&exe).unwrap());
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(&exe).unwrap(), &mut hash).unwrap();
    assert_eq!(
        format!("{:x}", hash.finalize()),
        digest.to_ascii_lowercase()
    );
    let root = PathBuf::from(format!(r"C:\Lab\nc-backup-{id}"));
    if phase == "seed" {
        fs::create_dir(&root).unwrap();
    }
    check_tree(&root).unwrap();
    let profile = root.join("profile");
    if phase != "seed" {
        assert!(plain_entry(&profile).unwrap());
    }
    let mut vault = VaultRuntime::open_in_dir(profile.clone(), false).unwrap();
    let slot = LOCAL_BACKUP_KEY_SECRET;
    let sealed = root.join("original.dpapi");
    let stamp = profile.join("local-vault-backup-last-app-version");
    let host = |label: &str| Host {
        id: "fixture".into(),
        hostname: "lab.invalid".into(),
        label: label.into(),
        ..Default::default()
    };
    if phase == "seed" {
        assert!(!vault.ensure_app_version_backup("1.0.0").unwrap());
        vault.upsert_host(host("original")).unwrap();
        assert_eq!(vault.set_local_backup_retention(1).unwrap(), 1);
        let path = vault.create_local_backup("manual").unwrap().unwrap();
        let key = vault.load_secret(slot).unwrap().unwrap();
        fs::write(sealed, escrow(key.as_bytes(), true)).unwrap();
        fs::write(
            root.join("name"),
            path.file_name().unwrap().to_str().unwrap(),
        )
        .unwrap();
        fs::write(root.join("digest"), Sha256::digest(fs::read(path).unwrap())).unwrap();
        vault.upsert_host(host("edited")).unwrap();
        vault.delete_secret(slot).unwrap();
        return;
    }
    let hosts = &vault.snapshot().payload.hosts;
    assert_eq!(hosts.len(), 1);
    if phase == "reopen" {
        assert_eq!(hosts[0].label, "original");
        return;
    }
    assert_eq!(hosts[0].label, "edited");
    let name = fs::read_to_string(root.join("name")).unwrap();
    assert!(
        name.starts_with("backup-")
            && name.ends_with(".json")
            && !name.contains([':', '/', '\\'])
            && !name.chars().any(char::is_control)
    );
    let path = vault.local_backups_dir().join(name);
    let check = |v: &VaultRuntime| {
        assert_eq!(v.local_backup_retention(), 1);
        assert_eq!(v.list_local_backups().unwrap().len(), 1);
        assert_eq!(
            Sha256::digest(fs::read(&path).unwrap()).to_vec(),
            fs::read(root.join("digest")).unwrap()
        );
        assert_eq!(fs::read_to_string(&stamp).unwrap(), "1.0.0");
        assert_eq!(v.snapshot().payload.hosts[0].label, "edited");
    };
    check(&vault);
    if phase == "restore" {
        let original = String::from_utf8(escrow(&fs::read(sealed).unwrap(), false)).unwrap();
        assert!(vault.load_secret(slot).unwrap().unwrap() != original);
        vault.store_secret(slot, &original).unwrap();
        check(&vault);
        vault.restore_local_backup(&path).unwrap();
        assert_eq!(vault.snapshot().payload.hosts[0].label, "original");
        return;
    }
    assert!(matches!(phase.as_str(), "missing" | "wrong"));
    let before = vault.load_secret(slot).unwrap();
    assert_eq!(before.is_none(), phase == "missing");
    assert!(vault.create_local_backup("manual").is_err());
    check(&vault);
    assert!(vault.ensure_app_version_backup("1.1.0").is_err());
    check(&vault);
    assert!(vault.restore_local_backup(&path).is_err());
    check(&vault);
    assert!(vault.load_secret(slot).unwrap() == before);
    if phase == "missing" {
        use netcatty_domain::storage::{encode_backup_key, generate_backup_key};
        vault
            .store_secret(slot, &encode_backup_key(&generate_backup_key()))
            .unwrap();
    }
}
