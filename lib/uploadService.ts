/**
 * Shared Upload Service
 *
 * Provides core upload logic for both SftpView and SftpModal components.
 * Handles bundled folder uploads with aggregate progress tracking,
 * cancellation support, and works for both local and remote (SFTP) uploads.
 */

import { extractDropEntries, DropEntry, getDropEntryLocalPath, getPathForFile } from "./sftpFileUtils";
import { createUploadQueue } from "./uploadQueue";
import { logger } from "./logger";
import { uploadFoldersCompressed } from "./uploadCompressed";
import {
  canReplaceSftpConflict,
  describeSftpExistingKind,
  describeSftpIncomingKind,
  getSftpConflictTypeKey,
} from "../domain/sftpConflict";
import { isMissingStatError } from "../domain/sftpStatError";
import { resolveSftpTransferConcurrency, runBoundedConcurrency } from "../domain/sftpTransferConcurrency";

// ============================================================================
// Types
// ============================================================================

export type {
  UploadBridge,
  UploadCallbacks,
  UploadConfig,
  UploadProgress,
  UploadResult,
  UploadTaskInfo,
} from "./uploadService.types";
import type { UploadCallbacks, UploadConfig, UploadResult } from "./uploadService.types";

// ============================================================================
// Helper Functions
// ============================================================================

const formatUploadError = (error: unknown): string =>
  error instanceof Error ? error.message : String(error);

const getDropEntrySize = (entry: DropEntry): number => (
  entry.isDirectory ? 0 : entry.file?.size ?? entry.size ?? 0
);
const getRootDropLocalPath = (rootName: string, entries: DropEntry[]): string | undefined => {
  const entry = entries.find((candidate) => getDropEntryLocalPath(candidate));
  const localPath = entry ? getDropEntryLocalPath(entry) : undefined;
  if (!entry || !localPath) return undefined;
  const normalizedLocal = localPath.replace(/\\/g, "/");
  const normalizedRelative = entry.relativePath.replace(/\\/g, "/");
  if (!normalizedLocal.endsWith(normalizedRelative)) return localPath;
  return `${normalizedLocal.slice(0, -normalizedRelative.length)}${rootName}`;
};
const isUploadableFileEntry = (entry: DropEntry): boolean =>
  !entry.isDirectory && (!!entry.file || !!getDropEntryLocalPath(entry));

/**
 * Check that a File without a local path can be read before staging it, so an
 * unreadable one never becomes an empty upload. Reads one byte, or an empty
 * file as a whole: empty files that can be read still upload.
 */
const canReadFileContent = async (file: File): Promise<boolean> => {
  try {
    await (file.size > 0 ? file.slice(0, 1) : file).arrayBuffer();
    return true;
  } catch {
    return false;
  }
};

const unreadableFileError = (fileName: string): string => (
  `Cannot read "${fileName}". If it was dragged directly out of an archive, extract it first and upload the extracted file.`
);

export interface UploadScanningTask {
  taskId: string;
  complete: () => void;
  fail: (error: unknown) => void;
  cancel: () => void;
  isOpen: () => boolean;
}

export function startUploadScanningTask(
  callbacks?: UploadCallbacks,
  taskId = crypto.randomUUID(),
  info?: { label?: string },
): UploadScanningTask {
  let open = true;
  callbacks?.onScanningStart?.(taskId, info);

  const close = (settle: () => void) => {
    if (!open) return;
    open = false;
    settle();
  };

  return {
    taskId,
    complete: () => close(() => callbacks?.onScanningEnd?.(taskId)),
    fail: (error) => close(() => callbacks?.onTaskFailed?.(taskId, formatUploadError(error))),
    cancel: () => close(() => callbacks?.onTaskCancelled?.(taskId)),
    isOpen: () => open,
  };
}

/**
 * Detect root folders from drop entries for bundled task creation
 */
export function detectRootFolders(entries: DropEntry[]): Map<string, DropEntry[]> {
  const rootFolders = new Map<string, DropEntry[]>();

  for (const entry of entries) {
    const parts = entry.relativePath.split('/');
    const rootName = parts[0];

    // Group if there's more than one part (from a folder) or the entry is a directory
    if (parts.length > 1 || entry.isDirectory) {
      if (!rootFolders.has(rootName)) {
        rootFolders.set(rootName, []);
      }
      rootFolders.get(rootName)!.push(entry);
    } else {
      // Standalone file - use its name as key with special prefix
      const key = `__file__${entry.relativePath}`;
      rootFolders.set(key, [entry]);
    }
  }

  return rootFolders;
}

/**
 * Sort entries: directories first, then by path depth
 */
export function sortEntries(entries: DropEntry[]): DropEntry[] {
  return [...entries].sort((a, b) => {
    if (a.isDirectory && !b.isDirectory) return -1;
    if (!a.isDirectory && b.isDirectory) return 1;
    const aDepth = a.relativePath.split('/').length;
    const bDepth = b.relativePath.split('/').length;
    return aDepth - bDepth;
  });
}

// ============================================================================
// Upload Controller
// ============================================================================

/**
 * Controller for managing upload operations with cancellation support
 */
export { UploadController } from "./uploadController";
import { UploadController } from "./uploadController";

// ============================================================================
// Core Upload Function
// ============================================================================

/**
 * Upload files from a DataTransfer object with bundled folder support
 *
 * @param dataTransfer - The DataTransfer object from a drop event
 * @param config - Upload configuration
 * @param controller - Optional upload controller for cancellation
 * @returns Array of upload results
 */
export async function uploadFromDataTransfer(
  dataTransfer: DataTransfer,
  config: UploadConfig,
  controller?: UploadController
): Promise<UploadResult[]> {
  const { callbacks } = config;

  // Reset controller if provided
  if (controller) {
    controller.reset();
    controller.setBridge(config.bridge);
  }

  // Create scanning placeholder

  const scanT0 = performance.now();
  const scanningTask = startUploadScanningTask(callbacks);
  let entries: DropEntry[];
  try {
    entries = await extractDropEntries(dataTransfer, {
      onProgress: (progress) => {
        callbacks?.onScanningProgress?.(scanningTask.taskId, progress);
      },
      isCancelled: () => controller?.isCancelled() === true,
    });
  } catch (error) {
    if (controller?.isCancelled() || /cancel/i.test(error instanceof Error ? error.message : String(error))) {
      scanningTask.cancel();
    } else {
      scanningTask.fail(error);
    }
    throw error;
  }
  if (controller?.isCancelled()) {
    scanningTask.cancel();
    return [{ fileName: "", success: false, cancelled: true }];
  }
  scanningTask.complete();
  logger.debug(`[SFTP:perf] extractDropEntries — ${entries.length} entries — ${(performance.now() - scanT0).toFixed(0)}ms`);

  if (entries.length === 0) {
    return [];
  }

  return uploadEntriesWithOptionalCompression(entries, config, controller);
}

/**
 * Upload a FileList or File array with bundled folder support
 */
export async function uploadFromFileList(
  fileList: FileList | File[],
  config: UploadConfig,
  controller?: UploadController
): Promise<UploadResult[]> {
  if (controller) {
    controller.reset();
    controller.setBridge(config.bridge);
  }

  // Convert FileList to DropEntry array
  // Use webkitRelativePath for folder uploads, fallback to file.name for regular file uploads
  const entries: DropEntry[] = Array.from(fileList).map(file => {
    const localPath = getPathForFile(file);
    // Use webkitRelativePath if available (folder upload), otherwise use file.name (regular file upload)
    const relativePath = (file as File & { webkitRelativePath?: string }).webkitRelativePath || file.name;
    return {
      file,
      localPath,
      relativePath,
      isDirectory: false,
    };
  });

  if (entries.length === 0) {
    return [];
  }

  return uploadEntriesWithOptionalCompression(entries, config, controller);
}

async function statUploadTarget({ bridge, isLocal, sftpId }: UploadConfig, path: string) {
  try {
    // 替换目标时检查链接自身，避免把链接指向的文件当作普通目标。
    if (isLocal) return await (bridge.lstatLocal ?? bridge.statLocal)?.(path);
    if (sftpId) return await (bridge.lstatSftp ?? bridge.statSftp)?.(sftpId, path);
  } catch (error) {
    if (!isMissingStatError(error)) throw error;
  }
  return null;
}

async function inspectUploadTargets(
  groups: Array<[string, DropEntry[]]>,
  config: UploadConfig,
  controller?: UploadController,
) {
  const groupInfos = groups.map(([key, groupEntries]) => {
    const isDirectory = !key.startsWith("__file__");
    const rootName = isDirectory ? key : key.slice("__file__".length);
    return {
      groupEntries,
      rootName,
      isDirectory,
      rootTargetPath: config.joinPath(config.targetPath, rootName),
      existing: null as Awaited<ReturnType<typeof statUploadTarget>>,
    };
  });
  const conflictCounts = new Map<string, number>();
  if (config.resolveConflict) {
    const concurrency = resolveSftpTransferConcurrency(() => config.fileTransferConcurrency);
    await runBoundedConcurrency(groupInfos, concurrency, async (info) => {
      if (controller?.isCancelled()) return;
      info.existing = await statUploadTarget(config, info.rootTargetPath);
      if (!info.existing) return;
      const key = getSftpConflictTypeKey(info.isDirectory, info.existing.type);
      conflictCounts.set(key, (conflictCounts.get(key) ?? 0) + 1);
    });
  }
  return { groupInfos, conflictCounts };
}

type UploadConflictAction = Awaited<ReturnType<NonNullable<UploadConfig["resolveConflict"]>>>;

const compressionFallbackError = "Compressed upload not supported - fallback needed";

const uploadConflictGroupKey = (fileName: string, isDirectory: boolean) => (
  `${isDirectory ? "directory" : "file"}:${fileName}`
);

/**
 * Resolve root conflicts once before selecting compressed vs regular transfer.
 * New folders and directory merges can use the atomic compressed path. Replace,
 * duplicate, and invalid merge cases stay on the regular path so their existing
 * semantics are preserved exactly and the user is never prompted twice.
 */
async function uploadEntriesWithOptionalCompression(
  entries: DropEntry[],
  config: UploadConfig,
  controller?: UploadController,
): Promise<UploadResult[]> {
  const {
    targetPath,
    sftpId,
    isLocal,
    callbacks,
    useCompressedUpload,
    resolveConflict,
  } = config;

  if (!useCompressedUpload || isLocal || !sftpId) {
    return uploadEntries(entries, config, controller);
  }

  const rootGroups = Array.from(detectRootFolders(entries).entries());
  if (!rootGroups.some(([key]) => !key.startsWith("__file__"))) {
    return uploadEntries(entries, config, controller);
  }

  const { groupInfos, conflictCounts } = await inspectUploadTargets(rootGroups, config, controller);

  const compressedGroups: Array<[string, DropEntry[]]> = [];
  const regularEntries: DropEntry[] = [];
  const resolvedResults: UploadResult[] = [];
  const selectedActions = new Map<string, UploadConflictAction>();

  for (const info of groupInfos) {
    if (controller?.isCancelled()) break;
    if (!info.existing || !resolveConflict) {
      if (info.isDirectory) compressedGroups.push([info.rootName, info.groupEntries]);
      else regularEntries.push(info.groupEntries[0]);
      continue;
    }

    const conflictKey = getSftpConflictTypeKey(info.isDirectory, info.existing.type);
    const action = await resolveConflict({
      fileName: info.rootName,
      targetPath: info.rootTargetPath,
      isDirectory: info.isDirectory,
      existingType: info.existing.type,
      existingSize: info.existing.size,
      newSize: info.groupEntries.reduce((sum, entry) => sum + getDropEntrySize(entry), 0),
      existingModified: info.existing.lastModified,
      newModified: Date.now(),
      applyToAllCount: conflictCounts.get(conflictKey) ?? 1,
    });

    if (action === "stop") {
      await controller?.cancel();
      return [{ fileName: info.rootName, success: false, cancelled: true }];
    }
    if (action === "skip") {
      resolvedResults.push({ fileName: info.rootName, success: false, cancelled: true });
      continue;
    }

    selectedActions.set(uploadConflictGroupKey(info.rootName, info.isDirectory), action);
    if (info.isDirectory && action === "merge" && info.existing.type === "directory") {
      compressedGroups.push([info.rootName, info.groupEntries]);
    } else {
      for (const entry of info.groupEntries) regularEntries.push(entry);
    }
  }

  let compressedResults: UploadResult[] = [];
  if (compressedGroups.length > 0 && !controller?.isCancelled()) {
    try {
      compressedResults = await uploadFoldersCompressed(
        compressedGroups,
        targetPath,
        sftpId,
        callbacks,
        controller,
      );
    } catch {
      compressedResults = compressedGroups.map(([fileName]) => ({
        fileName,
        success: false,
        error: compressionFallbackError,
      }));
    }
  }

  const fallbackFolderNames = new Set(
    compressedResults
      .filter((result) => !result.success && result.error === compressionFallbackError)
      .map((result) => result.fileName),
  );
  for (const [fileName, groupEntries] of compressedGroups) {
    if (fallbackFolderNames.has(fileName)) {
      for (const entry of groupEntries) regularEntries.push(entry);
    }
  }

  const terminalCompressedResults = compressedResults.filter((result) => (
    result.success || result.error !== compressionFallbackError
  ));
  if (regularEntries.length === 0) {
    return [...resolvedResults, ...terminalCompressedResults];
  }

  const replayResolvedConflict: UploadConfig["resolveConflict"] = resolveConflict
    ? async (conflict) => (
        selectedActions.get(uploadConflictGroupKey(conflict.fileName, conflict.isDirectory))
        ?? resolveConflict(conflict)
      )
    : undefined;
  const regularResults = await uploadEntries(
    regularEntries,
    { ...config, resolveConflict: replayResolvedConflict },
    controller,
  );
  return [...resolvedResults, ...terminalCompressedResults, ...regularResults];
}

/**
 * Core upload logic for entries
 */
async function uploadEntries(
  entries: DropEntry[],
  config: UploadConfig,
  controller?: UploadController,
): Promise<UploadResult[]> {
  const {
    targetPath, sftpId, isLocal, bridge, joinPath, callbacks,
    resolveConflict, targetHostId, fileTransferConcurrency, waitWhilePaused,
  } = config;
  const results: UploadResult[] = [];
  const createdDirs = new Set<string>();
  const failedDirs = new Map<string, string>();
  const reportedDirectoryFailures = new Set<string>();

  if (controller?.isCancelled()) {
    return [{ fileName: "", success: false, cancelled: true }];
  }

  const deleteTarget = async (
    path: string,
    expectedType?: "file" | "directory" | "symlink",
  ) => {
    if (isLocal) {
      await bridge.deleteLocalFile?.(path, expectedType);
    } else if (sftpId) {
      await bridge.deleteSftp?.(sftpId, path, expectedType);
    }
  };

  const splitNameForDuplicate = (name: string, isDirectory: boolean) => {
    if (isDirectory) return { baseName: name, ext: "" };
    const lastDot = name.lastIndexOf(".");
    if (lastDot <= 0) return { baseName: name, ext: "" };
    return { baseName: name.slice(0, lastDot), ext: name.slice(lastDot) };
  };

  const getDuplicateName = async (name: string, isDirectory: boolean) => {
    const { baseName, ext } = splitNameForDuplicate(name, isDirectory);
    for (let index = 1; index < 1000; index++) {
      const suffix = index === 1 ? " (copy)" : ` (copy ${index})`;
      const candidate = `${baseName}${suffix}${ext}`;
      const candidatePath = joinPath(targetPath, candidate);
      const existing = await statUploadTarget(config, candidatePath);
      if (!existing) return candidate;
    }
    return `${baseName} (copy ${Date.now()})${ext}`;
  };

  const renameRoot = (entry: DropEntry, oldName: string, newName: string): DropEntry => {
    if (entry.relativePath === oldName) {
      return { ...entry, relativePath: newName };
    }
    if (entry.relativePath.startsWith(`${oldName}/`)) {
      return { ...entry, relativePath: `${newName}/${entry.relativePath.slice(oldName.length + 1)}` };
    }
    return entry;
  };

  const ensureDirectory = async (dirPath: string): Promise<string | null> => {
    if (createdDirs.has(dirPath)) return null;
    const previousFailure = failedDirs.get(dirPath);
    if (previousFailure) return previousFailure;

    try {
      if (isLocal) {
        if (bridge.mkdirLocal) {
          await bridge.mkdirLocal(dirPath);
        }
      } else if (sftpId) {
        await bridge.mkdirSftp(sftpId, dirPath);
      }
      createdDirs.add(dirPath);
      return null;
    } catch (error) {
      const errorMessage = formatUploadError(error);
      failedDirs.set(dirPath, errorMessage);
      return errorMessage;
    }
  };

  let resolvedEntries = entries;
  if (resolveConflict) {
    const resolved: DropEntry[] = [];
    const groups = Array.from(detectRootFolders(entries));
    const { groupInfos, conflictCounts } = await inspectUploadTargets(groups, config, controller);
    for (const { groupEntries, rootName, isDirectory, rootTargetPath, existing } of groupInfos) {
      if (controller?.isCancelled()) break;

      if (!existing) {
        for (const entry of groupEntries) resolved.push(entry);
        continue;
      }

      const conflictKey = getSftpConflictTypeKey(isDirectory, existing.type);
      const newSize = groupEntries.reduce((sum, entry) => sum + getDropEntrySize(entry), 0);
      const action = await resolveConflict({
        fileName: rootName,
        targetPath: rootTargetPath,
        isDirectory,
        existingType: existing.type,
        existingSize: existing.size,
        newSize,
        existingModified: existing.lastModified,
        newModified: Date.now(),
        applyToAllCount: conflictCounts.get(conflictKey) ?? 1,
      });

      if (action === "stop") {
        await controller?.cancel();
        resolved.length = 0;
        results.push({ fileName: rootName, success: false, cancelled: true });
        break;
      }

      if (action === "skip") {
        results.push({ fileName: rootName, success: false, cancelled: true });
        continue;
      }

      if (action === "replace") {
        if (!canReplaceSftpConflict(isDirectory, existing.type)) {
          results.push({
            fileName: rootName,
            success: false,
            error: `Cannot replace existing ${describeSftpExistingKind(existing.type)} with ${describeSftpIncomingKind(isDirectory)}: ${rootTargetPath}`,
          });
          continue;
        }
        // Preserve confirmed remote regular files so stage+rename can restore
        // mode bits (#2954). Local writes do not use that transaction, so
        // unlink local files first to avoid truncating every alias of a hard
        // linked inode. Directories and symlinks must always be cleared.
        if (isLocal || existing.type !== "file") {
          await deleteTarget(rootTargetPath, existing.type);
        }
        for (const entry of groupEntries) resolved.push(entry);
        continue;
      }

      if (action === "duplicate") {
        const duplicateName = await getDuplicateName(rootName, isDirectory);
        for (const entry of groupEntries) resolved.push(renameRoot(entry, rootName, duplicateName));
        continue;
      }

      if (action === "merge" && !(isDirectory && existing.type === "directory")) {
        results.push({
          fileName: rootName,
          success: false,
          error: `Cannot merge existing ${describeSftpExistingKind(existing.type)} with ${describeSftpIncomingKind(isDirectory)}: ${rootTargetPath}`,
        });
        continue;
      }

      for (const entry of groupEntries) resolved.push(entry);
    }

    resolvedEntries = resolved;
  }

  if (resolvedEntries.length === 0) {
    return results;
  }

  const resolvedRootFolders = detectRootFolders(resolvedEntries);
  const sortedEntries = sortEntries(resolvedEntries);
  const explicitDirectoryPaths = new Map<string, string>();

  // Pre-create all needed directories in batch before file transfers
  const uploadT0 = performance.now();
  logger.debug(`[SFTP:perf] uploadEntries START — ${sortedEntries.length} entries, ${sortedEntries.filter(e => !e.isDirectory).length} files`);
  const allDirPaths = new Set<string>();
  for (const entry of sortedEntries) {
    if (entry.isDirectory) {
      const dirPath = joinPath(targetPath, entry.relativePath);
      allDirPaths.add(dirPath);
      explicitDirectoryPaths.set(dirPath, entry.relativePath);
    } else {
      const pathParts = entry.relativePath.split('/');
      if (pathParts.length > 1) {
        let parentPath = targetPath;
        for (let i = 0; i < pathParts.length - 1; i++) {
          parentPath = joinPath(parentPath, pathParts[i]);
          allDirPaths.add(parentPath);
        }
      }
    }
  }
  // Create directories in sorted order (parents before children) with limited concurrency
  const sortedDirPaths = Array.from(allDirPaths).sort();
  // Group by depth and create each depth level in parallel
  const dirsByDepth = new Map<number, string[]>();
  for (const dirPath of sortedDirPaths) {
    const depth = dirPath.split('/').length;
    const group = dirsByDepth.get(depth) || [];
    group.push(dirPath);
    dirsByDepth.set(depth, group);
  }
  const concurrency = resolveSftpTransferConcurrency(() => fileTransferConcurrency);
  const sortedDepths = Array.from(dirsByDepth.keys()).sort((a, b) => a - b);
  for (const depth of sortedDepths) {
    const dirs = dirsByDepth.get(depth)!;
    await runBoundedConcurrency(dirs, concurrency, async (dirPath) => {
      if (controller?.isCancelled()) return;
      const error = await ensureDirectory(dirPath);
      const relativePath = explicitDirectoryPaths.get(dirPath);
      if (!error || !relativePath || reportedDirectoryFailures.has(relativePath)) return;
      reportedDirectoryFailures.add(relativePath);
      results.push({ fileName: relativePath, success: false, error });
    });
    if (controller?.isCancelled()) {
      return [...results, { fileName: "", success: false, cancelled: true }];
    }
  }
  logger.debug(`[SFTP:perf] batch mkdir done — ${allDirPaths.size} dirs — ${(performance.now() - uploadT0).toFixed(0)}ms`);

  // Track bundled task progress
  const bundleProgress = new Map<string, {
    fileCount: number;
    completedCount: number;
    failedCount: number;
    cancelledCount: number;
  }>();
  const pendingTaskIds = new Set<string>();

  // Create bundled tasks for each root folder
  const bundleTaskIds = new Map<string, string>(); // rootName -> bundleTaskId

  for (const [rootName, rootEntries] of resolvedRootFolders) {
    const isStandaloneFile = rootName.startsWith("__file__");
    if (isStandaloneFile) continue;

    const fileCount = rootEntries.reduce((count, entry) => count + Number(isUploadableFileEntry(entry)), 0);
    if (fileCount === 0) continue;

    const bundleTaskId = crypto.randomUUID();
    bundleTaskIds.set(rootName, bundleTaskId);
    bundleProgress.set(bundleTaskId, {
      fileCount,
      completedCount: 0,
      failedCount: 0,
      cancelledCount: 0,
    });

    // Notify task created
    if (callbacks?.onTaskCreated) {
      const displayName = rootName;
      callbacks.onTaskCreated({
        id: bundleTaskId,
        fileName: rootName,
        displayName,
        isDirectory: true,
        progressMode: 'files',
        totalBytes: fileCount,
        transferredBytes: 0,
        speed: 0,
        fileCount,
        completedCount: 0,
        sourcePath: getRootDropLocalPath(rootName, rootEntries),
      });
      pendingTaskIds.add(bundleTaskId);
    }
  }

  // Helper to get bundle task ID for an entry
  const getBundleTaskId = (entry: DropEntry): string | null => {
    const parts = entry.relativePath.split('/');
    const rootName = parts[0];
    if (parts.length > 1 || entry.isDirectory) {
      return bundleTaskIds.get(rootName) || null;
    }
    return null;
  };

  // Upload a single file entry — returns result and handles progress
  const uploadSingleFile = async (
    entry: DropEntry,
    entryTargetPath: string,
    standaloneTransferId: string,
    fileTotalBytes: number,
    bundleTaskId: string | null,
  ): Promise<{ cancelled?: boolean; error?: string; warning?: string }> => {
    const isStoppedForFile = () => Boolean(controller?.isCancelled(standaloneTransferId, bundleTaskId));
    if (isStoppedForFile()) return { cancelled: true };
    let localFilePath = getDropEntryLocalPath(entry);
    let ownedTempPath: string | undefined;

    if (!localFilePath && entry.file) {
      await waitWhilePaused?.(standaloneTransferId, bundleTaskId ?? undefined);
      if (isStoppedForFile()) return { cancelled: true };
      const readable = await canReadFileContent(entry.file);
      // Nothing is registered for cancellation during the check, so look again before staging.
      if (isStoppedForFile()) return { cancelled: true };
      if (!readable) return { error: unreadableFileError(entry.file.name) };
    }

    if (
      !localFilePath
      && !isLocal
      && entry.file
      && bridge.stageUploadFile
      && bridge.deleteTempFile
    ) {
      controller?.addActiveTransfer(standaloneTransferId, bundleTaskId || undefined);
      try {
        ownedTempPath = await bridge.stageUploadFile(entry.file, standaloneTransferId);
      } catch (error) {
        controller?.removeActiveTransfer(standaloneTransferId);
        if (isStoppedForFile() || /cancel/i.test(error instanceof Error ? error.message : String(error))) {
          return { cancelled: true };
        }
        throw error;
      }
      localFilePath = ownedTempPath;
    }

    try {
      if (isStoppedForFile()) return { cancelled: true };
      if (waitWhilePaused) {
        await waitWhilePaused(standaloneTransferId, bundleTaskId || undefined);
        if (isStoppedForFile()) return { cancelled: true };
      }
      if (localFilePath && bridge.startStreamTransfer && (!isLocal ? !!sftpId : true)) {
        const fileTransferId = standaloneTransferId;
        controller?.addActiveTransfer(fileTransferId, bundleTaskId || undefined);

        let streamResult: { transferId: string; totalBytes?: number; error?: string; cancelled?: boolean; warning?: string } | undefined;
        try {
          streamResult = await bridge.startStreamTransfer({
              transferId: fileTransferId,
              sourcePath: localFilePath,
              targetPath: entryTargetPath,
              sourceType: 'local',
              targetType: isLocal ? 'local' : 'sftp',
              targetSftpId: isLocal ? undefined : sftpId,
              targetHostId: isLocal ? undefined : targetHostId,
              ...(bundleTaskId ? { parentTaskId: bundleTaskId } : null),
              totalBytes: fileTotalBytes,
              resumable: true,
              checkpointBytes: 0,
            });
        } finally {
          controller?.removeActiveTransfer(fileTransferId);
        }

        if (streamResult?.cancelled || streamResult?.error?.includes('cancelled')) {
          return { cancelled: true };
        }
        if (streamResult?.error) {
          return { error: streamResult.error };
        }
        return streamResult?.warning ? { warning: streamResult.warning } : {};
      } else {
        if (!entry.file) {
          return { error: "No local file data available" };
        }
        if (isLocal) {
          const arrayBuffer = await entry.file.arrayBuffer();
          if (isStoppedForFile()) return { cancelled: true };
          if (!bridge.writeLocalFile) throw new Error("writeLocalFile not available");
          await bridge.writeLocalFile(entryTargetPath, arrayBuffer);
        } else if (sftpId) {
          // Electron-backed files must expose a real local path so the unified
          // transfer runtime can stream them. Falling back to File.arrayBuffer()
          // duplicates the entire payload in renderer + IPC memory.
          return { error: "A local file path is required for streaming SFTP upload" };
        }
      }
      return {};
    } finally {
      if (ownedTempPath) {
        controller?.removeActiveTransfer(standaloneTransferId);
        await bridge.deleteTempFile?.(ownedTempPath).catch(() => {});
      }
    }
  };

  // 独立文件在选择时展示，目录内的子任务等拿到并发名额后再创建。
  const queue = createUploadQueue(config, controller);
  for (const entry of sortedEntries) {
    if (!isUploadableFileEntry(entry)) continue;
    const bundleId = getBundleTaskId(entry);
    if (bundleId) {
      queue.push(entry, bundleId);
      continue;
    }
    const taskId = crypto.randomUUID();
    queue.push(entry, taskId);
    if (callbacks?.onTaskCreated) {
      callbacks.onTaskCreated({
        id: taskId,
        fileName: entry.relativePath,
        displayName: entry.relativePath,
        isDirectory: false,
        progressMode: "bytes",
        totalBytes: getDropEntrySize(entry),
        transferredBytes: 0,
        speed: 0,
        fileCount: 1,
        completedCount: 0,
        sourcePath: getDropEntryLocalPath(entry),
      });
      pendingTaskIds.add(taskId);
    }
  }
  queue.finish();

  const createBundledChildTask = (entry: DropEntry, bundleTaskId: string): string => {
    const taskId = crypto.randomUUID();
    if (callbacks?.onTaskCreated) {
      callbacks.onTaskCreated({
        id: taskId,
        fileName: entry.relativePath,
        displayName: entry.relativePath,
        isDirectory: false,
        progressMode: 'bytes',
        parentTaskId: bundleTaskId,
        totalBytes: getDropEntrySize(entry),
        transferredBytes: 0,
        speed: 0,
        fileCount: 1,
        completedCount: 0,
        sourcePath: getDropEntryLocalPath(entry),
      });
      pendingTaskIds.add(taskId);
    }
    return taskId;
  };

  const settleTask = (
    taskId: string,
    settle: (taskId: string) => void,
  ) => {
    if (!taskId) return;
    if (!pendingTaskIds.delete(taskId)) return;
    settle(taskId);
  };

  const publishBundleProgress = (bundleTaskId: string) => {
    const progress = bundleProgress.get(bundleTaskId);
    if (!progress) return;
    const total = progress.fileCount - progress.cancelledCount;
    if (total === 0) {
      settleTask(bundleTaskId, (id) => callbacks?.onTaskCancelled?.(id));
      return;
    }
    callbacks?.onTaskProgress?.(bundleTaskId, {
      transferred: progress.completedCount,
      total,
      speed: 0,
      percent: progress.completedCount / total * 100,
    });
    if (progress.completedCount === total) {
      settleTask(bundleTaskId, (id) => callbacks?.onTaskCompleted?.(id, total));
    }
  };

  const worker = async () => {
    for (;;) {
      const job = await queue.take();
      if (!job || controller?.isCancelled()) return;
      const { entry, taskId } = job;
      const progress = bundleProgress.get(taskId);
      if (controller?.isCancelled(taskId)) {
        settleTask(taskId, (id) => callbacks?.onTaskCancelled?.(id));
        results.push({ fileName: entry.relativePath, success: false, cancelled: true });
        continue;
      }

      const fileId = progress ? createBundledChildTask(entry, taskId) : taskId;
      const fileTotalBytes = getDropEntrySize(entry);
      const lifecycleManaged = bridge.managesTransferLifecycle === true
        && !!getDropEntryLocalPath(entry)
        && !!bridge.startStreamTransfer;
      const settleFile = (callback: (id: string) => void) => {
        if (lifecycleManaged) pendingTaskIds.delete(fileId);
        else settleTask(fileId, callback);
      };

      let result: Awaited<ReturnType<typeof uploadSingleFile>>;
      try {
        result = await uploadSingleFile(
          entry,
          joinPath(targetPath, entry.relativePath),
          fileId,
          fileTotalBytes,
          progress ? taskId : null,
        );
      } catch (error) {
        result = { error: formatUploadError(error) };
      }

      if (result.cancelled || controller?.isCancelled(fileId, taskId)) {
        settleFile((id) => callbacks?.onTaskCancelled?.(id));
        if (controller?.isCancelled()) return;
        results.push({ fileName: entry.relativePath, success: false, cancelled: true });
        if (progress && !controller?.isGroupCancelled(taskId)) {
          progress.cancelledCount++;
          publishBundleProgress(taskId);
        }
      } else if (result.error) {
        const message = result.error;
        results.push({ fileName: entry.relativePath, success: false, error: message });
        if (progress) progress.failedCount++;
        settleFile((id) => callbacks?.onTaskFailed?.(id, message));
      } else {
        if (result.warning) callbacks?.onTaskWarning?.(fileId, result.warning);
        results.push({ fileName: entry.relativePath, success: true, ...(result.warning ? { warning: result.warning } : {}) });
        settleFile((id) => callbacks?.onTaskCompleted?.(id, fileTotalBytes));
        if (progress) {
          progress.completedCount++;
          publishBundleProgress(taskId);
        }
      }
    }
  };

  try {
    await Promise.all(Array.from({ length: Math.min(concurrency, queue.length) }, worker));
  } finally {
    queue.dispose();
  }

  if (controller?.isCancelled()) {
    for (const taskId of pendingTaskIds) {
      settleTask(taskId, (id) => callbacks?.onTaskCancelled?.(id));
    }
    results.push({ fileName: "", success: false, cancelled: true });
  } else {
    for (const [bundleId, progress] of bundleProgress) {
      if (controller?.isGroupCancelled(bundleId)) {
        settleTask(bundleId, (id) => callbacks?.onTaskCancelled?.(id));
      } else if (progress.failedCount > 0) {
        const total = progress.fileCount - progress.cancelledCount;
        const message = progress.failedCount === total
          ? `All ${total} files failed`
          : `${progress.failedCount} of ${total} files failed`;
        settleTask(bundleId, (id) => callbacks?.onTaskFailed?.(id, message));
      }
    }
  }

  return results;
}

/**
 * Upload entries directly (used when entries are already extracted)
 */
export async function uploadEntriesDirect(
  entries: DropEntry[],
  config: UploadConfig,
  controller?: UploadController
): Promise<UploadResult[]> {
  if (controller?.isCancelled()) {
    return [{ fileName: "", success: false, cancelled: true }];
  }

  if (controller) {
    // Keep cancel latches/listeners from the external drop scan so the user
    // can still cancel while pre-task work (stat / conflict / mkdir) runs.
    controller.prepareForEntries();
    controller.setBridge(config.bridge);
  }

  if (entries.length === 0) {
    return [];
  }

  return uploadEntriesWithOptionalCompression(entries, config, controller);
}
