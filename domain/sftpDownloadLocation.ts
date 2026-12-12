/**
 * Pure rules for where SFTP download dialogs open (#4353).
 *
 * Prefer the last chosen folder, then the default local folder from settings.
 * The main process verifies existence before falling back to system Downloads
 * instead of letting the OS choose -- on Windows that could be the application
 * install directory.
 */

export type SftpDownloadDialogDirectoryOptions = {
  preferredDirectory?: string;
  secondaryDirectory?: string;
  fallbackDirectory: "downloads";
};

/** Trim a stored directory value; blank / non-string values mean "unset". */
export const normalizeSftpDefaultDownloadDirectory = (value: unknown): string => {
  if (typeof value !== "string") return "";
  return value.trim();
};

/** Build directory hints, keeping the settings default if last-used is stale. */
export const buildSftpDownloadDialogDirectoryOptions = (
  storedDirectory: unknown,
  lastDirectory?: unknown,
): SftpDownloadDialogDirectoryOptions => {
  const defaultDirectory = normalizeSftpDefaultDownloadDirectory(storedDirectory);
  const lastUsedDirectory = normalizeSftpDefaultDownloadDirectory(lastDirectory);
  if (lastUsedDirectory && defaultDirectory) {
    return {
      preferredDirectory: lastUsedDirectory,
      secondaryDirectory: defaultDirectory,
      fallbackDirectory: "downloads",
    };
  }
  const preferredDirectory = lastUsedDirectory || defaultDirectory;
  return preferredDirectory
    ? { preferredDirectory, fallbackDirectory: "downloads" }
    : { fallbackDirectory: "downloads" };
};
