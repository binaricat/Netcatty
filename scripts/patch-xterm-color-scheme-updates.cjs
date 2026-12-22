#!/usr/bin/env node
/* global process, console */
"use strict";

const fs = require("node:fs");
const path = require("node:path");

const EXPECTED_VERSIONS = {
  xterm: "6.1.0-beta.292",
};

const ON_CHANGE_COLORS_ORIGINAL =
  "this._register(this._inputHandler.onRequestColorSchemeQuery(()=>this._reportColorScheme()))," +
  "this._register(this._themeService.onChangeColors(()=>{this.coreService.decPrivateModes.colorSchemeUpdates&&this._reportColorScheme()}))";

const ON_CHANGE_COLORS_REPLACEMENT =
  "this._lastColorScheme=this._getColorScheme()," +
  "this._register(this._inputHandler.onRequestColorSchemeQuery(()=>this._reportColorScheme()))," +
  "this._register(this._themeService.onChangeColors(()=>{const e=this._getColorScheme();e!==this._lastColorScheme&&(this._lastColorScheme=e,this.coreService.decPrivateModes.colorSchemeUpdates&&this._reportColorScheme())}))";

// DEC Private Mode 2031 (color scheme updates) should only emit CSI ? 997 ; Ps n
// when the computed dark/light polarity (1 vs 2) actually changes, not on cursor
// color (OSC 12/112), ANSI palette (OSC 4/104), or no-op theme re-applications.
// Explicit CSI ? 996 n queries continue to report unconditionally.
const PATCHES = [
  {
    file: "xterm/lib/xterm.js",
    original:
      "_reportColorScheme(){if(!this._themeService)return;const e=E.rgb.relativeLuminance(this._themeService.colors.background.rgba>>8)<E.rgb.relativeLuminance(this._themeService.colors.foreground.rgba>>8)?1:2;this.coreService.triggerDataEvent(`\x1b[?997;${e}n`)}",
    replacement:
      "_getColorScheme(){if(!this._themeService)return;return E.rgb.relativeLuminance(this._themeService.colors.background.rgba>>8)<E.rgb.relativeLuminance(this._themeService.colors.foreground.rgba>>8)?1:2}_reportColorScheme(){const e=this._getColorScheme();if(void 0===e)return;this._lastColorScheme=e,this.coreService.triggerDataEvent(`\x1b[?997;${e}n`)}",
  },
  {
    file: "xterm/lib/xterm.mjs",
    original:
      "_reportColorScheme(){if(!this._themeService)return;let e=Z.relativeLuminance(this._themeService.colors.background.rgba>>8),t=Z.relativeLuminance(this._themeService.colors.foreground.rgba>>8),r=e<t?1:2;this.coreService.triggerDataEvent(`\\x1B[?997;${r}n`)}",
    replacement:
      "_getColorScheme(){if(!this._themeService)return;let e=Z.relativeLuminance(this._themeService.colors.background.rgba>>8),t=Z.relativeLuminance(this._themeService.colors.foreground.rgba>>8);return e<t?1:2}_reportColorScheme(){let r=this._getColorScheme();if(r===void 0)return;this._lastColorScheme=r,this.coreService.triggerDataEvent(`\\x1B[?997;${r}n`)}",
  },
  {
    file: "xterm/lib/xterm.js",
    original: ON_CHANGE_COLORS_ORIGINAL,
    replacement: ON_CHANGE_COLORS_REPLACEMENT,
  },
  {
    file: "xterm/lib/xterm.mjs",
    original: ON_CHANGE_COLORS_ORIGINAL,
    replacement: ON_CHANGE_COLORS_REPLACEMENT,
  },
];

function patchXtermSource(source, patch) {
  // Check the fully patched shape first, then reject any additional original
  // occurrences in the remainder so partial/duplicate matches fail closed.
  const patchedCount = source.split(patch.replacement).length - 1;
  if (patchedCount === 1 && !source.replace(patch.replacement, () => "").includes(patch.original)) {
    return { source, changed: false };
  }
  const originalCount = source.split(patch.original).length - 1;
  if (patchedCount === 0 && originalCount === 1) {
    return { source: source.replace(patch.original, () => patch.replacement), changed: true };
  }
  throw new Error(`${patch.file}: unexpected color-scheme-updates patch shape (original=${originalCount}, patched=${patchedCount})`);
}

function patchInstalledXterm(root = process.cwd()) {
  const base = path.resolve(root, "node_modules/@xterm");
  for (const [name, expected] of Object.entries(EXPECTED_VERSIONS)) {
    const actual = JSON.parse(fs.readFileSync(path.join(base, name, "package.json"), "utf8")).version;
    if (actual !== expected) throw new Error(`unsupported @xterm/${name} version ${actual}; expected ${expected}`);
  }
  // Validate every bundle before writing any, so a changed dependency cannot
  // leave an installation partially patched.
  const files = new Map();
  let changed = 0;
  for (const patch of PATCHES) {
    const source = files.get(patch.file) ?? fs.readFileSync(path.join(base, patch.file), "utf8");
    const result = patchXtermSource(source, patch);
    files.set(patch.file, result.source);
    if (result.changed) changed++;
  }
  if (changed) {
    for (const [file, source] of files) fs.writeFileSync(path.join(base, file), source);
    fs.rmSync(path.resolve(root, "node_modules/.vite"), { recursive: true, force: true });
  }
  return { changed, checked: PATCHES.length };
}

if (require.main === module) {
  try {
    const result = patchInstalledXterm();
    console.log(`[patch-xterm-color-scheme-updates] changed=${result.changed} checked=${result.checked}`);
  } catch (error) {
    console.error(`[patch-xterm-color-scheme-updates] ERROR: ${error.message}`);
    process.exitCode = 1;
  }
}

module.exports = { EXPECTED_VERSIONS, PATCHES, patchXtermSource, patchInstalledXterm };
