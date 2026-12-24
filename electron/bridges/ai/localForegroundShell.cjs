"use strict";

const { readFileSync } = require("node:fs");
const path = require("node:path");

const SHELL_NAMES = new Set(["sh", "bash", "zsh", "dash", "ash", "ksh", "mksh", "fish", "csh", "tcsh"]);

function parseProcStat(text) {
  // comm may itself contain spaces or parentheses. Fields after its final ')'
  // start at field 3 (state); tpgid is field 8.
  const end = text.lastIndexOf(")");
  const start = text.indexOf("(");
  if (start < 0 || end <= start) return null;
  const fields = text.slice(end + 1).trim().split(/\s+/);
  const tpgid = Number(fields[5]);
  return Number.isSafeInteger(tpgid) && tpgid > 0
    ? { tpgid, comm: text.slice(start + 1, end) } : null;
}

function inspectLocalForegroundShell(pid, { platform = process.platform, readFile = readFileSync } = {}) {
  if (platform !== "linux" || !Number.isSafeInteger(pid) || pid <= 0) return null;
  try {
    const root = parseProcStat(readFile(`/proc/${pid}/stat`, "utf8"));
    if (!root) return null;
    const foreground = parseProcStat(readFile(`/proc/${root.tpgid}/stat`, "utf8"));
    if (!foreground || foreground.tpgid !== root.tpgid) return null;
    const comm = foreground.comm.replace(/^-/, "");
    let isInteractiveShell = false;
    if (SHELL_NAMES.has(comm)) {
      const argv = readFile(`/proc/${root.tpgid}/cmdline`, "utf8").split("\0");
      if (argv.at(-1) === "") argv.pop();
      // A shell executing a command or script is not evidence of an idle
      // interactive shell. Accept only option-only invocations, excluding -c.
      isInteractiveShell = argv.length > 0
        && path.posix.basename(argv[0]).replace(/^-/, "") === comm
        && argv.slice(1).every(arg => arg.startsWith("-") && arg !== "-"
          && !/^-[^-]*c/.test(arg) && !/^--command(?:=|$)/.test(arg));
      if (isInteractiveShell) {
        // Forked subshells inherit argv but reset ignored job-control signals.
        const status = readFile(`/proc/${root.tpgid}/status`, "utf8");
        const sigIgn = /^SigIgn:[ \t]*([0-9a-fA-F]+)[ \t]*$/m.exec(status);
        const jobControlMask = 0x380000n; // SIGTSTP, SIGTTIN, SIGTTOU
        isInteractiveShell = !!sigIgn && (BigInt(`0x${sigIgn[1]}`) & jobControlMask) === jobControlMask;
      }
    }
    // Do not reconcile across a foreground handoff during the inspection.
    const current = parseProcStat(readFile(`/proc/${pid}/stat`, "utf8"));
    return current?.tpgid === root.tpgid ? { tpgid: root.tpgid, comm, isInteractiveShell } : null;
  } catch {
    // A process can exit, or /proc can be restricted (e.g. root's cmdline).
    return null;
  }
}

module.exports = { inspectLocalForegroundShell };
