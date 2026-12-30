//! Loopback RFB fixture. Inspect the wire after each actual toolbar click.
use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::VncConfig;
use std::sync::mpsc;

#[::core::prelude::v1::test]
fn vnc_options_quality_changes_the_live_rfb_encoding_and_requests_a_full_frame() {
    let root = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let endpoint = vnc_fixture(move |socket| {
        // Skip unrelated RFB input messages, identifying SetEncodings by its
        // count and first encoding. Validate a full, non-incremental request.
        let mut bytes = Vec::new();
        let mut buffer = [0; 512];
        let mut observed = 0;
        while observed < 5 && bytes.len() < 16384 {
            let n = socket.read(&mut buffer).unwrap();
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..n]);
            while let Some(pos) = bytes.windows(8).position(|msg| {
                msg[..3] == [2, 0, 0]
                    && (16..=17).contains(&msg[3])
                    && msg[4..] == (-308i32).to_be_bytes()
            }) {
                let start = pos + 4;
                let end = start + 4 * usize::from(bytes[pos + 3]);
                if bytes.len() < end + 10 {
                    break;
                }
                let encodings = bytes[start..end]
                    .chunks_exact(4)
                    .map(|c| i32::from_be_bytes(c.try_into().unwrap()))
                    .collect::<Vec<_>>();
                assert_eq!(bytes[end..end + 10], [3, 0, 0, 0, 0, 0, 0, 32, 0, 16]);
                tx.send(encodings).unwrap();
                bytes.drain(..end + 10);
                observed += 1;
            }
        }
    });
    let stop = save_vnc_endpoint(root.path(), endpoint);
    {
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let mut host = vault.payload().hosts[0].clone();
        host.vnc_config = Some(VncConfig {
            quality: Some(4),
            compression_level: Some(8),
            ..Default::default()
        });
        vault.upsert_host(host).unwrap();
    }
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    wait(&mut ui, "VNC frame", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .rdp_vnc_controller
                .snapshot(&id)
                .is_some_and(|s| s.render_image.is_some())
        })
    });
    click(&mut ui, "rd-options-btn");
    for (label, suffix) in [
        ("rd-qual-High", vec![-23, -254]),
        ("rd-qual-Medium", vec![-26, -251]),
        ("rd-qual-Low (Bandwidth)", vec![-29, -249]),
        ("rd-qual-Lossless", vec![-250]),
        ("rd-qual-Auto", vec![-28, -248]),
    ] {
        click(&mut ui, label);
        let values = rx
            .recv_timeout(Duration::from_secs(4))
            .unwrap_or_else(|err| panic!("{label}: {err}"));
        let mut expected = vec![
            -308, 7, 16, 1, 5, 6, 0, -223, -224, -258, -239, -240, 0x574d5664, -312, -313,
        ];
        expected.extend(suffix);
        assert_eq!(values, expected, "{label}");
        if label.ends_with("Lossless") {
            assert!(!values.iter().any(|value| (-32..=-23).contains(value)));
        }
    }
    let _ = stop.send(());
}
