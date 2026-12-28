//! Composite `AssetSource` serving bundled distro/OS SVGs, custom icons, and
//! official font binaries alongside `gpui_kit::assets::AllAssets`.
//!
//! `AllAssets::load` returns an error for missing paths, so we check `BundledAssets`
//! first (returning `Ok(None)` for unknown paths) and fall through to `AllAssets`
//! for all Lucide icons.

use std::borrow::Cow;

use gpui_kit::{App, AssetSource, Result, SharedString};
use rust_embed::RustEmbed;

#[cfg(target_os = "windows")]
#[derive(RustEmbed)]
#[folder = "assets"]
#[include = "distro/**/*.svg"]
#[include = "shells/**/*.svg"]
#[include = "system-icons/tmux.svg"]
#[include = "port-forward/**/*.svg"]
#[include = "docker-icons/**/*.svg"]
#[include = "docker-icons/**/*.png"]
#[include = "docker-icons/NOTICE.md"]
#[include = "icons/**/*.svg"]
#[include = "ai/**/*"]
#[include = "import/**/*"]
#[include = "fonts/**/*.ttf"]
struct BundledAssets;

#[cfg(not(target_os = "windows"))]
#[derive(RustEmbed)]
#[folder = "assets"]
#[include = "distro/**/*.svg"]
#[include = "shells/**/*.svg"]
#[include = "system-icons/tmux.svg"]
#[include = "port-forward/**/*.svg"]
#[include = "docker-icons/**/*.svg"]
#[include = "docker-icons/**/*.png"]
#[include = "docker-icons/NOTICE.md"]
#[include = "icons/**/*.svg"]
#[include = "ai/**/*"]
#[include = "import/**/*"]
#[include = "fonts/**/*.ttf"]
#[exclude = "fonts/NotoColorEmojiFlags.ttf"]
struct BundledAssets;

impl AssetSource for BundledAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Ok(Self::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter_map(|name| name.starts_with(path).then(|| name.into()))
            .collect())
    }
}

/// Composite asset source registered on `gpui_kit::application()`.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = crate::app_icon::thumbnail_bytes(path) { return Ok(Some(Cow::Borrowed(bytes))); }
        if let Some(bytes) = BundledAssets.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::AllAssets.list(path)?;
        paths.extend(BundledAssets.list(path)?);
        paths.extend(crate::app_icon::GROUPS.iter().flat_map(|(_, group)| *group).map(|v| v.thumbnail).filter(|p| p.starts_with(path)).map(SharedString::from));
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Official bundled font asset paths loaded into GPUI's `TextSystem` at startup.
pub const BUNDLED_FONT_PATHS: &[&str] = &[
    "fonts/MonaSans-Regular.ttf",
    "fonts/MonaSans-Medium.ttf",
    "fonts/MonaSans-SemiBold.ttf",
    "fonts/MonaSans-Bold.ttf",
    "fonts/JetBrainsMono-Regular.ttf",
    "fonts/JetBrainsMono-Medium.ttf",
    "fonts/JetBrainsMono-SemiBold.ttf",
    "fonts/JetBrainsMono-Bold.ttf",
    "fonts/SymbolsNerdFontMono-Regular.ttf",
    #[cfg(target_os="windows")]
    "fonts/NotoColorEmojiFlags.ttf",
    "fonts/SarasaMonoSC-Regular.ttf",
];

/// Packaging runs this through the staged executable, outside the application lifecycle.
pub fn check_bundled_assets() -> Result<usize> {
    let assets = AppAssets;
    let paths = assets.list("")?;
    let server = gpui_kit::assets::IconName::Server.path();
    let required = [
        "distro/ubuntu.svg", "icons/app-logo-art.svg", "icons/app-logo-cat.svg", "shells/bash.svg", "port-forward/cloud.svg",
        "docker-icons/NOTICE.md", "import/csv.png", "ai/agents/catty.svg", server.as_ref(),
    ];
    for name in required.iter().chain(BUNDLED_FONT_PATHS) {
        anyhow::ensure!(paths.iter().any(|p| p.as_ref() == *name), "Missing bundled asset {name}");
    }
    for path in &paths {
        match assets.load(path)? {
            Some(Cow::Borrowed(bytes)) if !bytes.is_empty() => {}
            _ => anyhow::bail!("Asset {path} must be embedded in the executable"),
        }
    }
    Ok(paths.len())
}

#[cfg(test)]
/// Collect all bundled TTF font binaries ready for `cx.text_system().add_fonts(...)`.
pub fn bundled_font_bytes() -> Result<Vec<Cow<'static, [u8]>>> {
    let mut fonts = Vec::with_capacity(BUNDLED_FONT_PATHS.len());
    for path in BUNDLED_FONT_PATHS {
        let bytes = BundledAssets.load(path)?
            .ok_or_else(|| anyhow::anyhow!("Missing bundled font {path}"))?;
        fonts.push(bytes);
    }
    Ok(fonts)
}

/// UI chrome fonts registered at cold startup (~188 KiB).
const STARTUP_FONT_PATHS: &[&str] = &[
    "fonts/MonaSans-Regular.ttf",
    "fonts/MonaSans-Medium.ttf",
    "fonts/MonaSans-SemiBold.ttf",
    "fonts/MonaSans-Bold.ttf",
];

/// Shared by plugins and terminals, without the larger fallback fonts.
const MONO_FONT_PATHS: &[&str] = &[
    "fonts/JetBrainsMono-Regular.ttf",
    "fonts/JetBrainsMono-Medium.ttf",
    "fonts/JetBrainsMono-SemiBold.ttf",
    "fonts/JetBrainsMono-Bold.ttf",
];

const DEFERRED_FONT_PATHS: &[&str] = &[
    "fonts/SymbolsNerdFontMono-Regular.ttf",
    #[cfg(target_os="windows")]
    "fonts/NotoColorEmojiFlags.ttf",
    "fonts/SarasaMonoSC-Regular.ttf",
];

struct MonoFontsRegistered;
impl gpui_kit::Global for MonoFontsRegistered {}

// The CoreText fallback needs live files for the duration of the app. Share
// a single registration between terminal startup and font picker workers.
#[cfg(target_os = "macos")]
#[derive(Default, Clone)]
pub(crate) struct MacFallbackFonts(
    std::sync::Arc<std::sync::OnceLock<Vec<tempfile::NamedTempFile>>>,
);
#[cfg(target_os = "macos")]
impl gpui_kit::Global for MacFallbackFonts {}

pub(crate) fn prepare_font_access(cx: &App) -> impl FnOnce() + Send + 'static {
    #[cfg(target_os = "macos")]
    let files = cx.try_global::<MacFallbackFonts>().cloned();
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
    move || {
        #[cfg(target_os = "macos")]
        if let Some(files) = files {
            files.0.get_or_init(crate::mac_fonts::register);
        }
    }
}

struct TerminalFontsRegistered;
impl gpui_kit::Global for TerminalFontsRegistered {}

struct TerminalFontsRegistering;
impl gpui_kit::Global for TerminalFontsRegistering {}

fn load_font_paths(paths: &[&str]) -> Vec<Cow<'static, [u8]>> {
    let mut fonts = Vec::with_capacity(paths.len());
    for path in paths {
        match BundledAssets.load(path) {
            Ok(Some(bytes)) => fonts.push(bytes),
            Ok(None) => eprintln!("netcatty-gpui: missing bundled font {path}"),
            Err(err) => eprintln!("netcatty-gpui: failed to read bundled font {path}: {err}"),
        }
    }
    fonts
}

fn register_font_paths(paths: &[&str], cx: &App) -> bool {
    let fonts = load_font_paths(paths);
    if fonts.is_empty() {
        return false;
    }
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("netcatty-gpui: failed to register bundled fonts: {err}");
        return false;
    }
    true
}

fn embedded_font(path: &str) -> Option<&'static [u8]> {
    match BundledAssets::get(path)?.data {
        Cow::Borrowed(bytes) => Some(bytes),
        Cow::Owned(_) => None,
    }
}

pub(crate) fn embedded_mono_font(index: usize) -> Option<&'static [u8]> {
    embedded_font(MONO_FONT_PATHS.get(index)?)
}

/// The worker only borrows embedded bytes. No text system registration,
/// disk access or allocation of a separate fallback font per worker.
pub(crate) fn canvas_fonts() -> Option<[&'static [u8]; 2]> {
    Some([
        embedded_font("fonts/MonaSans-Regular.ttf")?,
        embedded_font("fonts/SarasaMonoSC-Regular.ttf")?,
    ])
}

pub(crate) fn register_canvas_fonts() {
    if let Some([ui, fallback]) = canvas_fonts() {
        netcatty_transport::plugin_host::register_canvas_fonts(ui, fallback);
    }
}

/// Register lightweight UI chrome fonts (Mona Sans 400-700) at cold startup.
/// Heavy terminal/CJK/Nerd fonts are deferred until first terminal or explicit preview use.
pub fn register_startup_fonts(cx: &App) {
    register_canvas_fonts();
    register_font_paths(STARTUP_FONT_PATHS, cx);
}

pub fn ensure_mono_fonts_registered(cx: &mut App) {
    if !cx.has_global::<MonoFontsRegistered>() && register_font_paths(MONO_FONT_PATHS, cx) {
        cx.set_global(MonoFontsRegistered);
    }
}

/// Register terminal monospace fonts immediately and register heavy CJK/Nerd fallback
/// fonts (~15.4 MB) off the UI thread so opening terminals or previews never stalls.
pub fn ensure_terminal_fonts_registered(cx: &mut App) {
    ensure_mono_fonts_registered(cx);
    if cx.has_global::<TerminalFontsRegistered>() || cx.has_global::<TerminalFontsRegistering>() {
        return;
    }
    let fonts = load_font_paths(DEFERRED_FONT_PATHS);
    if fonts.is_empty() {
        return;
    }
    cx.set_global(TerminalFontsRegistering);
    let text_system = cx.text_system().clone();
    let prepare = prepare_font_access(cx);
    let register = cx.background_executor().spawn(async move {
        prepare();
        text_system.add_fonts(fonts)
    });
    cx.spawn(async move |cx| {
        let result = register.await;
        let _ = cx.update(|cx| {
            cx.remove_global::<TerminalFontsRegistering>();
            match result {
                Ok(()) => {
                    cx.set_global(TerminalFontsRegistered);
                    crate::theme::terminal_appearance::refresh_system_fonts_if_initialized(cx);
                    cx.refresh_windows();
                }
                Err(err) => {
                    eprintln!("netcatty-gpui: failed to register deferred bundled fonts: {err}");
                }
            }
        });
    })
    .detach();
}

/// Register all bundled official fonts synchronously (Mona Sans 400-700, JetBrains Mono 400-700,
/// Symbols Nerd Font Mono, Sarasa Mono SC) and seed the unified font cache. Used by tests.
#[allow(dead_code)]
pub fn register_bundled_fonts(cx: &mut App) {
    register_startup_fonts(cx);
    ensure_mono_fonts_registered(cx);
    if !cx.has_global::<TerminalFontsRegistered>() && register_font_paths(DEFERRED_FONT_PATHS, cx) {
        cx.set_global(TerminalFontsRegistered);
    }
    let families = cx.text_system().all_font_names();
    crate::theme::terminal_appearance::replace_available_fonts(families, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    #[cfg(all(target_os = "macos", feature = "ui-tests"))]
    #[test]
    fn mac_fallback_files_are_lazy_and_shared_by_font_workers() {
        let app = gpui_kit::TestAppContext::single();
        let files = MacFallbackFonts::default();
        let (first, second) = app.update(|cx| {
            cx.set_global(files.clone());
            register_startup_fonts(cx);
            (prepare_font_access(cx), prepare_font_access(cx))
        });
        assert!(files.0.get().is_none());
        std::thread::scope(|s| {
            s.spawn(first);
            s.spawn(second);
        });
        let registered = files.0.get().unwrap();
        assert!(registered.iter().all(|file| file.path().exists()));
        app.update(|cx| prepare_font_access(cx)());
        assert!(std::ptr::eq(registered, files.0.get().unwrap()));
    }

    #[test]
    fn import_dialog_artwork_decodes_from_the_embedded_package() {
        for path in [
            "import/putty.png",
            "import/moba.jpg",
            "import/csv.png",
            "import/securecrt.png",
            "import/file.png",
        ] {
            let bytes = AppAssets.load(path).unwrap().expect(path);
            let picture = image::load_from_memory(&bytes).expect(path);
            assert!(picture.width() > 0 && picture.height() > 0);
        }
    }

    #[test]
    fn loads_distro_custom_and_lucide_assets() {
        let ubuntu = AppAssets
            .load("distro/ubuntu.svg")
            .expect("ubuntu svg load should not error")
            .expect("ubuntu svg should exist");
        assert!(!ubuntu.is_empty());

        for icon in [
            "import/rdp.svg",
            "icons/rdp-protocol.svg",
            "icons/jumpserver.svg",
            "icons/system-rdp-client.svg",
            "icons/system-vnc-client.svg",
            "icons/vnc-protocol.svg",
            "icons/app-logo-cat.svg",
            "icons/app-logo-face.svg",
            "icons/app-wordmark.svg",
        ] {
            let bytes = AppAssets
                .load(icon)
                .unwrap_or_else(|e| panic!("failed to load {icon}: {e}"))
                .unwrap_or_else(|| panic!("missing embedded icon {icon}"));
            assert!(!bytes.is_empty());
        }

        // The bundled Lucide Key matches Electron, whose handle is at the lower left.
        let key = AppAssets.load(IconName::Key.path().as_ref()).unwrap().unwrap();
        assert_eq!(key.as_ref(), include_bytes!("../assets/icons/key.svg"));

        let server = AppAssets
            .load(IconName::Server.path().as_ref())
            .expect("lucide Server icon load should not error")
            .expect("lucide Server icon should exist");
        assert!(!server.is_empty());

        let listed = AppAssets.list("distro/").expect("list distro assets");
        assert_eq!(listed.len(), 28);
    }

    #[test]
    fn loads_all_bundled_official_fonts() {
        let fonts = bundled_font_bytes().expect("bundled fonts should load");
        assert_eq!(fonts.len(), BUNDLED_FONT_PATHS.len());
        for (path, bytes) in BUNDLED_FONT_PATHS.iter().zip(fonts.iter()) {
            assert!(!bytes.is_empty(), "empty font binary at {path}");
            // Verify SFNT / TrueType header magic (`0x00010000` or `OTTO`)
            assert!(
                bytes.len() >= 12
                    && (bytes[0..4] == [0x00, 0x01, 0x00, 0x00] || &bytes[0..4] == b"OTTO"),
                "invalid SFNT magic in {path}: {:?}",
                &bytes[0..4]
            );
        }
    }
}
