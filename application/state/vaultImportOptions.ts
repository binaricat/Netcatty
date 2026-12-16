import type { VaultImportDestination } from "../../domain/vaultImport";
import type { VaultImportFileEncoding } from "./vaultImportFile";

/** Options for a vault host-file import (kept out of UI modules). */
export type VaultImportOptions = {
  managed?: boolean;
  /** CSV only: update the HashicorpVault settings of existing hosts; never add hosts. */
  updateExistingOnly?: boolean;
  filePath?: string;
  encoding?: VaultImportFileEncoding;
  masterPassword?: string;
  destination?: VaultImportDestination;
};

/** Notification sink so application/state hooks do not import UI toast. */
export type VaultImportNotifier = {
  success: (message: string, title?: string) => void;
  error: (message: string, title?: string) => void;
  warning: (message: string, title?: string) => void;
};
