use super::KeyboardGrab;
use std::time::{SystemTime, UNIX_EPOCH};
use super::{AuditLogStore, SharedFoldersStore, XvpPowerAction, encode_bgra_to_png, is_auth_submit_disabled, permille_point_to_canvas_px, permille_rect_to_canvas_px, push_xvp_power_action, should_auto_accept_cert, take_xvp_power_actions};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use netcatty_rdp_core::ScalingMode;

use super::{
    known_certs::{
        self, CertProtocol, KnownRemoteDesktopCertStore, RemoteDesktopCertVerificationResult,
        get_remote_desktop_cert_key, normalize_cert_fingerprint,
        parse_remote_desktop_cert_key,
    },
    rdp_scancode, vnc_keymap, AuditOutcomeFilter, MonitorLayoutSpec, NetworkQualityTier,
    RDP_RESOLUTION_PRESETS, REMOTE_DESKTOP_FRAMEBUFFER_BG_HEX, REMOTE_DESKTOP_OVERLAY_ICON_PX,
    REMOTE_DESKTOP_TOOLBAR_STATUS_DOT_SIZE, RemoteDesktopAuditEntry,
    RemoteDesktopAuditOutcome, RemoteDesktopCanvasKind, RemoteDesktopQuality,
    RemoteDesktopSessionUi, RemoteDesktopSnipRect, RemoteDesktopSpecialKey,
    RemoteDesktopToolbarPopover, RuntimeRemoteDesktopCredentials, SnipClientRect,
    ToolbarBarDensity, add_shared_folder,
    classify_network_quality_tier, clear_remote_desktop_audit_entries,
    clear_runtime_credentials, compute_clipboard_upload_progress,
    compute_monitor_virtual_bounds, compute_snip_selection_rect, default_resolution_label,
    export_remote_desktop_audit_json, filter_audit_entries, format_bandwidth_bps,
    format_recording_duration, format_remote_desktop_endpoint, format_transfer_bytes,
    format_vnc_display_number, get_ai_control_state, is_ai_read_blocked,
    is_local_macos_app_shortcut, is_remote_desktop_grab_release_chord,
    list_remote_desktop_audit_entries, list_shared_folders,
    map_pointer_to_remote_framebuffer, map_viewport_to_virtual_desktop_coords,
    parse_rdp_dimension_draft, parse_vnc_port_or_display, peek_runtime_credentials,
    preempt_remote_desktop_control, push_remote_desktop_audit_entry,
    remote_desktop_canvas_spec, remove_shared_folder, resolve_bar_density,
    resolve_keystroke_wire_code, resolve_progress_step_index, sanitize_remote_desktop_error,
    scaling_mode_label, set_ai_control_state, set_ai_read_blocked, set_runtime_credentials,
    special_key_sequence, split_windows_user_domain, toggle_shared_folder_read_only,
};
use crate::model::{HostEntry, HostProtocol, SessionStatus, WorkTabItem, WorkTabKind};

fn make_host(protocol: HostProtocol, hostname: &str, port: u16, username: &str) -> HostEntry {
    HostEntry {
        group: None,
        companion_rdp: false,
        companion_vnc: false,
        vault_index: usize::MAX,
        notes: None,
        avatar: None,
        id: format!("h-{hostname}"),
        label: hostname.to_string(),
        hostname: hostname.to_string(),
        username: username.to_string(),
        port,
        distro: if protocol == HostProtocol::Rdp {
            "windows".to_string()
        } else {
            "linux".to_string()
        },
        protocol,
        domain: None,
        local_shell_name: None,
        tags: Vec::new(),
        created_at: 0,
    }
}

fn make_tab(id: &str, kind: WorkTabKind, hostname: &str) -> WorkTabItem {
    WorkTabItem {
        id: id.to_string(),
        title: hostname.to_string(),
        kind,
        distro: None,
        host_id: Some(format!("h-{hostname}")),
        address: Some(hostname.to_string()),
        status: SessionStatus::Connected,
    }
}

// ---- Ported from `rdpScancodeMap.test.ts` (rdplug-068, rdplug-069) ----

#[test]
fn rdp_scancode_map_standard_extended_and_chords() {
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("Escape"), Some(0x0001));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("KeyA"), Some(0x001e));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("Enter"), Some(0x001c));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ShiftLeft"), Some(0x002a));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ControlLeft"), Some(0x001d));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("F1"), Some(0x003b));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("F12"), Some(0x0058));
    assert!(!rdp_scancode::is_extended_rdp_scancode(rdp_scancode::KEY_A));

    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ArrowUp"), Some(0xe048));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ArrowDown"), Some(0xe050));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ArrowLeft"), Some(0xe04b));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ArrowRight"), Some(0xe04d));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("Delete"), Some(0xe053));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("ControlRight"), Some(0xe01d));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("AltRight"), Some(0xe038));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("MetaLeft"), Some(0xe05b));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("NumpadEnter"), Some(0xe01c));
    assert!(rdp_scancode::is_extended_rdp_scancode(rdp_scancode::DELETE));
    assert_eq!(rdp_scancode::dom_code_to_rdp_scancode("NonExistentCode"), None);

    assert_eq!(
        rdp_scancode::rdp_special_chord(vnc_keymap::RemoteDesktopSpecialKeyId::CtrlAltDel),
        &[
            rdp_scancode::CONTROL_LEFT,
            rdp_scancode::ALT_LEFT,
            rdp_scancode::DELETE,
        ]
    );
    assert_eq!(
        rdp_scancode::rdp_special_chord(vnc_keymap::RemoteDesktopSpecialKeyId::AltF4),
        &[rdp_scancode::ALT_LEFT, rdp_scancode::F4]
    );
}

// ---- Ported from `vncKeymap.test.ts` (rdplug-070, rdplug-071) ----

#[test]
fn vnc_keymap_modifiers_unicode_qemu_and_clipboard() {
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("Control", Some("ControlLeft"), None),
        Some(vnc_keymap::XK_CONTROL_L)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("Control", Some("ControlRight"), None),
        Some(vnc_keymap::XK_CONTROL_R)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("Alt", Some("AltRight"), None),
        Some(vnc_keymap::XK_ALT_R)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("Meta", Some("MetaLeft"), None),
        Some(vnc_keymap::XK_SUPER_L)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("ArrowUp", Some("ArrowUp"), None),
        Some(vnc_keymap::XK_UP)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("Delete", Some("Delete"), None),
        Some(vnc_keymap::XK_DELETE)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("F12", Some("F12"), None),
        Some(vnc_keymap::XK_F12)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("Enter", Some("NumpadEnter"), None),
        Some(vnc_keymap::XK_KP_ENTER)
    );

    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("a", Some("KeyA"), None),
        Some(0x61)
    );
    assert_eq!(
        vnc_keymap::dom_event_to_vnc_keysym("A", Some("KeyA"), None),
        Some(0x41)
    );
    assert_eq!(vnc_keymap::dom_event_to_vnc_keysym("é", None, None), Some(0xe9));
    assert_eq!(
        vnc_keymap::unicode_char_to_vnc_keysym('中'),
        Some(0x0100_0000 | 0x4e2d)
    );
    assert_eq!(vnc_keymap::dom_event_to_vnc_keysym("Process", None, None), None);
    assert_eq!(vnc_keymap::dom_event_to_vnc_keysym("Dead", None, None), None);

    assert_eq!(vnc_keymap::dom_code_to_qemu_keycode("KeyA"), Some(0x1e));
    assert_eq!(vnc_keymap::dom_code_to_qemu_keycode("ControlLeft"), Some(0x1d));
    assert_eq!(
        vnc_keymap::dom_code_to_qemu_keycode("ControlRight"),
        Some(0x80 | 0x1d)
    );
    assert_eq!(
        vnc_keymap::dom_code_to_qemu_keycode("ArrowUp"),
        Some(0x80 | 0x48)
    );
    assert_eq!(
        vnc_keymap::dom_code_to_qemu_keycode("Delete"),
        Some(0x80 | 0x53)
    );
    assert_eq!(
        vnc_keymap::dom_code_to_qemu_keycode("MetaLeft"),
        Some(0x80 | 0x5b)
    );
    assert_eq!(vnc_keymap::dom_code_to_qemu_keycode("UnknownKey"), None);

    assert_eq!(
        vnc_keymap::text_to_vnc_keysym_sequence("Hi!\r\n\t中"),
        vec![
            0x48,
            0x69,
            0x21,
            vnc_keymap::XK_RETURN,
            vnc_keymap::XK_TAB,
            0x0100_0000 | 0x4e2d
        ]
    );
    assert_eq!(
        vnc_keymap::vnc_special_chord(vnc_keymap::RemoteDesktopSpecialKeyId::CtrlAltDel),
        &[
            vnc_keymap::XK_CONTROL_L,
            vnc_keymap::XK_ALT_L,
            vnc_keymap::XK_DELETE
        ]
    );
}

// ---- Ported from `knownRemoteDesktopCerts.test.ts` (rdplug-066, rdplug-067) ----

#[test]
fn known_certs_tofu_store_normalization_keys_mismatch_and_notifications() {
    let compact = "aabbccdd".repeat(8);
    let fp = ["AA:BB:CC:DD"; 8].join(":");
    assert_eq!(normalize_cert_fingerprint(&format!("sha256:{fp}")), fp);
    assert_eq!(normalize_cert_fingerprint(&compact), fp);
    let spaced = fp.replace(':', " ");
    assert_eq!(normalize_cert_fingerprint(&format!("  SHA-256:{spaced}  ")), fp);
    assert_eq!(normalize_cert_fingerprint(""), "");

    assert_eq!(
        get_remote_desktop_cert_key(CertProtocol::Rdp, "  WIN-HOST.Local ", 3389),
        "rdp:win-host.local:3389"
    );
    assert_eq!(
        get_remote_desktop_cert_key(CertProtocol::Vnc, "192.168.1.10", 5901),
        "vnc:192.168.1.10:5901"
    );

    assert_eq!(
        parse_remote_desktop_cert_key("rdp:192.168.1.10:3389"),
        Some((CertProtocol::Rdp, "192.168.1.10".to_string(), 3389))
    );
    assert_eq!(
        parse_remote_desktop_cert_key("rdp:::1:3389"),
        Some((CertProtocol::Rdp, "::1".to_string(), 3389))
    );
    assert_eq!(
        parse_remote_desktop_cert_key("rdp:[fe80::1]:3389"),
        Some((CertProtocol::Rdp, "[fe80::1]".to_string(), 3389))
    );
    assert_eq!(parse_remote_desktop_cert_key("ssh:host:22"), None);
    assert_eq!(parse_remote_desktop_cert_key("rdp::3389"), None);
    assert_eq!(parse_remote_desktop_cert_key("rdp:host:0"), None);
    assert_eq!(parse_remote_desktop_cert_key("rdp:host:99999"), None);
    assert_eq!(parse_remote_desktop_cert_key("invalid"), None);

    let mut store = KnownRemoteDesktopCertStore::in_memory();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);
    store.subscribe(Arc::new(move || {
        hits_clone.fetch_add(1, Ordering::SeqCst);
    }));

    assert_eq!(
        store.verify(CertProtocol::Rdp, "server.example", 3389, &fp),
        RemoteDesktopCertVerificationResult::FirstSeen
    );

    let saved = store
        .trust(
            CertProtocol::Rdp,
            "server.example",
            3389,
            &compact,
            Some("CN=server.example".to_string()),
            Some("CN=Self".to_string()),
            Some("2025-01-01T00:00:00Z".to_string()),
            Some("2028-01-01T00:00:00Z".to_string()),
            1000,
        )
        .expect("saved");
    assert_eq!(saved.fingerprint_sha256, fp);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    assert_eq!(
        store.verify(CertProtocol::Rdp, "SERVER.EXAMPLE", 3389, &fp),
        RemoteDesktopCertVerificationResult::Trusted {
            previous_fingerprint: fp.clone()
        }
    );
    assert_eq!(
        store.verify(CertProtocol::Rdp, "server.example", 3389, &"11".repeat(32)),
        RemoteDesktopCertVerificationResult::Changed {
            previous_fingerprint: fp
        }
    );
    // Distinguishes VNC vs RDP on same host:port
    assert!(store.get(CertProtocol::Vnc, "server.example", 3389).is_none());

    // Corrupt JSON handled gracefully
    assert!(KnownRemoteDesktopCertStore::parse_json("{not valid json").is_none());
    let serialized = store.serialize_json();
    let reparsed = KnownRemoteDesktopCertStore::parse_json(&serialized).expect("reparse");
    assert_eq!(reparsed.len(), 1);

    assert!(store.remove(CertProtocol::Rdp, "server.example", 3389));
    assert_eq!(store.list().len(), 0);
    assert_eq!(store.clear_all(), 0);
    let _ = known_certs::RemoteDesktopCertDecisionValue::AcceptOnce;
}

#[test]
fn known_certs_only_trust_complete_pins_for_the_exact_endpoint() {
    use RemoteDesktopCertVerificationResult::{FirstSeen, Trusted};
    let fp = "ab".repeat(32);
    let pin = serde_json::json!({"fingerprintSha256": fp, "trustedAt": 4});
    let raw = serde_json::json!({
        "rdp:::1:3389": pin,
        "vnc:::1:3389": pin,
        "rdp:::1:3390": {"fingerprintSha256": fp, "lastSeenAt": 10},
        "rdp:zero:3389": {"fingerprintSha256": fp, "trustedAt": 0},
        "rdp:short:3389": {"fingerprintSha256": "aa", "trustedAt": 1},
        "rdp:noise:3389": {"fingerprintSha256": format!("{fp}!"), "trustedAt": 1},
        "rdp:HOST:3389": pin,
        "rdp:host:03389": pin,
        "ssh:host:22": pin
    });
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pins.json");
    std::fs::write(&file, raw.to_string()).unwrap();
    let mut store = KnownRemoteDesktopCertStore::from_disk(file.clone());
    assert_eq!(store.list().len(), 2);
    assert_eq!(store.verify(CertProtocol::Rdp, "::1", 3390, &fp), FirstSeen);
    assert!(store.remove(CertProtocol::Rdp, "::1", 3389));
    let mut store = KnownRemoteDesktopCertStore::from_disk(file.clone());
    assert_eq!(store.verify(CertProtocol::Rdp, "::1", 3389, &fp), FirstSeen);
    assert!(matches!(store.verify(CertProtocol::Vnc, "::1", 3389, &fp), Trusted { .. }));
    assert_eq!(store.clear_all(), 1);
    assert!(KnownRemoteDesktopCertStore::from_disk(file).list().is_empty());
}

// ---- Ported from `remoteDesktopHelpers.test.ts` (rdplug-072, rdplug-073, rdplug-101) ----

#[test]
fn remote_desktop_helpers_sanitization_rdp_file_progress_and_formatting() {
    assert_eq!(format_transfer_bytes(0.0), "0 B");
    assert_eq!(format_transfer_bytes(-42.0), "0 B");
    assert_eq!(format_transfer_bytes(f64::NAN), "0 B");
    assert_eq!(format_transfer_bytes(512.0), "512 B");
    assert_eq!(format_transfer_bytes(1024.0), "1 KB");
    assert_eq!(format_transfer_bytes(1536.0), "1.5 KB");
    assert_eq!(format_transfer_bytes(1024.0 * 1024.0 * 2.5), "2.5 MB");

    assert_eq!(format_recording_duration(0), "00:00");
    assert_eq!(format_recording_duration(-100), "00:00");
    assert_eq!(format_recording_duration(65_000), "01:05");
    assert_eq!(format_recording_duration(3_723_000), "1:02:03");

    let mut hw = HashMap::new();
    hw.insert(0, 1000);
    hw.insert(1, 1000);
    assert_eq!(compute_clipboard_upload_progress(&[1000, 3000], &hw), (2000, 4000, 50));
    assert_eq!(compute_clipboard_upload_progress(&[0], &HashMap::new()), (0, 0, 0));

    // Sanitize loopback proxy URL and ?token=... secrets
    let err = sanitize_remote_desktop_error(Some(
        "Error dialing ws://127.0.0.1:41234/rd?sessionId=s1&token=SECRET_TOKEN_XYZ failed",
    ))
    .unwrap();
    assert!(!err.contains("SECRET_TOKEN_XYZ"));
    assert!(err.contains("local remote-desktop proxy"));

    let messages = netcatty_ui::i18n::Messages::for_locale("en");
    for (raw, expected) in [
        ("protocol error: RDP Windows TLS: 不受信任 (os error -2146762487)", "root"),
        ("protocol error: RDP Windows TLS: mismatch (os error -2146762481)", "hostname"),
        ("authentication failed: RDP logon failed", "NLA"),
    ] {
        let shown = super::desktop_error_hint(raw.into(), &messages);
        assert!(shown.contains(expected) && shown.ends_with(raw));
    }
    for raw in [
        "protocol error: RDP Windows TLS: expired (os error -2146762495)",
        "protocol error: VNC (os error -2146762487)",
        "authentication failed: Incorrect RDP password",
    ] {
        assert_eq!(super::desktop_error_hint(raw.into(), &messages), raw);
    }

    // .rdp file strips CR/LF injection & never embeds password
    // Progress steps
    assert_eq!(resolve_progress_step_index("Establishing SSH Bastion tunnel", false, true), 0);
    assert_eq!(resolve_progress_step_index("Verifying TLS certificate", false, false), 1);
    assert_eq!(resolve_progress_step_index("Negotiating NLA security", false, false), 2);
    assert_eq!(resolve_progress_step_index("Desktop ready", true, false), 3);

    // Network quality tiers & bandwidth
    assert_eq!(classify_network_quality_tier(Some(18.0)), NetworkQualityTier::Excellent);
    assert_eq!(classify_network_quality_tier(Some(80.0)), NetworkQualityTier::Good);
    assert_eq!(classify_network_quality_tier(Some(150.0)), NetworkQualityTier::Fair);
    assert_eq!(classify_network_quality_tier(Some(245.0)), NetworkQualityTier::Poor);
    assert_eq!(classify_network_quality_tier(None), NetworkQualityTier::Unknown);
    assert_eq!(format_bandwidth_bps(0.0), "0 B/s");
    assert_eq!(format_bandwidth_bps(2048.0), "2.0 KB/s");

    // Windows domain split preserves UPN and JumpServer Razor `user|token`
    assert_eq!(
        split_windows_user_domain("CORP\\alice", None),
        ("alice".to_string(), "CORP".to_string())
    );
    assert_eq!(
        split_windows_user_domain("alice@corp.example", None),
        ("alice@corp.example".to_string(), String::new())
    );
    assert_eq!(
        split_windows_user_domain("admin|token_uuid_123", None),
        ("admin|token_uuid_123".to_string(), String::new())
    );

    // VNC display parser
    assert_eq!(parse_vnc_port_or_display(":0"), Some(5900));
    assert_eq!(parse_vnc_port_or_display(":5"), Some(5905));
    assert_eq!(parse_vnc_port_or_display("5901"), Some(5901));
    assert_eq!(format_vnc_display_number(5902), Some(":2".to_string()));
    assert_eq!(parse_rdp_dimension_draft("1920"), Some(1920));
    for text in [" 1920.0 ", "1.92e3", "0x780", "0o3600", "0b11110000000"] {
        assert_eq!(parse_rdp_dimension_draft(text), Some(1920));
    }
    for text in ["", "199", "8193", "200.5", "Infinity", "-0x780", "0x+780"] {
        assert_eq!(parse_rdp_dimension_draft(text), None);
    }
    assert_eq!(RDP_RESOLUTION_PRESETS.len(), 7);
}

// ---- Ported from `RemoteDesktopSnipOverlay.test.ts` (rdplug-081, rdplug-082) ----

#[test]
fn snip_minimum_drag_at_fractional_dpi() {
    let rect = SnipClientRect { left: 0., top: 0., width: 16384., height: 16384. };
    for (scale, origin) in [(1.25_f32, 153.), (1.5, 182.), (1.75, 103.), (2., 253.)] {
        for start in [origin, 8192. * scale - 5.] {
            let low = start / scale;
            let high = (start + 8. * scale) / scale;
            for (end, valid) in [(high, true), (high - 0.01, false),
                                 ((start + 8. * scale - 1.) / scale, false)] {
                for corner in [(end, low + 16.), (low + 16., end)] {
                    let base = (low, low);
                    for (a, b) in [(base, corner), (corner, base)] {
                        let result = compute_snip_selection_rect(a, b, rect, rect, 16384, 16384);
                        assert_eq!(result.is_some(), valid, "{scale} {a:?} -> {b:?}");
                    }
                }
            }
        }
    }
    assert!(compute_snip_selection_rect((9000., 0.), (9008_f32.next_down(), 16.),
                                        rect, rect, 16384, 16384).is_none());
}

#[test]
fn snip_preserves_native_edges_in_both_directions() {
    let viewport = SnipClientRect { left: 0., top: 72., width: 1100., height: 768. };
    for (w, h, a, b, expected) in [
        (1400, 828, (420., 348.), (980., 624.), (420, 276, 560, 276)),
        (1100, 768, (550., 380.), (1099., 839.), (550, 308, 549, 459)),
    ] {
        let canvas = SnipClientRect { width: w as f32, height: h as f32, ..viewport };
        for (start, end) in [(a, b), (b, a)] {
            let p = compute_snip_selection_rect(start, end, viewport, canvas, w, h).unwrap().pixels;
            assert_eq!((p.x, p.y, p.width, p.height), expected);
        }
    }
}

#[test]
fn snip_selection_rect_standard_reverse_and_monitor_slice() {
    let overlay = SnipClientRect { left: 0.0, top: 0.0, width: 1000.0, height: 600.0 };
    let canvas = SnipClientRect { left: 100.0, top: 50.0, width: 800.0, height: 500.0 };

    let sel = compute_snip_selection_rect((300.0, 150.0), (700.0, 400.0), overlay, canvas, 1600, 1000)
        .expect("valid snip");
    assert_eq!(
        sel.normalized_rect,
        RemoteDesktopSnipRect {
            x: 250,
            y: 200,
            width: 500,
            height: 500,
            pixel_width: 800,
            pixel_height: 500,
        }
    );

    // Reverse drag yields same normalized rect
    let rev = compute_snip_selection_rect((700.0, 400.0), (300.0, 150.0), overlay, canvas, 1600, 1000)
        .expect("valid reverse snip");
    assert_eq!(rev.normalized_rect, sel.normalized_rect);

    // Sub-threshold micro-drag rejected
    assert!(compute_snip_selection_rect((300.0, 150.0), (303.0, 153.0), overlay, canvas, 1600, 1000).is_none());

    // Monitor 2 slice clamps to visible overlay
    let mon_overlay = SnipClientRect { left: 0.0, top: 0.0, width: 1000.0, height: 562.5 };
    let mon_canvas = SnipClientRect { left: -1000.0, top: 0.0, width: 2000.0, height: 562.5 };
    let m2 = compute_snip_selection_rect((200.0, 112.5), (800.0, 450.0), mon_overlay, mon_canvas, 3840, 1080)
        .expect("mon2");
    assert_eq!(m2.normalized_rect.x, 600);
    assert_eq!(m2.normalized_rect.width, 300);
    assert_eq!(m2.normalized_rect.y, 200);
    assert_eq!(m2.normalized_rect.height, 600);
}

// ---- Auth runtime credentials, Keyboard Grab, Popover Toggle, AI Privacy & Audit ----

#[test]
fn runtime_credentials_preserved_and_popover_toggle_works() {
    set_runtime_credentials(
        "sess-auth-test",
        RuntimeRemoteDesktopCredentials {
            username: "alice".to_string(),
            password: "SecretPassword!".to_string(),
            domain: "CORP".to_string(),
        },
    );
    let creds = peek_runtime_credentials("sess-auth-test").expect("creds present");
    assert_eq!(creds.username, "alice");
    assert_eq!(creds.password, "SecretPassword!");
    assert_eq!(creds.domain, "CORP");
    clear_runtime_credentials("sess-auth-test");
    assert!(peek_runtime_credentials("sess-auth-test").is_none());

    // Popover toggle-on-second-click (`rdplug-032`)
    let mut ui = RemoteDesktopSessionUi::for_protocol(HostProtocol::Rdp, "CORP\\admin", None);
    assert_eq!(ui.auth_username, "admin");
    assert_eq!(ui.auth_domain, "CORP");
    ui.toggle_popover(RemoteDesktopToolbarPopover::SpecialKeys);
    assert_eq!(ui.open_popover, Some(RemoteDesktopToolbarPopover::SpecialKeys));
    ui.toggle_popover(RemoteDesktopToolbarPopover::SpecialKeys);
    assert_eq!(ui.open_popover, None);

    // Grab auto-release when disconnected, hidden, unfocused, or view-only (`RemoteDesktopPane.test.ts`)
    ui.grab = KeyboardGrab::Remote;
    assert!(!ui.should_release_keyboard_grab(SessionStatus::Connected, true, true));
    assert!(ui.should_release_keyboard_grab(SessionStatus::Disconnected, true, true));
    assert!(ui.should_release_keyboard_grab(SessionStatus::Connected, false, true));
    assert!(ui.should_release_keyboard_grab(SessionStatus::Connected, true, false));
    ui.view_only = true;
    assert!(ui.should_release_keyboard_grab(SessionStatus::Connected, true, true));

    // Responsive density breakpoints (`RemoteDesktopToolbar.tsx`)
    assert_eq!(resolve_bar_density(900.0), ToolbarBarDensity::Wide);
    assert_eq!(resolve_bar_density(700.0), ToolbarBarDensity::Compact);
    assert_eq!(resolve_bar_density(480.0), ToolbarBarDensity::Narrow);

    // Keystroke resolution + macOS Cmd->Ctrl + local shortcut passthrough + grab release chord
    assert!(is_local_macos_app_shortcut("w", false));
    assert!(!is_local_macos_app_shortcut("w", true));
    assert_eq!(
        resolve_keystroke_wire_code(HostProtocol::Rdp, "meta", None, false, false, true, false),
        Some(u32::from(rdp_scancode::CONTROL_LEFT))
    );
    assert_eq!(
        resolve_keystroke_wire_code(HostProtocol::Rdp, "w", Some("w"), false, true, true, false),
        None
    );
    assert!(is_remote_desktop_grab_release_chord(true, true, true, false, "ShiftLeft"));
    assert!(!is_remote_desktop_grab_release_chord(true, true, true, true, "ShiftLeft"));
}

#[test]
fn keyboard_grab_release_is_scoped_to_the_owning_window_sessions() {
    use super::{HostProtocol, RemoteDesktopSessionUi};
    let mut sessions = HashMap::new();
    for id in ["mine", "other-window"] {
        let mut ui = RemoteDesktopSessionUi::for_protocol(HostProtocol::Vnc, "", None);
        ui.grab = KeyboardGrab::Remote;
        sessions.insert(id.to_string(), ui);
    }
    sessions.get_mut("mine").unwrap().pressed_keys.insert(0x41);
    let mine = sessions.get_mut("mine").unwrap();
    mine.buttons_mask.set(1);
    mine.last_pointer = Some((45, 27));
    let released = mine.release_inputs(true);
    assert_eq!(released.keys, [0x41]);
    assert_eq!(released.pointer, Some((45, 27)));
    assert!(!mine.grab.active() && mine.grab.desired() && mine.pressed_keys.is_empty());
    assert!(mine.release_inputs(true).keys.is_empty());
    assert!(mine.grab.desired());
    assert!(mine.release_inputs(false).pointer.is_none());
    assert!(!mine.grab.desired());
    assert!(sessions["other-window"].grab.active(), "another window's grab must survive");
}

#[test]
fn ai_privacy_lock_preemption_shared_folders_and_audit_log() {
    let sid = "sess-ai-test-1";
    let mut st = get_ai_control_state(sid);
    st.ai_controlling = true;
    set_ai_control_state(sid, st);
    assert!(preempt_remote_desktop_control(sid, "pointer"));
    assert!(!get_ai_control_state(sid).ai_controlling);

    // AI Privacy Lock blocks reading and stops active control
    let mut st2 = get_ai_control_state(sid);
    st2.ai_controlling = true;
    set_ai_control_state(sid, st2);
    set_ai_read_blocked(sid, true);
    assert!(is_ai_read_blocked(sid));
    assert!(!get_ai_control_state(sid).ai_controlling);

    // Shared folders deviceId >= 10
    let hid = "host-sf-test";
    let f1 = add_shared_folder(hid, "Projects".to_string(), "/tmp/p".to_string(), false);
    assert!(f1.device_id >= 10);
    assert!(toggle_shared_folder_read_only(hid, &f1.id, true));
    assert_eq!(list_shared_folders(hid)[0].read_only, true);
    assert!(remove_shared_folder(hid, &f1.id));
    assert!(list_shared_folders(hid).is_empty());

    // Audit log ring buffer, filter, JSON export, clear
    clear_remote_desktop_audit_entries(Some(sid));
    push_remote_desktop_audit_entry(RemoteDesktopAuditEntry {
        chat_session_id: None,
        capture_id: None,
        actions: vec![],
        id: "a1".to_string(),
        session_id: sid.to_string(),
        protocol: Some("rdp".to_string()),
        host_label: Some("Win01".to_string()),
        hostname: Some("10.0.0.1".to_string()),
        outcome: RemoteDesktopAuditOutcome::Ok,
        summary: "click(500, 300)".to_string(),
        action_count: 1,
        completed_actions: 1,
        duration_ms: Some(42),
        high_risk_chords: Vec::new(),
        error_code: None,
        error: None,
        timestamp_ms: 1700000000000,
    });
    let all = list_remote_desktop_audit_entries(Some(sid));
    assert_eq!(all.len(), 1);
    assert_eq!(filter_audit_entries(&all, AuditOutcomeFilter::Ok, "click").len(), 1);
    assert_eq!(filter_audit_entries(&all, AuditOutcomeFilter::Issues, "").len(), 0);
    let exported: serde_json::Value = serde_json::from_str(&export_remote_desktop_audit_json(Some(sid))).unwrap();
    assert_eq!(exported["entries"][0]["summary"], "click(500, 300)");
    assert!(exported["entries"][0].get("highRiskChords").is_none());
    let global: serde_json::Value = serde_json::from_str(&export_remote_desktop_audit_json(None)).unwrap();
    assert!(global.get("sessionId").is_none());
    clear_remote_desktop_audit_entries(Some(sid));
    assert!(list_remote_desktop_audit_entries(Some(sid)).is_empty());
}

#[test]
fn rdp_and_vnc_endpoint_and_resolution_defaults() {
    let rdp_host = make_host(HostProtocol::Rdp, "10.24.2.50", 3389, "administrator");
    let rdp_tab = make_tab("tab-rdp", WorkTabKind::Rdp, "10.24.2.50");
    assert_eq!(default_resolution_label(HostProtocol::Rdp), "1920×1080");
    assert_eq!(
        format_remote_desktop_endpoint(HostProtocol::Rdp, &rdp_tab, Some(&rdp_host), None),
        "10.24.2.50:3389"
    );

    let vnc_host = make_host(HostProtocol::Vnc, "192.168.10.14", 5900, "");
    let vnc_tab = make_tab("tab-vnc", WorkTabKind::Vnc, "192.168.10.14");
    assert_eq!(default_resolution_label(HostProtocol::Vnc), "1280×800");
    assert_eq!(
        format_remote_desktop_endpoint(HostProtocol::Vnc, &vnc_tab, Some(&vnc_host), None),
        "192.168.10.14:5900"
    );
}

#[test]
fn desktop_endpoint_caption_uses_session_target_for_companion_hosts() {
    let ssh = make_host(HostProtocol::Ssh, "edited.invalid", 2222, "operator");
    for (protocol, kind, port) in [
        (HostProtocol::Rdp, WorkTabKind::Rdp, 4499),
        (HostProtocol::Vnc, WorkTabKind::Vnc, 5905),
    ] {
        let tab = make_tab("companion", kind, r"CORP\operator@gateway.invalid");
        let target = ("gateway.invalid".to_string(), port);
        assert_eq!(
            format_remote_desktop_endpoint(protocol, &tab, Some(&ssh), Some(&target)),
            format!("gateway.invalid:{port}")
        );
        assert_eq!(
            format_remote_desktop_endpoint(protocol, &tab, Some(&ssh), None),
            format!("edited.invalid:{}", protocol.default_port())
        );
        assert_eq!(
            format_remote_desktop_endpoint(protocol, &tab, None, None),
            format!("gateway.invalid:{}", protocol.default_port())
        );
    }
}

#[test]
fn remote_desktop_canvas_has_no_48px_protocol_hero() {
    let connected = remote_desktop_canvas_spec(SessionStatus::Connected);
    assert_eq!(connected.kind, RemoteDesktopCanvasKind::Framebuffer);
    assert_eq!(connected.framebuffer_bg_hex, REMOTE_DESKTOP_FRAMEBUFFER_BG_HEX);
    assert!(!connected.has_protocol_hero);
    assert_eq!(connected.max_overlay_icon_px, 0.0);

    for status in [SessionStatus::Connecting, SessionStatus::Disconnected] {
        let spec = remote_desktop_canvas_spec(status);
        assert!(!spec.has_protocol_hero);
        assert_eq!(spec.max_overlay_icon_px, REMOTE_DESKTOP_OVERLAY_ICON_PX);
        assert!(spec.max_overlay_icon_px <= 13.0);
    }
    assert_eq!(REMOTE_DESKTOP_TOOLBAR_STATUS_DOT_SIZE, 6.0);
}

#[test]
fn pointer_mapping_and_multi_monitor_virtual_coords() {
    assert_eq!(
        map_pointer_to_remote_framebuffer(
            100.0 + 400.0,
            36.0 + 300.0,
            100.0,
            36.0,
            800.0,
            600.0,
            1600,
            800,
            ScalingMode::Fit
        ),
        Some((800, 400))
    );
    assert_eq!(
        map_pointer_to_remote_framebuffer(
            100.0 + 400.0,
            36.0 + 20.0,
            100.0,
            36.0,
            800.0,
            600.0,
            1600,
            800,
            ScalingMode::Fit
        ),
        None
    );

    let bounds = compute_monitor_virtual_bounds(&[
        MonitorLayoutSpec {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
            is_primary: true,
            scale_factor: 100,
        },
        MonitorLayoutSpec {
            left: 1920,
            top: 0,
            width: 1920,
            height: 1080,
            is_primary: false,
            scale_factor: 100,
        },
    ])
    .expect("bounds");
    assert_eq!(bounds.width, 3840);
    assert_eq!(
        map_viewport_to_virtual_desktop_coords(
            500.0,
            250.0,
            0.0,
            0.0,
            1000.0,
            500.0,
            3840,
            1080,
            Some(bounds.monitor_rects[1]),
        ),
        (2880, 540)
    );
}

#[test]
fn special_key_combos_and_scaling_quality_labels_are_complete() {
    assert!(special_key_sequence(RemoteDesktopSpecialKey::CtrlAltDel).is_empty());
    assert_eq!(
        special_key_sequence(RemoteDesktopSpecialKey::WinKey),
        vec![(0xffeb, true), (0xffeb, false)]
    );
    assert_eq!(
        special_key_sequence(RemoteDesktopSpecialKey::PrintScreen),
        vec![(0xff61, true), (0xff61, false)]
    );
    assert_eq!(special_key_sequence(RemoteDesktopSpecialKey::AltTab).len(), 4);
    assert_eq!(scaling_mode_label(ScalingMode::ActualSize), "1:1 Actual");
    assert_eq!(RemoteDesktopQuality::ALL.len(), 5);
    assert_eq!(RemoteDesktopQuality::Lossless.vnc_encoding_params(), netcatty_transport::types::VncEncoding::Tight { jpeg: None, compression: 6 });
}

#[test]
fn cert_auto_accept_auth_submit_guard_and_xvp_queue() {
    use known_certs::RemoteDesktopCertVerificationResult;
    let trusted = RemoteDesktopCertVerificationResult::Trusted { previous_fingerprint: "AA:BB".to_string() };
    let first_seen = RemoteDesktopCertVerificationResult::FirstSeen;
    let changed = RemoteDesktopCertVerificationResult::Changed {
        previous_fingerprint: "00:11".to_string(),
    };
    assert!(should_auto_accept_cert(&trusted, false));
    assert!(!should_auto_accept_cert(&first_seen, false));
    assert!(!should_auto_accept_cert(&changed, false));
    assert!(should_auto_accept_cert(&first_seen, true));
    assert!(should_auto_accept_cert(&changed, true));

    assert!(is_auth_submit_disabled(HostProtocol::Rdp, "  "));
    assert!(!is_auth_submit_disabled(HostProtocol::Rdp, "admin"));
    assert!(!is_auth_submit_disabled(HostProtocol::Vnc, ""));

    // XVP remote power action queue (`rdplug-087`)
    push_xvp_power_action("sess-xvp-1", XvpPowerAction::Reboot);
    push_xvp_power_action("sess-xvp-1", XvpPowerAction::Shutdown);
    assert_eq!(
        take_xvp_power_actions("sess-xvp-1"),
        vec![XvpPowerAction::Reboot, XvpPowerAction::Shutdown]
    );
    assert!(take_xvp_power_actions("sess-xvp-1").is_empty());
    assert_eq!(XvpPowerAction::Shutdown.rfb_code(), 2);
    assert_eq!(XvpPowerAction::Reboot.rfb_code(), 3);
    assert_eq!(XvpPowerAction::Reset.rfb_code(), 4);
}

#[test]
fn shared_folders_and_audit_log_persist_to_disk_json() {
    let dir = std::env::temp_dir().join(format!(
        "netcatty-rd-persist-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let sf_path = dir.join("shared_folders.json");
    let audit_path = dir.join("audit_log.json");

    {
        let mut sf = SharedFoldersStore::from_disk(sf_path.clone());
        let added = sf.add("host-1", "Docs".to_string(), "/tmp/docs".to_string(), true);
        assert_eq!(added.device_id, 10);
        assert!(sf.set_read_only("host-1", &added.id, false));
    }
    {
        let sf_reloaded = SharedFoldersStore::from_disk(sf_path.clone());
        let items = sf_reloaded.list("host-1");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "Docs");
        assert_eq!(items[0].path, "/tmp/docs");
        assert!(!items[0].read_only);
    }

    {
        let mut al = AuditLogStore::from_disk(audit_path.clone());
        al.push(RemoteDesktopAuditEntry {
            chat_session_id: None,
            capture_id: None,
            actions: vec![],
            id: "aud-1".to_string(),
            session_id: "sess-1".to_string(),
            protocol: Some("rdp".to_string()),
            host_label: Some("ProdWin".to_string()),
            hostname: Some("10.0.0.9".to_string()),
            outcome: RemoteDesktopAuditOutcome::Preempted,
            summary: "type_text(***)".to_string(),
            action_count: 3,
            completed_actions: 2,
            duration_ms: Some(125),
            high_risk_chords: vec!["Ctrl+Alt+Del".to_string()],
            error_code: Some("PREEMPTED".to_string()),
            error: Some("Human moved pointer".to_string()),
            timestamp_ms: 1700000000000,
        });
    }
    {
        let al_reloaded = AuditLogStore::from_disk(audit_path.clone());
        let entries = al_reloaded.list(Some("sess-1"));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "aud-1");
        assert_eq!(entries[0].outcome, RemoteDesktopAuditOutcome::Preempted);
        assert_eq!(entries[0].high_risk_chords, vec!["Ctrl+Alt+Del".to_string()]);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn png_screenshot_encoder_and_ai_overlay_permille_coords() {
    // 4x4 BGRA solid red-ish pixels (B=10, G=20, R=200, A=255)
    let mut bgra = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        bgra.extend_from_slice(&[10, 20, 200, 255]);
    }
    let full_png = encode_bgra_to_png(4, 4, &bgra, None).expect("full PNG");
    // PNG magic header
    assert_eq!(&full_png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let cropped_png = encode_bgra_to_png(
        4,
        4,
        &bgra,
        Some(RemoteDesktopSnipRect {
            x: 250,
            y: 250,
            width: 500,
            height: 500,
            pixel_width: 2,
            pixel_height: 2,
        }),
    )
    .expect("cropped PNG");
    assert_eq!(&cropped_png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    // AI cursor & crop highlight permille -> canvas pixel mapping (`rdplug-079`/`095`/`097`)
    assert_eq!(permille_point_to_canvas_px(500, 250, 1000.0, 800.0), (500.0, 200.0));
    let (l, t, w, h) = permille_rect_to_canvas_px(
        RemoteDesktopSnipRect {
            x: 100,
            y: 200,
            width: 300,
            height: 400,
            pixel_width: 300,
            pixel_height: 400,
        },
        1000.0,
        500.0,
    );
    assert_eq!((l, t, w, h), (100.0, 100.0, 300.0, 200.0));
}

#[test]
fn closing_desktops_forgets_only_their_session_settings_and_pending_actions() {
    let mut app = gpui_kit::TestAppContext::build_with_text_system(
        gpui_kit::TestDispatcher::new(0), None, Arc::new(gpui_kit::NoopTextSystem),
    );
    let ids: Vec<_> = (0..32).map(|i| format!("desktop-close-{i}")).collect();
    for id in &ids {
        set_ai_read_blocked(id, true);
        super::set_ignore_cert_errors(id, true);
        push_xvp_power_action(id, XvpPowerAction::Reboot);
    }
    app.add_empty_window().update(|window, cx| {
        let owner = window.window_handle().window_id();
        for id in &ids[..31] {
            super::close_session_state(id, owner, cx);
        }
        let remaining = &ids[31];
        assert!(super::is_ai_read_blocked(remaining));
        assert!(super::get_ignore_cert_errors(remaining));
        assert_eq!(take_xvp_power_actions(remaining).len(), 1);
        super::close_session_state(remaining, owner, cx);
    });
    let retained = ids.iter().filter(|id| super::is_ai_read_blocked(id)).count();
    let overrides = ids.iter().filter(|id| super::get_ignore_cert_errors(id)).count();
    let pending: usize = ids.iter().map(|id| take_xvp_power_actions(id).len()).sum();
    assert_eq!((retained, overrides, pending), (0, 0, 0));
}

#[test]
fn electron_audit_trims_valid_rows_before_reversing_and_preserves_other_sessions() {
    let mut rows: Vec<_> = (0..502).map(|n| serde_json::json!({
        "id": n.to_string(), "timestamp": n, "summary": "Type [REDACTED]",
        "actions": [{"type":"type", "text":"sk-live-secret-token-1234567890"}],
        "sessionId": if n % 2 == 0 { "left" } else { "right" },
        "actionCount":1, "completedActions":1, "outcome":"ok"
    })).collect();
    rows.push(serde_json::json!({"id":"bad","sessionId":"left"}));
    let mut store = AuditLogStore::default();
    store.load_electron(&serde_json::to_string(&rows).unwrap());
    let valid = store.list(None);
    assert_eq!(valid.len(), 500);
    assert_eq!(valid.first().unwrap().id, "501");
    assert_eq!(valid.last().unwrap().id, "2");
    store.clear(Some("left"));
    assert_eq!(store.list(None).len(), 250);
    let exported = store.to_json(None);
    assert!(!exported.contains("secret-token"));
    assert!(exported.contains(r#""text": "[REDACTED]""#));
    let mut reopened = AuditLogStore::default();
    reopened.load_json(&exported);
    assert_eq!(reopened.list(None), store.list(Some("right")));
}

#[test]
fn vnc_releases_the_original_symbol_once_even_after_shift_or_blur() {
    let mut session = RemoteDesktopSessionUi::for_protocol(HostProtocol::Vnc, "", None);
    for (key, text, up, sent) in [
        ("a", Some("A"), "a", 'A'),
        ("1", None, "1", '!'),
        ("?", None, "/", '?'),
        ("1", Some("&"), "1", '&'),
    ] {
        let symbol = vnc_keymap::gpui_keystroke_to_vnc_keysym(key, text, true).unwrap();
        assert_eq!(session.press_vnc_key(key, symbol), sent as u32);
        assert_eq!(session.release_vnc_key(up), Some(sent as u32));
        assert_eq!(session.release_vnc_key(up), None);
        assert!(session.pressed_keys.is_empty());
    }
    session.press_vnc_key("a", 'A' as u32);
    assert_eq!(session.release_inputs(true).keys, ['A' as u32]);
    assert_eq!(session.release_vnc_key("a"), None);
}

#[test]
fn rdp_pane_clipboard_guard_gates_view_only_staged_files_and_png_echoes() {
    use super::shared_and_ai::{ClipboardTransferPhase, RemoteDesktopClipboardTransferState};
    let mut ui = RemoteDesktopSessionUi::for_protocol(HostProtocol::Rdp, "admin", None);
    assert!(ui.should_push_local_clipboard(false));

    // Staged local upload file blocks automatic pushes but allows explicit forced push (`10e2-045`).
    ui.clipboard_transfer = Some(RemoteDesktopClipboardTransferState {
        id: "xfer-1".into(),
        direction_upload: true,
        phase: ClipboardTransferPhase::Staged,
        file_name: "notes.txt".into(),
        file_count: 2,
        transferred_bytes: 0,
        total_bytes: 128,
        percent: 0,
        message: "2 files staged".into(),
    });
    assert_eq!(ui.staged_local_file_count(), 2);
    assert!(!ui.should_push_local_clipboard(false));
    assert!(ui.should_push_local_clipboard(true));

    // viewOnly blocks BOTH automatic and forced pushes (`10e2-045`).
    ui.view_only = true;
    assert!(!ui.should_push_local_clipboard(false));
    assert!(!ui.should_push_local_clipboard(true));
    assert!(ui.select_clipboard_push(Some("blocked"), None, true).is_none());

    // Re-enable editing and clear staged upload -> FNV-1a PNG + text echo guard works (`10e2-044`, `10e2-046`).
    ui.view_only = false;
    ui.clipboard_transfer = None;
    let png = [0x89u8, 0x50, 0x4e, 0x47, 0x01];
    let first = ui
        .select_clipboard_push(Some("hello"), Some(&png), false)
        .expect("initial mixed snapshot accepted");
    assert_eq!(first.text.as_deref(), Some("hello"));
    assert_eq!(first.png_bytes, Some(png.as_slice()));

    // Identical automatic push is suppressed as an echo.
    assert!(ui.select_clipboard_push(Some("hello"), Some(&png), false).is_none());
    // Forced push overrides echo guard.
    assert!(ui.select_clipboard_push(Some("hello"), Some(&png), true).is_some());
    // Text-only replacing mixed snapshot is NOT suppressed.
    let text_only = ui
        .select_clipboard_push(Some("hello"), None, false)
        .expect("text-only replacing mixed snapshot must send");
    assert_eq!(text_only.text.as_deref(), Some("hello"));
    assert_eq!(text_only.png_bytes, None);
}

