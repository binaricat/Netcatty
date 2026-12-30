//! Read back the icon that AppKit shows for this process, on the main thread.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/app_icon.rs"]
mod app_icon;

#[cfg(target_os = "macos")]
fn main() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    let main = MainThreadMarker::new().expect("AppKit main thread");
    let app = NSApplication::sharedApplication(main);
    let dir = tempfile::tempdir().unwrap();
    for variant in app_icon::GROUPS.iter().flat_map(|(_, group)| *group) {
        assert!(app_icon::apply_dock(variant, main));
        let shown = app
            .applicationIconImage()
            .unwrap()
            .TIFFRepresentation()
            .unwrap();
        std::fs::write(
            dir.path().join(format!("{}.tiff", variant.id)),
            shown.to_vec(),
        )
        .unwrap();
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let result = std::process::Command::new("/usr/bin/swift")
        .arg(root.join("../scripts/check-dock-icon.swift"))
        .arg(root.join("assets/brand/variants/macos"))
        .arg(dir.path())
        .status()
        .unwrap();
    assert!(result.success());
}

#[cfg(not(target_os = "macos"))]
fn main() {}
