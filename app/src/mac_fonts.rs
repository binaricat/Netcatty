//! GPUI's memory fonts are not visible to CoreText cascade matching.
use core_foundation::{base::{CFType, CFTypeRef, TCFType}, string::{CFString, CFStringRef}, url::{CFURL, CFURLRef}};
use std::io::Write;
use tempfile::NamedTempFile;

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    fn CTFontCreateWithName(name: CFStringRef, size: f64, matrix: *const std::ffi::c_void) -> CFTypeRef;
    fn CTFontCopyFamilyName(font: CFTypeRef) -> CFStringRef;
    fn CTFontCopyPostScriptName(font: CFTypeRef) -> CFStringRef;
    fn CTFontManagerRegisterFontsForURL(url: CFURLRef, scope: u32, error: *mut *mut std::ffi::c_void) -> bool;
}

// Keep the backing files alive until the application event loop exits.
#[cfg(not(test))]
pub(crate) fn register() -> Vec<NamedTempFile> {
    use gpui_kit::AssetSource as _;
    let sarasa = crate::assets::AppAssets
        .load("fonts/SarasaMonoSC-Regular.ttf")
        .ok()
        .flatten();
    let nerd = crate::assets::AppAssets
        .load("fonts/SymbolsNerdFontMono-Regular.ttf")
        .ok()
        .flatten();
    let mut entries: Vec<(&str, &str, &[u8])> = Vec::with_capacity(2);
    if let Some(bytes) = sarasa.as_deref() {
        entries.push(("Sarasa Mono SC", "Sarasa-Mono-SC-Regular", bytes));
    }
    if let Some(bytes) = nerd.as_deref() {
        entries.push(("Symbols Nerd Font Mono", "SymbolsNFM", bytes));
    }
    register_from_bytes(&entries)
}

#[cfg(test)]
pub(crate) fn register() -> Vec<NamedTempFile> {
    register_from_bytes(&[
        (
            "Sarasa Mono SC",
            "Sarasa-Mono-SC-Regular",
            include_bytes!("../assets/fonts/SarasaMonoSC-Regular.ttf").as_slice(),
        ),
        (
            "Symbols Nerd Font Mono",
            "SymbolsNFM",
            include_bytes!("../assets/fonts/SymbolsNerdFontMono-Regular.ttf").as_slice(),
        ),
    ])
}

// CoreText may return a substitute for a missing font. Match the returned
// face explicitly instead of materializing two catalogs of every installed font.
fn installed(family: &str, postscript: &str) -> bool {
    [postscript, family].into_iter().any(|query| {
        let name = CFString::new(query);
        // SAFETY: name lives through the call. CoreText Create/Copy results
        // are owned and wrapped exactly once after checking for null.
        unsafe {
            let raw = CTFontCreateWithName(name.as_concrete_TypeRef(), 12., std::ptr::null());
            if raw.is_null() { return false; }
            let font = CFType::wrap_under_create_rule(raw);
            let matches = |raw: CFStringRef, expected: &str| {
                !raw.is_null() && CFString::wrap_under_create_rule(raw)
                    .to_string().eq_ignore_ascii_case(expected)
            };
            matches(CTFontCopyPostScriptName(font.as_CFTypeRef()), postscript)
                || matches(CTFontCopyFamilyName(font.as_CFTypeRef()), family)
        }
    })
}

fn register_from_bytes(entries: &[(&str, &str, &[u8])]) -> Vec<NamedTempFile> {
    let mut files = Vec::new();
    for &(family, name, bytes) in entries {
        if installed(family, name) {
            continue;
        }
        match register_one(bytes) {
            Ok(file) => files.push(file),
            Err(err) => eprintln!("netcatty-gpui: CoreText fallback unavailable for {family}: {err}"),
        }
    }
    files
}

fn register_one(bytes: &[u8]) -> std::io::Result<NamedTempFile> {
    let mut file = tempfile::Builder::new().suffix(".ttf").tempfile()?;
    file.write_all(bytes)?;
    let url = CFURL::from_path(file.path(), false).ok_or_else(|| std::io::Error::other("invalid font URL"))?;
    // Data-only descriptors fail with 303. The single-URL API completes synchronously.
    const PROCESS: u32 = 1;
    // SAFETY: the URL is live throughout the call, and the error out-parameter is optional.
    if !unsafe { CTFontManagerRegisterFontsForURL(url.as_concrete_TypeRef(), PROCESS, std::ptr::null_mut()) } {
        return Err(std::io::Error::other("font registration rejected"));
    }
    Ok(file)
}

#[cfg(test)]
#[test]
fn core_text_substitutions_dont_mask_missing_faces() {
    assert!(installed("Helvetica", "Helvetica"));
    assert!(!installed("Netcatty Missing 0x3c7f", "NetcattyMissing-0x3c7f"));
}
