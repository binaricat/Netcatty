fn main() {
    println!("cargo:rerun-if-changed=src/macos_browser_downloads.h");
    println!("cargo:rerun-if-changed=src/macos_webview.m");
    println!("cargo:rerun-if-changed=src/macos_browser_snapshot.h");
    println!("cargo:rerun-if-changed=src/macos_browser_focus.h");
    println!("cargo:rerun-if-changed=src/macos_browser_certificate.h");

    // The host selects the cc build dependency; the target selects the WebView.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/macos_webview.m")
            .flag("-fobjc-arc")
            .flag("-fmodules")
            .flag("-Wno-deprecated-declarations")
            .compile("netcatty_macos_webview");

        println!("cargo:rustc-link-lib=framework=WebKit");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=Network");
        println!("cargo:rustc-link-lib=framework=Security");
    }
}
