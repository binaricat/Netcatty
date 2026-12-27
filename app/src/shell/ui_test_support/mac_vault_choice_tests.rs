use super::*;
use crate::mac_vault_choice::{KEEP, SWITCH, accepted};
use netcatty_domain::{DomainError, FileVaultStore, models::Host};
use rfd::MessageDialogResult;
use std::{fs, path::PathBuf, process::Command};

#[::core::prelude::v1::test]
fn mac_vault_source_cold_start() {
    const ROOT: &str = "NETCATTY_TEST_VAULT_CHOICE";
    const STEP: &str = "NETCATTY_TEST_VAULT_STEP";
    if let Some(path) = std::env::var_os(ROOT) {
        let root = PathBuf::from(path);
        let local = root.join("native");
        let step = std::env::var(STEP).unwrap();
        let rows = [(
            "netcatty_hosts_v1",
            r#"[{"id":"electron","label":"Shared","hostname":"shared.invalid"}]"#,
        )];
        let install = matches!(step.as_str(), "direct" | "cancel");
        let mut asked = false;
        let result = FileVaultStore::connect_choice_fixture(
            &root,
            &local,
            install.then_some(&rows[..]),
            || {
                asked = true;
                accepted(match step.as_str() {
                    "cancel" => MessageDialogResult::Custom("Cancel".into()),
                    "dismiss" => MessageDialogResult::Cancel,
                    "keep" => MessageDialogResult::Custom(KEEP.into()),
                    "switch" => MessageDialogResult::Custom(SWITCH.into()),
                    _ => panic!("unexpected choice: {step}"),
                })
            },
        );
        if step == "missing" {
            assert!(matches!(result, Err(DomainError::MissingDesktopProfile)));
            return;
        }
        result.unwrap();
        assert_eq!(
            asked,
            matches!(step.as_str(), "cancel" | "dismiss" | "keep" | "switch")
        );
        let shared = matches!(step.as_str(), "direct" | "switch" | "restart" | "restored");
        assert_eq!(FileVaultStore::desktop_profile_attached(&local), shared);
        let mut vault = VaultRuntime::open_in_dir(local.clone(), true).unwrap();
        if step == "seed" {
            vault
                .upsert_host(Host {
                    id: "native".into(),
                    label: "Local".into(),
                    hostname: "local.invalid".into(),
                    ..Default::default()
                })
                .unwrap();
        }
        assert_eq!(vault.payload().hosts.len(), 1);
        let host = &vault.payload().hosts[0];
        assert_eq!(
            host.hostname,
            if shared {
                "shared.invalid"
            } else {
                "local.invalid"
            }
        );
        let mut test = test_app();
        test.update(|cx| cx.set_global(OfflineHome(local.clone())));
        let (app, _, mut ui) = window_with_vault(&local, test, vault);
        app.background_executor.allow_parking();
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("vault-host-card-native").is_some(), !shared);
        assert_eq!(
            ui.debug_bounds("vault-host-card-electron").is_some(),
            shared
        );
        app.quit();
        return;
    }
    // ACTIVE lives for the process. Exercise the same two profiles across real restarts.
    for steps in [
        &["direct"][..],
        &["seed", "cancel", "dismiss", "keep", "switch"],
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("native")).unwrap();
        fs::write(root.join("fixture-only"), "Netcatty").unwrap();
        let native = root.join("native/vault.json");
        let marker = root.join("native/desktop-selected");
        let run = |step: &str| {
            let before = fs::read(&native).ok();
            let result = Command::new(std::env::current_exe().unwrap())
                .env(ROOT, root)
                .env(STEP, step)
                .arg("mac_vault_source_cold_start")
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "{step}: {result:?}"
            );
            if step != "seed" {
                assert_eq!(fs::read(&native).ok(), before);
            }
            eprintln!("{step}: ok");
        };
        for step in steps {
            run(step);
            assert_eq!(marker.exists(), matches!(*step, "direct" | "switch"));
        }
        run("restart");
        let selected = fs::read(&marker).unwrap();
        let source = root.join("Local Storage");
        let held = root.join("held");
        fs::rename(&source, &held).unwrap();
        run("missing");
        assert_eq!(fs::read(&marker).unwrap(), selected);
        fs::rename(held, source).unwrap();
        run("restored");
    }
}
