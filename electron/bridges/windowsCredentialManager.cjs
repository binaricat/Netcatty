"use strict";

const childProcess = require("node:child_process");
const path = require("node:path");

const CRED_TYPE_GENERIC = 1;
const CRED_TYPE_DOMAIN_PASSWORD = 2;
const CRED_PERSIST_SESSION = 1;
const DEFAULT_RDP_PORT = 3389;
const DEFAULT_HELPER_TIMEOUT_MS = 15_000;

function sanitizeSingleLine(value) {
  return typeof value === "string" ? value.replace(/[\r\n\0]/g, "").trim() : "";
}

function buildTermsRVTarget(host, port = DEFAULT_RDP_PORT) {
  const cleanHost = sanitizeSingleLine(host);
  if (!cleanHost) return "";
  const parsedPort = Number(port);
  const effectivePort = Number.isInteger(parsedPort) && parsedPort >= 1 && parsedPort <= 65535
    ? parsedPort
    : DEFAULT_RDP_PORT;
  const hostPart = cleanHost.includes(":") && !cleanHost.startsWith("[")
    ? `[${cleanHost}]`
    : cleanHost;
  return effectivePort === DEFAULT_RDP_PORT
    ? `TERMSRV/${hostPart}`
    : `TERMSRV/${hostPart}:${effectivePort}`;
}

function formatWindowsCredentialUsername(username, domain) {
  const rawUser = sanitizeSingleLine(username);
  const explicitDomain = sanitizeSingleLine(domain);
  const backslashIdx = rawUser.indexOf("\\");
  if (backslashIdx !== -1) {
    const parsedDomain = rawUser.slice(0, backslashIdx).trim();
    const parsedUser = rawUser.slice(backslashIdx + 1).trim();
    const effectiveDomain = explicitDomain || parsedDomain;
    if (!parsedUser) return "";
    return effectiveDomain ? `${effectiveDomain}\\${parsedUser}` : parsedUser;
  }
  if (!rawUser) return "";
  return explicitDomain ? `${explicitDomain}\\${rawUser}` : rawUser;
}

function resolveHelperScriptPath(basePath = path.join(__dirname, "windowsCredentialManager.ps1")) {
  return String(basePath).replace(/app\.asar([\\/])/, "app.asar.unpacked$1");
}

function resolvePowerShellExecutable(processImpl = process) {
  const systemRoot = processImpl?.env?.SystemRoot || processImpl?.env?.SYSTEMROOT || processImpl?.env?.WINDIR;
  if (typeof systemRoot === "string" && systemRoot.trim()) {
    return path.win32.join(systemRoot.trim(), "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
  }
  return "powershell.exe";
}

function resolveMstscExecutable(processImpl = process) {
  const systemRoot = processImpl?.env?.SystemRoot || processImpl?.env?.SYSTEMROOT || processImpl?.env?.WINDIR;
  if (typeof systemRoot === "string" && systemRoot.trim()) {
    return path.win32.join(systemRoot.trim(), "System32", "mstsc.exe");
  }
  return "mstsc.exe";
}

function createWindowsCredentialManager(options = {}) {
  const {
    processImpl = process,
    platform = processImpl.platform,
    spawnImpl = childProcess.spawn,
    scriptPath = resolveHelperScriptPath(),
    timeoutMs = DEFAULT_HELPER_TIMEOUT_MS,
  } = options;

  const invokeHelper = (request) => {
    if (platform !== "win32") {
      return Promise.resolve({ ok: false, exists: false, error: "unsupported_platform" });
    }
    const target = sanitizeSingleLine(request?.target);
    if (!target) {
      return Promise.resolve({ ok: false, exists: false, error: "missing_target" });
    }
    if (request.op === "write" && (typeof request.password !== "string" || request.password.length === 0)) {
      return Promise.resolve({ ok: false, error: "missing_password" });
    }

    const psExe = resolvePowerShellExecutable(processImpl);
    const args = [
      "-NoProfile",
      "-NonInteractive",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      scriptPath,
    ];

    return new Promise((resolve) => {
      let child;
      try {
        child = spawnImpl(psExe, args, {
          stdio: ["pipe", "pipe", "pipe"],
          windowsHide: true,
        });
      } catch {
        resolve({ ok: false, exists: false, error: "spawn_failed" });
        return;
      }

      if (!child || !child.stdin || !child.stdout) {
        resolve({ ok: false, exists: false, error: "spawn_failed" });
        return;
      }

      let settled = false;
      const stdoutChunks = [];
      const finish = (result) => {
        if (settled) return;
        settled = true;
        if (timer) {
          clearTimeout(timer);
          timer = null;
        }
        resolve(result);
      };

      let timer = timeoutMs > 0
        ? setTimeout(() => {
            try { child.kill?.(); } catch { /* ignore */ }
            finish({ ok: false, exists: false, error: "timeout" });
          }, timeoutMs)
        : null;

      child.stdout.on("data", (chunk) => {
        stdoutChunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), "utf8"));
      });
      child.stderr?.on("data", () => {
        // Intentionally discard stderr to avoid ever echoing sensitive details into logs.
      });
      child.stdin.on("error", () => {
        // Handled via child error/close.
      });
      child.once("error", () => {
        finish({ ok: false, exists: false, error: "spawn_error" });
      });
      child.once("close", (code) => {
        if (code !== 0) {
          finish({ ok: false, exists: false, error: "helper_exit_nonzero", exitCode: code });
          return;
        }
        const raw = Buffer.concat(stdoutChunks).toString("utf8").trim();
        const lines = raw.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
        const lastLine = lines.length > 0 ? lines[lines.length - 1] : "";
        if (!lastLine) {
          finish({ ok: false, exists: false, error: "empty_response" });
          return;
        }
        try {
          const parsed = JSON.parse(lastLine);
          if (!parsed || typeof parsed !== "object") {
            finish({ ok: false, exists: false, error: "invalid_response" });
            return;
          }
          finish(parsed);
        } catch {
          finish({ ok: false, exists: false, error: "invalid_response" });
        }
      });

      try {
        child.stdin.end(JSON.stringify(request), "utf8");
      } catch {
        finish({ ok: false, exists: false, error: "stdin_write_failed" });
      }
    });
  };

  return {
    read(target) {
      return invokeHelper({ op: "read", target });
    },
    write({ target, username, password }) {
      return invokeHelper({
        op: "write",
        target,
        username: typeof username === "string" ? username : "",
        password,
      });
    },
    delete(target, options = {}) {
      const request = { op: "delete", target };
      if (options && options.domainOnly === true) {
        request.domainOnly = true;
      }
      return invokeHelper(request);
    },
  };
}

const defaultWindowsCredentialManager = createWindowsCredentialManager();

module.exports = {
  CRED_TYPE_GENERIC,
  CRED_TYPE_DOMAIN_PASSWORD,
  CRED_PERSIST_SESSION,
  DEFAULT_RDP_PORT,
  buildTermsRVTarget,
  formatWindowsCredentialUsername,
  resolveHelperScriptPath,
  resolvePowerShellExecutable,
  resolveMstscExecutable,
  createWindowsCredentialManager,
  defaultWindowsCredentialManager,
};
