"use strict";

const fs = require("node:fs");
const path = require("node:path");
const {
  extractOvpnExternalFileRefs,
  inlineOvpnExternalFiles,
} = require("../../../domain/ovpnParser.shared.cjs");
const { defaultVpnTunnelPool } = require("./vpnTunnelPool.cjs");

const MAX_OVPN_FILE_BYTES = 1024 * 1024; // 1 MiB safety limit for config & cert/key files

function safeSend(sender, channel, payload) {
  try {
    if (sender && !sender.isDestroyed?.()) {
      sender.send(channel, payload);
      return true;
    }
  } catch {
    // Ignore destroyed window race
  }
  return false;
}

function isPathInsideDir(parentDir, candidatePath) {
  const rel = path.relative(parentDir, candidatePath);
  return rel !== "" && !rel.startsWith("..") && !path.isAbsolute(rel);
}

/**
 * Read an `.ovpn` file from disk and automatically inline any referenced sibling
 * files (`ca`, `cert`, `key`, `tls-auth`, `tls-crypt`, `extra-certs`) located
 * inside the `.ovpn` directory. External or traversal paths are reported in
 * `missingFiles` so the user can pick them explicitly via the file dialog.
 * @param {string} ovpnFilePath
 */
function readAndInlineOvpnFile(ovpnFilePath) {
  const stat = fs.statSync(ovpnFilePath);
  if (!stat.isFile()) {
    throw new Error("Selected .ovpn path is not a file.");
  }
  if (stat.size > MAX_OVPN_FILE_BYTES) {
    throw new Error("Selected .ovpn file exceeds the 1 MB size limit.");
  }
  const rawText = fs.readFileSync(ovpnFilePath, "utf8");
  const baseDir = fs.realpathSync(path.dirname(ovpnFilePath));
  const refs = extractOvpnExternalFileRefs(rawText);

  const fileContents = {};
  const inlinedFiles = [];
  const missingFiles = [];

  for (const ref of refs) {
    if (path.isAbsolute(ref.filePath)) {
      missingFiles.push({ directive: ref.directive, filePath: ref.filePath });
      continue;
    }
    const resolvedPath = path.resolve(baseDir, ref.filePath);
    try {
      const realRefPath = fs.realpathSync(resolvedPath);
      if (!isPathInsideDir(baseDir, realRefPath)) {
        missingFiles.push({ directive: ref.directive, filePath: ref.filePath });
        continue;
      }
      const refStat = fs.statSync(realRefPath);
      if (refStat.isFile() && refStat.size <= MAX_OVPN_FILE_BYTES) {
        fileContents[ref.directive] = fs.readFileSync(realRefPath, "utf8");
        inlinedFiles.push({ directive: ref.directive, filePath: ref.filePath });
      } else {
        missingFiles.push({ directive: ref.directive, filePath: ref.filePath });
      }
    } catch {
      missingFiles.push({ directive: ref.directive, filePath: ref.filePath });
    }
  }

  const ovpnContent = inlineOvpnExternalFiles(rawText, fileContents);
  const fileName = path.basename(ovpnFilePath);
  const label = fileName.replace(/\.(ovpn|conf)$/i, "") || "OpenVPN";

  return {
    canceled: false,
    fileName,
    label,
    ovpnContent,
    inlinedFiles,
    missingFiles,
  };
}

function registerWorkerHandlers(ipcMain, pool = defaultVpnTunnelPool) {
  const subscribedSenders = new Map(); // sender.id -> sender

  const onStatus = (status) => {
    for (const [id, sender] of subscribedSenders.entries()) {
      if (!safeSend(sender, "netcatty:vpn:status", status)) {
        subscribedSenders.delete(id);
      }
    }
  };
  pool.on("status", onStatus);

  ipcMain.handle("netcatty:vpn:subscribe", (event) => {
    const sender = event?.sender;
    if (sender && typeof sender.id === "number") {
      subscribedSenders.set(sender.id, sender);
    }
    const snapshot = pool.listStatuses();
    // Send the snapshot on the same ordered channel as subsequent pool updates.
    safeSend(sender, "netcatty:vpn:status", snapshot);
    return snapshot;
  });

  ipcMain.handle("netcatty:vpn:unsubscribe", (event) => {
    const sender = event?.sender;
    if (sender && typeof sender.id === "number") {
      subscribedSenders.delete(sender.id);
    }
    return true;
  });

  ipcMain.handle("netcatty:vpn:connect", async (_event, payload) => {
    return pool.connectProfile(payload?.vpnConfig || payload);
  });

  ipcMain.handle("netcatty:vpn:disconnect", async (_event, payload) => {
    const profileId = typeof payload === "string" ? payload : payload?.profileId;
    if (!profileId) return null;
    return pool.disconnectProfile(profileId);
  });

  ipcMain.handle("netcatty:vpn:disconnectAll", async () => {
    pool.disconnectAll();
    return true;
  });

  ipcMain.handle("netcatty:vpn:listStatuses", async () => {
    return pool.listStatuses();
  });

  ipcMain.handle("netcatty:vpn:testConnection", async (_event, payload) => {
    const vpnConfig = payload?.vpnConfig || payload;
    return pool.testConnection(
      payload?.testId ? { ...vpnConfig, testId: payload.testId } : vpnConfig,
    );
  });

  ipcMain.handle("netcatty:vpn:cancelTest", async (_event, payload) => {
    const testId = typeof payload === "string" ? payload : payload?.testId;
    return pool.cancelTestConnection(testId);
  });

  ipcMain.handle("netcatty:vpn:startRelay", async (_event, payload) => {
    return pool.startTcpRelay(payload || {});
  });

  ipcMain.handle("netcatty:vpn:stopRelay", async (_event, payload) => {
    const relayId = typeof payload === "string" ? payload : payload?.relayId;
    return pool.stopTcpRelay(relayId);
  });
}

function registerHandlers(ipcMain, options = {}) {
  const { terminalWorkerManager, dialog, BrowserWindow } = options;

  // Main-process file dialog for importing .ovpn + bundling referenced sibling files
  if (dialog) {
    ipcMain.handle("netcatty:vpn:importOvpnFile", async (event) => {
      try {
        const win = BrowserWindow?.fromWebContents?.(event.sender) || BrowserWindow?.getFocusedWindow?.() || undefined;
        const result = await dialog.showOpenDialog(win, {
          title: "Import OpenVPN Configuration",
          properties: ["openFile"],
          filters: [
            { name: "OpenVPN Configurations", extensions: ["ovpn", "conf"] },
            { name: "All Files", extensions: ["*"] },
          ],
        });
        if (result.canceled || !result.filePaths?.[0]) {
          return { canceled: true };
        }
        return readAndInlineOvpnFile(result.filePaths[0]);
      } catch (err) {
        return {
          canceled: false,
          error: err?.message || String(err),
        };
      }
    });

    ipcMain.handle("netcatty:vpn:pickKeyFile", async (event, payload) => {
      try {
        const win =
          BrowserWindow?.fromWebContents?.(event.sender) ||
          BrowserWindow?.getFocusedWindow?.() ||
          undefined;
        const title =
          typeof payload?.title === "string" && payload.title.trim()
            ? payload.title.trim()
            : "Select Certificate or Key File";
        const result = await dialog.showOpenDialog(win, {
          title,
          properties: ["openFile"],
          filters: [
            { name: "Certificates & Keys", extensions: ["crt", "cer", "pem", "key", "txt"] },
            { name: "All Files", extensions: ["*"] },
          ],
        });
        if (result.canceled || !result.filePaths?.[0]) {
          return { canceled: true };
        }
        const selectedPath = result.filePaths[0];
        const stat = fs.statSync(selectedPath);
        if (!stat.isFile()) {
          return { canceled: false, error: "Selected path is not a file." };
        }
        if (stat.size > MAX_OVPN_FILE_BYTES) {
          return { canceled: false, error: "Selected file exceeds the 1 MB size limit." };
        }
        const content = fs.readFileSync(selectedPath, "utf8");
        return {
          canceled: false,
          fileName: path.basename(selectedPath),
          content,
        };
      } catch (err) {
        return {
          canceled: false,
          error: err?.message || String(err),
        };
      }
    });
  }

  if (terminalWorkerManager) {
    const subscribedSenders = new Map(); // sender.id -> sender

    const forwardToWorker = (channel, opts = {}) => {
      ipcMain.handle(channel, async (event, payload) => {
        if (opts.idleResult && !terminalWorkerManager.isRunning?.()) {
          return opts.idleResult();
        }
        return terminalWorkerManager.request(channel, payload, {
          webContentsId: event?.sender?.id,
        });
      });
    };

    ipcMain.handle("netcatty:vpn:subscribe", async (event) => {
      const sender = event?.sender;
      if (sender && typeof sender.id === "number") {
        const alreadySubscribed = subscribedSenders.has(sender.id);
        subscribedSenders.set(sender.id, sender);
        if (!alreadySubscribed) {
          sender.once?.("destroyed", () => {
            subscribedSenders.delete(sender.id);
            if (terminalWorkerManager.isRunning?.()) {
              void terminalWorkerManager
                .request("netcatty:vpn:unsubscribe", undefined, { webContentsId: sender.id })
                .catch(() => {});
            }
          });
        }
      }
      if (!terminalWorkerManager.isRunning?.()) {
        safeSend(sender, "netcatty:vpn:status", []);
        return [];
      }
      return terminalWorkerManager.request("netcatty:vpn:subscribe", undefined, {
        webContentsId: sender?.id,
      });
    });

    ipcMain.handle("netcatty:vpn:unsubscribe", async (event) => {
      const sender = event?.sender;
      if (sender && typeof sender.id === "number") {
        subscribedSenders.delete(sender.id);
      }
      if (!terminalWorkerManager.isRunning?.()) {
        return true;
      }
      return terminalWorkerManager.request("netcatty:vpn:unsubscribe", undefined, {
        webContentsId: sender?.id,
      });
    });

    forwardToWorker("netcatty:vpn:connect");
    forwardToWorker("netcatty:vpn:disconnect", { idleResult: () => null });
    forwardToWorker("netcatty:vpn:disconnectAll", { idleResult: () => true });
    forwardToWorker("netcatty:vpn:listStatuses", { idleResult: () => [] });
    forwardToWorker("netcatty:vpn:testConnection");
    forwardToWorker("netcatty:vpn:cancelTest", { idleResult: () => false });
    forwardToWorker("netcatty:vpn:startRelay");
    forwardToWorker("netcatty:vpn:stopRelay", { idleResult: () => ({ ok: true }) });

    terminalWorkerManager.onWorkerExit?.(() => {
      for (const [id, sender] of subscribedSenders) {
        if (!safeSend(sender, "netcatty:vpn:status", [])) subscribedSenders.delete(id);
      }
    });

    terminalWorkerManager.onWorkerStarted?.(() => {
      for (const sender of subscribedSenders.values()) {
        if (sender?.isDestroyed?.()) continue;
        void terminalWorkerManager
          .request("netcatty:vpn:subscribe", undefined, { webContentsId: sender.id })
          .catch(() => {});
      }
    });

    return;
  }

  registerWorkerHandlers(ipcMain);
}

module.exports = {
  registerHandlers,
  registerWorkerHandlers,
  readAndInlineOvpnFile,
  defaultVpnTunnelPool,
};
