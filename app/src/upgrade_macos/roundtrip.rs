use super::*;
use netcatty_domain::{FileVaultStore, VaultStore};
use std::process::Command;

const MODE: &str = "NC_MAC_ROUNDTRIP_WORKER";

fn native(base: &Path, mode: &str) {
    let store =
        FileVaultStore::desktop_fixture(&base.join("netcatty"), base.join("netcatty-gpui"), true)
            .unwrap();
    let mut data = store.load_snapshot().unwrap();
    let report = data.desktop_history_import.as_ref();
    let skipped = report.map_or(0, |r| r.skipped_chats);
    let chats = data.payload.ai_sessions.as_mut().unwrap();
    assert_eq!((chats.len(), skipped), (1, 0), "(imported, skipped)");
    assert!(report.is_none_or(|r| r.skipped_replays == 0));
    let edited = mode == "restart";
    let note = &mut data.payload.notes[0];
    assert_eq!(note.title, if edited { "新" } else { "旧" });
    let image = "![图](data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=)";
    assert_eq!(
        note.content,
        format!("{image}{}", if edited { "\n新增" } else { "" })
    );
    let future = serde_json::json!({"nested":[false,null,"猫"]});
    assert_eq!(note.extras["future"], future);
    let chat = &mut chats[0];
    let content = if edited { "新回复" } else { "原文" };
    assert_eq!(
        *chat,
        serde_json::json!({
            "id":"chat", "title":"旧", "agentId":"catty", "scope":{"type":"global"},
            "createdAt":1, "updatedAt":2, "future":future,
            "messages":[{"id":"m", "role":"assistant", "content":content, "timestamp":1, "future":future}]
        })
    );
    assert_eq!(
        data.shell_history[0].command,
        if edited { "pwd" } else { "ls" }
    );
    assert_eq!(
        data.connection_logs[0].terminal_data.as_deref(),
        Some(if edited { "新回放" } else { "旧回放" })
    );
    if mode == "edit" {
        note.title = "新".into();
        note.content.push_str("\n新增");
        chat["messages"][0]["content"] = "新回复".into();
        data.shell_history[0].command = "pwd".into();
        data.connection_logs[0].terminal_data = Some("新回放".into());
        store.save_snapshot(&data).unwrap();
    }
}

#[test]
#[ignore = "requires NETCATTY_TEST_ELECTRON with a disposable profile"]
fn mac_content_roundtrip() {
    if let Ok(mode) = std::env::var(MODE) {
        native(&std::env::current_dir().unwrap(), &mode);
        return;
    }
    for scenario in ["rollback", "healthy", "reference", "clone"] {
        let healthy = scenario == "healthy";
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let root = base.join("netcatty");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("fixture-only"), "Netcatty").unwrap();
        let electron = |mode: &str| {
            assert!(
                Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
                    .arg(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/src/upgrade_macos/roundtrip.cjs"
                    ))
                    .arg(&root)
                    .arg(mode)
                    .env("HOME", base)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        let worker = |dir: &Path, mode: &str| {
            assert!(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--ignored", "mac_content_roundtrip", "--nocapture"])
                    .env(MODE, mode)
                    .env("HOME", base)
                    .current_dir(dir)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        electron(scenario);
        if matches!(scenario, "reference" | "clone") {
            worker(base, "probe");
            electron("original");
            continue;
        }
        fs::create_dir(base.join("netcatty-gpui")).unwrap();
        let state = base.join(".netcatty-upgrade");
        let prepared = state.join("prepared");
        fs::create_dir_all(&prepared).unwrap();
        for name in PROFILES {
            assert!(
                Command::new("/usr/bin/ditto")
                    .arg(base.join(name))
                    .arg(prepared.join(name))
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let tx = Transaction::begin(base.into()).unwrap().unwrap();
        worker(base, "edit");
        if healthy {
            tx.commit().unwrap();
        }
        drop(tx);
        if healthy {
            for _ in 0..2 {
                assert!(Transaction::begin(base.into()).unwrap().is_none());
                worker(base, "restart");
                electron("edited");
            }
        } else {
            for _ in 0..2 {
                check_restart(base);
                electron("original");
                worker(base, "original");
            }
            let saved = base.join("salvage");
            fs::create_dir(&saved).unwrap();
            for name in PROFILES {
                assert!(
                    Command::new("/usr/bin/ditto")
                        .arg(state.join(format!("failed/{name}.rejected")))
                        .arg(saved.join(name))
                        .status()
                        .unwrap()
                        .success()
                );
            }
            worker(&saved, "restart");
        }
    }
}
