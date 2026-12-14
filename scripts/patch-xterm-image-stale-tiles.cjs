#!/usr/bin/env node
/* global process, console */
"use strict";

const fs = require("node:fs");
const path = require("node:path");

const EXPECTED_VERSION = "0.10.0-beta.292";

// Text writes clear HAS_EXTENDED but leave sparse image tiles behind (#4801).
// Only Kitty placements should survive those writes. Layer/zIndex cannot identify
// Kitty: SIXEL, IIP and Kitty all use top/0, so carry a Kitty-only storage marker.
// Pinned-version workaround until the addon is upgraded; patch both runtime bundles.
const PATCHES = [
  {
    file: "lib/addon-image.js",
    original: 'this._addImageOpts={scrolling:!0,layer:"top",zIndex:0,cursorPos:"iip"},this._previousOnImageDeleted=',
    replacement: 'this._addImageOpts={scrolling:!0,layer:"top",zIndex:0,cursorPos:"iip",kitty:!0},this._previousOnImageDeleted=',
  },
  {
    file: "lib/addon-image.mjs",
    original: 'this._addImageOpts={scrolling:!0,layer:"top",zIndex:0,cursorPos:"iip"};this._previousOnImageDeleted=',
    replacement: 'this._addImageOpts={scrolling:!0,layer:"top",zIndex:0,cursorPos:"iip",kitty:!0};this._previousOnImageDeleted=',
  },
  {
    file: "lib/addon-image.js",
    original: "layer:A.layer,zIndex:A.zIndex}",
    replacement: "layer:A.layer,zIndex:A.zIndex,kitty:A.kitty}",
  },
  {
    file: "lib/addon-image.mjs",
    original: "layer:t.layer,zIndex:t.zIndex}",
    replacement: "layer:t.layer,zIndex:t.zIndex,kitty:t.kitty}",
  },
  {
    file: "lib/addon-image.js",
    original: "if(!e||void 0===e.imageId||-1===e.imageId)continue;s=e}",
    replacement: "if(!e||void 0===e.imageId||-1===e.imageId||!this._images.get(e.imageId)?.kitty)continue;s=e}",
  },
  {
    file: "lib/addon-image.mjs",
    original: "if(!u||u.imageId===void 0||u.imageId===-1)continue;_=u}",
    replacement: "if(!u||u.imageId===void 0||u.imageId===-1||!this._images.get(u.imageId)?.kitty)continue;_=u}",
  },
  {
    file: "lib/addon-image.js",
    original: "if(!e||e.imageId!==o||e.tileId!==t+d)break;d++",
    replacement: "if(!e||e.imageId!==o||e.tileId!==t+d||(!a?.kitty&&!(268435456&A.getBg(i))))break;d++",
  },
  {
    file: "lib/addon-image.mjs",
    original: "if(!f||f.imageId!==l||f.tileId!==u+p)break;p++",
    replacement: "if(!f||f.imageId!==l||f.tileId!==u+p||(!C?.kitty&&!(g.getBg(I)&268435456)))break;p++",
  },
];

function patchImageSource(source, patch) {
  const originalCount = source.split(patch.original).length - 1;
  const patchedCount = source.split(patch.replacement).length - 1;
  if (originalCount === 1 && patchedCount === 0) {
    return { source: source.replace(patch.original, patch.replacement), changed: true };
  }
  if (originalCount === 0 && patchedCount === 1) return { source, changed: false };
  throw new Error(
    `${patch.file}: unexpected image-stale-tiles patch shape ` +
      `(original=${originalCount}, patched=${patchedCount})`,
  );
}

function patchInstalledImage(root = process.cwd()) {
  const base = path.resolve(root, "node_modules/@xterm/addon-image");
  const version = JSON.parse(fs.readFileSync(path.join(base, "package.json"), "utf8")).version;
  if (version !== EXPECTED_VERSION) {
    throw new Error(`unsupported @xterm/addon-image version ${version}; expected ${EXPECTED_VERSION}`);
  }
  // Validate both complete bundles before writing either one.
  const files = new Map();
  let changed = 0;
  for (const patch of PATCHES) {
    const source = files.get(patch.file) ?? fs.readFileSync(path.join(base, patch.file), "utf8");
    const result = patchImageSource(source, patch);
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
    const result = patchInstalledImage();
    console.log(`[patch-xterm-image-stale-tiles] changed=${result.changed} checked=${result.checked}`);
  } catch (error) {
    console.error(`[patch-xterm-image-stale-tiles] ERROR: ${error.message}`);
    process.exitCode = 1;
  }
}

module.exports = { EXPECTED_VERSION, PATCHES, patchImageSource, patchInstalledImage };
