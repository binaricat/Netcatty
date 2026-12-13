"use strict";
/* global __dirname, console */

const assert = require("node:assert/strict");
const { app, BrowserWindow } = require("electron");
const fs = require("node:fs");
const path = require("node:path");
const esbuild = require("esbuild");

const root = path.resolve(__dirname, "..");
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let win;

const fail = (message) => {
  console.error("TERMINAL_BACKGROUND_IMAGE_TRANSPARENCY_FAIL", message);
  win?.destroy();
  app.exit(1);
};

const sampleCenter = async () => {
  const image = await win.webContents.capturePage();
  const size = image.getSize();
  const bitmap = image.toBitmap();
  const scale = Math.sqrt(bitmap.length / (size.width * size.height * 4));
  const bitmapWidth = Math.round(size.width * scale);
  const bitmapHeight = Math.round(size.height * scale);
  const x = Math.floor(bitmapWidth / 2);
  const y = Math.floor(bitmapHeight / 2);
  const offset = (y * bitmapWidth + x) * 4;
  const blue = bitmap[offset];
  const green = bitmap[offset + 1];
  const red = bitmap[offset + 2];
  const alpha = bitmap[offset + 3];
  return {
    red,
    green,
    blue,
    alpha,
    redVisible: red > 180 && green < 80 && blue < 80,
  };
};

const mountTerminal = async (options, afterMount) => {
  await win.webContents.executeJavaScript(`(() => {
    window.__disposeTerminal?.();
    const root = document.getElementById("root");
    root.replaceChildren();
    const host = document.createElement("div");
    host.style.cssText = "position:absolute;inset:0;background:transparent";
    root.appendChild(host);
    const { Terminal, WebglAddon } = window.__xterm;
    const term = new Terminal({
      cols: 40,
      rows: 12,
      fontSize: 16,
      allowTransparency: ${options.allowTransparency},
      theme: { background: ${JSON.stringify(options.background)}, foreground: "#ffffff" },
    });
    term.open(host);
    host.style.background = "transparent";
    if (${options.webgl}) {
      try {
        term.loadAddon(new WebglAddon());
      } catch {
        // DOM renderer is still a useful comparison.
      }
    }
    window.__terminal = term;
    window.__disposeTerminal = () => {
      term.dispose();
      window.__terminal = null;
    };
  })()`);
  await delay(300);
  if (afterMount) {
    await win.webContents.executeJavaScript(afterMount);
    await delay(300);
  }
  return sampleCenter();
};

app.on("window-all-closed", () => {});

app.whenReady().then(async () => {
  const timeout = setTimeout(() => fail("timed out"), 30000);
  try {
    const bundle = esbuild.buildSync({
      stdin: {
        contents: [
          'export { Terminal } from "@xterm/xterm";',
          'export { WebglAddon } from "@xterm/addon-webgl";',
        ].join("\n"),
        loader: "ts",
        resolveDir: root,
      },
      bundle: true,
      format: "cjs",
      platform: "browser",
      target: "chrome148",
      write: false,
      define: {
        "import.meta.env.DEV": "false",
        "import.meta.env.PROD": "true",
        "import.meta": "{}",
      },
    }).outputFiles[0].text;

    win = new BrowserWindow({
      show: true,
      width: 420,
      height: 320,
      webPreferences: {
        nodeIntegration: true,
        contextIsolation: false,
        sandbox: false,
        backgroundThrottling: false,
      },
    });

    await win.loadURL(
      "data:text/html,<body style='margin:0;background:%23ff0000;overflow:hidden'><div id='root' style='width:100vw;height:100vh'></div></body>",
    );
    await win.webContents.insertCSS(
      fs.readFileSync(require.resolve("@xterm/xterm/css/xterm.css"), "utf8"),
    );
    await win.webContents.executeJavaScript(`(() => {
      const loaded = { exports: {} };
      ((module, exports) => { ${bundle} })(loaded, loaded.exports);
      window.__xterm = loaded.exports;
    })()`);

    const transparentWebgl = await mountTerminal({
      webgl: true,
      allowTransparency: true,
      background: "rgba(0, 0, 0, 0)",
    });
    const opaqueWebgl = await mountTerminal({
      webgl: true,
      allowTransparency: false,
      background: "rgba(0, 0, 0, 0)",
    });
    const solidThemeWebgl = await mountTerminal({
      webgl: true,
      allowTransparency: true,
      background: "#000000",
    });
    const transparentDom = await mountTerminal({
      webgl: false,
      allowTransparency: true,
      background: "rgba(0, 0, 0, 0)",
    });
    const liveTransparencyEnable = await mountTerminal(
      {
        webgl: true,
        allowTransparency: false,
        background: "rgba(0, 0, 0, 0)",
      },
      `window.__terminal.options.allowTransparency = true;`,
    );
    const liveTransparencyDisable = await mountTerminal(
      {
        webgl: true,
        allowTransparency: true,
        background: "rgba(0, 0, 0, 0)",
      },
      `window.__terminal.options.allowTransparency = false;`,
    );
    const liveThemeUpdate = await mountTerminal(
      {
        webgl: true,
        allowTransparency: true,
        background: "#000000",
      },
      `window.__terminal.options.theme = {
        ...window.__terminal.options.theme,
        background: "rgba(0, 0, 0, 0)",
      };`,
    );

    const results = {
      transparentWebgl,
      opaqueWebgl,
      solidThemeWebgl,
      transparentDom,
      liveTransparencyEnable,
      liveTransparencyDisable,
      liveThemeUpdate,
    };
    console.log("TERMINAL_BACKGROUND_IMAGE_TRANSPARENCY", JSON.stringify(results));

    assert.equal(transparentWebgl.redVisible, true, "transparent WebGL canvas must show the red base");
    assert.equal(opaqueWebgl.redVisible, false, "allowTransparency:false must stay opaque");
    assert.equal(solidThemeWebgl.redVisible, false, "an opaque theme background must hide the base");
    assert.equal(transparentDom.redVisible, true, "the DOM renderer must support transparency");
    assert.equal(
      liveTransparencyEnable.redVisible,
      true,
      "allowTransparency must be enableable after the terminal opens",
    );
    assert.equal(
      liveTransparencyDisable.redVisible,
      false,
      "allowTransparency must be disableable after the terminal opens",
    );
    assert.equal(liveThemeUpdate.redVisible, true, "theme updates must apply without reopening");

    clearTimeout(timeout);
    win.destroy();
    app.exit(0);
  } catch (error) {
    clearTimeout(timeout);
    fail(error?.stack || error?.message || String(error));
  }
});
