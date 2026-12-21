const fs = require("node:fs");
const path = require("node:path");
const {
  parsePort,
  toDeepLinkUrl,
} = require("./puttyCommandLine.cjs");

const SSH_PROTOCOL = "ssh";

function stripWrappingQuotes(value) {
  return value.trim().replace(/^["']|["']$/g, "");
}

function isXshellSessionPath(arg) {
  if (typeof arg !== "string" || !arg.trim()) return false;
  return /\.xsh$/i.test(stripWrappingQuotes(arg));
}

function isElectronExecutableName(arg) {
  if (typeof arg !== "string") return false;
  const base = arg.replace(/^.*[/\\]/, "").toLowerCase();
  return base === "electron" || base === "electron.exe";
}

function isArgvNoise(arg, index, argv) {
  if (typeof arg !== "string") return true;
  if (index === 0) return true;
  if (arg === "." || arg === "--") return true;
  if (arg.startsWith("--")) return true;
  if (
    index === 1
    && isElectronExecutableName(argv?.[0])
    && /\.(?:js|cjs|mjs|asar)$/i.test(arg)
  ) {
    return true;
  }
  return false;
}

function collectXshellSessionPaths(argv) {
  if (!Array.isArray(argv)) return [];
  const paths = [];
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (isArgvNoise(arg, index, argv)) continue;
    if (!isXshellSessionPath(arg)) continue;
    paths.push(stripWrappingQuotes(arg));
  }
  return paths;
}

function decodeSessionFileContent(raw) {
  if (Buffer.isBuffer(raw)) {
    if (raw.length >= 2 && raw[0] === 0xff && raw[1] === 0xfe) {
      return raw.subarray(2).toString("utf16le");
    }
    if (raw.length >= 3 && raw[0] === 0xef && raw[1] === 0xbb && raw[2] === 0xbf) {
      return raw.subarray(3).toString("utf8");
    }
    return raw.toString("utf8");
  }
  return String(raw).replace(/^\uFEFF/, "");
}

/**
 * Minimal case-insensitive INI reader for NetSarang Xshell .xsh files.
 * Section names and keys are normalized to lowercase; later duplicate keys win.
 */
function parseIniSections(text) {
  const sections = Object.create(null);
  let current = "";
  sections[current] = Object.create(null);

  for (const rawLine of String(text).replace(/^\uFEFF/, "").split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith(";") || line.startsWith("#")) continue;
    const sectionMatch = line.match(/^\[(.+)\]$/);
    if (sectionMatch) {
      current = sectionMatch[1].trim().toLowerCase();
      if (!sections[current]) sections[current] = Object.create(null);
      continue;
    }
    const eq = line.indexOf("=");
    if (eq < 0) continue;
    const key = line.slice(0, eq).trim().toLowerCase();
    const value = line.slice(eq + 1);
    if (!key) continue;
    sections[current][key] = value;
  }
  return sections;
}

function parseXshellSessionText(text) {
  if (typeof text !== "string" || !text.trim()) return null;
  const sections = parseIniSections(text);
  const connection = sections.connection || {};
  const auth = sections["connection:authentication"] || {};

  const protocol = String(connection.protocol || "").trim().toLowerCase();
  if (protocol && protocol !== SSH_PROTOCOL) {
    return null;
  }

  const hostname = String(connection.host || "").trim();
  if (!hostname) return null;

  const port = parsePort(connection.port);
  const username = String(auth.username || "").trim() || undefined;

  // Xshell stores Password= encrypted; never treat it as a usable secret.
  const url = toDeepLinkUrl({
    protocol: SSH_PROTOCOL,
    username,
    hostname,
    port: port || undefined,
  });

  return {
    protocol: SSH_PROTOCOL,
    url,
    hostname,
    ...(username ? { username } : {}),
    ...(port ? { port } : {}),
  };
}

function deriveTabNameFromPath(filePath) {
  const base = path.basename(filePath).replace(/\.xsh$/i, "").trim();
  return base || undefined;
}

function resolveSessionFilePath(filePath, baseDirectory) {
  const cleaned = stripWrappingQuotes(filePath);
  if (!cleaned) return "";
  if (baseDirectory && !path.isAbsolute(cleaned)) {
    return path.resolve(baseDirectory, cleaned);
  }
  return cleaned;
}

function parseXshellSessionFile(filePath, { baseDirectory, fsModule = fs } = {}) {
  if (typeof filePath !== "string" || !filePath.trim()) return null;
  const resolved = resolveSessionFilePath(filePath, baseDirectory);
  if (!isXshellSessionPath(resolved)) return null;
  try {
    if (!fsModule.existsSync(resolved)) return null;
    const raw = fsModule.readFileSync(resolved);
    const parsed = parseXshellSessionText(decodeSessionFileContent(raw));
    if (!parsed) return null;
    const tabName = deriveTabNameFromPath(resolved);
    return {
      ...parsed,
      ...(tabName ? { tabName } : {}),
    };
  } catch {
    return null;
  }
}

function collectXshellSessionDeepLinkIntents(argv, options = {}) {
  const paths = collectXshellSessionPaths(argv);
  const intents = [];
  for (const filePath of paths) {
    const parsed = parseXshellSessionFile(filePath, options);
    if (parsed?.url) {
      intents.push({
        rawUrl: parsed.url,
        ...(parsed.tabName ? { tabName: parsed.tabName } : {}),
      });
    }
  }
  return intents;
}

function collectXshellSessionDeepLinkUrls(argv, options = {}) {
  return collectXshellSessionDeepLinkIntents(argv, options).map((intent) => intent.rawUrl);
}

module.exports = {
  collectXshellSessionDeepLinkIntents,
  collectXshellSessionDeepLinkUrls,
  collectXshellSessionPaths,
  isXshellSessionPath,
  parseXshellSessionFile,
  parseXshellSessionText,
};
