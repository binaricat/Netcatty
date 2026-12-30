# Netcatty patch

Upstream crate: gpui-pre-windows 0.3.15, a snapshot of Zed's gpui_windows
at a36d4850f3c087bfef8a3552e2e15d72d97efdf4, Apache-2.0.
Registry archive SHA256:
`b0613af77cece0b3ed9086a77a4f799010ff9f0ce2be32766e5eea738a7c1858`.
Original Cargo manifest and source/license are preserved; workspace lockfile
replaces the crate-specific registry lockfile.

The DirectWrite fallback builder previously searched only system fonts, and
passed a null collection to AddMapping (also system-only). Netcatty registers
Sarasa Mono SC and Nerd symbols in the private in-memory font collection.
Resolve each configured family in that collection first, then the system
collection, and map its Unicode ranges against that actual collection. Preserve
configured-family ordering and ordinary system fallback mappings.

Invalidate font-to-ID resolution after new fonts register or system collection
refreshes, without deleting prior FontInfo or invalidating live glyph layouts.
Report glyph index 0 (the reserved .notdef glyph) as missing, not as coverage.

On Windows, run the headless regression from the workspace root with
`cargo test --locked -p gpui-pre-windows --lib deferred_terminal_fonts_replace_cached_fallbacks`.
It exercises the terminal's two-stage font registration and checks the actual
faces, private collection, byte indices and glyph IDs for mixed text.

When a requested primary family is absent from both the private and system font
collections (for example macOS Menlo migrated from Electron settings onto
Windows), fall back to the first available family in `font.fallbacks` instead
of returning `None` and letting GPUI drop to the proportional system UI font.
