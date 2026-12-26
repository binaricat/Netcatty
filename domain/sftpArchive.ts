const ARCHIVE_SUFFIXES: Array<{ kind: string; suffixes: string[] }> = [
  { kind: "tar.gz", suffixes: [".tar.gz", ".tgz"] },
  { kind: "tar.bz2", suffixes: [".tar.bz2", ".tbz2", ".tar.bzip2"] },
  { kind: "tar.xz", suffixes: [".tar.xz", ".txz"] },
  { kind: "tar.zst", suffixes: [".tar.zst", ".tzst"] },
  { kind: "tar", suffixes: [".tar"] },
  { kind: "zip", suffixes: [".zip"] },
  { kind: "gz", suffixes: [".gz"] },
  { kind: "bz2", suffixes: [".bz2"] },
  { kind: "xz", suffixes: [".xz"] },
];

function archiveBaseName(fileName: string): string {
  const normalized = String(fileName || "").replace(/\\/g, "/");
  const parts = normalized.split("/");
  return parts[parts.length - 1] || "";
}

export function getSftpArchiveKind(fileName: string): string | null {
  const base = archiveBaseName(fileName).toLowerCase();
  if (!base) return null;
  for (const entry of ARCHIVE_SUFFIXES) {
    if (entry.suffixes.some((suffix) => base.endsWith(suffix) && base.length > suffix.length)) {
      return entry.kind;
    }
  }
  return null;
}

export function isExtractableArchive(fileName: string): boolean {
  return getSftpArchiveKind(fileName) != null;
}

export interface SftpExtractRequest extends SftpExtractOptions {
  archivePath: string;
}

export interface SftpExtractOptions {
  /** Absolute folder to extract into. It is created when missing. */
  targetDir: string;
  /** Without this, files already at the destination are reported as EEXIST. */
  overwrite?: boolean;
}

export interface SftpExtractResult {
  success: boolean;
  code?: string;
  error?: string;
}

const WINDOWS_ABSOLUTE_RE = /^(?:[A-Za-z]:[\\/]|\\\\[^\\/])/;

/** Drop empty and "." parts and apply "..", which never climbs above the root. */
function collapseSegments(parts: string[]): string[] {
  const result: string[] = [];
  for (const part of parts) {
    if (part === "..") result.pop();
    else if (part && part !== ".") result.push(part);
  }
  return result;
}

function normalizeWindowsFolder(path: string): string {
  const parts = path.split(/[\\/]/);
  if (/^[A-Za-z]:$/.test(parts[0])) {
    return `${parts[0]}\\${collapseSegments(parts.slice(1)).join("\\")}`;
  }
  // UNC: the server and share are the root.
  const root = `\\\\${parts.slice(2, 4).filter(Boolean).join("\\")}`;
  return [root, ...collapseSegments(parts.slice(4))].join("\\");
}

export function getArchiveDirectory(archivePath: string): string {
  if (WINDOWS_ABSOLUTE_RE.test(archivePath)) {
    return normalizeWindowsFolder(archivePath.replace(/[\\/][^\\/]*$/, "\\"));
  }
  return archivePath.slice(0, archivePath.lastIndexOf("/")) || "/";
}

/**
 * Absolute folder for what the user typed. Relative input starts at the folder
 * that holds the archive. Returns null when it cannot be used as a folder.
 */
export function resolveExtractDirectory(input: string, archivePath: string): string | null {
  // The folder is quoted for the shell, so "~" would become a literal name.
  if (!input.trim() || /[\0\r\n]/.test(input) || /^~(?:[\\/]|$)/.test(input)) return null;
  const base = getArchiveDirectory(archivePath);
  if (WINDOWS_ABSOLUTE_RE.test(archivePath)) {
    if (WINDOWS_ABSOLUTE_RE.test(input)) return normalizeWindowsFolder(input);
    // "C:folder" and "\\folder" depend on a current drive the app does not have.
    if (/^(?:[A-Za-z]:|[\\/])/.test(input)) return null;
    return normalizeWindowsFolder(`${base}\\${input}`);
  }
  return `/${collapseSegments((input.startsWith("/") ? input : `${base}/${input}`).split("/")).join("/")}`;
}

/**
 * Suggested folder: "dist.zip" goes to "dist" beside it. A single compressed
 * file such as "notes.txt.gz" needs no folder of its own.
 */
export function getDefaultExtractDirectory(archivePath: string): string {
  const base = getArchiveDirectory(archivePath);
  const name = archiveBaseName(archivePath);
  const lower = name.toLowerCase();
  const kind = getSftpArchiveKind(name);
  if (!kind || kind === "gz" || kind === "bz2" || kind === "xz") return base;
  const suffix = ARCHIVE_SUFFIXES.find((entry) => entry.kind === kind)!
    .suffixes.find((value) => lower.endsWith(value))!;
  const stem = name.slice(0, -suffix.length);
  if (stem === "." || stem === "..") return base;
  return resolveExtractDirectory(`./${stem}`, archivePath) ?? base;
}
