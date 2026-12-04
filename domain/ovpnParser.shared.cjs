"use strict";

const INLINE_BLOCK_TAGS = new Set([
  "ca",
  "cert",
  "key",
  "tls-auth",
  "tls-crypt",
  "tls-crypt-v2",
  "extra-certs",
  "secret",
  "pkcs12",
]);

const EXTERNAL_FILE_DIRECTIVES = new Set([
  "ca",
  "cert",
  "key",
  "tls-auth",
  "tls-crypt",
  "tls-crypt-v2",
  "extra-certs",
]);

const SECRET_INLINE_TAGS = new Set([
  "key",
  "tls-auth",
  "tls-crypt",
  "tls-crypt-v2",
  "secret",
  "pkcs12",
]);

const SPLITTABLE_BLOCK_TAGS = new Set([
  "ca",
  "cert",
  "key",
  "tls-auth",
  "tls-crypt",
  "extra-certs",
]);

/**
 * Tokenize a single OpenVPN directive line supporting single/double quotes and
 * backslash escapes, and stripping trailing `#` / `;` comments outside quotes.
 * @param {string} rawLine
 * @returns {string[]}
 */
function tokenizeOvpnLine(rawLine) {
  const tokens = [];
  let current = "";
  let inSingle = false;
  let inDouble = false;
  let hasToken = false;

  for (let i = 0; i < rawLine.length; i += 1) {
    const ch = rawLine[i];

    if (inSingle) {
      if (ch === "'") {
        inSingle = false;
      } else {
        current += ch;
      }
      continue;
    }

    if (inDouble) {
      if (ch === "\\" && i + 1 < rawLine.length) {
        current += rawLine[i + 1];
        i += 1;
      } else if (ch === '"') {
        inDouble = false;
      } else {
        current += ch;
      }
      continue;
    }

    if (ch === "#" || ch === ";") {
      break;
    }

    if (ch === " " || ch === "\t" || ch === "\r") {
      if (hasToken) {
        tokens.push(current);
        current = "";
        hasToken = false;
      }
      continue;
    }

    if (ch === "'") {
      inSingle = true;
      hasToken = true;
      continue;
    }

    if (ch === '"') {
      inDouble = true;
      hasToken = true;
      continue;
    }

    if (ch === "\\" && i + 1 < rawLine.length) {
      current += rawLine[i + 1];
      i += 1;
      hasToken = true;
      continue;
    }

    current += ch;
    hasToken = true;
  }

  if (hasToken) {
    tokens.push(current);
  }
  return tokens;
}

/**
 * Normalize an OpenVPN proto string to 'tcp' | 'udp' | null.
 * @param {string | undefined} rawProto
 * @returns {'tcp' | 'udp' | null}
 */
function normalizeOvpnProto(rawProto) {
  if (!rawProto) return null;
  const lower = String(rawProto).trim().toLowerCase();
  if (
    lower === "tcp" ||
    lower === "tcp-client" ||
    lower === "tcp4" ||
    lower === "tcp4-client" ||
    lower === "tcp6" ||
    lower === "tcp6-client"
  ) {
    return "tcp";
  }
  if (lower === "udp" || lower === "udp4" || lower === "udp6") {
    return "udp";
  }
  return null;
}

/**
 * Extract an explicit IPv4/IPv6 address-family constraint from an OpenVPN proto string.
 * @param {string | undefined} rawProto
 * @returns {4 | 6 | null}
 */
function normalizeOvpnFamily(rawProto) {
  if (!rawProto) return null;
  const lower = String(rawProto).trim().toLowerCase();
  if (lower === "tcp4" || lower === "tcp4-client" || lower === "udp4") return 4;
  if (lower === "tcp6" || lower === "tcp6-client" || lower === "udp6") return 6;
  return null;
}

/**
 * Parse an `.ovpn` configuration text into structured fields.
 * Never touches the filesystem; pure function usable in renderer and worker.
 * @param {string} rawText
 */
function parseOvpnConfig(rawText) {
  const text = String(rawText || "");
  const lines = text.split(/\r?\n/);

  const remotes = [];
  const routes = [];
  const dnsServers = [];
  const warnings = [];
  const errors = [];
  const externalFiles = [];

  let defaultProto = "udp";
  let defaultFamily = null;
  let defaultPort = 1194;
  let devType = "tun";
  let keyDirection = null; // 0 | 1 | null
  let cipher = null;
  let dataCiphers = [];
  let auth = "SHA1";
  let authUserPass = false;
  let remoteCertTls = null;
  let verifyX509Name = null;
  let renegSec = 3600;
  let ping = 0;
  let pingRestart = 0;
  let routeNoPull = false;
  let compress = null;
  let tlsMinVersion = null;
  let mtu = 1500;
  let tunMtu = 1500;
  let pull = true;

  let ca = null;
  let cert = null;
  let key = null;
  let tlsAuth = null;
  let tlsCrypt = null;
  let tlsCryptV2 = null;
  let extraCerts = null;

  let activeBlockTag = null;
  let activeBlockLines = [];
  let activeConnection = null;

  for (let lineIdx = 0; lineIdx < lines.length; lineIdx += 1) {
    const rawLine = lines[lineIdx];
    const trimmed = rawLine.trim();

    if (activeBlockTag) {
      if (trimmed.toLowerCase() === `</${activeBlockTag}>`) {
        const blockBody = activeBlockLines.join("\n").trim();
        if (activeConnection) errors.push(`Inline <${activeBlockTag}> is not supported inside <connection> blocks.`);
        else if (activeBlockTag === "ca") ca = blockBody;
        else if (activeBlockTag === "cert") cert = blockBody;
        else if (activeBlockTag === "key") key = blockBody;
        else if (activeBlockTag === "tls-auth") tlsAuth = blockBody;
        else if (activeBlockTag === "tls-crypt") tlsCrypt = blockBody;
        else if (activeBlockTag === "tls-crypt-v2") tlsCryptV2 = blockBody;
        else if (activeBlockTag === "extra-certs") extraCerts = blockBody;
        else if (activeBlockTag === "secret") {
          warnings.push("Static pre-shared secret mode (<secret>) is not supported; TLS client mode is required.");
        } else if (activeBlockTag === "pkcs12") {
          warnings.push("PKCS#12 (<pkcs12>) bundles are not directly supported; export PEM <ca>/<cert>/<key> blocks instead.");
        }
        activeBlockTag = null;
        activeBlockLines = [];
      } else {
        activeBlockLines.push(rawLine);
      }
      continue;
    }

    if (!trimmed || trimmed.startsWith("#") || trimmed.startsWith(";")) {
      continue;
    }

    const openTagMatch = trimmed.match(/^<([a-z0-9-]+)>$/i);
    if (openTagMatch) {
      const tag = openTagMatch[1].toLowerCase();
      if (tag === "connection") {
        if (activeConnection) {
          errors.push("Nested <connection> blocks are not allowed.");
        } else {
          activeConnection = { proto: defaultProto, family: defaultFamily, port: defaultPort, remote: null };
        }
        continue;
      }
      if (INLINE_BLOCK_TAGS.has(tag)) {
        activeBlockTag = tag;
        activeBlockLines = [];
        continue;
      }
    }

    const closeTagMatch = trimmed.match(/^<\/([a-z0-9-]+)>$/i);
    if (closeTagMatch && closeTagMatch[1].toLowerCase() === "connection") {
      if (!activeConnection) {
        errors.push("Unexpected </connection> closing tag.");
      } else {
        const { remote, port, proto, family } = activeConnection;
        if (remote) {
          remotes.push({
            host: remote.host,
            port: remote.port ?? port,
            proto: remote.proto ?? proto,
            family: remote.proto ? remote.family : family,
          });
        } else {
          errors.push("Each <connection> block must contain one remote directive.");
        }
        activeConnection = null;
      }
      continue;
    }

    const tokens = tokenizeOvpnLine(rawLine);
    if (tokens.length === 0) continue;

    const directive = tokens[0].toLowerCase().replace(/^--/, "");
    const args = tokens.slice(1);

    if (activeConnection && !["proto", "remote", "port", "rport", "nobind"].includes(directive)) {
      errors.push(`Directive ${directive} is not supported inside <connection> blocks.`);
      continue;
    }

    switch (directive) {
      case "proto": {
        const p = normalizeOvpnProto(args[0]);
        if (p) {
          const fam = normalizeOvpnFamily(args[0]);
          if (activeConnection) {
            activeConnection.proto = p;
            activeConnection.family = fam;
          } else {
            defaultProto = p;
            defaultFamily = fam;
          }
        } else if (activeConnection) {
          errors.push("Unsupported protocol in <connection> block.");
        } else if (args[0]) warnings.push(`Unsupported proto directive: ${args[0]}`);
        break;
      }
      case "port":
      case "rport": {
        const p = Number.parseInt(args[0], 10);
        if (/^\d+$/.test(args[0] || "") && p >= 1 && p <= 65535) {
          if (activeConnection) {
            activeConnection.port = p;
          } else {
            defaultPort = p;
          }
        } else if (activeConnection) errors.push(`Invalid ${directive} in <connection> block.`);
        break;
      }
      case "remote": {
        const host = args[0]?.trim();
        if (!host) break;
        const portArg = args[1] ? Number.parseInt(args[1], 10) : NaN;
        const port = /^\d+$/.test(args[1] || "") && portArg >= 1 && portArg <= 65535
          ? portArg
          : null;
        const proto = normalizeOvpnProto(args[2]);
        const family = normalizeOvpnFamily(args[2]);
        const entry = { host, port, proto, family };
        if (activeConnection) {
          if (activeConnection.remote) {
            errors.push("Each <connection> block must contain one remote directive.");
          } else if ((args[1] && port === null) || (args[2] && proto === null)) {
            errors.push("Invalid remote port or protocol in <connection> block.");
          } else {
            activeConnection.remote = entry;
          }
        } else {
          remotes.push(entry);
        }
        break;
      }
      case "http-proxy":
      case "socks-proxy": {
        errors.push(`The userspace OpenVPN client does not support ${directive}.`);
        break;
      }
      case "dev": {
        const devVal = (args[0] || "").toLowerCase();
        if (devVal.startsWith("tap")) {
          devType = "tap";
          errors.push("Layer-2 TAP mode (dev tap) is not supported; use Layer-3 TUN (dev tun).");
        } else {
          devType = "tun";
        }
        break;
      }
      case "dev-type": {
        const devVal = (args[0] || "").toLowerCase();
        if (devVal === "tap") {
          devType = "tap";
          errors.push("Layer-2 TAP mode (dev-type tap) is not supported; use Layer-3 TUN (dev tun).");
        } else if (devVal === "tun") {
          devType = "tun";
        }
        break;
      }
      case "key-direction": {
        if (args[0] === "0") keyDirection = 0;
        else if (args[0] === "1") keyDirection = 1;
        else if (args[0] === "bidirectional") keyDirection = null;
        break;
      }
      case "cipher": {
        if (args[0]) cipher = args[0].toUpperCase();
        break;
      }
      case "data-ciphers":
      case "ncp-ciphers": {
        if (args[0]) {
          dataCiphers = args[0]
            .split(":")
            .map((c) => c.trim().toUpperCase())
            .filter(Boolean);
        }
        break;
      }
      case "auth": {
        if (args[0]) auth = args[0].toUpperCase();
        break;
      }
      case "auth-user-pass": {
        authUserPass = true;
        break;
      }
      case "remote-cert-tls": {
        if (args[0]) remoteCertTls = args[0].toLowerCase();
        break;
      }
      case "verify-x509-name": {
        if (args[0]) {
          verifyX509Name = {
            name: args[0],
            type: (args[1] || "subject").toLowerCase(),
          };
        }
        break;
      }
      case "reneg-sec": {
        const n = Number.parseInt(args[0], 10);
        if (Number.isInteger(n) && n >= 0) renegSec = n;
        break;
      }
      case "ping": {
        const n = Number.parseInt(args[0], 10);
        if (Number.isInteger(n) && n >= 0) ping = n;
        break;
      }
      case "ping-restart": {
        const n = Number.parseInt(args[0], 10);
        if (Number.isInteger(n) && n >= 0) pingRestart = n;
        break;
      }
      case "keepalive": {
        const interval = Number.parseInt(args[0], 10);
        const timeout = Number.parseInt(args[1], 10);
        if (Number.isInteger(interval) && interval > 0) ping = interval;
        if (Number.isInteger(timeout) && timeout > 0) pingRestart = timeout;
        break;
      }
      case "route-nopull": {
        routeNoPull = true;
        break;
      }
      case "nopull": {
        pull = false;
        break;
      }
      case "pull":
      case "client": {
        pull = true;
        break;
      }
      case "route": {
        if (args[0]) {
          routes.push({
            network: args[0],
            netmask: args[1] || "255.255.255.255",
            gateway: args[2] || null,
          });
        }
        break;
      }
      case "dhcp-option": {
        if ((args[0] || "").toUpperCase() === "DNS" && args[1]) {
          dnsServers.push(args[1]);
        }
        break;
      }
      case "compress": {
        const mode = (args[0] || "stub-v2").toLowerCase();
        compress = mode;
        if (mode !== "stub" && mode !== "stub-v2" && mode !== "migrate") {
          warnings.push(`OpenVPN compression "${mode}" is not supported; disable compression or use stub-v2.`);
        }
        break;
      }
      case "comp-lzo": {
        const mode = (args[0] || "adaptive").toLowerCase();
        if (mode === "no") {
          compress = "stub";
        } else {
          compress = "lzo";
          warnings.push("LZO compression (comp-lzo) is not supported; only uncompressed or comp-lzo no / stub-v2 tunnels work.");
        }
        break;
      }
      case "tls-version-min": {
        if (args[0]) tlsMinVersion = args[0];
        break;
      }
      case "tun-mtu": {
        const n = Number.parseInt(args[0], 10);
        if (Number.isInteger(n) && n >= 576 && n <= 9000) tunMtu = n;
        break;
      }
      case "link-mtu": {
        const n = Number.parseInt(args[0], 10);
        if (Number.isInteger(n) && n >= 576 && n <= 9000) mtu = n;
        break;
      }
      default: {
        if (EXTERNAL_FILE_DIRECTIVES.has(directive) && args[0] && args[0] !== "[inline]") {
          const ref = {
            directive,
            filePath: args[0],
            lineIndex: lineIdx,
          };
          if (directive === "tls-auth" && (args[1] === "0" || args[1] === "1")) {
            ref.direction = Number.parseInt(args[1], 10);
            keyDirection = ref.direction;
          }
          externalFiles.push(ref);
        }
        break;
      }
    }
  }

  if (activeBlockTag) {
    errors.push(`Unclosed inline <${activeBlockTag}> block.`);
  }

  if (activeConnection) {
    errors.push("Unclosed <connection> block.");
  }

  // Apply defaults to remotes whose port or proto was omitted. A proto declared
  // by the remote itself or by its <connection> block owns the address family
  // too, so the global family must not leak into those blocks (a file-level
  // `proto tcp6` would otherwise force an unconstrained block-level `proto udp`
  // onto IPv6).
  const resolvedRemotes = remotes.map((r) => {
    const family = r.proto ? r.family : defaultFamily;
    return {
      host: r.host,
      port: r.port ?? defaultPort,
      proto: r.proto ?? defaultProto,
      ...(family ? { family } : {}),
    };
  });

  if (resolvedRemotes.length === 0) {
    errors.push("No remote server (remote <host> [port]) found in .ovpn configuration.");
  }

  if (!ca && !externalFiles.some((f) => f.directive === "ca")) {
    errors.push("Missing CA certificate (<ca> block or ca directive).");
  }

  if (tlsCryptV2) {
    errors.push("tls-crypt-v2 is not yet supported; use tls-crypt or tls-auth.");
  }

  return {
    remotes: resolvedRemotes,
    proto: resolvedRemotes[0]?.proto || defaultProto,
    devType,
    ca,
    cert,
    key,
    tlsAuth,
    tlsCrypt,
    tlsCryptV2,
    extraCerts,
    keyDirection,
    cipher,
    dataCiphers,
    auth,
    authUserPass,
    remoteCertTls,
    verifyX509Name,
    renegSec,
    ping,
    pingRestart,
    pull,
    routeNoPull,
    routes,
    dnsServers,
    compress,
    tlsMinVersion,
    mtu,
    tunMtu,
    externalFiles,
    warnings,
    errors,
  };
}

/**
 * Extract all external file directives (`ca`, `cert`, `key`, `tls-auth`, `tls-crypt`, `extra-certs`)
 * that are not already inlined.
 * @param {string} rawText
 * @returns {Array<{ directive: string, filePath: string, direction?: number }>}
 */
function extractOvpnExternalFileRefs(rawText) {
  const parsed = parseOvpnConfig(rawText);
  return parsed.externalFiles.map(({ directive, filePath, direction }) =>
    direction !== undefined ? { directive, filePath, direction } : { directive, filePath }
  );
}

/**
 * Replace external file directives in an `.ovpn` config with inline XML blocks
 * (`<ca>`, `<cert>`, `<key>`, `<tls-auth>`, `<tls-crypt>`, `<extra-certs>`).
 * Keys in `fileContentsByDirective` are directive names (e.g., `"ca"`, `"tls-auth"`).
 *
 * @param {string} rawText
 * @param {Record<string, string>} fileContentsByDirective
 * @returns {string}
 */
function inlineOvpnExternalFiles(rawText, fileContentsByDirective) {
  if (!fileContentsByDirective || Object.keys(fileContentsByDirective).length === 0) {
    return String(rawText || "");
  }

  const lines = String(rawText || "").split(/\r?\n/);
  const outputLines = [];
  const blocksToAppend = [];
  let hasKeyDirectionDirective = false;
  let pendingKeyDirection = null;
  let insideInlineBlock = null;

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (insideInlineBlock) {
      outputLines.push(rawLine);
      if (trimmed.toLowerCase() === `</${insideInlineBlock}>`) {
        insideInlineBlock = null;
      }
      continue;
    }

    const openTagMatch = trimmed.match(/^<([a-z0-9-]+)>$/i);
    if (openTagMatch && INLINE_BLOCK_TAGS.has(openTagMatch[1].toLowerCase())) {
      insideInlineBlock = openTagMatch[1].toLowerCase();
      outputLines.push(rawLine);
      continue;
    }

    if (!trimmed || trimmed.startsWith("#") || trimmed.startsWith(";")) {
      outputLines.push(rawLine);
      continue;
    }

    const tokens = tokenizeOvpnLine(rawLine);
    const directive = tokens[0]?.toLowerCase();

    if (directive === "key-direction") {
      hasKeyDirectionDirective = true;
      outputLines.push(rawLine);
      continue;
    }

    if (
      directive &&
      EXTERNAL_FILE_DIRECTIVES.has(directive) &&
      tokens[1] &&
      tokens[1] !== "[inline]" &&
      typeof fileContentsByDirective[directive] === "string" &&
      fileContentsByDirective[directive].trim().length > 0
    ) {
      if (directive === "tls-auth" && (tokens[2] === "0" || tokens[2] === "1")) {
        pendingKeyDirection = tokens[2];
      }
      blocksToAppend.push({
        tag: directive,
        content: fileContentsByDirective[directive].trim(),
      });
      continue;
    }

    outputLines.push(rawLine);
  }

  if (pendingKeyDirection !== null && !hasKeyDirectionDirective) {
    outputLines.push(`key-direction ${pendingKeyDirection}`);
  }

  for (const block of blocksToAppend) {
    outputLines.push("");
    outputLines.push(`<${block.tag}>`);
    outputLines.push(block.content);
    outputLines.push(`</${block.tag}>`);
  }

  return outputLines.join("\n").trimEnd() + "\n";
}

/**
 * Redact private key and static key blocks from `.ovpn` text for safe display/logging.
 * @param {string} rawText
 * @returns {string}
 */
function redactOvpnSecrets(rawText) {
  const lines = String(rawText || "").split(/\r?\n/);
  const out = [];
  let redactingTag = null;

  for (const line of lines) {
    const trimmed = line.trim();
    if (redactingTag) {
      if (trimmed.toLowerCase() === `</${redactingTag}>`) {
        out.push("[REDACTED]");
        out.push(line);
        redactingTag = null;
      }
      continue;
    }
    const openMatch = trimmed.match(/^<([a-z0-9-]+)>$/i);
    if (openMatch && SECRET_INLINE_TAGS.has(openMatch[1].toLowerCase())) {
      redactingTag = openMatch[1].toLowerCase();
      out.push(line);
      continue;
    }
    out.push(line);
  }
  return out.join("\n");
}

/**
 * Split an `.ovpn` configuration into clean config directives plus separate
 * certificate/key fields so editors can display and modify them independently.
 * Unclosed blocks and unsupported block types (`<secret>`, `<pkcs12>`,
 * `<tls-crypt-v2>`) are preserved in `configBody` so validation still reports them.
 *
 * @param {string} rawText
 */
function splitOvpnContent(rawText) {
  const lines = String(rawText || "").split(/\r?\n/);
  const bodyLines = [];
  const blocks = Object.create(null);

  let activeTag = null;
  let activeContentLines = [];
  let activeRawLines = [];
  let explicitKeyDirection;
  let externalTlsMode = null;
  let externalKeyDirection;

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();

    if (activeTag) {
      activeRawLines.push(rawLine);
      if (trimmed.toLowerCase() === `</${activeTag}>`) {
        if (activeTag === "connection") bodyLines.push(...activeRawLines);
        else blocks[activeTag] = activeContentLines.join("\n").trim();
        activeTag = null;
        activeContentLines = [];
        activeRawLines = [];
      } else {
        activeContentLines.push(rawLine);
      }
      continue;
    }

    const openMatch = trimmed.match(/^<([a-z0-9-]+)>$/i);
    const tag = openMatch?.[1].toLowerCase();
    if (tag === "connection" || SPLITTABLE_BLOCK_TAGS.has(tag)) {
      activeTag = tag;
      activeContentLines = [];
      activeRawLines = [rawLine];
      continue;
    }

    if (trimmed && !trimmed.startsWith("#") && !trimmed.startsWith(";")) {
      const tokens = tokenizeOvpnLine(rawLine);
      const directive = tokens[0]?.toLowerCase();

      if (directive === "key-direction") {
        if (tokens[1] === "0") explicitKeyDirection = 0;
        else if (tokens[1] === "1") explicitKeyDirection = 1;
        else if (tokens[1]?.toLowerCase() === "bidirectional") explicitKeyDirection = null;
        continue;
      }

      if (directive === "tls-auth" && tokens[1] && tokens[1] !== "[inline]") {
        if (!externalTlsMode) externalTlsMode = "tls-auth";
        if (tokens[2] === "0") externalKeyDirection = 0;
        else if (tokens[2] === "1") externalKeyDirection = 1;
      } else if (directive === "tls-crypt" && tokens[1] && tokens[1] !== "[inline]") {
        externalTlsMode = "tls-crypt";
      }
    }

    bodyLines.push(rawLine);
  }

  // Preserve any unclosed block verbatim so validation reports the syntax error.
  if (activeTag && activeRawLines.length > 0) {
    bodyLines.push(...activeRawLines);
  }

  // Collapse consecutive blank lines left behind by removed inline blocks.
  const compactBodyLines = [];
  let prevBlank = false;
  for (const line of bodyLines) {
    const isBlank = line.trim().length === 0;
    if (isBlank) {
      if (!prevBlank && compactBodyLines.length > 0) {
        compactBodyLines.push("");
      }
      prevBlank = true;
    } else {
      compactBodyLines.push(line);
      prevBlank = false;
    }
  }
  while (compactBodyLines.length > 0 && compactBodyLines[compactBodyLines.length - 1] === "") {
    compactBodyLines.pop();
  }

  let tlsKeyMode = "none";
  let tlsKey = "";
  if (blocks["tls-crypt"]) {
    tlsKeyMode = "tls-crypt";
    tlsKey = blocks["tls-crypt"];
  } else if (blocks["tls-auth"]) {
    tlsKeyMode = "tls-auth";
    tlsKey = blocks["tls-auth"];
  } else if (externalTlsMode) {
    tlsKeyMode = externalTlsMode;
    tlsKey = "";
  }

  const keyDirection =
    explicitKeyDirection !== undefined
      ? explicitKeyDirection
      : externalKeyDirection !== undefined
        ? externalKeyDirection
        : null;

  return {
    configBody: compactBodyLines.join("\n"),
    ca: blocks["ca"] || "",
    cert: blocks["cert"] || "",
    key: blocks["key"] || "",
    tlsKeyMode,
    tlsKey,
    keyDirection,
    extraCerts: blocks["extra-certs"] || "",
  };
}

/**
 * Strip matching external-file or standalone directives (outside inline blocks)
 * from an `.ovpn` config snippet.
 *
 * @param {string} rawText
 * @param {string | string[]} directives
 * @returns {string}
 */
function stripOvpnExternalDirective(rawText, directives) {
  const targetSet = new Set(
    (Array.isArray(directives) ? directives : [directives])
      .filter(Boolean)
      .map((d) => String(d).toLowerCase()),
  );
  if (targetSet.size === 0) return String(rawText || "");

  const lines = String(rawText || "").split(/\r?\n/);
  const out = [];
  let insideInlineTag = null;

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (insideInlineTag) {
      out.push(rawLine);
      if (trimmed.toLowerCase() === `</${insideInlineTag}>`) {
        insideInlineTag = null;
      }
      continue;
    }

    const openMatch = trimmed.match(/^<([a-z0-9-]+)>$/i);
    if (openMatch && INLINE_BLOCK_TAGS.has(openMatch[1].toLowerCase())) {
      insideInlineTag = openMatch[1].toLowerCase();
      out.push(rawLine);
      continue;
    }

    if (trimmed && !trimmed.startsWith("#") && !trimmed.startsWith(";")) {
      const tokens = tokenizeOvpnLine(rawLine);
      const directive = tokens[0]?.toLowerCase();
      if (directive && targetSet.has(directive)) {
        continue;
      }
    }

    out.push(rawLine);
  }

  return out.join("\n");
}

/**
 * Recombine split OpenVPN config directives and certificate/key fields back into
 * a canonical self-contained `.ovpn` configuration string.
 *
 * @param {{
 *   configBody?: string,
 *   ca?: string,
 *   cert?: string,
 *   key?: string,
 *   tlsKeyMode?: "none" | "tls-auth" | "tls-crypt",
 *   tlsKey?: string,
 *   keyDirection?: 0 | 1 | null,
 *   extraCerts?: string,
 * }} parts
 * @returns {string}
 */
function composeOvpnContent(parts) {
  const caText = String(parts?.ca || "").trim();
  const certText = String(parts?.cert || "").trim();
  const keyText = String(parts?.key || "").trim();
  const extraCertsText = String(parts?.extraCerts || "").trim();
  const tlsKeyMode =
    parts?.tlsKeyMode === "tls-auth" || parts?.tlsKeyMode === "tls-crypt"
      ? parts.tlsKeyMode
      : "none";
  const tlsKeyText = tlsKeyMode === "none" ? "" : String(parts?.tlsKey || "").trim();
  const keyDirection =
    parts?.keyDirection === 0 || parts?.keyDirection === 1 ? parts.keyDirection : null;

  const directivesToReplace = new Set();
  if (caText) directivesToReplace.add("ca");
  if (certText) directivesToReplace.add("cert");
  if (keyText) directivesToReplace.add("key");
  if (extraCertsText) directivesToReplace.add("extra-certs");
  if (tlsKeyText) {
    directivesToReplace.add("tls-auth");
    directivesToReplace.add("tls-crypt");
    directivesToReplace.add("key-direction");
  }

  const lines = String(parts?.configBody || "").split(/\r?\n/);
  const cleanedLines = [];
  let skipTag = null;
  let pendingBlockLines = [];

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();

    if (skipTag) {
      pendingBlockLines.push(rawLine);
      if (trimmed.toLowerCase() === `</${skipTag}>`) {
        if (skipTag === "connection") cleanedLines.push(...pendingBlockLines);
        skipTag = null;
        pendingBlockLines = [];
      }
      continue;
    }

    const openMatch = trimmed.match(/^<([a-z0-9-]+)>$/i);
    if (openMatch) {
      const tag = openMatch[1].toLowerCase();
      if (tag === "connection" || SPLITTABLE_BLOCK_TAGS.has(tag)) {
        skipTag = tag;
        pendingBlockLines = [rawLine];
        continue;
      }
    }

    if (trimmed && !trimmed.startsWith("#") && !trimmed.startsWith(";")) {
      const tokens = tokenizeOvpnLine(rawLine);
      const directive = tokens[0]?.toLowerCase();
      if (directive && directivesToReplace.has(directive)) {
        continue;
      }
    }

    cleanedLines.push(rawLine);
  }

  // Keep unclosed inline blocks intact so validation surfaces the error.
  if (skipTag && pendingBlockLines.length > 0) {
    cleanedLines.push(...pendingBlockLines);
  }

  while (cleanedLines.length > 0 && cleanedLines[cleanedLines.length - 1].trim() === "") {
    cleanedLines.pop();
  }

  if (tlsKeyMode === "tls-auth" && tlsKeyText && (keyDirection === 0 || keyDirection === 1)) {
    cleanedLines.push(`key-direction ${keyDirection}`);
  }

  const blocks = [];
  if (caText) blocks.push({ tag: "ca", content: caText });
  if (certText) blocks.push({ tag: "cert", content: certText });
  if (keyText) blocks.push({ tag: "key", content: keyText });
  if (tlsKeyMode === "tls-auth" && tlsKeyText) {
    blocks.push({ tag: "tls-auth", content: tlsKeyText });
  } else if (tlsKeyMode === "tls-crypt" && tlsKeyText) {
    blocks.push({ tag: "tls-crypt", content: tlsKeyText });
  }
  if (extraCertsText) blocks.push({ tag: "extra-certs", content: extraCertsText });

  for (const block of blocks) {
    if (cleanedLines.length > 0) {
      cleanedLines.push("");
    }
    cleanedLines.push(`<${block.tag}>`);
    cleanedLines.push(block.content);
    cleanedLines.push(`</${block.tag}>`);
  }

  if (cleanedLines.length === 0) return "";
  return cleanedLines.join("\n").trimEnd() + "\n";
}

module.exports = {
  tokenizeOvpnLine,
  normalizeOvpnProto,
  parseOvpnConfig,
  extractOvpnExternalFileRefs,
  inlineOvpnExternalFiles,
  redactOvpnSecrets,
  splitOvpnContent,
  composeOvpnContent,
  stripOvpnExternalDirective,
};
