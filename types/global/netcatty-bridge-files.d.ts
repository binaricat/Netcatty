import type { SftpFilenameEncoding } from "../../types";

declare global {
  /**
   * Opt-in directory hints for native open/save dialogs. The main process
   * opens `preferredDirectory` when it is an existing absolute directory and
   * otherwise tries `secondaryDirectory` before the named system folder.
   */
  interface NetcattyDialogDirectoryOptions {
    preferredDirectory?: string;
    secondaryDirectory?: string;
    fallbackDirectory?: "downloads";
  }

  interface NetcattyBridge {
    // File opener helpers (for "Open With" feature)
    selectApplication?(): Promise<{ path: string; name: string } | null>;
    openWithApplication?(filePath: string, appPath: string): Promise<boolean>;
    openWithSystemDefault?(filePath: string): Promise<{ success: boolean; error?: string }>;
    downloadSftpToTempWithProgress?(
      sftpId: string,
      remotePath: string,
      fileName: string,
      encoding: SftpFilenameEncoding | undefined,
      transferId: string
    ): Promise<{ localPath: string; cancelled: boolean }>;

    // Save dialog for file downloads
    aiChatSaveTextFile?(file: { name: string; content: string }): Promise<{
      status: 'saved' | 'cancelled' | 'invalid' | 'exists' | 'failed';
    }>;
    showSaveDialog?(
      defaultPath: string,
      filters?: Array<{ name: string; extensions: string[] }>,
      directoryOptions?: NetcattyDialogDirectoryOptions,
    ): Promise<string | null>;
    selectDirectory?(title?: string, defaultPath?: string, directoryOptions?: NetcattyDialogDirectoryOptions): Promise<string | null>;
    selectFile?(title?: string, defaultPath?: string, filters?: Array<{ name: string; extensions: string[] }>): Promise<string | null>;

    // File watcher for auto-sync feature
    startFileWatch?(localPath: string, remotePath: string, sftpId: string, encoding?: SftpFilenameEncoding): Promise<{ watchId: string }>;
    stopFileWatch?(watchId: string, cleanupTempFile?: boolean): Promise<{ success: boolean }>;
    listFileWatches?(): Promise<Array<{ watchId: string; localPath: string; remotePath: string; sftpId: string }>>;
    registerTempFile?(sftpId: string, localPath: string): Promise<{ success: boolean }>;
    unregisterTempFile?(sftpId: string, localPath: string): Promise<{ success: boolean; retained?: boolean }>;
    onFileWatchSynced?(cb: (payload: { watchId: string; localPath: string; remotePath: string; bytesWritten: number; warning?: string }) => void): () => void;
    onFileWatchError?(cb: (payload: { watchId: string; localPath: string; remotePath: string; error: string }) => void): () => void;
    onFileWatchStopped?(cb: (payload: { watchId: string; localPath: string; remotePath: string; sftpId: string }) => void): () => void;

    // Temp file cleanup
    deleteTempFile?(filePath: string): Promise<{ success: boolean }>;
    stageUploadFile?(file: File, transferId: string): Promise<string>;
    cancelStagedUploadFile?(transferId: string): Promise<{ success: boolean }>;

    // Crash Logs
    getCrashLogs?(): Promise<Array<{ fileName: string; date: string; size: number; entryCount: number }>>;
    readCrashLog?(fileName: string): Promise<Array<{
      timestamp: string;
      source: string;
      message: string;
      stack?: string;
      errorMeta?: Record<string, unknown>;
      extra?: Record<string, unknown>;
      pid?: number;
      platform?: string;
      arch?: string;
      version?: string;
      electronVersion?: string;
      osVersion?: string;
      memoryMB?: { rss: number; heapUsed: number; heapTotal: number };
      activeSessionCount?: number;
      uptimeSeconds?: number;
    }>>;
    clearCrashLogs?(): Promise<{ deletedCount: number }>;
    openCrashLogsDir?(): Promise<{ success: boolean }>;

    // Temp directory management
    getTempDirInfo?(): Promise<{ path: string; fileCount: number; totalSize: number; isCustom: boolean; defaultPath: string }>;
    chooseTempDir?(): Promise<string | null>;
    setCustomTempDir?(dir: string): Promise<{ ok: boolean; path?: string; error?: string }>;
    resetCustomTempDir?(): Promise<{ ok: boolean; path?: string; error?: string }>;
    clearTempDir?(): Promise<{ deletedCount: number; failedCount: number; error?: string }>;
    getTempDirPath?(): Promise<string>;
    openTempDir?(): Promise<{ success: boolean }>;
    getToolOutputPersistenceStatus?(): Promise<{ durable: boolean; reason?: string }>;
    writeToolOutputTemp?(record: import('../../infrastructure/ai/harness/toolOutputStore').PersistedToolOutputRecord, content: string): Promise<{ ok: boolean; path?: string; manifestPath?: string; error?: string }>;
    restoreToolOutputTemp?(handleId: string, chatSessionId: string): Promise<{
      path: string;
      record: import('../../infrastructure/ai/harness/toolOutputStore').PersistedToolOutputRecord;
    } | null>;
    readToolOutputTemp?(filePath: string, request?: {
      mode?: 'head' | 'tail' | 'full' | 'range' | 'search';
      maxChars?: number;
      offset?: number;
      query?: string;
    }): Promise<unknown | null>;
    deleteToolOutputTemp?(filePath: string): Promise<{ ok: boolean }>;
    deleteChatToolOutputsTemp?(chatSessionId: string): Promise<{ deletedCount: number }>;
    deleteTerminalToolOutputsTemp?(chatSessionId: string, terminalSessionId: string): Promise<{ deletedCount: number }>;
    deleteTerminalToolOutputsEverywhereTemp?(terminalSessionId: string): Promise<{ deletedCount: number }>;

    // Session Logs
    exportSessionLog?(payload: {
      /** Already rendered screen text; preserve row boundaries without replaying controls. */
      plainText?: boolean;
      terminalData: string;
      hostLabel: string;
      hostname: string;
      startTime: number;
      format: 'txt' | 'raw' | 'html';
    }): Promise<{ success: boolean; canceled?: boolean; filePath?: string }>;
    selectSessionLogsDir?(): Promise<{ success: boolean; canceled?: boolean; directory?: string }>;
    autoSaveSessionLog?(payload: {
      terminalData: string;
      hostLabel: string;
      hostname: string;
      hostId: string;
      startTime: number;
      format: 'txt' | 'raw' | 'html';
      directory: string;
    }): Promise<{ success: boolean; error?: string; filePath?: string }>;
    openSessionLogsDir?(directory: string): Promise<{ success: boolean; error?: string }>;
    clearSessionLogsDir?(directory: string): Promise<{ success: boolean; deletedCount: number; failedCount: number; error?: string }>;
    chooseManualSessionLogPath?(payload: {
      sessionId: string;
      sessionName?: string;
      preferredDirectory?: string;
      format?: 'txt' | 'raw' | 'html';
    }): Promise<{
      success: boolean;
      canceled?: boolean;
      error?: string;
      selectionToken?: string;
      filePath?: string;
      format?: 'txt' | 'raw' | 'html';
    }>;
    startManualSessionLog?(payload: {
      sessionId: string;
      sessionName?: string;
      preferredDirectory?: string;
      /** Opaque token from chooseManualSessionLogPath (path is main-process only). */
      selectionToken?: string;
      format?: 'txt' | 'raw' | 'html';
      timestampsEnabled?: boolean;
      initialLine?: string;
      alternateScreenActive?: boolean;
    }): Promise<{ success: boolean; started: boolean; canceled?: boolean; error?: string; filePath?: string }>;
    stopManualSessionLog?(payload: {
      sessionId: string;
    }): Promise<{ success: boolean; stopped: boolean; error?: string; filePath?: string }>;
    prepareSessionLog?(payload: { sessionId: string }): Promise<{ success: boolean; filePath?: string; error?: string }>;
    revealSessionLog?(payload: { sessionId: string }): Promise<{ success: boolean; error?: string }>;
    getManualSessionLogStatus?(payload: {
      sessionId: string;
    }): Promise<{ success: boolean; isLogging: boolean; hasSessionLog: boolean; error?: string }>;

    // Get file path from File object (for drag-and-drop, uses Electron's webUtils)
    getPathForFile?(file: File): string | undefined;
    startLocalFileDrag?(payload: { requestId: string; paths: string[] }): Promise<{ started: boolean; error?: string }>;
    cancelLocalFileDrag?(requestId: string): void;
    showSystemNotification?(payload: {
      title: string;
      body: string;
      sessionId?: string;
      /** Skip a second notification for the same approval across windows. */
      dedupeKey?: string;
      /** Show only when no Netcatty window is focused. */
      whenUnfocused?: boolean;
    }): Promise<{ shown: boolean; reason?: string }>;
    setExternalMcpApprovalAlertMode?(payload: {
      mode: 'off' | 'unfocused' | 'always';
    }): Promise<{ mode: 'off' | 'unfocused' | 'always' }>;
    readClipboardText?(): Promise<string>;
    writeClipboardText?(text: string): Promise<boolean>;
    readClipboardFiles?(): Promise<Array<{ path: string; name: string; isDirectory: boolean; size?: number }>>;
    readClipboardImage?(): Promise<{ path: string; name: string; mediaType: string; size?: number } | null>;
    readClipboardImagePng?(): Promise<Uint8Array | null>;
    hasClipboardImage?(): Promise<boolean>;

    // Credential encryption (field-level safeStorage for sensitive data at rest)
    credentialsAvailable?(): Promise<boolean>;
    credentialsEncrypt?(plaintext: string): Promise<string>;
    credentialsDecrypt?(value: string): Promise<string>;
    previewTotp?(payload: { text?: string; uri?: string }): Promise<{
      ok: boolean;
      uri?: string;
      code?: string;
      secondsRemaining?: number;
      period?: number;
      algorithm?: string;
      digits?: number;
      issuer?: string;
      label?: string;
      error?: string;
    }>;
    scanTotpQrFromScreen?(): Promise<{
      ok: boolean;
      uri?: string;
      code?: string;
      secondsRemaining?: number;
      period?: number;
      algorithm?: string;
      digits?: number;
      issuer?: string;
      label?: string;
      error?: string;
    }>;
  }
}

export {};
