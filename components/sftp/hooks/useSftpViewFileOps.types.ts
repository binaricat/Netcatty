import type React from "react";
import type { MutableRefObject } from "react";
import type { Host, RemoteFile, SftpFileEntry, SftpFilenameEncoding } from "../../../types";
import type { SftpStateApi } from "../../../application/state/useSftpState";
import type { FileOpenerType, SystemAppInfo } from "../../../lib/sftpFileUtils";
import type { TextEditorModalSnapshot } from "../../TextEditorModal";
import type { SftpExtractRequest, SftpExtractResult } from "../../../domain/sftpArchive";
import type { SftpArchiveCreationOptions, SftpArchiveCreationResult, SftpArchiveCreationTarget } from "../../../domain/sftpArchiveCreation";

export interface UseSftpViewFileOpsParams {
  sftpRef: MutableRefObject<SftpStateApi>;
  behaviorRef: MutableRefObject<string>;
  autoSyncRef: MutableRefObject<boolean>;
  getOpenerForFileRef: MutableRefObject<
    (fileName: string) => { openerType?: FileOpenerType; systemApp?: SystemAppInfo } | null
  >;
  setOpenerForExtension: (
    extension: string,
    openerType: FileOpenerType,
    systemApp?: SystemAppInfo,
  ) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  showSaveDialog?: (
    defaultPath: string,
    filters?: Array<{ name: string; extensions: string[] }>,
    directoryOptions?: NetcattyDialogDirectoryOptions,
  ) => Promise<string | null>;
  selectDirectory?: (
    title?: string,
    defaultPath?: string,
    directoryOptions?: NetcattyDialogDirectoryOptions,
  ) => Promise<string | null>;
  getSftpIdForConnection?: (connectionId: string) => string | undefined;
  /** Application-layer fresh stat for download source snapshots (kept off the raw bridge). */
  statSftp?: (sftpId: string, path: string, encoding?: SftpFilenameEncoding) => Promise<SftpStatResult>;
  listSftp?: (sftpId: string, path: string, encoding?: SftpFilenameEncoding) => Promise<RemoteFile[]>;
}

export interface UseSftpViewFileOpsResult {
  permissionsState: { file: SftpFileEntry; side: "left" | "right"; fullPath: string } | null;
  setPermissionsState: React.Dispatch<
    React.SetStateAction<{ file: SftpFileEntry; side: "left" | "right"; fullPath: string } | null>
  >;
  showTextEditor: boolean;
  setShowTextEditor: React.Dispatch<React.SetStateAction<boolean>>;
  textEditorTarget: {
    file: SftpFileEntry;
    side: "left" | "right";
    fullPath: string;
  } | null;
  setTextEditorTarget: React.Dispatch<
    React.SetStateAction<{
      file: SftpFileEntry;
      side: "left" | "right";
      fullPath: string;
    } | null>
  >;
  textEditorContent: string;
  setTextEditorContent: React.Dispatch<React.SetStateAction<string>>;
  loadingTextContent: boolean;
  showFileOpenerDialog: boolean;
  setShowFileOpenerDialog: React.Dispatch<React.SetStateAction<boolean>>;
  fileOpenerTarget: {
    file: SftpFileEntry;
    side: "left" | "right";
    fullPath: string;
  } | null;
  setFileOpenerTarget: React.Dispatch<
    React.SetStateAction<{
      file: SftpFileEntry;
      side: "left" | "right";
      fullPath: string;
    } | null>
  >;
  handleSaveTextFile: (content: string) => Promise<void>;
  onPromoteToTab: (snapshot: TextEditorModalSnapshot) => void;
  onPopOut: (snapshot: TextEditorModalSnapshot) => void;
  handleFileOpenerSelect: (
    openerType: FileOpenerType,
    setAsDefault: boolean,
    systemApp?: SystemAppInfo,
  ) => Promise<void>;
  handleSelectSystemApp: () => Promise<SystemAppInfo | null>;
  onEditPermissionsLeft: (file: SftpFileEntry, fullPath?: string) => void;
  onEditPermissionsRight: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenEntryLeft: (entry: SftpFileEntry, fullPath?: string) => void;
  onOpenEntryRight: (entry: SftpFileEntry, fullPath?: string) => void;
  onEditFileLeft: (file: SftpFileEntry, fullPath?: string) => void;
  onEditFileRight: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenFileLeft: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenFileRight: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenFileWithSystemDefaultLeft: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenFileWithSystemDefaultRight: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenFileWithLeft: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenFileWithRight: (file: SftpFileEntry, fullPath?: string) => void;
  onOpenInExternalEditorLeft: (entry: SftpFileEntry, fullPath?: string, host?: Host) => void;
  onOpenInExternalEditorRight: (entry: SftpFileEntry, fullPath?: string, host?: Host) => void;
  onDownloadFileLeft: (file: SftpFileEntry, fullPath?: string) => void;
  onDownloadFileRight: (file: SftpFileEntry, fullPath?: string) => void;
  onExtractArchiveLeft: (file: SftpFileEntry, fullPath?: string) => void | Promise<void>;
  onExtractArchiveRight: (file: SftpFileEntry, fullPath?: string) => void | Promise<void>;
  onExtractArchiveToLeft: (request: SftpExtractRequest, target: SftpArchiveCreationTarget) => Promise<SftpExtractResult>;
  onExtractArchiveToRight: (request: SftpExtractRequest, target: SftpArchiveCreationTarget) => Promise<SftpExtractResult>;
  onCreateArchiveLeft: (options: SftpArchiveCreationOptions, target: SftpArchiveCreationTarget) => Promise<SftpArchiveCreationResult>;
  onCreateArchiveRight: (options: SftpArchiveCreationOptions, target: SftpArchiveCreationTarget) => Promise<SftpArchiveCreationResult>;
  onDownloadFilesLeft: (files: SftpFileEntry[], fullPaths?: string[]) => void;
  onDownloadFilesRight: (files: SftpFileEntry[], fullPaths?: string[]) => void;
  onUploadExternalFilesLeft: (dataTransfer: DataTransfer, targetPath?: string) => void;
  onUploadExternalFilesRight: (dataTransfer: DataTransfer, targetPath?: string) => void;
  onUploadExternalFileListLeft: (fileList: FileList, targetPath?: string) => void;
  onUploadExternalFileListRight: (fileList: FileList, targetPath?: string) => void;
  onUploadExternalFolderLeft: (targetPath?: string) => Promise<void>;
  onUploadExternalFolderRight: (targetPath?: string) => Promise<void>;
}
