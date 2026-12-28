fn main() {
    println!("cargo:rustc-check-cfg=cfg(netcatty_recovery)");
    // The independent recovery package can omit only its optional profile fixture tests.
    println!("cargo:rustc-check-cfg=cfg(netcatty_recovery_minimal)");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        compile_windows_version_info();
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Large debug binaries exceed the compact unwind offset limit of
        // Apple's linker. Rust ships a Mach-O linker alongside the compiler.
        if std::env::var("PROFILE").as_deref() == Ok("debug")
            && std::env::var_os("RUSTC_LINKER").is_none()
        {
            let rustc = std::env::var_os("RUSTC").unwrap();
            let host = std::env::var("HOST").unwrap();
            let output = std::process::Command::new(rustc)
                .args(["--print", "sysroot"])
                .output()
                .expect("read Rust sysroot");
            let root = String::from_utf8(output.stdout).unwrap();
            let linker = std::path::Path::new(root.trim())
                .join("lib/rustlib").join(host).join("bin/gcc-ld/ld64.lld");
            if linker.is_file() {
                println!("cargo:rustc-link-arg-bin=netcatty-gpui=-fuse-ld={}", linker.display());
            }
        }
        // Mach-O keeps a separate export trie even after stripping symbols.
        // Hide Rust v0 nested and generic functions in the desktop executable.
        // Leave named C/Objective-C entry points and debug symbols intact.
        for pattern in ["__RNv*", "__RINv*"] {
            println!("cargo:rustc-link-arg-bin=netcatty-gpui=-Wl,-unexported_symbol,{pattern}");
        }
    }
}

// Embed the public Windows executable identity before packaging or signing.
// The internal Cargo target deliberately keeps its existing name.
fn compile_windows_version_info() {
    println!("cargo:rerun-if-changed=assets/netcatty.ico");
    let version = env!("CARGO_PKG_VERSION");
    let major: u16 = env!("CARGO_PKG_VERSION_MAJOR")
        .parse()
        .expect("PE version major");
    let minor: u16 = env!("CARGO_PKG_VERSION_MINOR")
        .parse()
        .expect("PE version minor");
    let patch: u16 = env!("CARGO_PKG_VERSION_PATCH")
        .parse()
        .expect("PE version patch");
    // Stable PE versions end in .0. Put RC builds in the preceding revision
    // range so even a minor/major rollover sorts below its final release.
    let (major, minor, patch, revision) = match env!("CARGO_PKG_VERSION_PRE").strip_prefix("rc.") {
        Some(rc) => {
            let core = (u64::from(major) << 32) | (u64::from(minor) << 16) | u64::from(patch);
            let previous = core.checked_sub(1).expect("RC must follow 0.0.0");
            ((previous >> 32) as u16, (previous >> 16) as u16, previous as u16,
             rc.parse::<u16>().expect("PE candidate revision"))
        }
        None => (major, minor, patch, 0),
    };
    let resource = format!(
        r#"
1 ICON "netcatty.ico"

1 VERSIONINFO
 FILEVERSION {major},{minor},{patch},{revision}
 PRODUCTVERSION {major},{minor},{patch},{revision}
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0x0L
 FILEOS 0x40004L
 FILETYPE 0x1L
 FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "binaricat\0"
            VALUE "FileDescription", "Netcatty\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "InternalName", "Netcatty\0"
            VALUE "OriginalFilename", "Netcatty.exe\0"
            VALUE "ProductName", "Netcatty\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let icon_source = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"),
    )
    .join("assets")
    .join("netcatty.ico");
    std::fs::copy(&icon_source, out_dir.join("netcatty.ico"))
        .expect("copy Windows application icon");
    let path = out_dir.join("netcatty-version.rc");
    std::fs::write(&path, resource).expect("write Windows version resource");
    embed_resource::compile_for(&path, ["netcatty-gpui"], embed_resource::NONE)
        .manifest_required()
        .expect("embed Netcatty Windows version resource");
}
