import type { Snippet } from "./models";
import { isScriptSnippet } from "./snippetScript.ts";
import { listSnippetVariableTokens } from "./snippetVariables.ts";
import {
  isShellScriptSafeForPathInsertion,
  quoteSftpPathForShell,
  type SftpTerminalShellKind,
} from "./sftpTerminalPath.ts";

/** Snippet variables filled from the SFTP selection when run from its context menu. */
export const SFTP_SNIPPET_VARIABLES = ["path", "paths", "name", "names", "dir"] as const;
type SftpSnippetVariable = (typeof SFTP_SNIPPET_VARIABLES)[number];

export type SftpSnippetTarget = {
  /** Entry that was right-clicked. */
  path: string;
  /** Every selected entry, including `path`. */
  paths: string[];
};

export type SftpSnippetMenu = {
  snippets: Snippet[];
  onRun: (snippet: Snippet, target: SftpSnippetTarget) => void;
};

export type SftpSnippetValuesResult =
  | { ok: true; values: Record<string, string> }
  | { ok: false; reason: "quotedPlaceholder" | "unsupportedName" | "mixedFolders" };

const WINDOWS_PATH_RE = /^(?:\/?[A-Za-z]:[\\/]|\\\\)/;
const HEREDOC_RE = /(?:^|[^<])<<(?!<)/;

/** Command snippets the user opted into the SFTP context menu, in vault order. */
export function listSftpMenuSnippets(snippets: Snippet[]): Snippet[] {
  return snippets
    .filter((snippet) => snippet.showInSftpMenu && !isScriptSnippet(snippet))
    .sort((a, b) => (a.order ?? 0) - (b.order ?? 0));
}

function splitPath(path: string): { dir: string; name: string } {
  // Backslash is an ordinary filename character on POSIX servers.
  const index = WINDOWS_PATH_RE.test(path)
    ? Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"))
    : path.lastIndexOf("/");
  if (index < 0) return { dir: ".", name: path };
  const parent = path.slice(0, index);
  const isRoot = parent === "" || /^\/?[A-Za-z]:$/.test(parent);
  return { dir: isRoot ? path.slice(0, index + 1) : parent, name: path.slice(index + 1) };
}

function quoteName(name: string, shellKind: SftpTerminalShellKind): string | null {
  // Quoting does not stop a leading dash from being parsed as an option.
  const isWindowsShell = shellKind === "powershell" || shellKind === "cmd";
  const safeName = name.startsWith("-") ? `${isWindowsShell ? ".\\" : "./"}${name}` : name;
  return quoteSftpPathForShell(safeName, shellKind);
}

/**
 * Resolve the SFTP variables used by a snippet to shell-quoted text.
 *
 * Values are already quoted, so a placeholder inside quotes or a heredoc is
 * refused: there a crafted file name could otherwise be evaluated by the shell.
 */
export function resolveSftpSnippetValues(
  command: string,
  target: SftpSnippetTarget,
  shellKind: SftpTerminalShellKind,
): SftpSnippetValuesResult {
  const isSftpVariable = (name: string): name is SftpSnippetVariable =>
    (SFTP_SNIPPET_VARIABLES as readonly string[]).includes(name);

  const used = new Set<SftpSnippetVariable>();
  let prefix = "";
  let cursor = 0;
  for (const token of listSnippetVariableTokens(command)) {
    prefix += command.slice(cursor, token.start);
    cursor = token.end;
    if (isSftpVariable(token.name)) {
      if (HEREDOC_RE.test(prefix) || !isShellScriptSafeForPathInsertion(prefix, shellKind)) {
        return { ok: false, reason: "quotedPlaceholder" };
      }
      used.add(token.name);
    }
    prefix += "x";
  }

  const { dir, name } = splitPath(target.path);
  const parts = target.paths.map(splitPath);
  if (used.has("names") && parts.some((part) => part.dir !== dir)) {
    return { ok: false, reason: "mixedFolders" };
  }

  const joinAll = (items: Array<string | null>): string | null =>
    items.length > 0 && items.every((item) => item !== null) ? items.join(" ") : null;
  const resolvers: Record<SftpSnippetVariable, () => string | null> = {
    path: () => quoteSftpPathForShell(target.path, shellKind),
    paths: () => joinAll(target.paths.map((path) => quoteSftpPathForShell(path, shellKind))),
    name: () => quoteName(name, shellKind),
    names: () => joinAll(parts.map((part) => quoteName(part.name, shellKind))),
    dir: () => quoteSftpPathForShell(dir, shellKind),
  };

  const values: Record<string, string> = {};
  for (const variable of used) {
    const value = resolvers[variable]();
    if (value === null) return { ok: false, reason: "unsupportedName" };
    values[variable] = value;
  }
  return { ok: true, values };
}
