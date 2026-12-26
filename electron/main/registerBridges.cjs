"use strict";

let cloudSyncSessionPassword = null;
const perfTrace = require("../perfTrace.cjs");
const { readClipboardFiles, readClipboardImage, readClipboardImagePngBytes, hasClipboardImage } = require("../bridges/clipboardFiles.cjs");
const { registerSystemNotificationHandlers } = require("../bridges/systemNotification.cjs");
const {
  installWindowAttention,
  registerExternalMcpApprovalAlertHandlers,
} = require("../bridges/windowAttention.cjs");
const { handleZmodemDragDropUpload } = require("../bridges/zmodemDragDropHandler.cjs");
const {
  resolveSaveDialogDefaultPath,
  resolveDirectoryDialogDefaultPath,
} = require("./dialogDefaultPath.cjs");

const excludedFigSpecPrefixes = ["aws", "gcloud", "az"];

function isExcludedFigSpec(commandName) {
  return excludedFigSpecPrefixes.some((prefix) => commandName === prefix || commandName.startsWith(`${prefix}/`));
}

function filterExcludedFigSpecs(specNames) {
  return specNames.filter((name) => !isExcludedFigSpec(name));
}

// The bundled specs for these commands describe the native BSD tools. Their
// root-level local overrides describe GNU tools, so they must not replace the
// bundled versions in macOS sessions.
const macBundledFigSpecs = new Set(["base64", "date"]);

async function loadFigSpec(electronDir, commandName, hostOs) {
  // The renderer supplies command names; never allow them to escape the specs
  // directory or resolve to excluded packages.
  if (typeof commandName !== "string" || !commandName || commandName.startsWith("/") ||
      commandName.startsWith("\\") || commandName.includes("..") ||
      !/^[@a-zA-Z0-9._/+-]+$/.test(commandName) || isExcludedFigSpec(commandName)) return null;

  const fs = require("fs");
  const path = require("path");
  const { pathToFileURL } = require("url");
  const specDir = path.join(electronDir, "specs");
  const platformSpec = hostOs === "macos" ? path.join(specDir, "macos", `${commandName}.js`) : null;
  const localSpec = path.join(specDir, `${commandName}.js`);
  const bundledSpec = path.join(electronDir, "..", "node_modules", "@withfig", "autocomplete", "build", `${commandName}.js`);
  const specFile = platformSpec && fs.existsSync(platformSpec)
    ? platformSpec
    : !(hostOs === "macos" && macBundledFigSpecs.has(commandName)) && fs.existsSync(localSpec)
      ? localSpec
      : bundledSpec;
  if (!fs.existsSync(specFile)) return null;
  const mod = await import(pathToFileURL(specFile).href);
  const spec = mod.default?.default ?? mod.default ?? null;
  // IPC requires serializable data — JSON round-trip strips functions/symbols.
  return spec ? JSON.parse(JSON.stringify(spec)) : null;
}

async function listFigSpecs(electronDir, hostOs) {
  const fs = require("fs");
  const path = require("path");
  const mod = await import("@withfig/autocomplete");
  const figSpecs = mod.default || [];
  const specDir = path.join(electronDir, "specs");
  const localNames = [];
  // A macOS-only command must not appear in another session's command list:
  // it would be suggested, then always load as null.
  const dirs = hostOs === "macos" ? [specDir, path.join(specDir, "macos")] : [specDir];

  // Every directory is optional and must be read independently.
  for (const dir of dirs) {
    try {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        if (!entry.name.endsWith(".js")) continue;
        let isFile = entry.isFile();
        if (entry.isSymbolicLink()) {
          try { isFile = fs.statSync(path.join(dir, entry.name)).isFile(); } catch { /* dangling or inaccessible */ }
        }
        if (isFile) localNames.push(entry.name.slice(0, -3));
      }
    } catch { /* optional specs directory is unavailable */ }
  }
  return filterExcludedFigSpecs([...new Set([...figSpecs, ...localNames])]);
}

function registerFigSpecHandlers(ipcMain, electronDir) {
  ipcMain.handle("netcatty:figspec:list", async (_event, hostOs) => {
    try {
      return await listFigSpecs(electronDir, hostOs);
    } catch (err) {
      console.warn("[Main] Failed to load fig spec list:", err?.message || err);
      return [];
    }
  });
  ipcMain.handle("netcatty:figspec:load", async (_event, commandName, hostOs) => {
    try {
      return await loadFigSpec(electronDir, commandName, hostOs);
    } catch (err) {
      // A broken spec module must not reject the renderer's invoke; completion
      // degrades to "no suggestions" while the main log keeps the cause.
      console.warn("[Main] Failed to load fig spec:", commandName, err?.message);
      return null;
    }
  });
}

function waitForApplicationSpawn(child, requireCleanLauncherExit = false) {
  return new Promise((resolve, reject) => {
    const onSpawn = () => {
      if (requireCleanLauncherExit) return;
      cleanup();
      resolve();
    };
    const onClose = (code) => {
      if (!requireCleanLauncherExit) return;
      cleanup();
      if (code === 0) resolve();
      else reject(new Error(`Application launcher exited with code ${code}`));
    };
    const onError = (error) => {
      cleanup();
      reject(error);
    };
    const cleanup = () => {
      child.removeListener("spawn", onSpawn);
      child.removeListener("error", onError);
      child.removeListener("close", onClose);
    };
    child.once("spawn", onSpawn);
    child.once("error", onError);
    if (requireCleanLauncherExit) child.once("close", onClose);
  });
}

async function launchFileWithApplication({
  filePath,
  appPath,
  platform = process.platform,
  spawnImpl = require("node:child_process").spawn,
}) {
  console.log(`[Main] Opening file with application:`);
  console.log(`[Main]   File: ${filePath}`);
  console.log(`[Main]   App: ${appPath}`);
  console.log(`[Main]   Platform: ${platform}`);

  let child;
  try {
    // On macOS, `open -a` is a short-lived launcher whose exit we await via
    // waitForApplicationSpawn(..., true), so piping stderr only captures launch
    // errors and destroying it afterwards cannot SIGPIPE the launched GUI app.
    // On Linux/Windows we launch the detached GUI app directly and return on
    // "spawn", so use stdio: "ignore" to avoid both leaked pipe FDs and SIGPIPE
    // from closing the read end while the detached app writes warnings to stderr.
    const spawnOptions = {
      detached: true,
      stdio: platform === "darwin" ? ["ignore", "ignore", "pipe"] : "ignore",
    };
    if (platform === "darwin") {
      // On macOS, use 'open' command with -a flag for specific app
      const args = ["-a", appPath, filePath];
      console.log(`[Main]   Command: open ${args.join(' ')}`);
      child = spawnImpl("open", args, spawnOptions);
    } else if (platform === "win32") {
      // Spawn the selected executable directly. This preserves paths with
      // spaces without a shell and reports an invalid app path as ENOENT.
      console.log(`[Main]   Command: ${appPath} ${filePath}`);
      child = spawnImpl(appPath, [filePath], spawnOptions);
    } else {
      // On Linux, spawn the app with the file
      console.log(`[Main]   Command: ${appPath} ${filePath}`);
      child = spawnImpl(appPath, [filePath], spawnOptions);
    }

    // Log any errors from the child process
    child.on("error", (err) => {
      console.error(`[Main] Failed to start application:`, err.message);
    });

    child.stderr?.on("data", (data) => {
      // On Windows, stderr may be encoded in GBK/CP936, try to decode
      if (platform === "win32") {
        try {
          // Try decoding as GBK (code page 936) for Chinese Windows
          const { TextDecoder } = require("node:util");
          const decoder = new TextDecoder("gbk");
          const decoded = decoder.decode(data);
          console.log(`[Main] Application stderr: ${decoded}`);
        } catch {
          // Fallback to hex dump if decoding fails
          console.log(`[Main] Application stderr (hex): ${data.toString("hex")}`);
        }
      } else {
        console.error(`[Main] Application stderr:`, data.toString());
      }
    });

    child.on("exit", (code, signal) => {
      // On Windows, many apps (like Notepad++) pass the file to an existing instance
      // and immediately exit with code 1, this is normal behavior
      if (code !== 0 && code !== null) {
        if (platform === "win32") {
          console.log(`[Main] Application exited with code: ${code}, signal: ${signal} (this may be normal for single-instance apps)`);
        } else {
          console.warn(`[Main] Application exited with code: ${code}, signal: ${signal}`);
        }
      } else {
        console.log(`[Main] Application started successfully`);
      }
    });

    // spawn() reports ENOENT and similar launch failures asynchronously.
    // Do not acknowledge success until the child has actually started, so
    // the renderer can unregister and delete its downloaded temp file.
    await waitForApplicationSpawn(child, platform === "darwin");
    child.stderr?.destroy?.();
    child.unref();
    return true;
  } catch (err) {
    child?.stderr?.destroy?.();
    console.error(`[Main] Error opening file with application:`, err);
    throw err;
  }
}

function createCloudSyncSessionPasswordReader({
  getAppLockController,
  getCachedPassword,
  setCachedPassword,
  readPersistedPassword,
}) {
  return async function readCloudSyncSessionPassword() {
    const controller = getAppLockController?.();
    if (controller?.getRuntimeState?.()?.locked === true) {
      return null;
    }
    const cached = getCachedPassword();
    if (cached) return cached;
    const persisted = readPersistedPassword();
    setCachedPassword(persisted);
    return persisted;
  };
}

function createBridgeRegistrar(context) {
  const {
    electronModule,
    app,
    BrowserWindow,
    shell,
    clipboard,
    path,
    fs,
    os,
    preload,
    effectiveDevServerUrl,
    isDev,
    getAppIconPath,
    isMac,
    electronDir,
    sessions,
    sftpClients,
    CLOUD_SYNC_PASSWORD_FILE,
    getCliDiscoveryFilePath,
    sshBridge,
    sftpBridge,
    localFsBridge,
    transferBridge,
    portForwardingBridge,
    terminalBridge,
    crashLogBridge,
    ptyProcessTree,
    ensureMainWindow,
    getOauthBridge,
    getGithubAuthBridge,
    getGoogleAuthBridge,
    getOnedriveAuthBridge,
    getCloudSyncBridge,
    getFileWatcherBridge,
    getTempDirBridge,
    getSessionLogsBridge,
    getCompressUploadBridge,
    getGlobalShortcutBridge,
    getCredentialBridge,
    getAutoUpdateBridge,
    getAiBridge,
    getHttpNetworkProxyBridge,
    getWindowManager,
    getVaultBackupBridge,
    getAppLockController,
    isPathInside,
  } = context;

  let bridgesRegistered = false;
  
  /**
   * Register all IPC bridges with Electron
   */
  const registerBridges = (win) => {
    if (bridgesRegistered) return;
    bridgesRegistered = true;
  
    const { ipcMain } = electronModule;
    const { safeStorage } = electronModule;
    const oauthBridge = getOauthBridge();
    const githubAuthBridge = getGithubAuthBridge();
    const googleAuthBridge = getGoogleAuthBridge();
    const onedriveAuthBridge = getOnedriveAuthBridge();
    const cloudSyncBridge = getCloudSyncBridge();
    const fileWatcherBridge = getFileWatcherBridge();
    const tempDirBridge = getTempDirBridge();
    const sessionLogsBridge = getSessionLogsBridge();
    const compressUploadBridge = getCompressUploadBridge();
    const globalShortcutBridge = getGlobalShortcutBridge();
    const credentialBridge = getCredentialBridge();
    const autoUpdateBridge = getAutoUpdateBridge();
    const aiBridge = getAiBridge();
    const httpNetworkProxyBridge = getHttpNetworkProxyBridge();
    const vaultBackupBridge = getVaultBackupBridge();
    const appLockController = getAppLockController?.();
    const {
      createTrustedPluginBridgeSender,
      registerPluginBridge,
    } = require("../plugins/pluginBridge.cjs");
    let terminalWorkerManager = null;
    const { toElectronAccelerator } = require("../plugins/keybindings.cjs");
    const { startPluginHost } = require("../plugins/hostBootstrap.cjs");
    perfTrace.mark("main:plugin-host:start");
    const pluginHostService = startPluginHost({
      env: process.env,
      createService: () => {
        const { createPluginHostService } = require("../plugins/hostService.cjs");
        const {
          terminalInterceptorChoiceLabel,
          terminalInterceptorIdentifier,
          terminalInterceptorMessages,
        } = require("../plugins/terminalInterceptorMessages.cjs");
        return createPluginHostService({
          app,
          electron: electronModule,
          safeStorage,
          getInteractionWindow: () => win,
          getPermissionWindows: () => getWindowManager().getManagedAppWindows(),
          getTerminalWorkerManager: () => terminalWorkerManager,
          isAppLocked: () => getAppLockController?.()?.getRuntimeState?.()?.locked !== false,
          subscribeAppLock: (listener) => getAppLockController?.()?.subscribe?.(listener),
          getLocale: () => getWindowManager().getCurrentLanguage?.() ?? "en",
          onRuntimeFailure: ({ kind, pluginId, pluginVersion, runtimeId, runtimeKind, crashCount, quarantined, error }) => {
            crashLogBridge.captureError("plugin-runtime", error ?? new Error(`Plugin runtime failure (${kind})`), {
              kind,
              pluginId,
              pluginVersion,
              runtimeId,
              runtimeKind,
              crashCount,
              quarantined,
            });
          },
          onViewDiagnostic: (kind, message, extra) => {
            crashLogBridge.captureDiagnostic("plugin-view", message, {
              kind,
              ...(extra && typeof extra === "object" ? extra : {}),
            });
          },
          requestTerminalInterceptorSelection: async ({ direction, providers }) => {
            const messages = terminalInterceptorMessages(getWindowManager().getCurrentLanguage?.() ?? "en");
            const buttons = [
              ...providers.map(terminalInterceptorChoiceLabel),
              messages.noInterceptor,
            ];
            const result = await electronModule.dialog.showMessageBox(win, {
              type: "question",
              title: messages.selectTitle(direction),
              message: messages.selectMessage(direction),
              buttons,
              cancelId: buttons.length - 1,
              defaultId: buttons.length - 1,
              noLink: true,
            });
            return result.response >= 0 && result.response < providers.length
              ? providers[result.response].provider.id
              : null;
          },
          showTerminalInterceptorWarning: (warning) => {
            const messages = terminalInterceptorMessages(getWindowManager().getCurrentLanguage?.() ?? "en");
            void electronModule.dialog.showMessageBox(win, {
              type: "warning",
              title: messages.warningTitle,
              message: messages.warningMessage,
              detail: warning?.providerId
                ? `${messages.warningDetail}\n${terminalInterceptorIdentifier(warning.providerId)}`
                : messages.warningDetail,
            }).catch(() => {});
          },
        });
      },
      registerShutdown: (handler) => {
        const { registerPluginShutdown } = require("../plugins/shutdownCoordinator.cjs");
        return registerPluginShutdown(handler);
      },
      logger: console,
    });
    perfTrace.mark("main:plugin-host:end");
    registerPluginBridge(ipcMain, {
      manager: pluginHostService?.manager,
      interactionService: pluginHostService?.interactionService,
      permissionEngine: pluginHostService?.permissionEngine,
      permissionDecisionHost: pluginHostService?.permissionDecisionHost,
      runtimeSupervisor: pluginHostService?.runtimeSupervisor,
      database: pluginHostService?.database,
      catalogService: pluginHostService?.catalogService,
      contributionService: pluginHostService?.contributionService,
      terminalProviderService: pluginHostService?.terminalProviderService,
      terminalDataPipelineService: pluginHostService?.terminalDataPipelineService,
      extensionProviderService: pluginHostService?.extensionProviderService,
      syncSidecarService: pluginHostService?.syncSidecarService,
      credentialResolver: pluginHostService?.credentialResolver,
      secretStore: pluginHostService?.secretStore,
      getTerminalWorkerManager: () => terminalWorkerManager,
      selectImporterFile: async (event) => {
        const owner = electronModule.BrowserWindow.fromWebContents(event.sender);
        const result = await electronModule.dialog.showOpenDialog(owner || undefined, {
          title: "Select file to import",
          properties: process.platform === "linux" ? ["openFile"] : ["openFile", "showHiddenFiles"],
          filters: [{ name: "All Files", extensions: ["*"] }],
        });
        return result.canceled ? null : result.filePaths[0] ?? null;
      },
      resolveBrandIcon: (pluginId) => pluginHostService?.contributionIconService?.resolveBrand(pluginId),
      resolveContributionIcon: (payload) => pluginHostService?.contributionIconService?.resolve(payload),
      themeService: pluginHostService?.themeService,
      logService: pluginHostService?.logService,
      hostDrawnViewHost: pluginHostService?.hostDrawnViewHost,
      viewBadgeService: pluginHostService?.viewBadgeService,
      aiSidebarService: pluginHostService?.aiSidebarService,
      env: process.env,
      isTrustedSender: createTrustedPluginBridgeSender({ devServerUrl: effectiveDevServerUrl }),
      broadcast: (channel, payload) => {
        for (const window of electronModule.BrowserWindow.getAllWindows()) {
          if (!window.isDestroyed() && !window.webContents.isDestroyed()) window.webContents.send(channel, payload);
        }
      },
    });
    if (pluginHostService?.contributionService) {
      const windowManager = getWindowManager();
      const {
        createThemeContributionNativeImage,
        resolveApplicationMenuIconReference,
      } = require("../plugins/themeContributionIcon.cjs");
      const applicationMenuPackageIcons = new Map();
      const pendingApplicationMenuPackageIcons = new Map();
      let applicationMenuIconGeneration = 0;
      const applicationMenuProvider = () => {
          const snapshot = pluginHostService.contributionService.snapshot({
            locale: windowManager.getCurrentLanguage?.() ?? "en",
            context: { "netcatty.surface": "application" },
          });
          return snapshot.plugins.flatMap((plugin) => {
            const commandById = new Map(plugin.commands.map((command) => [command.id, command]));
            return plugin.menus
            .filter((menu) => menu.location === "application" && menu.visible)
            .sort((left, right) => (left.order ?? 0) - (right.order ?? 0))
            .map((menu) => {
              const iconReference = resolveApplicationMenuIconReference(menu, commandById);
              let icon;
              if (iconReference?.kind === "theme") {
                icon = createThemeContributionNativeImage(
                  electronModule.nativeImage,
                  iconReference,
                  electronModule.nativeTheme?.shouldUseDarkColors === true,
                );
              } else if (iconReference?.kind === "package" && pluginHostService.contributionIconService) {
                const iconKey = JSON.stringify([plugin.id, iconReference.light, iconReference.dark ?? null]);
                const resolved = applicationMenuPackageIcons.get(iconKey);
                if (resolved) {
                  const dataUrl = electronModule.nativeTheme?.shouldUseDarkColors && resolved.dark
                    ? resolved.dark
                    : resolved.light;
                  const candidate = electronModule.nativeImage?.createFromDataURL?.(dataUrl);
                  if (candidate && !candidate.isEmpty?.()) icon = candidate;
                } else if (!pendingApplicationMenuPackageIcons.has(iconKey)) {
                  const generation = applicationMenuIconGeneration;
                  const pending = pluginHostService.contributionIconService.resolve({
                    pluginId: plugin.id,
                    icon: iconReference,
                  }).then((next) => {
                    if (generation !== applicationMenuIconGeneration) return;
                    applicationMenuPackageIcons.set(iconKey, next);
                    windowManager.setPluginApplicationMenuProvider?.(applicationMenuProvider);
                  }).catch(() => {}).finally(() => {
                    if (pendingApplicationMenuPackageIcons.get(iconKey) === pending) {
                      pendingApplicationMenuPackageIcons.delete(iconKey);
                    }
                  });
                  pendingApplicationMenuPackageIcons.set(iconKey, pending);
                }
              }
              return {
              id: menu.id,
              label: menu.title,
              icon,
              enabled: menu.enabled,
              checked: menu.checked,
              group: menu.group ?? "",
              order: menu.order ?? 0,
              accelerator: toElectronAccelerator(menu.shortcut),
              click: (_menuItem, _window, event) => {
                const command = event?.altKey && menu.alt ? menu.alt : menu.command;
                void pluginHostService.contributionService.executeCommand(command, undefined, {
                  source: "application-menu",
                  context: { "netcatty.surface": "application" },
                }).catch((error) => console.warn("[Plugins] Application command failed:", error?.message ?? error));
              },
              };
            });
          });
      };
      const refreshPluginApplicationMenu = ({ invalidateIcons = false } = {}) => {
        if (invalidateIcons) {
          applicationMenuIconGeneration += 1;
          applicationMenuPackageIcons.clear();
          pendingApplicationMenuPackageIcons.clear();
        }
        windowManager.setPluginApplicationMenuProvider?.(applicationMenuProvider);
      };
      refreshPluginApplicationMenu();
      pluginHostService.contributionService.onDidChange(() => refreshPluginApplicationMenu({ invalidateIcons: true }));
      electronModule.nativeTheme?.on?.("updated", () => {
        windowManager.setPluginApplicationMenuProvider?.(applicationMenuProvider);
      });
    }
    const { registerSystemThemeListener } = require("../bridges/systemTheme.cjs");
    registerSystemThemeListener({
      nativeTheme: electronModule.nativeTheme,
      getWindows: () => BrowserWindow.getAllWindows(),
    });
  
    const getCloudSyncPasswordPath = () => {
      try {
        return path.join(app.getPath("userData"), CLOUD_SYNC_PASSWORD_FILE);
      } catch {
        return null;
      }
    };
  
    const readPersistedCloudSyncPassword = () => {
      try {
        if (!safeStorage?.isEncryptionAvailable?.()) return null;
        const filePath = getCloudSyncPasswordPath();
        if (!filePath || !fs.existsSync(filePath)) return null;
        const base64 = fs.readFileSync(filePath, "utf8");
        if (!base64) return null;
        const buf = Buffer.from(base64, "base64");
        const decrypted = safeStorage.decryptString(buf);
        return typeof decrypted === "string" && decrypted.length ? decrypted : null;
      } catch (err) {
        console.warn("[CloudSync] Failed to read persisted password:", err?.message || err);
        return null;
      }
    };
  
    const persistCloudSyncPassword = (password) => {
      try {
        if (!safeStorage?.isEncryptionAvailable?.()) return false;
        const filePath = getCloudSyncPasswordPath();
        if (!filePath) return false;
        const encrypted = safeStorage.encryptString(password);
        fs.writeFileSync(filePath, encrypted.toString("base64"), { mode: 0o600 });
        return true;
      } catch (err) {
        console.warn("[CloudSync] Failed to persist password:", err?.message || err);
        return false;
      }
    };
  
    const clearPersistedCloudSyncPassword = () => {
      try {
        const filePath = getCloudSyncPasswordPath();
        if (filePath && fs.existsSync(filePath)) {
          fs.unlinkSync(filePath);
        }
      } catch (err) {
        console.warn("[CloudSync] Failed to clear persisted password:", err?.message || err);
      }
    };
  
    // Initialize bridges with shared dependencies
    const userDataDir = app.getPath("userData");
    const cliDiscoveryFilePath = getCliDiscoveryFilePath({ userDataDir });
    const { createTerminalOutputChannel } = require("../bridges/terminalOutputChannel.cjs");
    const {
      createTerminalWorkerManager,
      isTerminalWorkerEnabled,
      registerTransportIdleTtlSettingsSync,
    } = require("../bridges/terminalWorkerManager.cjs");
    const terminalOutputChannel = createTerminalOutputChannel({
      MessageChannelMain: electronModule.MessageChannelMain,
    });
    terminalWorkerManager = isTerminalWorkerEnabled({ env: process.env }) && electronModule.utilityProcess
      ? createTerminalWorkerManager({
          utilityProcess: electronModule.utilityProcess,
          electronModule,
          terminalOutputChannel,
          MessageChannelMain: electronModule.MessageChannelMain,
          userDataDir,
        })
      : null;
    registerTransportIdleTtlSettingsSync(ipcMain, terminalWorkerManager);
    if (terminalWorkerManager) {
      const { registerPluginShutdown } = require("../plugins/shutdownCoordinator.cjs");
      registerPluginShutdown(async () => {
        try {
          await terminalWorkerManager.request("netcatty:portforward:stopAll", {}, {});
        } catch (error) {
          console.warn("[PortForward] Worker shutdown cleanup failed:", error?.message || error);
        }
      });
    }
    const terminalPipelineSessionManager = terminalWorkerManager ?? {
      getSessionOwnerWebContentsId(sessionId) {
        const owner = sessions.get(sessionId)?.webContentsId;
        return Number.isSafeInteger(owner) ? owner : null;
      },
      ownsSession(sessionId, webContentsId) {
        return Number.isSafeInteger(webContentsId)
          && sessions.get(sessionId)?.webContentsId === webContentsId;
      },
    };
    pluginHostService?.terminalDataPipelineService?.bindTerminalWorkerManager(
      terminalPipelineSessionManager,
    );
    const reportOpenedSessionActivity = (event) => aiBridge.reportOpenedSessionActivity?.(event);
    terminalWorkerManager?.addOutputTap?.((sessionId) => {
      reportOpenedSessionActivity({ sessionId, phase: "touch" });
    });
    const deps = {
      sessions,
      sftpClients,
      electronModule,
      ensureMainWindow,
      getMainWindow: () => getWindowManager().getMainWindow?.(),
      sendWhenRendererReady: (...args) => getWindowManager().sendWhenRendererReady?.(...args),
      cliDiscoveryFilePath,
      userDataDir,
      terminalOutputChannel,
      terminalWorkerManager,
      reportOpenedSessionActivity,
      transferBridge,
    };
  
    sshBridge.init(deps);
    sftpBridge.init(deps);
    transferBridge.init(deps);
    terminalBridge.init(deps);
    fileWatcherBridge.init(deps);
    globalShortcutBridge.init({
      ...deps,
      getAppLockController,
    });
    aiBridge.init(deps);
    crashLogBridge.init(deps);
  
    // Initialize compress upload bridge with transferBridge dependency
    compressUploadBridge.init({
      ...deps,
      transferBridge,
    });
  
    // Initialize temp directory (synchronously)
    tempDirBridge.configureTempDirPreference?.(electronModule);
    tempDirBridge.ensureTempDir();
    terminalWorkerManager?.setCustomTempDir(tempDirBridge.getCustomTempDir());
    const syncSshDebugLogPath = () => {
      const logPath = sshBridge.getSshDebugLogFilePath?.();
      if (logPath) terminalWorkerManager?.setSshDebugLogFilePath?.(logPath);
    };
    syncSshDebugLogPath();

    // Register all IPC handlers
    sshBridge.registerHandlers(ipcMain, {
      terminalWorkerManager,
      manageSessionLogRestart: !terminalWorkerManager,
    });
    const stopMonitoring = () => terminalWorkerManager
      ? terminalWorkerManager.request("netcatty:monitor:stop-all", {}, {}).catch(() => {})
      : sshBridge.stopAllMonitoring();
    electronModule.powerMonitor?.on("suspend", stopMonitoring);
    require("../plugins/shutdownCoordinator.cjs").registerPluginShutdown(stopMonitoring);
    sftpBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    localFsBridge.registerHandlers(ipcMain);
    require("../bridges/localFileDragBridge.cjs").registerHandlers(ipcMain, {
      getWindows: () => getWindowManager().getAppContentWindows?.() || [],
      nativeImage: electronModule.nativeImage,
      app,
    });
    transferBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    portForwardingBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    const vpnBridge = require("../bridges/vpnBridge/index.cjs");
    vpnBridge.registerHandlers(ipcMain, {
      terminalWorkerManager,
      dialog: electronModule.dialog,
      BrowserWindow,
    });
    require("../plugins/shutdownCoordinator.cjs").registerPluginShutdown(async () => {
      try {
        if (terminalWorkerManager) {
          await terminalWorkerManager.request("netcatty:vpn:disconnectAll", {}, {});
        } else {
          vpnBridge.defaultVpnTunnelPool.disconnectAll();
        }
      } catch (error) {
        console.warn("[VpnBridge] Shutdown cleanup failed:", error?.message || error);
      }
    });
    const sshChannelBridge = require("../bridges/sshChannelBridge.cjs");
    sshChannelBridge.init({ sessions, sftpClients, userDataDir });
    sshChannelBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    const externalEditorBridge = require("../bridges/externalEditorBridge.cjs");
    externalEditorBridge.init({
      userDataDir,
      sshChannelBridge,
      terminalWorkerManager,
    });
    externalEditorBridge.registerHandlers(ipcMain, {
      terminalWorkerManager,
      sshChannelBridge,
    });
    require("../plugins/shutdownCoordinator.cjs").registerPluginShutdown(async () => {
      try {
        if (terminalWorkerManager) {
          await terminalWorkerManager.request("netcatty:ssh-bridge:stop", {}, {});
        } else {
          await sshChannelBridge.stop();
        }
      } catch (error) {
        console.warn("[SshChannelBridge] Shutdown cleanup failed:", error?.message || error);
      }
    });
    const remoteDesktopBridge = require("../bridges/remoteDesktopBridge.cjs");
    const remoteDesktopMainOs = remoteDesktopBridge.registerHandlers(ipcMain, {
      terminalWorkerManager,
      electronModule,
      tempDirBridge,
      portForwardingBridge,
      registerOsHandlers: true,
    });
    const remoteDesktopRecordingsModule = require("../bridges/remoteDesktopRecordingsBridge.cjs");
    const remoteDesktopRecordingsBridge = remoteDesktopRecordingsModule.init({
      app,
      userDataDir,
      electronModule,
      shell,
      BrowserWindow,
    });
    remoteDesktopRecordingsBridge.registerHandlers(ipcMain);
    void remoteDesktopRecordingsBridge.runGc({ purgeAllInactiveParts: true }).catch(() => {});
    require("../plugins/shutdownCoordinator.cjs").registerPluginShutdown(async () => {
      try {
        await remoteDesktopRecordingsBridge.cleanupAll();
      } catch (error) {
        console.warn("[Recordings] Shutdown cleanup failed:", error?.message || error);
      }
      try {
        if (terminalWorkerManager) {
          await terminalWorkerManager.request("netcatty:remote-desktop:stopAll", {}, {});
        } else {
          await remoteDesktopBridge.stopAll();
        }
      } catch (error) {
        console.warn("[RemoteDesktop] Shutdown cleanup failed:", error?.message || error);
      }
      try {
        await remoteDesktopMainOs?.cleanupMainOsResources?.();
      } catch {
        // ignore
      }
    });
    if (electronModule.WebContentsView && electronModule.session?.fromPartition) {
      const { createHostBrowserManager } = require("../hostBrowser/hostBrowserManager.cjs");
      const hostBrowserPortForwardingBridge =
        terminalWorkerManager && typeof portForwardingBridge.createWorkerPortForwardingAdapter === "function"
          ? portForwardingBridge.createWorkerPortForwardingAdapter(terminalWorkerManager)
          : portForwardingBridge;
      const hostBrowserManager = createHostBrowserManager({
        electron: electronModule,
        app,
        portForwardingBridge: hostBrowserPortForwardingBridge,
      });
      ipcMain.handle("netcatty:host-browser:request-panel", (event, request) => {
        const senderWindow = BrowserWindow.fromWebContents(event.sender);
        const mainWindow = getWindowManager().getMainWindow?.();
        if (!senderWindow || senderWindow.webContents !== event.sender || !mainWindow || mainWindow.isDestroyed()
          || typeof request?.host?.id !== "string") throw new Error("Browser opener is unavailable");
        mainWindow.webContents.send("netcatty:host-browser:request-panel", request);
        mainWindow.show();
        mainWindow.focus();
        return true;
      });
      app.once?.("will-quit", () => hostBrowserManager.closeAll());
    }
    terminalBridge.registerHandlers(ipcMain, {
      terminalWorkerManager,
      manageSessionLogRestart: !terminalWorkerManager,
    });

    const scriptBridge = require("../bridges/scriptBridge.cjs");
    scriptBridge.init({
      sessions,
      electronModule,
      terminalBridge,
      terminalWorkerManager,
      getMainWindow: () => win,
    });
    scriptBridge.registerHandlers(ipcMain);

    const { createSystemManagerBridge } = require("../bridges/systemManagerBridge.cjs");
    const systemManagerBridge = createSystemManagerBridge({
      getSessions: () => sessions,
      execOnEtSession: (...args) => terminalBridge.execOnEtSession(...args),
      ensureMoshStatsConnection: (...args) => sshBridge.ensureMoshStatsConnection(...args),
      process,
    });
    systemManagerBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    oauthBridge.setupOAuthBridge(ipcMain);
    githubAuthBridge.registerHandlers(ipcMain, electronModule);
    googleAuthBridge.registerHandlers(ipcMain, electronModule);
    onedriveAuthBridge.registerHandlers(ipcMain, electronModule);
    cloudSyncBridge.registerHandlers(ipcMain, electronModule);
    fileWatcherBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    tempDirBridge.registerHandlers(ipcMain, shell, electronModule, terminalWorkerManager, {
      onTempDirChanged: syncSshDebugLogPath,
    });
    sessionLogsBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    compressUploadBridge.registerHandlers(ipcMain, { terminalWorkerManager });
    globalShortcutBridge.registerHandlers(ipcMain);
    credentialBridge.registerHandlers(ipcMain, electronModule);
    const { registerTotpHandlers } = require("../bridges/totpBridge.cjs");
    registerTotpHandlers(ipcMain, electronModule);
    autoUpdateBridge.init(deps);
    autoUpdateBridge.registerHandlers(ipcMain);
    aiBridge.registerHandlers(ipcMain);
    httpNetworkProxyBridge.registerHandlers(ipcMain, electronModule);
    crashLogBridge.registerHandlers(ipcMain);
    const aiSessionsBackupBridge = require("../bridges/aiSessionsBackupBridge.cjs");
    aiSessionsBackupBridge.init({ electronModule });
    aiSessionsBackupBridge.registerHandlers(ipcMain);
    require('../bridges/chatTextFileBridge.cjs').registerChatTextFileHandlers(ipcMain, electronModule);
    vaultBackupBridge.registerHandlers(ipcMain, electronModule);
    appLockController?.registerHandlers?.(ipcMain);
  
    // ZMODEM cancel handler
    ipcMain.on("netcatty:zmodem:cancel", (event, payload) => {
      if (terminalWorkerManager) {
        terminalWorkerManager.send("netcatty:zmodem:cancel", payload, {
          webContentsId: event?.sender?.id,
        });
        return;
      }
      const session = sessions.get(payload.sessionId);
      if (session?.zmodemSentry) {
        session.zmodemSentry.cancel(payload.options);
      }
    });

    ipcMain.handle("netcatty:zmodem:drag-drop-upload", async (event, payload) => {
      if (terminalWorkerManager) {
        return terminalWorkerManager.request("netcatty:zmodem:drag-drop-upload", payload, {
          webContentsId: event?.sender?.id,
        });
      }
      return handleZmodemDragDropUpload({ sessions, tempDirBridge, fs, path }, payload);
    });
  
    // Fig specifications are shared by every terminal session.
    registerFigSpecHandlers(ipcMain, electronDir);
  
    // Local directory listing for autocomplete (local terminal sessions)
    ipcMain.handle("netcatty:local:listdir", async (_event, payload) => {
      try {
        const {
          path: dirPath,
          foldersOnly,
          filterPrefix = "",
          limit = 100,
        } = payload || {};
        if (typeof dirPath !== "string" || dirPath.length === 0) {
          return { success: false, entries: [], error: "Invalid directory path" };
        }
        const resolvedPath = dirPath.startsWith("~")
          ? dirPath.replace(/^~/, require("os").homedir())
          : dirPath;
        const normalizedPrefix = typeof filterPrefix === "string" ? filterPrefix.toLowerCase() : "";
        const maxEntries = Number.isFinite(limit) ? Math.min(Math.max(1, Math.floor(limit)), 200) : 100;
        const entries = await fs.promises.readdir(resolvedPath, { withFileTypes: true });
        const result = [];
        for (const entry of entries) {
          if (result.length >= maxEntries) break;
          if (entry.name === "." || entry.name === "..") continue;
          if (normalizedPrefix && !entry.name.toLowerCase().startsWith(normalizedPrefix)) continue;
          let type = entry.isDirectory() ? "directory" : entry.isSymbolicLink() ? "symlink" : "file";
          if (foldersOnly) {
            if (type === "directory") {
              // keep
            } else if (type === "symlink") {
              try {
                const stat = await fs.promises.stat(path.join(resolvedPath, entry.name));
                if (!stat.isDirectory()) continue;
              } catch {
                continue;
              }
            } else {
              continue;
            }
          }
          result.push({ name: entry.name, type });
        }
        return { success: true, entries: result };
      } catch {
        return { success: false, entries: [] };
      }
    });
  
    // Settings window handler
    ipcMain.handle("netcatty:settings:open", async (event) => {
      try {
        await getWindowManager().openSettingsWindow(electronModule, {
          preload,
          devServerUrl: effectiveDevServerUrl,
          isDev,
          appIcon: getAppIconPath(),
          isMac,
          electronDir,
          sourceWindow: BrowserWindow.fromWebContents(event.sender),
        });
        return true;
      } catch (err) {
        console.error("[Main] Failed to open settings window:", err);
        return false;
      }
    });

    ipcMain.handle("netcatty:window:openSession", async (_event, payload) => {
      try {
        if (!payload || typeof payload !== "object" || !payload.sourceSession) {
          return { success: false, error: "Invalid session payload" };
        }
        const title = typeof payload.title === "string" && payload.title.trim()
          ? payload.title.trim()
          : "Netcatty";
        const win = await getWindowManager().createWindow(electronModule, {
          preload,
          devServerUrl: effectiveDevServerUrl,
          isDev,
          appIcon: getAppIconPath(),
          isMac,
          electronDir,
          route: "session-window",
          registerAsMainWindow: false,
          onRegisterBridge: registerBridges,
        });
        const appLockController = getAppLockController?.();
        if (typeof appLockController?.setWindowTitle === "function") {
          appLockController.setWindowTitle(win, title);
        } else {
          try {
            win.setTitle(title);
          } catch {
            // ignore
          }
        }
        const delivery = await getWindowManager().sendWhenRendererReady(
          win,
          "netcatty:window:openSession",
          {
            title,
            sourceSession: payload.sourceSession,
            localShellType: payload.localShellType,
          },
          { timeoutMs: 8000 },
        );
        if (!delivery.success) {
          console.warn(
            "[Main] New session window could not receive the duplicated tab:",
            delivery.reason || delivery.error,
          );
          return { success: false, error: delivery.error || "Failed to open new window" };
        }
        return { success: true };
      } catch (err) {
        console.error("[Main] Failed to open session in new window:", err);
        return { success: false, error: err?.message || "Failed to open new window" };
      }
    });

    ipcMain.handle("netcatty:window:openTerminalPopup", async (event, payload) => {
      try {
        if (!payload || typeof payload !== "object") {
          return { success: false, error: "Invalid popup payload" };
        }
        crashLogBridge.captureDiagnostic("terminal-popup", "openTerminalPopup IPC received", {
          title: payload.title,
          parentSessionId: payload.parentSessionId,
          startupCommand: payload.startupCommand,
          sourceSessionId: payload.sourceSession?.id,
          sourceProtocol: payload.sourceSession?.protocol,
          sourceHostLabel: payload.sourceSession?.hostLabel,
        });
        const sourceWindow = BrowserWindow.fromWebContents(event.sender);
        const result = await getWindowManager().openTerminalPopupWindow(electronModule, {
          preload,
          devServerUrl: effectiveDevServerUrl,
          isDev,
          appIcon: getAppIconPath(),
          isMac,
          electronDir,
          sourceWindow,
        }, payload);
        crashLogBridge.captureDiagnostic("terminal-popup", "openTerminalPopup IPC result", {
          title: payload.title,
          success: result?.success,
          error: result?.error,
          popupId: result?.popupId,
        });
        return result;
      } catch (err) {
        crashLogBridge.captureError("terminal-popup", err, {
          title: payload?.title,
          parentSessionId: payload?.parentSessionId,
        });
        console.error("[Main] Failed to open terminal popup:", err);
        return { success: false, error: err?.message || "Failed to open terminal popup" };
      }
    });

    ipcMain.handle("netcatty:window:closeTerminalPopup", async (event, popupId) => {
      if (typeof popupId !== "string" || !popupId) {
        return { success: false, error: "Invalid popup ID" };
      }
      const requesterWindow = BrowserWindow.fromWebContents(event.sender);
      const closed = getWindowManager().closeTerminalPopupWindow(popupId, requesterWindow);
      return { success: Boolean(closed) };
    });

    ipcMain.handle("netcatty:window:openEditor", async (event, payload) => {
      try {
        const sourceWindow = BrowserWindow.fromWebContents(event.sender);
        return await getWindowManager().openEditorWindow(electronModule, {
          preload,
          devServerUrl: effectiveDevServerUrl,
          isDev,
          appIcon: getAppIconPath(),
          isMac,
          electronDir,
          sourceWindow,
          sourceWebContents: event.sender,
        }, payload);
      } catch (err) {
        console.error("[Main] Failed to open editor window:", err);
        return { success: false, error: err?.message || "Failed to open editor window" };
      }
    });

    ipcMain.handle("netcatty:window:focusEditor", async (_event, payload) => {
      try {
        return getWindowManager().focusEditorTab(electronModule, payload?.editorId);
      } catch (err) {
        return { success: false, error: err?.message || "Failed to focus editor window" };
      }
    });

    ipcMain.handle("netcatty:window:closeEditorTabs", async (_event, payload) => {
      try {
        return await getWindowManager().closeEditorWindowTabs(electronModule, payload);
      } catch (err) {
        return { success: false, cancelled: true, closedIds: [], error: err?.message || "Failed to close editor tabs" };
      }
    });

    ipcMain.handle("netcatty:editorWindow:save", async (_event, payload) => {
      try {
        return await getWindowManager().saveEditorWindowTab(electronModule, payload);
      } catch (err) {
        return { ok: false, error: err?.message || "Save failed" };
      }
    });

    ipcMain.handle("netcatty:editorWindow:dock", async (_event, payload) => {
      try {
        return await getWindowManager().dockEditorTab(electronModule, payload);
      } catch (err) {
        return { success: false, error: err?.message || "Failed to dock editor tab" };
      }
    });

    ipcMain.on("netcatty:editorWindow:dirty", (_event, payload) => {
      try {
        getWindowManager().reportEditorDirty(electronModule, payload);
      } catch {
        // ignore
      }
    });

    ipcMain.on("netcatty:editorWindow:tabsClosed", (_event, payload) => {
      try {
        getWindowManager().reportEditorTabsClosed(electronModule, payload);
      } catch {
        // ignore
      }
    });

    ipcMain.on("netcatty:editorWindow:remapSession", (_event, payload) => {
      try {
        getWindowManager().remapEditorSession(electronModule, payload);
      } catch {
        // ignore
      }
    });
  
    // Cloud sync master password (stored in-memory + persisted via safeStorage)
    ipcMain.handle("netcatty:cloudSync:session:setPassword", async (_event, password) => {
      cloudSyncSessionPassword = typeof password === "string" && password.length ? password : null;
      if (cloudSyncSessionPassword) {
        persistCloudSyncPassword(cloudSyncSessionPassword);
        // Peer renderers may have observed MASTER_KEY_CONFIG before the
        // settings renderer finished unlocking and shared this password.
        for (const win of BrowserWindow.getAllWindows()) {
          if (!win.isDestroyed() && !win.webContents.isDestroyed()) {
            win.webContents.send("netcatty:cloudSync:session:passwordAvailable");
          }
        }
      } else {
        clearPersistedCloudSyncPassword();
      }
      return true;
    });
  
    ipcMain.handle("netcatty:cloudSync:session:getPassword", createCloudSyncSessionPasswordReader({
      getAppLockController,
      getCachedPassword: () => cloudSyncSessionPassword,
      setCachedPassword: (password) => {
        cloudSyncSessionPassword = password;
      },
      readPersistedPassword: readPersistedCloudSyncPassword,
    }));
  
    ipcMain.handle("netcatty:cloudSync:session:clearPassword", async () => {
      cloudSyncSessionPassword = null;
      clearPersistedCloudSyncPassword();
      return true;
    });
  
    // Open external URL in default browser. Falls back to an in-app
    // BrowserWindow when the OS has no handler for the URL (e.g. Windows with
    // no default browser configured — error 0x483). Rejects only in the rare
    // case where both the system browser AND the fallback window fail, so
    // existing callers that rely on rejection semantics still abort cleanly.
    ipcMain.handle("netcatty:openExternal", async (_event, url) => {
      const { shell } = electronModule;
      await getWindowManager().tryOpenExternalWithFallback(shell, url);
    });
  
    ipcMain.handle("netcatty:openPath", async (_event, targetPath) => {
      if (typeof targetPath !== "string" || targetPath.trim() === "") {
        return { success: false, error: "Invalid path" };
      }
  
      try {
        const { shell } = electronModule;
        const error = await shell.openPath(targetPath);
        return error ? { success: false, error } : { success: true };
      } catch (error) {
        return {
          success: false,
          error: error instanceof Error ? error.message : String(error),
        };
      }
    });
  
    // App information for About/Application screens
    ipcMain.handle("netcatty:app:getInfo", async () => {
      return {
        name: app.getName(),
        version: app.getVersion(),
        platform: process.platform,
      };
    });
  
    // PTY child process list for busy-check before close
    ipcMain.handle("netcatty:pty:childProcesses", async (event, sessionId) => {
      if (typeof sessionId !== "string") return [];
      if (terminalWorkerManager) {
        try {
          const result = await terminalWorkerManager.request("netcatty:pty:childProcesses", { sessionId }, {
            webContentsId: event?.sender?.id,
          });
          const children = Array.isArray(result) ? result : result?.children;
          if (Array.isArray(children)) return children;
        } catch {
          // Fall back to main-owned sessions when the worker is unavailable.
        }
      }
      return ptyProcessTree.getChildProcesses(sessionId);
    });
  
    // Native confirmation dialog when closing a session with a running process
    // Returns true only if the user explicitly clicks "Close". ESC/dialog-dismiss
    // resolves as cancelId (0) → false, which is the safe default (do not close).
    ipcMain.handle(
      "netcatty:dialog:confirmCloseBusy",
      async (event, payload) => {
        const command = typeof payload?.command === "string" ? payload.command : "unknown";
        const title = typeof payload?.title === "string" ? payload.title : "Confirm close";
        const message = typeof payload?.message === "string"
          ? payload.message
          : `Process "${command}" is still running and will be terminated.`;
        const cancelLabel = typeof payload?.cancelLabel === "string" ? payload.cancelLabel : "Cancel";
        const closeLabel = typeof payload?.closeLabel === "string" ? payload.closeLabel : "Close";
        const { dialog } = electronModule;
        const win = BrowserWindow.fromWebContents(event.sender);
        const { response } = await dialog.showMessageBox(win || undefined, {
          type: "warning",
          title,
          message,
          buttons: [cancelLabel, closeLabel],
          defaultId: 0,
          cancelId: 0,
          noLink: true,
        });
        return response === 1; // true = user picked Close
      },
    );
  
    // OSC 9/777/99 desktop notifications (Codex, iTerm2, kitty, rxvt)
    // and External MCP approval alerts, which reuse the same click-to-focus channel.
    registerSystemNotificationHandlers(ipcMain, {
      electronModule,
      BrowserWindow,
      getAppFocused: () => BrowserWindow.getAllWindows().some(
        (win) => win && !win.isDestroyed?.() && win.isFocused?.(),
      ),
    });
    installWindowAttention({
      app,
      platform: process.platform,
      getWindows: () => {
        try {
          return BrowserWindow.getAllWindows();
        } catch {
          return [];
        }
      },
    });
    registerExternalMcpApprovalAlertHandlers(ipcMain);

    // Clipboard helpers for renderer fallback paths (e.g. Monaco paste in Electron)
    ipcMain.handle("netcatty:clipboard:readText", async () => {
      try {
        const text = await clipboard?.readText?.();
        return typeof text === "string" ? text : "";
      } catch {
        return "";
      }
    });

    ipcMain.handle("netcatty:clipboard:writeText", async (_event, text) => {
      try {
        if (typeof clipboard?.writeText !== "function") return false;
        await clipboard.writeText(typeof text === "string" ? text : "");
        return true;
      } catch {
        return false;
      }
    });

    ipcMain.handle("netcatty:clipboard:readFiles", async () => {
      return await readClipboardFiles({ clipboard, fsImpl: fs, pathImpl: path });
    });

    ipcMain.handle("netcatty:clipboard:readImage", async () => {
      return await readClipboardImage({ clipboard, fsImpl: fs, tempDirBridge });
    });

    ipcMain.handle("netcatty:clipboard:readImagePng", async () => {
      return await readClipboardImagePngBytes({ clipboard });
    });

    ipcMain.handle("netcatty:clipboard:hasImage", async () => {
      return await hasClipboardImage({ clipboard });
    });
  
    // Select an application from system file picker
    ipcMain.handle("netcatty:selectApplication", async () => {
      const { dialog } = electronModule;
      
      let filters = [];
      let defaultPath;
      
      if (process.platform === "darwin") {
        filters = [{ name: "Applications", extensions: ["app"] }];
        defaultPath = "/Applications";
      } else if (process.platform === "win32") {
        filters = [{ name: "Executables", extensions: ["exe", "com", "bat", "cmd"] }];
        defaultPath = "C:\\Program Files";
      } else {
        // Linux - no specific filter, user can pick any executable
        filters = [{ name: "All Files", extensions: ["*"] }];
        defaultPath = "/usr/bin";
      }
      
      const result = await dialog.showOpenDialog({
        title: "Select Application",
        defaultPath,
        filters,
        properties: ["openFile"],
      });
      
      if (result.canceled || !result.filePaths.length) {
        return null;
      }
      
      const appPath = result.filePaths[0];
      const appName = path.basename(appPath).replace(/\.[^.]+$/, "");
      
      return { path: appPath, name: appName };
    });
  
    // Open a file with a specific application
    ipcMain.handle("netcatty:openWithApplication", async (_event, { filePath, appPath }) => {
      return launchFileWithApplication({ filePath, appPath });
    });

    // Open a file with the system default application
    ipcMain.handle("netcatty:openWithSystemDefault", async (_event, { filePath }) => {
      const { shell } = require("electron");

      try {
        const error = await shell.openPath(filePath);
        if (error) {
          return { success: false, error };
        }
        return { success: true };
      } catch (err) {
        return { success: false, error: err instanceof Error ? err.message : String(err) };
      }
    });
  
    // Show save file dialog and return selected path
    ipcMain.handle("netcatty:showSaveDialog", async (_event, { defaultPath, filters, directoryOptions }) => {
      const { dialog } = electronModule;
  
      const result = await dialog.showSaveDialog({
        defaultPath: resolveSaveDialogDefaultPath(defaultPath, directoryOptions, { app, fs, path }),
        filters: filters || [{ name: "All Files", extensions: ["*"] }],
      });
  
      if (result.canceled || !result.filePath) {
        return null;
      }
  
      return result.filePath;
    });
  
    // Select a file and return the selected path
    ipcMain.handle("netcatty:selectFile", async (_event, { title, defaultPath, filters }) => {
      const { dialog } = electronModule;
  
      const result = await dialog.showOpenDialog({
        title: title || "Select File",
        defaultPath: defaultPath || os.homedir(),
        filters: filters || [{ name: "All Files", extensions: ["*"] }],
        properties: process.platform === "linux" ? ["openFile"] : ["openFile", "showHiddenFiles"],
      });
  
      if (result.canceled || !result.filePaths.length) {
        return null;
      }
  
      return result.filePaths[0];
    });
  
    // Select a directory and return the selected path
    ipcMain.handle("netcatty:selectDirectory", async (_event, { title, defaultPath, directoryOptions }) => {
      const { dialog } = electronModule;
  
      const result = await dialog.showOpenDialog({
        title: title || "Select Directory",
        defaultPath: resolveDirectoryDialogDefaultPath(defaultPath, directoryOptions, { app, fs, path }),
        properties: ["openDirectory", "createDirectory"],
      });
  
      if (result.canceled || !result.filePaths.length) {
        return null;
      }
  
      return result.filePaths[0];
    });
  
    // Download SFTP file to temp with progress reporting via transfer events.
    // Progress/complete/cancelled events are delivered via the netcatty:transfer:*
    // channels (handled by transferBridge.startTransfer), so the IPC return value
    // only carries the resolved temp path. Cancellation is NOT an error here —
    // the UI already transitions the task to "cancelled" via the dedicated event.
    ipcMain.handle("netcatty:sftp:downloadToTempWithProgress", async (event, { sftpId, remotePath, fileName, encoding, transferId }) => {
      const localPath = await getTempDirBridge().getTempFilePath(fileName);
      const cleanupPartialDownload = async () => {
        try {
          await fs.promises.rm(localPath, { force: true });
        } catch (err) {
          console.warn(`[Main] Failed to clean temp download after interruption: ${localPath}`, err);
        }
      };
  
      try {
        // Omit totalBytes so transferBridge STATs the remote size. Explicit 0
        // means a planned empty snapshot and skips the remote body (#2787).
        const payload = {
          transferId,
          sourcePath: remotePath,
          targetPath: localPath,
          sourceType: "sftp",
          targetType: "local",
          sourceSftpId: sftpId,
          sourceEncoding: encoding,
        };
  
        const result = terminalWorkerManager
          ? await (transferBridge.runAdmittedTransfer ? transferBridge.runAdmittedTransfer(
              event,
              payload,
              undefined,
              () => terminalWorkerManager.request("netcatty:transfer:start", {
                ...payload,
                skipAdmission: true,
              }, {
                webContentsId: event?.sender?.id,
              }),
            ) : terminalWorkerManager.request("netcatty:transfer:start", payload, {
              webContentsId: event?.sender?.id,
            }))
          : await transferBridge.startTransfer(event, payload);
  
        if (result.error) {
          await cleanupPartialDownload();
          if (result.error === "Transfer cancelled") {
            return { localPath, cancelled: true };
          }
          throw new Error(result.error);
        }
        return { localPath, cancelled: false };
      } catch (err) {
        await cleanupPartialDownload();
        throw err;
      }
    });
  
    // Delete a temp file (for cleanup when editors close)
    ipcMain.handle("netcatty:deleteTempFile", async (_event, { filePath }) => {
      try {
        // Only allow deleting files in Netcatty temp directory for security
        const netcattyTempDir = path.resolve(getTempDirBridge().getTempDir());
        const resolvedPath = path.resolve(String(filePath || ""));
        if (!isPathInside(netcattyTempDir, resolvedPath)) {
          console.warn(`[Main] Refused to delete file outside Netcatty temp dir: ${filePath}`);
          return { success: false };
        }
        
        await fs.promises.unlink(resolvedPath);
        console.log(`[Main] Temp file deleted: ${filePath}`);
        return { success: true };
      } catch (err) {
        // Silently handle failures (file may be in use or already deleted)
        console.log(`[Main] Could not delete temp file: ${filePath} (${err.message})`);
        return { success: false };
      }
    });
  
    console.log('[Main] All bridges registered successfully');
  };

  return registerBridges;
}

module.exports = {
  createCloudSyncSessionPasswordReader,
  createBridgeRegistrar,
  filterExcludedFigSpecs,
  isExcludedFigSpec,
  loadFigSpec,
  registerFigSpecHandlers,
  _waitForApplicationSpawnForTests: waitForApplicationSpawn,
  _launchFileWithApplicationForTests: launchFileWithApplication,
};
