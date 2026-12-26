import type { SftpFileEntry } from "../../types";
import {
  getFileName,
  getParentPath,
  isSameSftpPath,
  joinPath,
} from "../../application/state/sftp/utils";
import { isNavigableDirectory } from "./utils";

export const MAX_SFTP_UPLOAD_TARGET_LABEL_LENGTH = 24;

export interface SftpUploadSubdirectoryTarget {
  targetPath: string;
  displayName: string;
}

export const formatSftpUploadTargetName = (
  name: string,
  maxLength = MAX_SFTP_UPLOAD_TARGET_LABEL_LENGTH,
): string => {
  const trimmed = name.trim();
  if (!trimmed) return "";
  if (trimmed.length <= maxLength) return trimmed;
  const characters = Array.from(trimmed);
  return characters.length <= maxLength ? trimmed : `${characters.slice(0, maxLength - 1).join("")}…`;
};

export const shouldShowSftpUploadFilesMenu = ({
  isLocal,
  hasFileListUpload,
}: {
  isLocal: boolean;
  hasFileListUpload: boolean;
}) => !isLocal && hasFileListUpload;

export const shouldShowSftpUploadFolderMenu = ({
  isLocal,
  hasFolderUpload,
}: {
  isLocal: boolean;
  hasFolderUpload: boolean;
}) => !isLocal && hasFolderUpload;

export const getSftpListUploadSubdirectoryTarget = (
  entry: SftpFileEntry,
  currentPath: string,
): SftpUploadSubdirectoryTarget | null => {
  if (!isNavigableDirectory(entry) || entry.name === "..") {
    return null;
  }
  return {
    targetPath: joinPath(currentPath, entry.name),
    displayName: formatSftpUploadTargetName(entry.name),
  };
};

export const getSftpTreeUploadFilesTargetPath = (
  entry: SftpFileEntry,
  entryPath: string,
): string | undefined => {
  if (entry.name === "..") {
    return undefined;
  }
  return isNavigableDirectory(entry) ? entryPath : getParentPath(entryPath);
};

export const getSftpTreeUploadSubdirectoryTarget = (
  entry: SftpFileEntry,
  entryPath: string,
  currentPath?: string,
): SftpUploadSubdirectoryTarget | null => {
  const targetPath = getSftpTreeUploadFilesTargetPath(entry, entryPath);
  if (!targetPath) {
    return null;
  }
  if (currentPath && isSameSftpPath(targetPath, currentPath)) {
    return null;
  }
  const rawName = isNavigableDirectory(entry)
    ? entry.name
    : (getFileName(targetPath) || targetPath);
  return {
    targetPath,
    displayName: formatSftpUploadTargetName(rawName),
  };
};

export const getSftpCurrentDirUploadFilesLabelKey = (
  hasSubdirectoryTarget: boolean,
): string =>
  hasSubdirectoryTarget
    ? "sftp.context.uploadFilesToCurrentDir"
    : "sftp.context.uploadFiles";

export const getSftpCurrentDirUploadFolderLabelKey = (
  hasSubdirectoryTarget: boolean,
): string =>
  hasSubdirectoryTarget
    ? "sftp.context.uploadFolderToCurrentDir"
    : "sftp.context.uploadFolder";

export const resolveSftpDropTargetPath = ({
  currentPath,
  dragOverEntry,
  dragOverNodePath,
}: {
  currentPath?: string;
  dragOverEntry?: string | null;
  dragOverNodePath?: string | null;
}): string | null => {
  if (dragOverNodePath) {
    return dragOverNodePath;
  }
  if (dragOverEntry && currentPath) {
    return joinPath(currentPath, dragOverEntry);
  }
  return currentPath || null;
};

export const hasExternalFileTransfer = (
  dataTransfer: Pick<DataTransfer, "types" | "files"> | null | undefined,
): boolean => {
  if (!dataTransfer) return false;
  return (
    dataTransfer.types?.includes("Files") === true
    || (dataTransfer.files?.length ?? 0) > 0
  );
};

export const hasExternalDropData = (
  dataTransfer: Pick<DataTransfer, "items" | "files"> | null | undefined,
): boolean => {
  if (!dataTransfer) return false;
  return (
    (dataTransfer.files?.length ?? 0) > 0
    || Array.from(dataTransfer.items ?? []).some((item) => item.kind === "file")
  );
};
