import type { Snippet } from "./models";
import { isScriptSnippet } from "./snippetScript.ts";
import {
  applySnippetVariables,
  listSnippetVariableTokens,
  parseSnippetVariables,
  resolveVariableValue,
} from "./snippetVariables.ts";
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
/**
 * Characters that can start another command. Names with them are refused even
 * when the quoting looks right: no scanner understands every shell construct,
 * and some, such as `[[ x -eq 0 ]]`, evaluate text that is already quoted.
 */
const COMMAND_CHARS_RE = /[$`;&|<>!^]/;
/** fish, zsh and PowerShell, but not cmd, can also run commands from parentheses. "(1)" is harmless. */
const COMMAND_PARENS_RE = /\((?!\d+\))/;
/** Scripts without quotes, brackets or expansions, where a quoted name always stays one word. */
const PLAIN_SCRIPT_RE = /^[^'"\u2018-\u201E`$\\()[\]{}<!]*$/;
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
  // PowerShell also runs on Linux and macOS, and accepts "./" on Windows.
  const safeName = name.startsWith("-") ? `${shellKind === "cmd" ? ".\\" : "./"}${name}` : name;
  return quoteSftpPathForShell(safeName, shellKind);
}

function isSftpVariable(name: string): name is SftpSnippetVariable {
  return (SFTP_SNIPPET_VARIABLES as readonly string[]).includes(name);
}

/** Whether names with parentheses such as "Song (Live).mp3" are safe in this script. */
function areParensSafe(
  command: string,
  sftpValues: string[],
  shellKind: SftpTerminalShellKind,
  textFor: (name: string) => string,
): boolean {
  if (shellKind === "cmd" || !sftpValues.some((value) => COMMAND_PARENS_RE.test(value))) return true;
  let text = "";
  let cursor = 0;
  for (const token of listSnippetVariableTokens(command)) {
    text += command.slice(cursor, token.start) + (isSftpVariable(token.name) ? "x" : textFor(token.name));
    cursor = token.end;
  }
  return PLAIN_SCRIPT_RE.test(text + command.slice(cursor));
}

/** Check the quoting around every SFTP placeholder, given the text of the other variables. */
function arePlaceholdersSafe(
  command: string,
  shellKind: SftpTerminalShellKind,
  textFor: (name: string) => string,
): boolean {
  let prefix = "";
  let cursor = 0;
  for (const token of listSnippetVariableTokens(command)) {
    prefix += command.slice(cursor, token.start);
    cursor = token.end;
    if (isSftpVariable(token.name)) {
      if (HEREDOC_RE.test(prefix) || !isShellScriptSafeForPathInsertion(prefix, shellKind)) return false;
      prefix += "x";
    } else {
      prefix += textFor(token.name);
    }
  }
  return true;
}

/**
 * Build the final command from the SFTP values and the text the user entered.
 *
 * Returns null when the entered text changes the quoting around a file name,
 * for example an apostrophe that closes or opens a quote before it.
 */
export function buildSftpSnippetCommand(
  command: string,
  values: Record<string, string>,
  shellKind: SftpTerminalShellKind,
): string | null {
  const defs = new Map(parseSnippetVariables(command).map((def) => [def.name, def]));
  const textFor = (name: string) => {
    const def = defs.get(name);
    return (def && resolveVariableValue(def, values)) ?? "";
  };
  if (!arePlaceholdersSafe(command, shellKind, textFor)) return null;
  const sftpValues = Object.keys(values).filter(isSftpVariable).map((name) => values[name]);
  if (!areParensSafe(command, sftpValues, shellKind, textFor)) return null;
  const result = applySnippetVariables(command, values);
  return result.ok ? result.command : null;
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
  if (!arePlaceholdersSafe(command, shellKind, () => "x")) {
    return { ok: false, reason: "quotedPlaceholder" };
  }
  const used = new Set(listSnippetVariableTokens(command).map((token) => token.name).filter(isSftpVariable));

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
    if (value === null || COMMAND_CHARS_RE.test(value)) return { ok: false, reason: "unsupportedName" };
    values[variable] = value;
  }
  if (!areParensSafe(command, Object.values(values), shellKind, () => "x")) {
    return { ok: false, reason: "unsupportedName" };
  }
  return { ok: true, values };
}
