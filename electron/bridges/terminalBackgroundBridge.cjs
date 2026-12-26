"use strict";

const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");

const BACKGROUND_DIR_NAME = "terminal-backgrounds";
const MAX_BYTES = 10 * 1024 * 1024;
const ALLOWED_EXTENSIONS = new Set(["png", "jpg", "jpeg", "webp"]);
const MIME_BY_EXTENSION = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  webp: "image/webp",
};
const EXTENSION_BY_MIME = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/webp": "webp",
};
const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

let deps = null;

function init(options) {
  deps = options;
  const { ipcMain } = options;
  if (!ipcMain) throw new Error("terminalBackgroundBridge.init requires ipcMain");

  ipcMain.handle("netcatty:terminalBackground:select", async (_event, payload) => selectImage(payload?.title));
  ipcMain.handle("netcatty:terminalBackground:save", async (_event, payload) => saveImage(payload));
  ipcMain.handle("netcatty:terminalBackground:load", async (_event, payload) => loadImage(payload));
  ipcMain.handle("netcatty:terminalBackground:clear", async (_event, payload) => clearImage(payload));
}

function getBackgroundDir() {
  const userDataDir = deps?.userDataDir;
  if (!userDataDir) throw new Error("terminal background directory is unavailable");
  return path.join(userDataDir, BACKGROUND_DIR_NAME);
}

async function ensureBackgroundDir() {
  const dir = getBackgroundDir();
  await fs.promises.mkdir(dir, { recursive: true });
  return dir;
}

function extensionFromName(fileName) {
  const extension = path.extname(String(fileName ?? "")).slice(1).toLowerCase();
  return ALLOWED_EXTENSIONS.has(extension) ? extension : null;
}

function isSafeFileName(fileName) {
  if (typeof fileName !== "string" || !fileName) return false;
  if (path.basename(fileName) !== fileName) return false;
  if (!/^[A-Za-z0-9._-]+$/.test(fileName)) return false;
  return Boolean(extensionFromName(fileName));
}

function toDataUrl(bytes, extension) {
  const mime = MIME_BY_EXTENSION[extension];
  if (!mime) throw new Error("unsupported_format");
  return `data:${mime};base64,${Buffer.from(bytes).toString("base64")}`;
}

function detectImageExtension(bytes) {
  if (bytes.length >= 8 && bytes.subarray(0, 8).equals(PNG_SIGNATURE)) return "png";
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return "jpg";
  }
  if (
    bytes.length >= 12
    && bytes.toString("ascii", 0, 4) === "RIFF"
    && bytes.toString("ascii", 8, 12) === "WEBP"
  ) {
    return "webp";
  }
  return null;
}

function parseDataUrl(dataUrl) {
  if (typeof dataUrl !== "string") throw new Error("unsupported_format");
  const match = /^data:(image\/(?:png|jpeg|webp));base64,([A-Za-z0-9+/=\s]+)$/.exec(dataUrl);
  if (!match) throw new Error("unsupported_format");

  const mime = match[1];
  const extension = EXTENSION_BY_MIME[mime];
  const bytes = Buffer.from(match[2].replace(/\s+/g, ""), "base64");
  if (bytes.length === 0) throw new Error("decode_failed");
  if (bytes.length > MAX_BYTES) throw new Error("too_large");
  if (detectImageExtension(bytes) !== extension) throw new Error("unsupported_format");
  return { bytes, extension };
}

async function fileToSelection(filePath) {
  const extension = extensionFromName(filePath);
  if (!extension) throw new Error("unsupported_format");
  const stat = await fs.promises.stat(filePath);
  if (!stat.isFile()) throw new Error("unsupported_format");
  if (stat.size > MAX_BYTES) throw new Error("too_large");
  const bytes = await fs.promises.readFile(filePath);
  const detectedExtension = detectImageExtension(bytes);
  if (!detectedExtension) throw new Error("unsupported_format");
  return {
    dataUrl: toDataUrl(bytes, detectedExtension),
  };
}

async function selectImage(title) {
  const { electronModule } = deps ?? {};
  const dialog = electronModule?.dialog;
  if (!dialog) throw new Error("unsupported");

  const result = await dialog.showOpenDialog({
    title: typeof title === "string" && title.trim()
      ? title
      : "Select Terminal Background Image",
    filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }],
    properties: ["openFile"],
  });
  if (result.canceled || !result.filePaths.length) return null;
  return fileToSelection(result.filePaths[0]);
}

function getStagingPath(fileName) {
  const tempDirBridge = deps?.tempDirBridge;
  if (!tempDirBridge || typeof tempDirBridge.getTempFilePath !== "function") {
    throw new Error("temporary staging directory is unavailable");
  }
  return tempDirBridge.getTempFilePath(fileName);
}

async function publishImage({ bytes, targetPath, fileName }) {
  const stagingPath = getStagingPath(fileName);
  let ownsStagingFile = false;
  try {
    const handle = await fs.promises.open(stagingPath, "wx");
    ownsStagingFile = true;
    try {
      await handle.writeFile(bytes);
    } finally {
      await handle.close().catch(() => {});
    }
    try {
      await fs.promises.rename(stagingPath, targetPath);
      ownsStagingFile = false;
    } catch (error) {
      // A custom managed temp directory may live on another volume than userData.
      if (error?.code !== "EXDEV") throw error;
      try {
        await fs.promises.copyFile(stagingPath, targetPath);
      } catch (copyError) {
        await fs.promises.unlink(targetPath).catch(() => {});
        throw copyError;
      }
    }
  } finally {
    if (ownsStagingFile) {
      await fs.promises.unlink(stagingPath).catch(() => {});
    }
  }
}

async function saveImage(payload) {
  const { bytes, extension } = parseDataUrl(payload?.dataUrl);
  const dir = await ensureBackgroundDir();
  const fileName = `background-${Date.now()}-${crypto.randomBytes(4).toString("hex")}.${extension}`;
  const targetPath = path.join(dir, fileName);

  await publishImage({ bytes, targetPath, fileName });

  const previousFileName = payload?.previousFileName;
  if (isSafeFileName(previousFileName) && previousFileName !== fileName) {
    await fs.promises.unlink(path.join(dir, previousFileName)).catch(() => {});
  }

  return { fileName };
}

async function loadImage(payload) {
  const fileName = payload?.fileName;
  if (!isSafeFileName(fileName)) return { status: "missing" };

  const extension = extensionFromName(fileName);
  const expectedExtension = extension === "jpeg" ? "jpg" : extension;
  const filePath = path.join(getBackgroundDir(), fileName);
  try {
    const stat = await fs.promises.stat(filePath);
    if (!stat.isFile()) return { status: "missing" };
    if (stat.size > MAX_BYTES) return { status: "error", error: "too_large" };
    const bytes = await fs.promises.readFile(filePath);
    if (detectImageExtension(bytes) !== expectedExtension) {
      return { status: "error", error: "unsupported_format" };
    }
    return {
      status: "ready",
      dataUrl: toDataUrl(bytes, extension),
    };
  } catch (error) {
    if (error?.code === "ENOENT") return { status: "missing" };
    return { status: "error", error: "load_failed" };
  }
}

async function clearImage(payload) {
  const fileName = payload?.fileName;
  if (!isSafeFileName(fileName)) return { success: false };
  try {
    await fs.promises.unlink(path.join(getBackgroundDir(), fileName));
    return { success: true };
  } catch (error) {
    if (error?.code === "ENOENT") return { success: true };
    return { success: false };
  }
}

module.exports = {
  init,
  _isSafeFileNameForTests: isSafeFileName,
  _parseDataUrlForTests: parseDataUrl,
  _setDepsForTests: (nextDeps) => {
    deps = nextDeps;
  },
  _saveImageForTests: saveImage,
  _loadImageForTests: loadImage,
  _clearImageForTests: clearImage,
};
