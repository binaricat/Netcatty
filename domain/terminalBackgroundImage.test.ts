import assert from "node:assert/strict";
import test from "node:test";

import {
  DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS,
  isTerminalBackgroundImageConfigured,
  normalizeTerminalBackgroundImageBlur,
  normalizeTerminalBackgroundImageFileName,
  normalizeTerminalBackgroundImageFitMode,
  normalizeTerminalBackgroundImageOpacity,
  normalizeTerminalBackgroundImageSettings,
} from "./terminalBackgroundImage.ts";

test("background image defaults stay conservative", () => {
  assert.deepEqual(DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS, {
    enabled: false,
    fileName: null,
    opacity: 0.2,
    blurPx: 4,
    fitMode: "cover",
  });
});

test("background image filenames reject traversal and unsupported formats", () => {
  assert.equal(normalizeTerminalBackgroundImageFileName("background-1.webp"), "background-1.webp");
  assert.equal(normalizeTerminalBackgroundImageFileName("C:\\temp\\wallpaper.png"), null);
  assert.equal(normalizeTerminalBackgroundImageFileName("../wallpaper.png"), null);
  assert.equal(normalizeTerminalBackgroundImageFileName("wallpaper.svg"), null);
  assert.equal(normalizeTerminalBackgroundImageFileName(""), null);
});

test("background image opacity and blur are clamped", () => {
  assert.equal(normalizeTerminalBackgroundImageOpacity(-1), 0.05);
  assert.equal(normalizeTerminalBackgroundImageOpacity(2), 1);
  assert.equal(normalizeTerminalBackgroundImageOpacity(Number.NaN), 0.2);
  assert.equal(normalizeTerminalBackgroundImageBlur(-5), 0);
  assert.equal(normalizeTerminalBackgroundImageBlur(999), 20);
  assert.equal(normalizeTerminalBackgroundImageBlur(3.6), 4);
});

test("background image fit mode only accepts cover or contain", () => {
  assert.equal(normalizeTerminalBackgroundImageFitMode("contain"), "contain");
  assert.equal(normalizeTerminalBackgroundImageFitMode("cover"), "cover");
  assert.equal(normalizeTerminalBackgroundImageFitMode("stretch"), "cover");
  assert.equal(normalizeTerminalBackgroundImageFitMode(undefined), "cover");
});

test("stored settings only enable the image when a valid filename exists", () => {
  const normalized = normalizeTerminalBackgroundImageSettings({
    enabled: true,
    fileName: "wallpaper.webp",
    opacity: 0.4,
    blurPx: 2,
    fitMode: "contain",
  });
  assert.deepEqual(normalized, {
    enabled: true,
    fileName: "wallpaper.webp",
    opacity: 0.4,
    blurPx: 2,
    fitMode: "contain",
  });
  assert.equal(isTerminalBackgroundImageConfigured(normalized), true);

  const invalid = normalizeTerminalBackgroundImageSettings({
    enabled: true,
    fileName: "../wallpaper.webp",
  });
  assert.equal(invalid.enabled, false);
  assert.equal(invalid.fileName, null);
  assert.equal(isTerminalBackgroundImageConfigured(invalid), false);
});
