import { useCallback, useRef, useState } from "react";
import type { Host, SftpFileEntry } from "../../../types";
import { getExternalEditorLabel } from "../../../domain/externalEditor";
import {
  getExternalEditorSettingsSnapshot,
  launchRemoteExternalEditor,
} from "../../../application/state/useExternalEditorSettings";
import type { TransferStatus } from "../../../domain/models";
import { getParentPath, joinTransferTargetPath } from "../../../application/state/sftp/utils";
import {
  DEFAULT_SFTP_FILE_TRANSFER_CONCURRENCY,
  runBoundedConcurrency,
} from "../../../application/state/sftp/transferConcurrency";
import { logger } from "../../../lib/logger";
import { toast } from "../../ui/toast";
import { netcattyBridge } from "../../../infrastructure/services/netcattyBridge";
import { getFileExtension, getLanguageId, FileOpenerType, SystemAppInfo } from "../../../lib/sftpFileUtils";
import { isNavigableDirectory } from "../utils";
import { resolveDownloadSourceSnapshot } from "../../../application/state/sftp/downloadSourceSnapshot";
import {
  getSftpDownloadDialogDirectoryOptions,
  rememberSftpDownloadDirectory,
} from "../../../application/state/sftp/downloadLocation";
import { reportSftpUploadResults } from "../reportSftpUploadResults";
import { editorTabStore } from "../../../application/state/editorTabStore";
import { popOutEditorTab } from "../../../application/state/editorWindowClient";
import { toEditorTabId, activeTabStore } from "../../../application/state/activeTabStore";
import type { TextEditorModalSnapshot } from "../../TextEditorModal";
import type { UseSftpViewFileOpsParams, UseSftpViewFileOpsResult } from "./useSftpViewFileOps.types";
import { assertSftpFileFitsBuiltinEditor } from "../sftpEditorFileLimits";
import type { PackedDownloadRequest } from "../../../application/state/sftp/useSftpTransfers.types";
import { createSftpArchiveForPane } from "../../../application/state/sftp/createSftpArchive";
import { extractSftpArchiveForPane } from "../../../application/state/sftp/extractSftpArchive";
import type { SftpExtractRequest } from "../../../domain/sftpArchive";
import type { SftpArchiveCreationOptions, SftpArchiveCreationTarget } from "../../../domain/sftpArchiveCreation";

/** Local multi-select blob downloads read whole files into ArrayBuffers. */
const LOCAL_BLOB_DOWNLOAD_CONCURRENCY = 1;
/**
 * Multi-select roots each start their own interleaved folder walk / session
 * work. Bound them so many selected directories cannot stampede the scheduler.
 */
const MULTI_SELECT_ROOT_DOWNLOAD_CONCURRENCY = DEFAULT_SFTP_FILE_TRANSFER_CONCURRENCY;

const promoteModalSnapshot = (snapshot: Parameters<typeof editorTabStore.promoteFromModal>[0]) => {
  try {
    return editorTabStore.promoteFromModal(snapshot);
  } catch (error) {
    toast.error(error instanceof Error ? error.message : "Failed to transfer editor", "SFTP");
    return null;
  }
};

export const useSftpViewFileOps = ({
  sftpRef,
  behaviorRef,
  autoSyncRef,
  getOpenerForFileRef,
  setOpenerForExtension,
  t,
  showSaveDialog,
  selectDirectory,
  getSftpIdForConnection,
  statSftp,
  listSftp,
}: UseSftpViewFileOpsParams): UseSftpViewFileOpsResult => {
  const [permissionsState, setPermissionsState] = useState<{
    file: SftpFileEntry;
    side: "left" | "right";
    fullPath: string;
  } | null>(null);

  const [showTextEditor, setShowTextEditor] = useState(false);
  const [textEditorTarget, setTextEditorTarget] = useState<{
    file: SftpFileEntry;
    side: "left" | "right";
    fullPath: string;
    /** Host ID at the time the file was opened, to prevent saving to wrong host.
     * Uses hostId (not connectionId) because auto-reconnect after a transient
     * disconnect generates a fresh connectionId for the same endpoint. */
    hostId?: string;
  } | null>(null);
  const [textEditorContent, setTextEditorContent] = useState("");
  const [loadingTextContent, setLoadingTextContent] = useState(false);

  const [showFileOpenerDialog, setShowFileOpenerDialog] = useState(false);
  const [fileOpenerTarget, setFileOpenerTarget] = useState<{
    file: SftpFileEntry;
    side: "left" | "right";
    fullPath: string;
  } | null>(null);

  // Refs for frequently-changing state used inside stable callbacks
  const fileOpenerTargetRef = useRef(fileOpenerTarget);
  fileOpenerTargetRef.current = fileOpenerTarget;
  const textEditorTargetRef = useRef(textEditorTarget);
  textEditorTargetRef.current = textEditorTarget;

  const onEditPermissionsLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => {
      const pane = sftpRef.current.leftPane;
      if (!pane.connection) return;
      setPermissionsState({
        file,
        side: "left",
        fullPath: fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name),
      });
    },
    [sftpRef],
  );
  const onEditPermissionsRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => {
      const pane = sftpRef.current.rightPane;
      if (!pane.connection) return;
      setPermissionsState({
        file,
        side: "right",
        fullPath: fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name),
      });
    },
    [sftpRef],
  );

  const handleEditFileForSide = useCallback(
    async (side: "left" | "right", file: SftpFileEntry, fullPath?: string) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      const resolvedFullPath = fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name);

      try {
        assertSftpFileFitsBuiltinEditor(file.size);
        setLoadingTextContent(true);
        setTextEditorTarget({ file, side, fullPath: resolvedFullPath, hostId: pane.connection.hostId });

        const content = await sftpRef.current.readTextFile(side, resolvedFullPath);

        setTextEditorContent(content);
        setShowTextEditor(true);
      } catch (e) {
        toast.error(e instanceof Error ? e.message : "Failed to load file", "SFTP");
        setTextEditorTarget(null);
      } finally {
        setLoadingTextContent(false);
      }
    },
    [sftpRef],
  );

  const handleOpenFileForSide = useCallback(
    async (side: "left" | "right", file: SftpFileEntry, fullPath?: string) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      const resolvedFullPath = fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name);
      const savedOpener = getOpenerForFileRef.current(file.name);

      if (savedOpener && savedOpener.openerType) {
        if (savedOpener.openerType === "builtin-editor") {
          handleEditFileForSide(side, file, resolvedFullPath);
          return;
        } else if (savedOpener.openerType === "system-app" && savedOpener.systemApp) {
          try {
            await sftpRef.current.downloadToTempAndOpen(
              side,
              resolvedFullPath,
              file.name,
              savedOpener.systemApp.path,
              { enableWatch: autoSyncRef.current },
            );
          } catch (e) {
            toast.error(e instanceof Error ? e.message : "Failed to open file", "SFTP");
          }
          return;
        }
      }

      setFileOpenerTarget({ file, side, fullPath: resolvedFullPath });
      setShowFileOpenerDialog(true);
    },
    [sftpRef, handleEditFileForSide, getOpenerForFileRef, autoSyncRef],
  );

  const handleFileOpenerSelect = useCallback(
    async (openerType: FileOpenerType, setAsDefault: boolean, systemApp?: SystemAppInfo) => {
      const target = fileOpenerTargetRef.current;
      if (!target) return;

      if (setAsDefault) {
        const ext = getFileExtension(target.file.name);
        setOpenerForExtension(ext, openerType, systemApp);
      }

      setShowFileOpenerDialog(false);

      if (openerType === "builtin-editor") {
        handleEditFileForSide(target.side, target.file, target.fullPath);
      } else if (openerType === "system-app" && systemApp) {
        try {
          await sftpRef.current.downloadToTempAndOpen(
            target.side,
            target.fullPath,
            target.file.name,
            systemApp.path,
            { enableWatch: autoSyncRef.current },
          );
        } catch (e) {
          toast.error(e instanceof Error ? e.message : "Failed to open file", "SFTP");
        }
      }

      setFileOpenerTarget(null);
    },
    [setOpenerForExtension, handleEditFileForSide, autoSyncRef, sftpRef],
  );

  const handleSelectSystemApp = useCallback(async (): Promise<SystemAppInfo | null> => {
    const result = await sftpRef.current.selectApplication();
    if (result) {
      return { path: result.path, name: result.name };
    }
    return null;
  }, [sftpRef]);

  const handleSaveTextFile = useCallback(
    async (content: string) => {
      const target = textEditorTargetRef.current;
      if (!target) return;

      // Verify the SFTP connection hasn't switched to a different host.
      // We check hostId (not connectionId) because auto-reconnect after a
      // transient disconnect generates a fresh connectionId for the same
      // endpoint.  The auto-connect effect in SftpSidePanel blocks
      // host-switching while the editor is open, so a hostId mismatch here
      // reliably indicates a genuinely different endpoint.
      const currentPane = target.side === "left"
        ? sftpRef.current.leftPane
        : sftpRef.current.rightPane;
      if (target.hostId && currentPane.connection?.hostId !== target.hostId) {
        throw new Error("SFTP connection changed while editing — file not saved to prevent writing to wrong host");
      }

      await sftpRef.current.writeTextFile(
        target.side,
        target.fullPath,
        content,
      );
    },
    [sftpRef],
  );

  const handlePromoteToTab = useCallback((snapshot: TextEditorModalSnapshot) => {
    const target = textEditorTargetRef.current;
    if (!target) return;
    const pane = target.side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
    const connection = pane.connection;
    if (!connection || !target.hostId) return;

    const editorId = promoteModalSnapshot({
      sessionId: connection.id,
      sftpTabId: pane.id,
      hostId: target.hostId,
      remotePath: target.fullPath,
      fileName: target.file.name,
      languageId: snapshot.languageId || getLanguageId(target.fullPath),
      content: snapshot.content,
      baselineContent: snapshot.baselineContent,
      wordWrap: snapshot.wordWrap,
      viewState: snapshot.viewState,
    });
    if (!editorId) return;
    if (editorTabStore.getTab(editorId)?.placement === "window") {
      void popOutEditorTab(editorId).then((ok) => {
        if (!ok) return;
        setShowTextEditor(false);
        setTextEditorTarget(null);
        setTextEditorContent("");
      });
      return;
    }
    activeTabStore.setActiveTabId(toEditorTabId(editorId));
    // Close the modal
    setShowTextEditor(false);
    setTextEditorTarget(null);
    setTextEditorContent("");
  }, [sftpRef]);

  const handlePopOut = useCallback((snapshot: TextEditorModalSnapshot) => {
    const target = textEditorTargetRef.current;
    if (!target) return;
    const pane = target.side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
    const connection = pane.connection;
    if (!connection || !target.hostId) return;

    const editorId = promoteModalSnapshot({
      sessionId: connection.id,
      sftpTabId: pane.id,
      hostId: target.hostId,
      remotePath: target.fullPath,
      fileName: target.file.name,
      languageId: snapshot.languageId || getLanguageId(target.fullPath),
      content: snapshot.content,
      baselineContent: snapshot.baselineContent,
      wordWrap: snapshot.wordWrap,
      viewState: snapshot.viewState,
    });
    if (!editorId) return;
    void popOutEditorTab(editorId).then((ok) => {
      if (!ok) return;
      setShowTextEditor(false);
      setTextEditorTarget(null);
      setTextEditorContent("");
    });
  }, [sftpRef]);

  const onEditFileLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleEditFileForSide("left", file, fullPath),
    [handleEditFileForSide],
  );
  const onEditFileRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleEditFileForSide("right", file, fullPath),
    [handleEditFileForSide],
  );
  const onOpenFileLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleOpenFileForSide("left", file, fullPath),
    [handleOpenFileForSide],
  );
  const onOpenFileRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleOpenFileForSide("right", file, fullPath),
    [handleOpenFileForSide],
  );

  const handleOpenFileWithSystemDefaultForSide = useCallback(
    (side: "left" | "right", file: SftpFileEntry, fullPath?: string) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      const resolvedFullPath = fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name);
      void sftpRef.current.openWithSystemDefault(side, resolvedFullPath, file.name, { enableWatch: autoSyncRef.current });
    },
    [sftpRef, autoSyncRef],
  );

  const onOpenFileWithSystemDefaultLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleOpenFileWithSystemDefaultForSide("left", file, fullPath),
    [handleOpenFileWithSystemDefaultForSide],
  );
  const onOpenFileWithSystemDefaultRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleOpenFileWithSystemDefaultForSide("right", file, fullPath),
    [handleOpenFileWithSystemDefaultForSide],
  );

  const handleOpenFileWithForSide = useCallback(
    (side: "left" | "right", file: SftpFileEntry, fullPath?: string) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      const resolvedFullPath = fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name);
      setFileOpenerTarget({ file, side, fullPath: resolvedFullPath });
      setShowFileOpenerDialog(true);
    },
    [sftpRef],
  );

  const onOpenFileWithLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleOpenFileWithForSide("left", file, fullPath),
    [handleOpenFileWithForSide],
  );
  const onOpenFileWithRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleOpenFileWithForSide("right", file, fullPath),
    [handleOpenFileWithForSide],
  );

  const handleOpenInExternalEditorForSide = useCallback(
    (side: "left" | "right", entry: SftpFileEntry, fullPath?: string, host?: Host) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      const conn = pane.connection;
      if (!conn || conn.isLocal) return;

      const resolvedFullPath = fullPath ?? sftpRef.current.joinPath(conn.currentPath, entry.name);
      const settings = getExternalEditorSettingsSnapshot();
      const editorLabel = getExternalEditorLabel(settings.defaultEditor);
      const sftpId = getSftpIdForConnection?.(conn.id);

      void launchRemoteExternalEditor({
        host: {
          hostId: host?.id ?? conn.hostId,
          hostname: conn.hostname ?? host?.hostname,
          port: conn.port ?? host?.port,
          username: conn.username ?? host?.username,
          label: host?.label ?? conn.hostLabel,
        },
        remotePath: resolvedFullPath,
        kind: isNavigableDirectory(entry) ? "dir" : "file",
        sessionId: conn.sourceSessionId,
        sftpId,
        settings,
      }).then(() => {
        toast.success(
          t("terminal.externalEditor.opened", { editor: editorLabel, path: resolvedFullPath }),
          editorLabel,
        );
      }).catch((error) => {
        logger.error("[SftpView] Failed to open remote path in external editor:", error);
        toast.error(
          error instanceof Error
            ? error.message
            : t("terminal.externalEditor.failed", { editor: editorLabel }),
          editorLabel,
        );
      });
    },
    [getSftpIdForConnection, sftpRef, t],
  );

  const onOpenInExternalEditorLeft = useCallback(
    (entry: SftpFileEntry, fullPath?: string, host?: Host) =>
      handleOpenInExternalEditorForSide("left", entry, fullPath, host),
    [handleOpenInExternalEditorForSide],
  );
  const onOpenInExternalEditorRight = useCallback(
    (entry: SftpFileEntry, fullPath?: string, host?: Host) =>
      handleOpenInExternalEditorForSide("right", entry, fullPath, host),
    [handleOpenInExternalEditorForSide],
  );

  const handleUploadExternalFilesForSide = useCallback(
    async (side: "left" | "right", dataTransfer: DataTransfer, targetPath?: string) => {
      try {
        const results = await sftpRef.current.uploadExternalFiles(side, dataTransfer, targetPath);
        reportSftpUploadResults({ results, t, toast });
      } catch (error) {
        logger.error("[SftpView] Failed to upload external files:", error);
        toast.error(
          error instanceof Error ? error.message : t("sftp.error.uploadFailed"),
          "SFTP",
        );
      }
    },
    [sftpRef, t],
  );

  const onUploadExternalFilesLeft = useCallback(
    (dataTransfer: DataTransfer, targetPath?: string) => handleUploadExternalFilesForSide("left", dataTransfer, targetPath),
    [handleUploadExternalFilesForSide],
  );

  const onUploadExternalFilesRight = useCallback(
    (dataTransfer: DataTransfer, targetPath?: string) => handleUploadExternalFilesForSide("right", dataTransfer, targetPath),
    [handleUploadExternalFilesForSide],
  );

  const handleUploadExternalFileListForSide = useCallback(
    async (side: "left" | "right", fileList: FileList, targetPath?: string) => {
      try {
        const results = await sftpRef.current.uploadExternalFileList(side, fileList, targetPath);
        reportSftpUploadResults({ results, t, toast });
      } catch (error) {
        logger.error("[SftpView] Failed to upload picked files:", error);
        toast.error(
          error instanceof Error ? error.message : t("sftp.error.uploadFailed"),
          "SFTP",
        );
      }
    },
    [sftpRef, t],
  );

  const onUploadExternalFileListLeft = useCallback(
    (fileList: FileList, targetPath?: string) => handleUploadExternalFileListForSide("left", fileList, targetPath),
    [handleUploadExternalFileListForSide],
  );

  const onUploadExternalFileListRight = useCallback(
    (fileList: FileList, targetPath?: string) => handleUploadExternalFileListForSide("right", fileList, targetPath),
    [handleUploadExternalFileListForSide],
  );

  const handleUploadExternalFolderForSide = useCallback(
    async (side: "left" | "right", targetPath?: string) => {
      if (!selectDirectory) {
        toast.error(t("sftp.error.uploadFailed"), "SFTP");
        return;
      }

      const selectedDirectory = await selectDirectory(t("sftp.context.uploadFolder"));
      if (!selectedDirectory) return;

      try {
        const results = await sftpRef.current.uploadExternalFolderPath(side, selectedDirectory, targetPath);
        const folderName = selectedDirectory.split(/[/\\]/).filter(Boolean).pop() || selectedDirectory;
        reportSftpUploadResults({
          results,
          t,
          toast,
          successMessage: `${t("sftp.uploadFolder")}: ${folderName}`,
        });
      } catch (error) {
        logger.error("[SftpView] Failed to upload picked folder:", error);
        toast.error(
          error instanceof Error ? error.message : t("sftp.error.uploadFailed"),
          "SFTP",
        );
      }
    },
    [selectDirectory, sftpRef, t],
  );

  const onUploadExternalFolderLeft = useCallback(
    (targetPath?: string) => handleUploadExternalFolderForSide("left", targetPath),
    [handleUploadExternalFolderForSide],
  );

  const onUploadExternalFolderRight = useCallback(
    (targetPath?: string) => handleUploadExternalFolderForSide("right", targetPath),
    [handleUploadExternalFolderForSide],
  );

  // Return the local folder only if the caller should continue via ordinary SFTP.
  const tryPackedDownload = useCallback(async (request: PackedDownloadRequest): Promise<string | null> => {
    let localDirectory = request.localDirectory;
    for (;;) {
      if (getSftpIdForConnection?.(request.connectionId) !== request.sftpId) {
        throw new Error("The SFTP connection changed while choosing the download target");
      }
      const status = await sftpRef.current.tryPackedDownload?.({ ...request, localDirectory }) ?? "regular";
      if (status === "conflict") {
        if (!window.confirm(t("sftp.packedDownload.conflict"))) return null;
        const destination = await selectDirectory?.(
          t("sftp.context.download"),
          undefined,
          getSftpDownloadDialogDirectoryOptions(),
        );
        if (!destination) return null;
        rememberSftpDownloadDirectory(destination);
        localDirectory = destination;
        continue;
      }
      if (status === "unsupported") toast.info(t("sftp.packedDownload.fallback"), "SFTP");
      if (status === "regular" || status === "unsupported") return localDirectory;
      if (status === "completed") toast.success(`${t("sftp.context.download")}: ${request.fileName}`, "SFTP");
      return null;
    }
  }, [getSftpIdForConnection, selectDirectory, sftpRef, t]);

  const handleDownloadFileForSide = useCallback(
    async (side: "left" | "right", file: SftpFileEntry, fullPath?: string) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      const resolvedFullPath = fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name);
      let isDirectory = isNavigableDirectory(file);

      try {
        // For local files, use blob download.
        if (pane.connection.isLocal) {
          if (isDirectory) {
            toast.error(t("sftp.error.downloadFailed"), "SFTP");
            return;
          }

          const content = await sftpRef.current.readBinaryFile(side, resolvedFullPath);

          const blob = new Blob([content], { type: "application/octet-stream" });
          const url = URL.createObjectURL(blob);
          const a = document.createElement("a");
          a.href = url;
          a.download = file.name;
          document.body.appendChild(a);
          a.click();
          document.body.removeChild(a);
          URL.revokeObjectURL(url);

          toast.success(`${t("sftp.context.download")}: ${file.name}`, "SFTP");
          return;
        }

        // For remote SFTP files/directories, use transfer-center downloads
        // (dedicated pool sessions via downloadToLocal).
        if (!showSaveDialog || !getSftpIdForConnection) {
          toast.error(t("sftp.error.downloadFailed"), "SFTP");
          return;
        }

        const sftpId = getSftpIdForConnection(pane.connection.id);
        if (!sftpId) {
          throw new Error("SFTP session not found");
        }

        // The listed entry can be stale when the file was deleted / recreated
        // in the terminal without refreshing the side panel. Re-stat so the
        // planned snapshot size and entry type match the real source.
        const sourceSnapshot = await resolveDownloadSourceSnapshot(
          statSftp,
          sftpId,
          resolvedFullPath,
          pane.filenameEncoding,
          listSftp,
        );
        isDirectory = sourceSnapshot.isDirectory;

        if (isDirectory) {
          if (!selectDirectory) {
            toast.error(t("sftp.error.downloadFailed"), "SFTP");
            return;
          }

          const selectedDirectory = await selectDirectory(
            t("sftp.context.download"),
            undefined,
            getSftpDownloadDialogDirectoryOptions(),
          );
          if (!selectedDirectory) return;
          rememberSftpDownloadDirectory(selectedDirectory);

          // The picker may stay open while the remote entry changes again.
          const selectedSnapshot = await resolveDownloadSourceSnapshot(
            statSftp,
            sftpId, resolvedFullPath, pane.filenameEncoding,
            listSftp,
          );
          if (!selectedSnapshot.isDirectory) {
            throw new Error("Remote source changed while choosing the download target");
          }
          // The ordinary walker follows selected directory symlinks. A tar stream
          // contains the link itself, which may point outside this selection.
          const destination = file.type === "symlink" ? selectedDirectory : await tryPackedDownload({
            names: [file.name], fileName: file.name, remoteDirectory: getParentPath(resolvedFullPath),
            localDirectory: selectedDirectory, sftpId, connectionId: pane.connection.id,
            sourceHostId: pane.connection.hostId, sourceHostLabel: pane.connection.hostLabel, sourceEncoding: pane.filenameEncoding,
          });
          if (!destination) return;
          const targetPath = joinTransferTargetPath(destination, file.name);

          try {
            const status = await sftpRef.current.downloadToLocal({
              fileName: file.name,
              sourcePath: resolvedFullPath,
              targetPath,
              sftpId,
              connectionId: pane.connection.id,
              sourceHostId: pane.connection.hostId,
              sourceHostLabel: pane.connection.hostLabel,
              sourceEncoding: pane.filenameEncoding,
              isDirectory: true,
            });
            if (status === "completed") {
              toast.success(`${t("sftp.context.download")}: ${file.name}`, "SFTP");
            } else if (status === "failed") {
              toast.error(`${t("sftp.error.downloadFailed")}: ${file.name}`, "SFTP");
            } else if (status === "attention") {
              toast.error(`${file.name}: another transfer for this path is already in progress`, "SFTP");
            }
          } catch (error) {
            const errorMessage = error instanceof Error ? error.message : t("sftp.error.downloadFailed");
            if (!errorMessage.includes("cancelled") && !errorMessage.includes("canceled")) {
              toast.error(errorMessage, "SFTP");
            }
          }

          return;
        }
        const targetPath = await showSaveDialog(
          file.name,
          undefined,
          getSftpDownloadDialogDirectoryOptions(),
        );
        if (!targetPath) return;
        rememberSftpDownloadDirectory(getParentPath(targetPath));

        const selectedSnapshot = await resolveDownloadSourceSnapshot(
          statSftp,
          sftpId, resolvedFullPath, pane.filenameEncoding,
          listSftp,
        );
        if (selectedSnapshot.isDirectory) {
          throw new Error("Remote source changed while choosing the download target");
        }
        // Route through downloadToLocal so FileZilla-style transfer pool
        // sessions are used (browse session stays free for listing).
        const status = await sftpRef.current.downloadToLocal({
          fileName: file.name,
          sourcePath: resolvedFullPath,
          targetPath,
          sftpId,
          connectionId: pane.connection.id,
          sourceHostId: pane.connection.hostId,
          sourceHostLabel: pane.connection.hostLabel,
          sourceEncoding: pane.filenameEncoding,
          isDirectory: false,
          totalBytes: selectedSnapshot.size,
        });
        if (status === "completed") {
          toast.success(`${t("sftp.context.download")}: ${file.name}`, "SFTP");
        } else if (status === "failed") {
          toast.error(`${t("sftp.error.downloadFailed")}: ${file.name}`, "SFTP");
        } else if (status === "attention") {
          toast.error(`${file.name}: another transfer for this path is already in progress`, "SFTP");
        }
      } catch (e) {
        logger.error("[SftpView] Failed to download file:", e);
        const errorMessage = e instanceof Error ? e.message : String(e);
        const isCancelError = errorMessage.includes("cancelled") || errorMessage.includes("canceled");
        if (!isCancelError) toast.error(errorMessage || t("sftp.error.downloadFailed"), "SFTP");
      }
    },
    [
      sftpRef,
      t,
      showSaveDialog,
      selectDirectory,
      getSftpIdForConnection,
      statSftp,
      listSftp,
      tryPackedDownload,
    ],
  );

  const onDownloadFileLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleDownloadFileForSide("left", file, fullPath),
    [handleDownloadFileForSide],
  );

  const onDownloadFileRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleDownloadFileForSide("right", file, fullPath),
    [handleDownloadFileForSide],
  );

  const handleExtractArchiveForSide = useCallback(
    async (side: "left" | "right", file: SftpFileEntry, fullPath?: string) => {
      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      const resolvedPath = fullPath ?? sftpRef.current.joinPath(pane.connection.currentPath, file.name);
      toast.info(t("sftp.extract.extracting", { fileName: file.name }), "SFTP");
      try {
        const bridge = netcattyBridge.get();
        if (pane.connection.isLocal) {
          if (!bridge?.extractLocalArchive) {
            throw new Error("Local extract unavailable");
          }
          await bridge.extractLocalArchive(resolvedPath);
        } else {
          const sftpId = getSftpIdForConnection?.(pane.connection.id);
          if (!sftpId || !bridge?.extractSftpArchive) {
            throw new Error("SFTP session not found");
          }
          await bridge.extractSftpArchive(sftpId, resolvedPath, pane.filenameEncoding);
        }
        await sftpRef.current.refresh(side);
        toast.success(t("sftp.extract.success", { fileName: file.name }), "SFTP");
      } catch (e) {
        logger.error("[SftpView] Failed to extract archive:", e);
        toast.error(
          t("sftp.extract.error", {
            fileName: file.name,
            error: e instanceof Error ? e.message : String(e),
          }),
          "SFTP",
        );
      }
    },
    [getSftpIdForConnection, sftpRef, t],
  );

  const onExtractArchiveLeft = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleExtractArchiveForSide("left", file, fullPath),
    [handleExtractArchiveForSide],
  );
  const onExtractArchiveRight = useCallback(
    (file: SftpFileEntry, fullPath?: string) => handleExtractArchiveForSide("right", file, fullPath),
    [handleExtractArchiveForSide],
  );

  const handleExtractArchiveToForSide = useCallback(
    async (side: "left" | "right", request: SftpExtractRequest, target: SftpArchiveCreationTarget) => {
      const result = await extractSftpArchiveForPane({
        getPane: () => side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane,
        target,
        request,
        bridge: netcattyBridge.get(),
        getSftpIdForConnection,
        clearListings: (connectionId) => sftpRef.current.clearCacheForConnection(connectionId),
        refresh: (tabId) => sftpRef.current.refresh(side, { tabId }),
        t,
      });
      if (result.success) {
        toast.success(t("sftp.extractTo.success", { path: request.targetDir }), "SFTP");
      }
      return result;
    },
    [getSftpIdForConnection, sftpRef, t],
  );
  const onExtractArchiveToLeft = useCallback(
    (request: SftpExtractRequest, target: SftpArchiveCreationTarget) => handleExtractArchiveToForSide("left", request, target),
    [handleExtractArchiveToForSide],
  );
  const onExtractArchiveToRight = useCallback(
    (request: SftpExtractRequest, target: SftpArchiveCreationTarget) => handleExtractArchiveToForSide("right", request, target),
    [handleExtractArchiveToForSide],
  );

  const handleCreateArchiveForSide = useCallback(
    async (side: "left" | "right", options: SftpArchiveCreationOptions, target: SftpArchiveCreationTarget) => {
      const result = await createSftpArchiveForPane({
        getPane: () => side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane,
        target,
        options,
        bridge: netcattyBridge.get(),
        getSftpIdForConnection,
        refresh: (tabId) => sftpRef.current.refresh(side, { tabId }),
        t,
      });
      if (result.success) {
        toast.success(t("sftp.archive.success", { fileName: options.archiveName }), "SFTP");
      }
      return result;
    },
    [getSftpIdForConnection, sftpRef, t],
  );
  const onCreateArchiveLeft = useCallback(
    (options: SftpArchiveCreationOptions, target: SftpArchiveCreationTarget) => handleCreateArchiveForSide("left", options, target),
    [handleCreateArchiveForSide],
  );
  const onCreateArchiveRight = useCallback(
    (options: SftpArchiveCreationOptions, target: SftpArchiveCreationTarget) => handleCreateArchiveForSide("right", options, target),
    [handleCreateArchiveForSide],
  );

  // Multi-file download. For local panes, each file auto-downloads as a blob
  // (no prompt). For remote panes, prompts for a target directory once and
  // streams all selected entries into it — avoids the per-file save dialog
  // that would otherwise appear N times.
  const handleDownloadFilesForSide = useCallback(
    async (side: "left" | "right", files: SftpFileEntry[], fullPaths?: string[]) => {
      if (files.length === 0) return;
      if (fullPaths && (fullPaths.length !== files.length || fullPaths.some((path) => !path))) return;
      if (files.length === 1) {
        await handleDownloadFileForSide(side, files[0], fullPaths?.[0]);
        return;
      }

      const pane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
      if (!pane.connection) return;

      if (pane.connection.isLocal) {
        // Sequential: each local download materializes a full ArrayBuffer.
        await runBoundedConcurrency(
          files,
          LOCAL_BLOB_DOWNLOAD_CONCURRENCY,
          async (file, index) => {
            await handleDownloadFileForSide(side, file, fullPaths?.[index]);
          },
        );
        return;
      }

      if (!selectDirectory || !getSftpIdForConnection) {
        toast.error(t("sftp.error.downloadFailed"), "SFTP");
        return;
      }

      const sftpId = getSftpIdForConnection(pane.connection.id);
      if (!sftpId) {
        toast.error(t("sftp.error.downloadFailed"), "SFTP");
        return;
      }

      const connectionId = pane.connection.id;
      const paths = fullPaths ?? files.map((file) => sftpRef.current.joinPath(pane.connection.currentPath, file.name));
      // Selecting two tree paths with the same basename needs two independent destinations.
      if (new Set(files.map((file) => file.name.normalize("NFC").toLowerCase())).size !== files.length) {
        for (const [index, file] of files.entries()) {
          const currentPane = side === "left" ? sftpRef.current.leftPane : sftpRef.current.rightPane;
          if (currentPane.connection?.id !== connectionId || getSftpIdForConnection(connectionId) !== sftpId) {
            toast.error("The SFTP connection changed while choosing the download target", "SFTP");
            return;
          }
          await handleDownloadFileForSide(side, file, paths[index]);
        }
        return;
      }
      const parents = paths.map((path) => getParentPath(path));
      let selectedDirectory = await selectDirectory(
        t("sftp.context.download"),
        undefined,
        getSftpDownloadDialogDirectoryOptions(),
      );
      if (!selectedDirectory) return;
      rememberSftpDownloadDirectory(selectedDirectory);

      if (parents.every((parent) => parent === parents[0]) && files.every((file) => file.type !== "symlink")) {
        try {
          selectedDirectory = await tryPackedDownload({
            names: files.map((file) => file.name),
            fileName: t("sftp.packedDownload.selection", { count: files.length }),
            remoteDirectory: parents[0], localDirectory: selectedDirectory,
            sftpId, connectionId: pane.connection.id, sourceHostId: pane.connection.hostId,
            sourceHostLabel: pane.connection.hostLabel, sourceEncoding: pane.filenameEncoding,
          });
        } catch (error) {
          toast.error(error instanceof Error ? error.message : t("sftp.error.downloadFailed"), "SFTP");
          return;
        }
        if (!selectedDirectory) return;
      }
      const destination = selectedDirectory;
      // Bound root jobs: each directory root walks and transfers independently,
      // so unbounded Promise.allSettled would multiply session / LIST pressure.
      const results: Array<PromiseSettledResult<{ file: SftpFileEntry; status: TransferStatus }>> = [];
      await runBoundedConcurrency(
        files,
        MULTI_SELECT_ROOT_DOWNLOAD_CONCURRENCY,
        async (file, index) => {
          try {
            const sourcePath = paths[index];
            const targetPath = joinTransferTargetPath(destination, file.name);
            // Re-stat each root: the listed entries can be stale after
            // terminal-side delete + recreate without a refresh.
            const sourceSnapshot = await resolveDownloadSourceSnapshot(
              statSftp,
              sftpId,
              sourcePath,
              pane.filenameEncoding,
              listSftp,
            );
            const isDirectory = sourceSnapshot.isDirectory;

            const status = await sftpRef.current.downloadToLocal({
              fileName: file.name,
              sourcePath,
              targetPath,
              sftpId,
              connectionId: pane.connection.id,
              sourceHostId: pane.connection.hostId,
              sourceHostLabel: pane.connection.hostLabel,
              sourceEncoding: pane.filenameEncoding,
              isDirectory,
              totalBytes: isDirectory ? undefined : sourceSnapshot.size,
            });
            results[index] = { status: "fulfilled", value: { file, status } };
          } catch (reason) {
            results[index] = { status: "rejected", reason };
          }
        },
      );

      for (const result of results) {
        if (!result) continue;
        if (result.status === "fulfilled") {
          const { file, status } = result.value;
          if (status === "completed") {
            toast.success(`${t("sftp.context.download")}: ${file.name}`, "SFTP");
          } else if (status === "failed") {
            toast.error(`${t("sftp.error.downloadFailed")}: ${file.name}`, "SFTP");
          } else if (status === "attention") {
            toast.error(`${file.name}: another transfer for this path is already in progress`, "SFTP");
          }
        } else {
          logger.error("[SftpView] Failed to download file:", result.reason);
          const errorMessage = result.reason instanceof Error ? result.reason.message : String(result.reason);
          const isCancelError = errorMessage.includes("cancelled") || errorMessage.includes("canceled");
          if (!isCancelError) toast.error(errorMessage || t("sftp.error.downloadFailed"), "SFTP");
        }
      }
    },
    [
      sftpRef,
      t,
      selectDirectory,
      getSftpIdForConnection,
      statSftp,
      listSftp,
      handleDownloadFileForSide,
      tryPackedDownload,
    ],
  );

  const onDownloadFilesLeft = useCallback(
    (files: SftpFileEntry[], fullPaths?: string[]) => handleDownloadFilesForSide("left", files, fullPaths),
    [handleDownloadFilesForSide],
  );

  const onDownloadFilesRight = useCallback(
    (files: SftpFileEntry[], fullPaths?: string[]) => handleDownloadFilesForSide("right", files, fullPaths),
    [handleDownloadFilesForSide],
  );

  const onOpenEntryLeft = useCallback(
    (entry: SftpFileEntry, fullPath?: string) => {
      const pane = sftpRef.current.leftPane;
      const isDir = isNavigableDirectory(entry);

      if (entry.name === ".." || isDir) {
        sftpRef.current.openEntry("left", entry);
        return;
      }

      if (behaviorRef.current === "transfer") {
        const sourcePath = fullPath ? getParentPath(fullPath) : pane.connection?.currentPath;
        const sourceConnectionId = pane.connection?.id;
        const fileData = [{
          name: entry.name,
          isDirectory: isDir,
          sourceConnectionId,
          sourcePath,
        }];
        sftpRef.current.startTransfer(fileData, "left", "right", {
          sourceConnectionId,
          sourcePath,
        });
      } else {
        onOpenFileLeft(entry, fullPath);
      }
    },
    [sftpRef, onOpenFileLeft, behaviorRef],
  );

  const onOpenEntryRight = useCallback(
    (entry: SftpFileEntry, fullPath?: string) => {
      const pane = sftpRef.current.rightPane;
      const isDir = isNavigableDirectory(entry);

      if (entry.name === ".." || isDir) {
        sftpRef.current.openEntry("right", entry);
        return;
      }

      if (behaviorRef.current === "transfer") {
        const sourcePath = fullPath ? getParentPath(fullPath) : pane.connection?.currentPath;
        const sourceConnectionId = pane.connection?.id;
        const fileData = [{
          name: entry.name,
          isDirectory: isDir,
          sourceConnectionId,
          sourcePath,
        }];
        sftpRef.current.startTransfer(fileData, "right", "left", {
          sourceConnectionId,
          sourcePath,
        });
      } else {
        onOpenFileRight(entry, fullPath);
      }
    },
    [sftpRef, onOpenFileRight, behaviorRef],
  );

  return {
    permissionsState,
    setPermissionsState,
    showTextEditor,
    setShowTextEditor,
    textEditorTarget,
    setTextEditorTarget,
    textEditorContent,
    setTextEditorContent,
    loadingTextContent,
    showFileOpenerDialog,
    setShowFileOpenerDialog,
    fileOpenerTarget,
    setFileOpenerTarget,
    handleSaveTextFile,
    onPromoteToTab: handlePromoteToTab,
    onPopOut: handlePopOut,
    handleFileOpenerSelect,
    handleSelectSystemApp,
    onEditPermissionsLeft,
    onEditPermissionsRight,
    onOpenEntryLeft,
    onOpenEntryRight,
    onEditFileLeft,
    onEditFileRight,
    onOpenFileLeft,
    onOpenFileRight,
    onOpenFileWithSystemDefaultLeft,
    onOpenFileWithSystemDefaultRight,
    onOpenFileWithLeft,
    onOpenFileWithRight,
    onOpenInExternalEditorLeft,
    onOpenInExternalEditorRight,
    onDownloadFileLeft,
    onDownloadFileRight,
    onExtractArchiveLeft,
    onExtractArchiveRight,
    onExtractArchiveToLeft,
    onExtractArchiveToRight,
    onCreateArchiveLeft,
    onCreateArchiveRight,
    onDownloadFilesLeft,
    onDownloadFilesRight,
    onUploadExternalFilesLeft,
    onUploadExternalFilesRight,
    onUploadExternalFileListLeft,
    onUploadExternalFileListRight,
    onUploadExternalFolderLeft,
    onUploadExternalFolderRight,
  };
};
