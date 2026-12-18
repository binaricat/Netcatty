const fsPromises = require("node:fs/promises");
const path = require("node:path");

const phases = new Set(["provider-sync", "prepare", "no-input", "model", "response", "apply"]);
const finishReasons = new Set(["stop", "length", "content-filter", "tool-calls", "error", "other", "unknown"]);
const skipReasons = new Set(["missing", "changed", "cancelled", "noModel", "empty", "busy", "protected"]);
const failReasons = new Set(["rateLimited", "timedOut", "authentication", "emptyResponse", "requestFailed"]);
const isInt = (value, min, max) => Number.isInteger(value) && value >= min && value <= max;
const isDuration = (value) => isInt(value, 0, 604_800_000);

// Only this allowlist crosses the renderer-to-disk boundary. No paths,
// conversation data, raw SDK reasons, or arbitrary errors are persisted.
function sanitize(value) {
  if (!value || typeof value.batchId !== "string"
    || !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(value.batchId)) return null;
  const { batchId, event, total, durationMs, concurrency, index, active, state, reason,
    phase, finishReason, hasVisibleText, usableTitle, statusCode, attempt, maxOutputTokens,
    estimatedInputTokens, inputTokens, prepareMs, modelMs } = value;
  const base = { batchId, event };
  if (event === "batch-start") {
    return isInt(total, 1, 100_000) && isInt(concurrency, 1, Math.min(total, 2))
      ? { ...base, total, concurrency } : null;
  }
  if (event === "batch-end") {
    return isInt(total, 1, 100_000) && isDuration(durationMs) ? { ...base, total, durationMs } : null;
  }
  if (!isInt(index, 1, 100_000) || !isInt(active, 0, 2)) return null;
  if (event === "item-start") return active > 0 ? { ...base, index, active } : null;
  if (event !== "item-result" || !isDuration(durationMs)) return null;
  if (state === "skipped" ? !skipReasons.has(reason) : state === "failed" ? !failReasons.has(reason)
    : state !== "updated" && state !== "unchanged") return null;
  return {
    ...base, index, active, durationMs, state,
    ...(state === "skipped" || state === "failed" ? { reason } : {}),
    ...(isInt(statusCode, 400, 599) ? { statusCode } : {}),
    ...(phases.has(phase) ? { phase } : {}),
    ...(finishReasons.has(finishReason) ? { finishReason } : {}),
    ...(typeof hasVisibleText === "boolean" ? { hasVisibleText } : {}),
    ...(typeof usableTitle === "boolean" ? { usableTitle } : {}),
    ...(isInt(attempt, 1, 2) ? { attempt } : {}),
    ...(isInt(maxOutputTokens, 1, 100_000) ? { maxOutputTokens } : {}),
    ...(isInt(estimatedInputTokens, 1, 100_000) ? { estimatedInputTokens } : {}),
    ...(isInt(inputTokens, 0, 1_000_000) ? { inputTokens } : {}),
    ...(isDuration(prepareMs) ? { prepareMs } : {}),
    ...(isDuration(modelMs) ? { modelMs } : {}),
  };
}

function createTitleDiagnosticsWriter(getUserData, { fs = fsPromises, maxBytes = 256 * 1024 } = {}) {
  let tail = Promise.resolve();
  let pending = 0;
  return async (value) => {
    const event = sanitize(value);
    if (!event || pending >= 512) return false;
    const line = JSON.stringify({ at: new Date().toISOString(), ...event }) + "\n";
    const bytes = Buffer.byteLength(line);
    if (bytes > maxBytes) return false;
    pending++;
    const write = tail.then(async () => {
      const dir = path.join(getUserData(), "diagnostics");
      const file = path.join(dir, "ai-title-regeneration.jsonl");
      await fs.mkdir(dir, { recursive: true });
      const size = await fs.stat(file).then(stat => stat.size, error => {
        if (error.code === "ENOENT") return 0;
        throw error;
      });
      if (size + bytes > maxBytes) await fs.rename(file, file + ".1");
      await fs.appendFile(file, line, "utf8");
      return true;
    }).catch(() => false).finally(() => { pending--; });
    tail = write;
    return write;
  };
}

module.exports = { createTitleDiagnosticsWriter };
