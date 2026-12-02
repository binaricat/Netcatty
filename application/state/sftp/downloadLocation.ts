import {
  buildSftpDownloadDialogDirectoryOptions,
  normalizeSftpDefaultDownloadDirectory,
  type SftpDownloadDialogDirectoryOptions,
} from "../../../domain/sftpDownloadLocation";
import {
  STORAGE_KEY_SFTP_DEFAULT_DOWNLOAD_DIR,
  STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR,
} from "../../../infrastructure/config/storageKeys";
import { localStorageAdapter } from "../../../infrastructure/persistence/localStorageAdapter";

/**
 * Read the device-local download folders at call time so every SFTP
 * surface (main view, terminal side panel, other windows) sees the latest
 * value without threading it through props.
 */
export const getSftpDownloadDialogDirectoryOptions = (): SftpDownloadDialogDirectoryOptions => {
  let stored: string | null = null;
  let lastUsed: string | null = null;
  try {
    stored = localStorageAdapter.readString(STORAGE_KEY_SFTP_DEFAULT_DOWNLOAD_DIR);
    lastUsed = localStorageAdapter.readString(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR);
  } catch {
    // Storage unavailable (non-browser host); fall back to system Downloads.
  }
  return buildSftpDownloadDialogDirectoryOptions(stored, lastUsed);
};

/** Remember a confirmed download destination without changing the setting. */
export const rememberSftpDownloadDirectory = (directory: string): void => {
  const normalized = normalizeSftpDefaultDownloadDirectory(directory);
  if (!normalized) return;
  try {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_LAST_DOWNLOAD_DIR, normalized);
  } catch {
    // Unavailable storage must not interrupt the download.
  }
};
