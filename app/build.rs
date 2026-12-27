fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Mach-O keeps a separate export trie even after stripping symbols.
        // Hide Rust v0 nested and generic functions in the desktop executable.
        // Leave named C/Objective-C entry points and debug symbols intact.
        for pattern in ["__RNv*", "__RINv*"] {
            println!("cargo:rustc-link-arg-bin=netcatty-gpui=-Wl,-unexported_symbol,{pattern}");
        }
    }
}
