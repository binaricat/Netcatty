"use strict";

/**
 * Keyless web search through WebRouter (https://github.com/Nimbleway/webrouter).
 *
 * The renderer can't start processes, so the search runs here: the WebRouter
 * CLI is run through uvx with a fixed argument list. The child process gets
 * only an allowlist of environment variables, so no API key from the user's
 * environment reaches it. Queries go to Nimble first, then to the next
 * keyless backend in WebRouter's order when one fails or returns nothing.
 */

const { execFile: defaultExecFile } = require("node:child_process");
const tempDirBridge = require("../tempDirBridge.cjs");

const WEBROUTER_PACKAGE = "webrouter>=0.19,<0.20";
const UVX_COMMAND = "uvx";
const WEBROUTER_TIMEOUT_MS = 60_000;
const MAX_QUERY_LENGTH = 2000;
const MAX_RESULTS_LIMIT = 20;
const ENV_ALLOWLIST = [
  "PATH", "HOME", "TMPDIR", "TEMP", "TMP", "LANG", "LC_ALL", "SYSTEMROOT",
  // Windows: uv looks up its cache and managed Python here.
  "LOCALAPPDATA", "APPDATA", "USERPROFILE",
  "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy",
  "NO_PROXY", "no_proxy", "SSL_CERT_FILE", "UV_CACHE_DIR", "UV_PYTHON_INSTALL_DIR",
];

// Errors go back to the renderer and into the chat, so they never carry the CLI's stderr or the
// error message: both can echo the query or provider responses.
const ERROR_MISSING_UV = "WebRouter needs uv (uvx): install it from https://docs.astral.sh/uv/";
const ERROR_TIMEOUT = "WebRouter search timed out.";
const ERROR_FAILED = "WebRouter search failed. Check that uv can download webrouter and that the network is reachable.";
const ERROR_INVALID_OUTPUT = "WebRouter returned invalid output.";

function isTrustedMainFrame(event) {
  return !!event?.senderFrame && event.senderFrame === event.sender?.mainFrame;
}

function webRouterEnv(source, platform = process.platform) {
  const env = {};
  if (!source) return env;
  if (platform === "win32") {
    // Windows variable names are case-insensitive, and getShellEnv() returns a plain object that keeps
    // their casing (SystemRoot, Path). Match names case-insensitively so SYSTEMROOT and PATH aren't lost:
    // Python can fail to start without SystemRoot.
    // An exact match wins: getShellEnv() adds a merged PATH next to the original Path.
    for (const name of ENV_ALLOWLIST) {
      if (source[name] !== undefined) env[name] = source[name];
    }
    const allowed = new Map(ENV_ALLOWLIST.map((name) => [name.toUpperCase(), name]));
    for (const [key, value] of Object.entries(source)) {
      const name = allowed.get(key.toUpperCase());
      if (name && value !== undefined && env[name] === undefined) env[name] = value;
    }
    return env;
  }
  for (const name of ENV_ALLOWLIST) {
    if (source[name] !== undefined) env[name] = source[name];
  }
  return env;
}

function webRouterArgs(query, maxResults) {
  return [
    "--python", ">=3.11", "--from", WEBROUTER_PACKAGE,
    "webrouter", "search",
    "-n", String(maxResults), "--no-data-apis",
    "--timeout", String(Math.floor(WEBROUTER_TIMEOUT_MS / 1000) - 5),
    "--", query,
  ];
}

function parseWebRouterOutput(stdout) {
  const data = JSON.parse(stdout);
  if (!data || !Array.isArray(data.results)) throw new Error("Invalid WebRouter output");
  return data.results
    .filter((r) => r && typeof r.url === "string" && /^https?:\/\//.test(r.url))
    .map((r) => ({
      title: typeof r.title === "string" ? r.title : "",
      url: r.url,
      content: (typeof r.description === "string" && r.description) || (typeof r.content === "string" && r.content) || "",
    }));
}

function runWebRouterSearch({ query, maxResults, env, execFile = defaultExecFile, getTempDir = tempDirBridge.getTempDir }) {
  return new Promise((resolve) => {
    // Run from Netcatty's temp directory, not the app or a project, so the child never starts next to a .env file.
    let cwd;
    try {
      cwd = getTempDir();
    } catch {
      resolve({ ok: false, error: ERROR_FAILED });
      return;
    }
    execFile(
      UVX_COMMAND,
      webRouterArgs(query, maxResults),
      { cwd, env: webRouterEnv(env), timeout: WEBROUTER_TIMEOUT_MS, maxBuffer: 4 * 1024 * 1024, windowsHide: true },
      (error, stdout) => {
        if (error) {
          if (error.code === "ENOENT") {
            resolve({ ok: false, error: ERROR_MISSING_UV });
            return;
          }
          resolve({ ok: false, error: error.killed ? ERROR_TIMEOUT : ERROR_FAILED });
          return;
        }
        try {
          resolve({ ok: true, results: parseWebRouterOutput(stdout) });
        } catch {
          resolve({ ok: false, error: ERROR_INVALID_OUTPUT });
        }
      },
    );
  });
}

function registerWebRouterHandlers({ ipcMain, validateSender, getShellEnv, execFile }) {
  ipcMain.handle("netcatty:ai:webrouter:search", async (event, request = {}) => {
    // validateSender checks the window; the frame check also refuses iframes inside it.
    if (!validateSender(event) || !isTrustedMainFrame(event)) return { ok: false, error: "Unauthorized IPC sender" };
    const query = typeof request.query === "string" ? request.query.trim() : "";
    if (!query || query.length > MAX_QUERY_LENGTH) {
      return { ok: false, error: `Search query must contain 1 to ${MAX_QUERY_LENGTH} characters.` };
    }
    const requested = Math.trunc(Number(request.maxResults));
    const maxResults = Number.isFinite(requested) ? Math.min(Math.max(requested, 1), MAX_RESULTS_LIMIT) : 5;
    // Apps started from the Dock don't inherit the shell PATH, so use the login-shell env when available.
    let env = process.env;
    try {
      env = (await getShellEnv?.()) || process.env;
    } catch {
      env = process.env;
    }
    return runWebRouterSearch({ query, maxResults, env, execFile });
  });
}

module.exports = {
  registerWebRouterHandlers,
  isTrustedMainFrame,
  runWebRouterSearch,
  webRouterArgs,
  webRouterEnv,
  parseWebRouterOutput,
};
