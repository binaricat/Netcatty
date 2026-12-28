fn main() {
    println!("cargo:rustc-check-cfg=cfg(netcatty_recovery)");
    println!("cargo:rustc-cfg=netcatty_recovery");
    println!("cargo:rustc-check-cfg=cfg(feature, values(\"ui-tests\"))");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(netcatty_recovery_minimal)");
    if std::env::var_os("CARGO_FEATURE_PROFILE_ROUNDTRIP").is_none() {
        println!("cargo:rustc-cfg=netcatty_recovery_minimal");
    }
}
