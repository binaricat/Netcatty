import type { SftpExtractRequest, SftpExtractResult } from "../../../domain/sftpArchive";
import type { SftpArchiveCreationTarget } from "../../../domain/sftpArchiveCreation";
import { logger } from "../../../lib/logger";
import type { SftpPane } from "./types";

interface ExtractSftpArchiveParams {
  getPane: () => Pick<SftpPane, "id" | "connection" | "filenameEncoding">;
  target: SftpArchiveCreationTarget;
  request: SftpExtractRequest;
  bridge: Pick<NetcattyBridge, "extractSftpArchive" | "extractLocalArchive"> | undefined;
  getSftpIdForConnection?: (connectionId: string) => string | undefined;
  /** Forget remembered folder listings, so that every changed folder is read again. */
  clearListings: (connectionId: string) => void;
  refresh: (paneId: string) => Promise<void>;
  t: (key: string) => string;
}

/** Extract into a chosen folder on the pane/connection that opened the dialog. */
export async function extractSftpArchiveForPane({
  getPane, target, request, bridge, getSftpIdForConnection, clearListings, refresh, t,
}: ExtractSftpArchiveParams): Promise<SftpExtractResult> {
  const pane = getPane();
  if (pane.id !== target.paneId || pane.connection?.id !== target.connectionId) {
    throw new Error(t("sftp.archive.connectionChanged"));
  }
  const { archivePath, ...options } = request;
  let result: SftpExtractResult;
  try {
    if (pane.connection.isLocal) {
      if (!bridge?.extractLocalArchive) throw new Error(t("sftp.extractTo.unavailable"));
      result = await bridge.extractLocalArchive(archivePath, options);
    } else {
      const sftpId = getSftpIdForConnection?.(target.connectionId);
      if (!sftpId || !bridge?.extractSftpArchive) throw new Error(t("sftp.extractTo.unavailable"));
      result = await bridge.extractSftpArchive(sftpId, archivePath, pane.filenameEncoding, options);
    }
  } finally {
    // A failed extraction can leave some files behind too.
    clearListings(target.connectionId);
  }
  if (!result.success) return result;

  // Refresh the original tab, even if another one is active now, but not when
  // that tab has been connected to something else.
  const current = getPane();
  if (current.id !== target.paneId || current.connection?.id === target.connectionId) {
    try {
      await refresh(target.paneId);
    } catch (error) {
      logger.warn("[SFTP] Archive extracted but directory refresh failed:", error);
    }
  }
  return result;
}
