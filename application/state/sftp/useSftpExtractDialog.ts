import { useCallback, useEffect, useRef, useState } from "react";
import {
  getDefaultExtractDirectory,
  resolveExtractDirectory,
  type SftpExtractRequest,
  type SftpExtractResult,
} from "../../../domain/sftpArchive";
import type { SftpArchiveCreationTarget } from "../../../domain/sftpArchiveCreation";

export interface SftpExtractDialogState {
  target: SftpArchiveCreationTarget;
  archivePath: string;
  fileName: string;
  /** Folder as typed; it may be relative to the archive's folder. */
  folder: string;
  busy: boolean;
  error: string | null;
  confirmOverwrite: boolean;
}

interface UseSftpExtractDialogParams {
  paneId: string;
  connectionId?: string;
  isActive: boolean;
  t: (key: string, params?: Record<string, unknown>) => string;
  onExtract?: (request: SftpExtractRequest, target: SftpArchiveCreationTarget) => Promise<SftpExtractResult>;
  onExtracted: () => void;
  /** The extraction failed after its dialog was closed, for example by a tab switch. */
  onHiddenFailure: (fileName: string, message: string) => void;
}

/** State for "Extract to...". Mirrors useSftpArchiveDialog, its counterpart for compressing. */
export function useSftpExtractDialog(params: UseSftpExtractDialogParams) {
  const [state, setState] = useState<SftpExtractDialogState | null>(null);
  const stateRef = useRef(state);
  const paramsRef = useRef(params);
  paramsRef.current = params;
  const generation = useRef(0);
  const pendingReload = useRef<SftpArchiveCreationTarget | null>(null);

  const update = useCallback((next: SftpExtractDialogState | null) => {
    stateRef.current = next;
    setState(next);
  }, []);

  const matchesTarget = useCallback((target: SftpArchiveCreationTarget) => {
    const current = paramsRef.current;
    return current.isActive && current.paneId === target.paneId && current.connectionId === target.connectionId;
  }, []);

  // Folders are always listed through the active tab, so reloading a hidden one
  // would fill it with files from another host. Wait until it is shown again.
  const flushPendingReload = useCallback(() => {
    if (!pendingReload.current || !matchesTarget(pendingReload.current)) return;
    pendingReload.current = null;
    paramsRef.current.onExtracted();
  }, [matchesTarget]);

  useEffect(flushPendingReload, [params.paneId, params.connectionId, params.isActive, flushPendingReload]);

  // The dialog belongs to the pane and connection on which it was opened.
  useEffect(() => {
    if (stateRef.current && !matchesTarget(stateRef.current.target)) {
      generation.current += 1;
      update(null);
    }
  }, [params.paneId, params.connectionId, params.isActive, matchesTarget, update]);

  useEffect(() => () => { generation.current += 1; }, []);

  const open = useCallback((archivePath: string, fileName: string) => {
    const current = paramsRef.current;
    if (!current.connectionId || !current.isActive || !current.onExtract || stateRef.current?.busy) return;
    generation.current += 1;
    update({
      target: { paneId: current.paneId, connectionId: current.connectionId },
      archivePath,
      fileName,
      folder: getDefaultExtractDirectory(archivePath),
      busy: false,
      error: null,
      confirmOverwrite: false,
    });
  }, [update]);

  const close = useCallback(() => {
    if (stateRef.current?.busy) return;
    generation.current += 1;
    update(null);
  }, [update]);

  const setFolder = useCallback((folder: string) => {
    const current = stateRef.current;
    if (!current || current.busy) return;
    update({ ...current, folder, error: null, confirmOverwrite: false });
  }, [update]);

  const submit = useCallback(async (overwrite = false) => {
    const current = stateRef.current;
    const { onExtract, t } = paramsRef.current;
    if (!current || current.busy || !onExtract || !matchesTarget(current.target)) return;
    // Replacing files needs its own click; Enter in the folder field is not enough.
    if (current.confirmOverwrite !== overwrite) return;
    const targetDir = resolveExtractDirectory(current.folder, current.archivePath);
    if (!targetDir) {
      update({ ...current, error: t("sftp.extractTo.invalidFolder") });
      return;
    }
    const requestGeneration = generation.current;
    const isStale = () => generation.current !== requestGeneration || !matchesTarget(current.target);
    update({ ...current, busy: true, error: null });
    try {
      const result = await onExtract({ archivePath: current.archivePath, targetDir, overwrite }, current.target);
      const conflict = !result.success && result.code === "EEXIST";
      if (isStale()) {
        if (!result.success) {
          paramsRef.current.onHiddenFailure(
            current.fileName,
            conflict ? t("sftp.extractTo.overwriteTitle") : result.error || t("sftp.extractTo.failed"),
          );
        } else {
          pendingReload.current = current.target;
          flushPendingReload();
        }
        return;
      }
      if (!result.success) {
        update({
          ...current, busy: false, confirmOverwrite: conflict,
          error: conflict ? null : result.error || t("sftp.extractTo.failed"),
        });
        return;
      }
      update(null);
      paramsRef.current.onExtracted();
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (isStale()) {
        paramsRef.current.onHiddenFailure(current.fileName, message);
        return;
      }
      update({ ...current, busy: false, confirmOverwrite: false, error: message });
    }
  }, [flushPendingReload, matchesTarget, update]);

  return { state: state && matchesTarget(state.target) ? state : null, open, close, setFolder, submit };
}
