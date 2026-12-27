use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::traits::PluginHostService;

#[::core::prelude::v1::test]
fn revoked_write_never_publishes_temporary_bytes() {
    use crate::runtime::settings_runtime::write_atomic_checked;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("chapter.txt");
    fs::write(&target, b"original").unwrap();
    let checks = std::cell::Cell::new(0);
    let result = write_atomic_checked(&target, b"aborted", || {
        checks.set(checks.get() + 1);
        checks.get() == 1
    });
    assert!(result.is_err());
    assert_eq!(checks.get(), 2);
    assert_eq!(fs::read(&target).unwrap(), b"original");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    write_atomic_checked(&target, b"new", || true).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let missing = dir.path().join("gone").join("child.txt");
    assert!(write_atomic_checked(&missing, b"late", || true).is_err());
    assert!(!missing.parent().unwrap().exists());
}

fn test_package(path: &Path, large: bool) {
    use std::io::Write;
    let manifest = json!({
        "manifestVersion":1,"id":"com.example.files","name":"files","publisher":"example",
        "version":"1.0.0","displayName":"Files","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","views.vault-pages","host.interactions"]},
        "activationEvents":["onView:com.example.files.page"],
        "permissions":{"required":["views"],"optional":["ui.interact"]},
        "contributes":{"views":[{"id":"com.example.files.page","title":"Files","location":"vault-page"}]}
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    let source: &[u8] = if large {
        br#"
async function copy(ui) {
  const {handleId,data} = await ui.openFile();
  if (!handleId || data.length !== (64 << 20)) throw Error("file size");
  for (let i=0; i<32; i++) if (data[i << 21] !== i+1) throw Error("chunk");
  const result=await ui.saveFile({defaultName:"copy.bin",data});
  await ui.closeFileHandle(result.handleId);
  await ui.closeFileHandle(handleId);
}
export default {async activate({ui}) {
  for (let n=0; n<8; n++) await copy(ui);
  await ui.saveFile({defaultName:"late.bin",data:"late"});
}};
"#
    } else {
        br#"
export default {async activate({ui}) {
  const {handleId,data} = await ui.openFile({readAs:"utf8"});
  if (data !== "chapter" || !handleId) throw Error("initial file");
  const {bindingToken} = await ui.bindFileHandle(handleId);
  await ui.closeFileHandle(handleId);
  async function stale(id) {
    try { await ui.readFileHandle(id); } catch { return; }
    throw Error("closed file");
  }
  await stale(handleId);
  const reopened = await ui.reopenFileHandle(bindingToken, {readAs:"utf8"});
  if (!reopened.found || reopened.data !== data) throw Error("reopen");
  const bytes = new Uint8Array([0,123,255]);
  await ui.writeFileHandle(reopened.handleId, bytes);
  if ((await ui.readFileHandle(reopened.handleId)).join() !== bytes.join()) throw Error("binary");
  await ui.revokeFileBinding(bindingToken);
  await stale(reopened.handleId);
  if ((await ui.reopenFileHandle(bindingToken)).found) throw Error("revoked");
  await ui.saveFile({defaultName:"copy.bin",data:bytes});
  await ui.saveFile({defaultName:"late.bin",data:bytes});
}};
"#
    };
    writer.write_all(source).unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn file_picker_round_trip_and_cancel_after_last_view_closed() {
    round_trip(false)
}

#[::core::prelude::v1::test]
#[ignore = "writes a 64 MiB isolated test file"]
fn file_picker_full_size_binary_round_trip() {
    round_trip(true)
}

fn round_trip(large: bool) {
    use netcatty_transport::plugin_host::HostViewUpdate;
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("files.ncpkg");
    let original = root.path().join("chapter.txt");
    let copy = root.path().join("copy.bin");
    let late = root.path().join("late.bin");
    if large {
        use std::io::{Seek, SeekFrom, Write};
        let mut input = std::fs::File::create(&original).unwrap();
        input.set_len(64 << 20).unwrap();
        for index in 0..32 {
            input.seek(SeekFrom::Start(index << 21)).unwrap();
            input.write_all(&[index as u8 + 1]).unwrap();
        }
    } else {
        std::fs::write(&original, b"chapter").unwrap();
    }
    test_package(&package, large);
    let app = crate::shell::ui_test_support::test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut ui) = crate::shell::ui_test_support::window_with_app(root.path(), app);
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let view = host
        .open_host_view(
            &plugin.id,
            "com.example.files.page",
            "vault:file-test",
            Json::Null,
        )
        .unwrap();
    let wait = |ui: &mut VisualTestContext, save: bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            ui.run_until_parked();
            if let Ok(HostViewUpdate::Failed(reason)) = view.updates().try_recv() {
                panic!("file round trip failed: {reason}");
            }
            let ready = if save {
                app.did_prompt_for_new_path()
            } else {
                app.did_prompt_for_paths()
            };
            if ready {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "missing picker, save={save}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let cycles = if large { 8 } else { 1 };
    wait(&mut ui, false);
    for cycle in 1..=cycles {
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && !opts.directories && !opts.multiple);
            Some(vec![original.clone()])
        });
        wait(&mut ui, true);
        if !large {
            assert_eq!(std::fs::read(&original).unwrap(), [0, 123, 255]);
        }
        app.simulate_new_path_selection(|_| Some(copy.clone()));
        wait(&mut ui, cycle == cycles);
        if large {
            use std::io::Read;
            let mut output = std::fs::File::open(&copy).unwrap();
            assert_eq!(output.metadata().unwrap().len(), 64 << 20);
            let mut chunk = vec![0; 2 << 20];
            for index in 0..32 {
                output.read_exact(&mut chunk).unwrap();
                assert_eq!(chunk[0], index + 1);
                assert!(chunk[1..].iter().all(|v| *v == 0));
            }
        } else {
            assert_eq!(std::fs::read(&copy).unwrap(), [0, 123, 255]);
        }
        #[cfg(all(feature = "ui-tests", target_os = "macos"))]
        if large {
            eprint!("copy {cycle} ");
            crate::runtime::plugin_test_memory::report();
        }
    }
    drop(view);
    app.simulate_new_path_selection(|_| Some(late.clone()));
    ui.run_until_parked();
    assert!(!late.exists());
    #[cfg(all(feature = "ui-tests", target_os = "macos"))]
    if large {
        std::thread::sleep(std::time::Duration::from_millis(100));
        ui.run_until_parked();
        eprint!("after closing ");
        crate::runtime::plugin_test_memory::report();
    }
    drop(shell);
    app.quit();
}
