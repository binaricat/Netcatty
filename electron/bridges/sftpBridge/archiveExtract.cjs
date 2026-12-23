/**
 * Detect archive types and build extract commands for remote SSH exec / local spawn.
 * Pure helpers plus local process I/O — no SFTP session access.
 */

"use strict";

const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const { spawn } = require("node:child_process");
const { pipeline } = require("node:stream/promises");
const zlib = require("node:zlib");

const ARCHIVE_KINDS = [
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

const EXTRACT_OPEN_TIMEOUT_MS = 15_000;
const EXTRACT_BASE_TIMEOUT_MS = 60_000;
const EXTRACT_MAX_TIMEOUT_MS = 10 * 60_000;
const EXTRACT_MAX_OUTPUT_BYTES = 64 * 1024;
const EXTRACT_RESULT_OK = "NETCATTY_EXTRACT_RESULT:OK";
const EXTRACT_RESULT_EXISTS = "NETCATTY_EXTRACT_RESULT:EEXIST";
const REPORT_REMOTE_CONFLICT = [`printf '%s\n' '${EXTRACT_RESULT_EXISTS}'`, "exit 0"];
const EXTRACT_CONFLICT = Object.freeze({
  success: false,
  code: "EEXIST",
  error: "The destination already contains files",
});

function getArchiveBaseName(filePath) {
  const normalized = String(filePath || "").replace(/\\/g, "/");
  const parts = normalized.split("/");
  return parts[parts.length - 1] || "";
}

function getArchiveKind(filePath) {
  const base = getArchiveBaseName(filePath).toLowerCase();
  if (!base) return null;
  for (const entry of ARCHIVE_KINDS) {
    if (entry.suffixes.some((suffix) => base.endsWith(suffix) && base.length > suffix.length)) {
      return entry.kind;
    }
  }
  return null;
}

function isExtractableArchive(filePath) {
  return getArchiveKind(filePath) != null;
}

function posixParentDir(remotePath) {
  const normalized = String(remotePath || "").replace(/\\/g, "/");
  if (!normalized || normalized === "/" || normalized === ".") {
    throw new Error("Archive path has no parent directory");
  }
  const trimmed = normalized.replace(/\/+$/, "") || "/";
  if (trimmed === "/") {
    throw new Error("Archive path has no parent directory");
  }
  const idx = trimmed.lastIndexOf("/");
  if (idx < 0) return ".";
  if (idx === 0) return "/";
  return trimmed.slice(0, idx);
}

function stripCompressionSuffix(filePath, kind) {
  const suffix = kind === "gz" ? ".gz" : kind === "bz2" ? ".bz2" : kind === "xz" ? ".xz" : "";
  if (!suffix) {
    throw new Error(`Cannot strip suffix for archive kind: ${kind}`);
  }
  const base = getArchiveBaseName(filePath);
  if (base.length <= suffix.length || !base.toLowerCase().endsWith(suffix)) {
    throw new Error(`Archive name does not match kind ${kind}`);
  }
  const parent = posixParentDir(filePath);
  const stem = base.slice(0, base.length - suffix.length);
  if (parent === "/") return `/${stem}`;
  if (parent === ".") return stem;
  return `${parent}/${stem}`;
}

function computeExtractTimeoutMs(archiveSize) {
  const size = Number(archiveSize);
  if (!Number.isFinite(size) || size <= 0) return EXTRACT_MAX_TIMEOUT_MS;
  const extra = Math.ceil(size / (10 * 1024 * 1024)) * 30_000;
  return Math.min(EXTRACT_MAX_TIMEOUT_MS, Math.max(EXTRACT_BASE_TIMEOUT_MS, EXTRACT_BASE_TIMEOUT_MS + extra));
}

/** Kinds that hold one compressed file instead of a list of entries. */
function isSingleFileKind(kind) {
  return kind === "gz" || kind === "bz2" || kind === "xz";
}

function buildExtractCommand(archivePath, { encoding = "utf-8", targetDir, overwrite = true } = {}) {
  const kind = getArchiveKind(archivePath);
  if (!kind) {
    throw new Error(`Unsupported archive type: ${getArchiveBaseName(archivePath) || archivePath}`);
  }
  const { assertSafeRemotePath, shellQuotePath } = require("./scpShell.cjs");
  const remotePath = assertSafeRemotePath(archivePath);
  const parent = targetDir ?? posixParentDir(remotePath);
  const qArchive = shellQuotePath(remotePath, encoding);
  const qParent = shellQuotePath(parent, encoding);

  if (kind === "tar") return `tar -xf ${qArchive} -C ${qParent}`;
  if (kind === "tar.gz") return `tar -xzf ${qArchive} -C ${qParent}`;
  if (kind === "tar.bz2") return `tar -xjf ${qArchive} -C ${qParent}`;
  if (kind === "tar.xz") return `tar -xJf ${qArchive} -C ${qParent}`;
  if (kind === "tar.zst") return `tar --zstd -xf ${qArchive} -C ${qParent}`;
  if (kind === "zip") {
    return [
      `if command -v unzip >/dev/null 2>&1; then`,
      `  unzip -qo ${qArchive} -d ${qParent} >/dev/null`,
      `elif tar -tf ${qArchive} >/dev/null 2>&1; then`,
      `  tar -xf ${qArchive} -C ${qParent}`,
      `else`,
      `  echo 'unzip is not installed on the remote host' >&2`,
      `  exit 127`,
      `fi`,
    ].join("\n");
  }

  const outputPath = targetDir === undefined
    ? stripCompressionSuffix(remotePath, kind)
    : singleFileOutputPath(remotePath, kind, targetDir);
  const decoder = kind === "gz" ? "gzip" : kind === "bz2" ? "bzip2" : kind === "xz" ? "xz" : null;
  if (!decoder) throw new Error(`Unsupported archive type: ${kind}`);
  return buildSingleFileExtractCommand(decoder, qArchive, outputPath, encoding, overwrite);
}

function singleFileOutputPath(remotePath, kind, targetDir) {
  return path.posix.join(targetDir, getArchiveBaseName(stripCompressionSuffix(remotePath, kind)));
}

/**
 * Run a POSIX script when the login shell may be fish, which cannot parse it.
 * Backslashes stay outside the quotes because fish treats them as escapes there.
 */
function wrapPosixScript(script) {
  return `exec sh -c '${script.replace(/['\\]/g, (char) => `'\\${char}'`)}'`;
}

/**
 * Extract into a chosen folder, creating it when needed. Unless overwrite is
 * set, files already there are reported as a conflict and nothing is changed.
 */
function buildExtractToCommand(archivePath, { encoding = "utf-8", targetDir, overwrite = false } = {}) {
  if (typeof targetDir !== "string" || !path.posix.isAbsolute(targetDir)) {
    throw new Error("Extraction folder must be an absolute path");
  }
  const { assertSafeRemotePath, shellQuotePath } = require("./scpShell.cjs");
  const extract = buildExtractCommand(archivePath, { encoding, targetDir, overwrite });
  const kind = getArchiveKind(archivePath);
  const conflictCheck = isSingleFileKind(kind)
    ? [
      `existing=${shellQuotePath(singleFileOutputPath(archivePath, kind, targetDir), encoding)}`,
      'if [ -e "$existing" ] || [ -L "$existing" ]; then',
      ...REPORT_REMOTE_CONFLICT,
      "fi",
    ]
    : [
      'if [ -d "$target" ]; then',
      // A folder that cannot be listed may hold files, so ask about it too. The
      // "x" keeps line breaks, which can be a whole file name, from being dropped.
      '  if ! entries=$(ls -A -- "$target" && printf x) || [ "$entries" != x ]; then',
      ...REPORT_REMOTE_CONFLICT,
      "  fi",
      "fi",
    ];
  return wrapPosixScript([
    "set -e",
    `target=${shellQuotePath(assertSafeRemotePath(targetDir), encoding)}`,
    'if { [ -e "$target" ] || [ -L "$target" ]; } && [ ! -d "$target" ]; then',
    "  echo 'Extraction target is not a folder' >&2",
    "  exit 1",
    "fi",
    ...(overwrite ? [] : conflictCheck),
    'mkdir -p -- "$target"',
    extract,
    `printf '%s\n' '${EXTRACT_RESULT_OK}'`,
  ].join("\n"));
}

function parseExtractToResult(stdout) {
  const marker = String(stdout || "").trim().split(/\r?\n/).at(-1);
  if (marker === EXTRACT_RESULT_OK) return { success: true };
  if (marker === EXTRACT_RESULT_EXISTS) return { ...EXTRACT_CONFLICT };
  throw new Error("Remote host did not confirm that the archive was extracted");
}

// A file can appear while the archive is being decompressed. `ln` never replaces
// one, and the fallback is for file systems without hard links.
const PUBLISH_NEW_REMOTE_FILE = [
  'if [ -e "$out" ] || [ -L "$out" ]; then',
  ...REPORT_REMOTE_CONFLICT,
  "fi",
  'if ln -- "$stage" "$out" 2>/dev/null; then',
  '  rm -f -- "$stage"',
  'elif [ -e "$out" ] || [ -L "$out" ]; then',
  ...REPORT_REMOTE_CONFLICT,
  'elif (umask 077; set -C; : > "$out") 2>/dev/null; then',
  '  mv -f -- "$stage" "$out"',
  'elif [ -e "$out" ] || [ -L "$out" ]; then',
  ...REPORT_REMOTE_CONFLICT,
  "else",
  "  echo 'could not create the extracted file' >&2",
  "  exit 1",
  "fi",
];

function buildSingleFileExtractCommand(decoder, qArchive, outputPath, encoding, overwrite) {
  const { shellQuotePath } = require("./scpShell.cjs");
  const qOut = shellQuotePath(outputPath, encoding);
  return [
    "set -e",
    `out=${qOut}`,
    `archive=${qArchive}`,
    "n=0",
    "stage=",
    "while [ \"$n\" -lt 32 ]; do",
    "  candidate=\"$out.netcatty-extract.$$.$n\"",
    "  if (umask 077; set -C; : > \"$candidate\") 2>/dev/null; then",
    "    stage=\"$candidate\"",
    "    break",
    "  fi",
    "  n=$((n + 1))",
    "done",
    "if [ -z \"$stage\" ]; then",
    "  echo 'could not allocate extraction staging file' >&2",
    "  exit 1",
    "fi",
    "trap 'rm -f -- \"$stage\"' EXIT",
    `${decoder} -dc -- "$archive" > "$stage"`,
    ...(overwrite ? [
      "if [ -d \"$out\" ]; then",
      "  echo 'extraction target is a directory' >&2",
      "  exit 1",
      "fi",
      "mv -f -- \"$stage\" \"$out\"",
    ] : PUBLISH_NEW_REMOTE_FILE),
    // `ln` and `mv` put the file inside a folder that appeared just before them.
    "if [ -d \"$out\" ]; then",
    "  rm -f -- \"$out/${stage##*/}\"",
    ...(overwrite
      ? ["  echo 'extraction target is a directory' >&2", "  exit 1"]
      : REPORT_REMOTE_CONFLICT),
    "fi",
    "trap - EXIT",
  ].join("\n");
}

function tarArgs(flag, archivePath, parentDir) {
  return flag ? [flag, archivePath, "-C", parentDir] : ["-xf", archivePath, "-C", parentDir];
}

function buildLocalExtractPlan(archivePath, platform = process.platform, targetDir = undefined) {
  const kind = getArchiveKind(archivePath);
  if (!kind) {
    throw new Error(`Unsupported archive type: ${path.basename(archivePath) || archivePath}`);
  }
  const parentDir = targetDir ?? path.dirname(archivePath);
  if (kind === "tar") return { command: "tar", args: tarArgs("-xf", archivePath, parentDir) };
  if (kind === "tar.gz") return { command: "tar", args: tarArgs("-xzf", archivePath, parentDir) };
  if (kind === "tar.bz2") return { command: "tar", args: tarArgs("-xjf", archivePath, parentDir) };
  if (kind === "tar.xz") return { command: "tar", args: tarArgs("-xJf", archivePath, parentDir) };
  if (kind === "tar.zst") return { command: "tar", args: ["--zstd", "-xf", archivePath, "-C", parentDir] };
  if (kind === "zip") {
    if (platform === "win32") {
      return { command: "tar", args: ["-xf", archivePath, "-C", parentDir] };
    }
    return {
      command: "unzip",
      args: ["-qo", archivePath, "-d", parentDir],
      fallback: { command: "tar", args: ["-xf", archivePath, "-C", parentDir] },
    };
  }

  const outputPath = path.join(parentDir, path.basename(stripCompressionSuffix(archivePath.replace(/\\/g, "/"), kind)));
  if (kind === "gz") return { builtin: "gunzip", archivePath, stdoutFile: outputPath };
  if (kind === "bz2") return { command: "bzip2", args: ["-dc", archivePath], stdoutFile: outputPath };
  if (kind === "xz") return { command: "xz", args: ["-dc", archivePath], stdoutFile: outputPath };
  throw new Error(`Unsupported archive type: ${kind}`);
}

function isMissingBinaryError(error) {
  const code = error?.code;
  return code === "ENOENT" || code === 127 || code === "127";
}

async function allocateLocalStagingFile(destFile) {
  for (let i = 0; i < 32; i += 1) {
    const stagingFile = `${destFile}.netcatty-extract.${crypto.randomBytes(6).toString("hex")}`;
    try {
      const handle = await fs.promises.open(stagingFile, "wx");
      await handle.close();
      return stagingFile;
    } catch (error) {
      if (error?.code !== "EEXIST") throw error;
    }
  }
  throw new Error("Could not allocate extraction staging file");
}

async function replaceLocalFile(stagingFile, destFile) {
  try {
    const destStat = await fs.promises.lstat(destFile);
    if (destStat.isDirectory()) {
      throw new Error("Extraction target is a directory");
    }
  } catch (error) {
    if (error?.code !== "ENOENT") throw error;
  }
  try {
    await fs.promises.rename(stagingFile, destFile);
  } catch (error) {
    if (error?.code === "EEXIST" || error?.code === "EPERM") {
      const backupFile = `${destFile}.netcatty-backup.${crypto.randomBytes(6).toString("hex")}`;
      await fs.promises.rename(destFile, backupFile);
      try {
        await fs.promises.rename(stagingFile, destFile);
      } catch (publishError) {
        try {
          await fs.promises.rename(backupFile, destFile);
        } catch {
          /* keep the backup file if restore also fails */
        }
        throw publishError;
      }
      await fs.promises.unlink(backupFile).catch(() => {});
      return;
    }
    try {
      await fs.promises.copyFile(stagingFile, destFile);
    } finally {
      await fs.promises.unlink(stagingFile).catch(() => {});
    }
  }
}

/** Move the finished file into place, but never over a file that is already there. */
async function publishNewLocalFile(stagingFile, destFile) {
  try {
    try {
      await fs.promises.link(stagingFile, destFile);
    } catch (error) {
      if (error?.code === "EEXIST") throw error;
      // Some file systems have no hard links.
      await fs.promises.copyFile(stagingFile, destFile, fs.constants.COPYFILE_EXCL);
    }
  } catch (error) {
    if (error?.code !== "EEXIST") throw error;
    throw Object.assign(new Error(EXTRACT_CONFLICT.error), { extractConflict: true });
  }
  await fs.promises.unlink(stagingFile).catch(() => {});
}

function publishLocalFile(stagingFile, destFile, overwrite) {
  return overwrite ? replaceLocalFile(stagingFile, destFile) : publishNewLocalFile(stagingFile, destFile);
}

function collectBoundedStderr(stream) {
  let stderr = "";
  stream.on("data", (chunk) => {
    if (stderr.length >= EXTRACT_MAX_OUTPUT_BYTES) return;
    stderr += String(chunk);
    if (stderr.length > EXTRACT_MAX_OUTPUT_BYTES) {
      stderr = stderr.slice(0, EXTRACT_MAX_OUTPUT_BYTES);
    }
  });
  return () => stderr;
}

async function gunzipLocalFile(archivePath, stdoutFile, timeoutMs, overwrite) {
  const stagingFile = await allocateLocalStagingFile(stdoutFile);
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  timer.unref?.();
  try {
    await pipeline(
      fs.createReadStream(archivePath),
      zlib.createGunzip(),
      fs.createWriteStream(stagingFile),
      { signal: ac.signal },
    );
    await publishLocalFile(stagingFile, stdoutFile, overwrite);
  } catch (error) {
    await fs.promises.unlink(stagingFile).catch(() => {});
    if (error?.extractConflict) throw error;
    if (error?.name === "AbortError") {
      throw new Error(`Local extraction timed out after ${timeoutMs} ms`);
    }
    const detail = error?.message ? `: ${error.message}` : "";
    throw new Error(`Local extraction failed${detail}`);
  } finally {
    clearTimeout(timer);
  }
}

async function pipeCommandToFile(command, args, stdoutFile, timeoutMs, overwrite) {
  const stagingFile = await allocateLocalStagingFile(stdoutFile);
  await new Promise((resolve, reject) => {
    const child = spawn(command, args, { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    const out = fs.createWriteStream(stagingFile);
    const readStderr = collectBoundedStderr(child.stderr);
    let settled = false;
    const timer = setTimeout(() => {
      finish(new Error(`Local extraction timed out after ${timeoutMs} ms`));
      try { child.kill("SIGKILL"); } catch { /* ignore */ }
    }, timeoutMs);
    timer.unref?.();
    const finish = (error) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      try { out.destroy(); } catch { /* ignore */ }
      if (error) {
        fs.promises.unlink(stagingFile).catch(() => {});
        reject(error);
        return;
      }
      resolve();
    };
    child.stdout.pipe(out);
    out.on("error", (error) => finish(error));
    child.on("error", (error) => finish(error));
    child.on("close", (code) => {
      if (code === 0) {
        out.end(() => finish(null));
        return;
      }
      const stderr = readStderr();
      finish(new Error(
        `Local extraction failed (code ${code})${stderr ? `: ${stderr.trim()}` : ""}`,
      ));
    });
  });
  try {
    await publishLocalFile(stagingFile, stdoutFile, overwrite);
  } catch (error) {
    await fs.promises.unlink(stagingFile).catch(() => {});
    throw error;
  }
}

function runSpawnedExtract(command, args, timeoutMs) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    const readStderr = collectBoundedStderr(child.stderr);
    let settled = false;
    const timer = setTimeout(() => {
      finish(new Error(`Local extraction timed out after ${timeoutMs} ms`));
      try { child.kill("SIGKILL"); } catch { /* ignore */ }
    }, timeoutMs);
    timer.unref?.();
    const finish = (error) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (error) reject(error);
      else resolve();
    };
    child.stdout.on("data", () => {});
    child.on("error", (error) => finish(error));
    child.on("close", (code) => {
      if (code === 0) {
        finish(null);
        return;
      }
      const stderr = readStderr();
      finish(new Error(
        `Local extraction failed (code ${code})${stderr ? `: ${stderr.trim()}` : ""}`,
      ));
    });
  });
}

async function runLocalExtractCommand(command, args, stdoutFile, timeoutMs, overwrite) {
  if (stdoutFile) {
    await pipeCommandToFile(command, args, stdoutFile, timeoutMs, overwrite);
    return;
  }
  await runSpawnedExtract(command, args, timeoutMs);
}

async function executeLocalExtractPlan(plan, { timeoutMs = EXTRACT_MAX_TIMEOUT_MS, overwrite = true } = {}) {
  if (plan.builtin === "gunzip") {
    await gunzipLocalFile(plan.archivePath, plan.stdoutFile, timeoutMs, overwrite);
    return;
  }
  try {
    await runLocalExtractCommand(plan.command, plan.args, plan.stdoutFile, timeoutMs, overwrite);
  } catch (error) {
    if (plan.fallback && isMissingBinaryError(error)) {
      await runLocalExtractCommand(
        plan.fallback.command,
        plan.fallback.args,
        plan.fallback.stdoutFile,
        timeoutMs,
        overwrite,
      );
      return;
    }
    throw error;
  }
}

/** Same rules as buildExtractToCommand: true when files are already there. */
async function hasLocalExtractConflict(plan, targetDir) {
  if (plan.stdoutFile) {
    return fs.promises.lstat(plan.stdoutFile).then(() => true, (error) => {
      if (error?.code === "ENOENT") return false;
      throw error;
    });
  }
  return fs.promises.readdir(targetDir).then((entries) => entries.length > 0, (error) => {
    if (error?.code === "ENOENT") return false;
    throw error;
  });
}

async function extractLocalArchiveFile(archivePath, { targetDir, overwrite = false } = {}) {
  if (typeof archivePath !== "string" || !archivePath) {
    throw new Error("Archive path is required");
  }
  const stat = await fs.promises.stat(archivePath);
  if (stat.isDirectory()) {
    throw new Error("Cannot extract a directory");
  }
  if (targetDir !== undefined && (typeof targetDir !== "string" || !path.isAbsolute(targetDir))) {
    throw new Error("Extraction folder must be an absolute path");
  }
  const plan = buildLocalExtractPlan(archivePath, process.platform, targetDir);
  if (targetDir !== undefined) {
    if (!overwrite && await hasLocalExtractConflict(plan, targetDir)) return { ...EXTRACT_CONFLICT };
    await fs.promises.mkdir(targetDir, { recursive: true });
  }
  try {
    await executeLocalExtractPlan(plan, {
      timeoutMs: computeExtractTimeoutMs(stat.size),
      // "Extract here" has no prompt and always replaces.
      overwrite: targetDir === undefined || overwrite,
    });
  } catch (error) {
    if (error?.extractConflict) return { ...EXTRACT_CONFLICT };
    throw error;
  }
  return { success: true };
}

module.exports = {
  ARCHIVE_KINDS,
  EXTRACT_OPEN_TIMEOUT_MS,
  EXTRACT_MAX_TIMEOUT_MS,
  EXTRACT_MAX_OUTPUT_BYTES,
  getArchiveKind,
  isExtractableArchive,
  posixParentDir,
  stripCompressionSuffix,
  computeExtractTimeoutMs,
  buildExtractCommand,
  buildExtractToCommand,
  parseExtractToResult,
  buildLocalExtractPlan,
  executeLocalExtractPlan,
  extractLocalArchiveFile,
};
