use super::*;
use serde_json::json;
use std::io::Write;

fn build_zip(manifest: &Value) -> Cursor<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("netcatty.plugin.json", opts).unwrap();
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        zip.start_file("index.js", opts).unwrap();
        zip.write_all(b"export default { activate() {} };").unwrap();
        zip.finish().unwrap();
    }
    buf.set_position(0);
    buf
}

fn view_manifest(features: Value, api_range: &str) -> Value {
    json!({
        "manifestVersion": 1,
        "name": "view-plugin",
        "id": "com.example.viewv2",
        "version": "1.0.0",
        "publisher": "Example",
        "displayName": "View V2",
        "engines": {
            "api": api_range,
            "netcatty": ">=0.0.0"
        },
        "main": { "browser": "index.js" },
        "features": features,
        "contributes": {
            "views": [{
                "id": "com.example.viewv2.panel",
                "title": "Panel",
                "location": "panel"
            }]
        }
    })
}

#[test]
fn accepts_both_views_host_drawn_and_v2_in_required_and_optional_for_api_0_2() {
    for features in [
        json!({ "required": ["views.host-drawn"] }),
        json!({ "required": ["views.host-drawn.v2"] }),
        json!({ "optional": ["views.host-drawn.v2"] }),
        json!({ "required": ["views.host-drawn"], "optional": ["views.host-drawn.v2"] }),
    ] {
        let manifest = view_manifest(features, ">=0.2.0 <0.3.0");
        let dir = tempfile::tempdir().unwrap();
        let summary = unpack(build_zip(&manifest), dir.path(), "deadbeef", Purpose::Admission)
            .expect("manifest with views.host-drawn(.v2) should pass admission");
        assert_eq!(summary.id, "com.example.viewv2");
        assert!(declares_host_drawn_view(&manifest["features"]));
    }
}

#[test]
fn rejects_old_electron_api_range_for_host_drawn_views() {
    let manifest = view_manifest(json!({ "required": ["views.host-drawn.v2"] }), ">=0.1.0 <0.2.0");
    let dir = tempfile::tempdir().unwrap();
    let err = unpack(build_zip(&manifest), dir.path(), "deadbeef", Purpose::Admission).unwrap_err();
    assert!(
        err.to_string().contains("0.2.0"),
        "expected rebuild guidance error, got: {err}"
    );
}

#[test]
fn negotiates_required_vs_optional_features_cleanly() {
    let supported = &[
        "views.host-drawn",
        "views.host-drawn.v2",
        "views.viewport",
        "filesystem.directory-enumeration",
    ];

    // Both v1 & v2 supported, unsupported optional silently omitted
    let features = json!({
        "required": ["views.host-drawn.v2"],
        "optional": ["views.host-drawn", "views.viewport", "future.unimplemented"]
    });
    let enabled = negotiate_features(&features, supported).unwrap();
    assert_eq!(
        enabled,
        vec![
            "views.host-drawn".to_string(),
            "views.host-drawn.v2".to_string(),
            "views.viewport".to_string(),
        ]
    );

    // Unsupported required feature MUST fail negotiation
    let missing_required = json!({
        "required": ["views.host-drawn.v2", "future.required"],
        "optional": ["views.viewport"]
    });
    assert!(negotiate_features(&missing_required, supported).is_err());

    // Host without directory-enumeration omits it when optional, rejects when required
    let no_dir_supported = &["views.host-drawn", "views.host-drawn.v2"];
    let opt_dir = json!({
        "required": ["views.host-drawn.v2"],
        "optional": ["filesystem.directory-enumeration"]
    });
    assert_eq!(
        negotiate_features(&opt_dir, no_dir_supported).unwrap(),
        vec!["views.host-drawn.v2".to_string()]
    );
    let req_dir = json!({
        "required": ["filesystem.directory-enumeration"]
    });
    assert!(negotiate_features(&req_dir, no_dir_supported).is_err());
}

#[test]
fn release_candidate_plugin_compatibility_checks_the_host_and_api_separately() {
    let accepts = |host: &str, range: &str, api: &str| {
        let manifest = json!({
            "version": "1.0.0",
            "engines": {"netcatty": range, "api": api}
        });
        check_engines_for_host(&manifest, host).is_ok()
    };
    let api = "0.1.0-internal.1";
    assert!(accepts("2.0.1-rc.2", ">=0.0.0", api));
    assert!(accepts("2.0.1-rc.2", "2.0.1", api));
    assert!(accepts("2.0.1-rc.2", "2.0.1-rc.2", api));
    assert!(!accepts("2.0.1-rc.2", ">=2.0.2", api));
    assert!(!accepts("2.0.1-rc.2", "<2.0.1", api));
    assert!(!accepts("2.0.1-rc.2", ">=0.0.0", "0.1.0"));
    assert!(!accepts("2.0.1-beta.1", ">=0.0.0", api));
    assert!(!accepts("2.0.1", "2.0.1-rc.2", api));
}
