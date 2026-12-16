/**
 * HashiCorp Vault SSH key source.
 *
 * Wraps the `vault` CLI (same workflow as the user's vload script): checks the
 * token, logs in via OIDC when needed, renews the token, and reads the
 * `private_key` field from a KV v2 secret. Keys are returned to the caller in
 * memory only; nothing is written to disk or persisted by Netcatty.
 */
const { execFile } = require("node:child_process");
const { utils: sshUtils } = require("ssh2");

const DEFAULT_SECRET_PREFIX = "ics-identity/ssh";
const DEFAULT_OIDC_PATH = "RHSSO";
const CLI_TIMEOUT_MS = 30 * 1000;
const LOGIN_TIMEOUT_MS = 5 * 60 * 1000;
const TOKEN_ERROR_PATTERN = /permission denied|missing client token|invalid token|token not found|bad token|token is expired|403/i;

function runVault(args, address, timeout = CLI_TIMEOUT_MS) {
  return new Promise((resolve) => {
    const env = { ...process.env };
    if (address) env.VAULT_ADDR = address;
    execFile("vault", args, { env, timeout, windowsHide: true, maxBuffer: 1024 * 1024 }, (error, stdout, stderr) => {
      resolve({
        ok: !error,
        stdout: String(stdout || ""),
        stderr: String(stderr || error?.message || ""),
      });
    });
  });
}

function normalizeConfig(config = {}) {
  return {
    address: typeof config.address === "string" ? config.address.trim() : "",
    oidcPath: (typeof config.oidcPath === "string" && config.oidcPath.trim()) || DEFAULT_OIDC_PATH,
    secretPrefix: (typeof config.secretPrefix === "string" && config.secretPrefix.trim().replace(/^\/+|\/+$/g, ""))
      || DEFAULT_SECRET_PREFIX,
  };
}

/**
 * Secret path for a host: `<prefix>/<hostname>/<username>`, unless the host
 * sets an explicit `secretPath`.
 */
function resolveSecretPath(config, hostname, username) {
  const explicit = typeof config?.secretPath === "string" ? config.secretPath.trim().replace(/^\/+|\/+$/g, "") : "";
  if (explicit) return explicit;
  const { secretPrefix } = normalizeConfig(config);
  return `${secretPrefix}/${hostname}/${username}`;
}

/**
 * `hooks.onLoginStart` / `hooks.onLoginEnd` fire around the OIDC login, which
 * usually opens a browser and waits for the user, so callers can show it.
 */
async function loginWithOidc(cfg, hooks = {}) {
  hooks.onLoginStart?.();
  try {
    const result = await runVault(
      ["login", "-no-print", "-method=oidc", `-path=${cfg.oidcPath}`],
      cfg.address,
      LOGIN_TIMEOUT_MS,
    );
    if (!result.ok) {
      throw new Error(`Vault OIDC login failed: ${result.stderr.trim() || "unknown error"}`);
    }
  } finally {
    hooks.onLoginEnd?.();
  }
}

async function isTokenValid(cfg) {
  return (await runVault(["token", "lookup"], cfg.address)).ok;
}

/** Returns true if the current token was renewed. */
async function renewToken(cfg) {
  return (await runVault(["token", "renew"], cfg.address)).ok;
}

async function ensureLoggedIn(cfg, hooks) {
  if (!(await isTokenValid(cfg))) {
    await loginWithOidc(cfg, hooks);
  }
}

/**
 * Normalizes the key the way vload does: Vault omits the trailing newline,
 * which OpenSSH tooling rejects. Validates the result with ssh2.
 */
function normalizePrivateKey(raw, secretPath) {
  let key = String(raw || "").replace(/\r\n/g, "\n");
  if (!key.trim()) {
    throw new Error(`Vault secret "${secretPath}" has no private_key field`);
  }
  if (!key.endsWith("\n")) key += "\n";

  const parsed = sshUtils.parseKey(key);
  // Encrypted keys are valid but need a passphrase, which Vault does not provide here.
  if (parsed instanceof Error && !/encrypted/i.test(parsed.message)) {
    throw new Error(`Vault secret "${secretPath}" is not a valid SSH private key: ${parsed.message}`);
  }
  return key;
}

async function readPrivateKeyOnce(cfg, secretPath) {
  const result = await runVault(["kv", "get", "-field=private_key", secretPath], cfg.address);
  if (!result.ok) {
    return { ok: false, tokenInvalid: TOKEN_ERROR_PATTERN.test(result.stderr), error: result.stderr.trim() };
  }
  return { ok: true, key: normalizePrivateKey(result.stdout, secretPath) };
}

/**
 * Reads a host's private key from Vault. Logs in (OIDC) if the token is
 * missing or invalid, and re-authenticates once if the read is rejected.
 */
async function fetchPrivateKey(vaultConfig, hostname, username, hooks) {
  const cfg = normalizeConfig(vaultConfig);
  const secretPath = resolveSecretPath(vaultConfig, hostname, username);

  await ensureLoggedIn(cfg, hooks);
  let read = await readPrivateKeyOnce(cfg, secretPath);
  if (!read.ok && read.tokenInvalid) {
    await loginWithOidc(cfg, hooks);
    read = await readPrivateKeyOnce(cfg, secretPath);
  }
  if (!read.ok) {
    throw new Error(`Failed to read SSH key from Vault "${secretPath}": ${read.error || "unknown error"}`);
  }
  return read.key;
}

/**
 * Called after SSH publickey rejection. Keys may have been rotated, so renew
 * the token silently first, then re-read. If renewal fails, fall back to OIDC.
 */
async function refreshPrivateKey(vaultConfig, hostname, username, hooks) {
  const cfg = normalizeConfig(vaultConfig);
  const secretPath = resolveSecretPath(vaultConfig, hostname, username);

  if (!(await renewToken(cfg))) {
    await ensureLoggedIn(cfg, hooks);
  }
  let read = await readPrivateKeyOnce(cfg, secretPath);
  if (!read.ok) {
    await loginWithOidc(cfg, hooks);
    read = await readPrivateKeyOnce(cfg, secretPath);
  }
  if (!read.ok) {
    throw new Error(`Failed to refresh SSH key from Vault "${secretPath}": ${read.error || "unknown error"}`);
  }
  return read.key;
}

module.exports = {
  resolveSecretPath,
  normalizePrivateKey,
  fetchPrivateKey,
  refreshPrivateKey,
};
