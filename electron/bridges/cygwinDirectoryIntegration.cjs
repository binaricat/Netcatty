const fs = require('node:fs');
const path = require('node:path');
const { execFile } = require('node:child_process');
const { promisify, TextDecoder } = require('node:util');
const { isDiscoveredCygwin } = require('../../lib/localShell.cjs');
const { createSessionPosixDirectoryReader, isPosixDirectoryPath } = require('./sessionPosixDirectoryReader.cjs');

const run = promisify(execFile);
const argsAllowed = new Set(['--login', '-l', '-i', '--noprofile', '--norc']);
const isCygwinPath = value => isPosixDirectoryPath(value) && !value.startsWith('//');

function findIdleCygwinBash(stdout, windowsPid) {
  const rows = stdout.split(/\r?\n/).flatMap(line => {
    const match = /^\s*([SIO]?)\s*([1-9]\d*)\s+(\d+)\s+\d+\s+(\d+)\s+(\S+)\s+\d+\s+\S+\s+(.+)$/.exec(line);
    return match ? [match.slice(1)] : [];
  });
  const matches = rows.filter(([, , , winpid]) => winpid === String(windowsPid));
  if (matches.length !== 1) return null;
  const [status, pid, , , tty, executable] = matches[0];
  if (status || executable !== '/usr/bin/bash' && executable !== '/bin/bash') return null;
  if (rows.some(([, other, parent, , otherTty]) => other !== pid
    && (parent === pid || (tty !== '?' && tty === otherTty)))) return null;
  return pid;
}

// The path crosses the Windows argv boundary as escaped UTF-8 bytes. Bash
// receives a fixed program, and the decoded path is used only as quoted data.

async function probeDirectory(shell, ps, directoryScript, env, windowsPid, operation, target, signal) {
  const options = { encoding: 'buffer', windowsHide: true, timeout: 2000, maxBuffer: 512 * 1024, signal, env };
  const readPid = async () => findIdleCygwinBash((await run(ps, ['-e', '-l'], options)).stdout.toString('utf8'), windowsPid);
  const pid = await readPid();
  if (!pid) return { error: 'unavailable' };
  const escaped = Array.from(Buffer.from(target, 'utf8'), byte => `\\x${byte.toString(16).padStart(2, '0')}`).join('');
  try {
    const { stdout } = await run(shell, ['--noprofile', '--norc', '-p', '-c', directoryScript, 'netcatty-directory',
      pid, operation, escaped || '-'], options);
    if (operation !== 'cwd' && await readPid() !== pid) return { error: 'unavailable' };
    const fields = new TextDecoder('utf-8', { fatal: true }).decode(stdout).split('\0');
    const [started, cwd, ...entries] = fields.slice(0, -1);
    const result = { identity: `${pid}:${started}`, cwd };
    if (operation === 'list') return { ...result, files: entries.map(name => ({ name, type: 'directory' })) };
    if (operation === 'realpath') return { ...result, path: entries[0] };
    return result;
  } catch (error) {
    if (error.code === 3) return { error: 'unavailable' };
    if (error.code === 5) return { error: 'accessDenied' };
    throw error;
  }
}

function prepareCygwinDirectoryIntegration(shell, args, env, discoveredCommand) {
  if (process.platform !== 'win32' || !isDiscoveredCygwin(shell, discoveredCommand)
    || !args.every(arg => argsAllowed.has(arg))) return null;
  const bin = path.win32.dirname(shell);
  const ps = path.win32.join(bin, 'ps.exe');
  if (!fs.existsSync(path.win32.join(bin, 'cygwin1.dll')) || !fs.existsSync(ps)) return null;
  let directoryScript;
  try { directoryScript = fs.readFileSync(path.join(__dirname, 'shellIntegration', 'directory-cygwin.sh'), 'utf8'); }
  catch { return null; }
  let windowsPid;
  const reader = createSessionPosixDirectoryReader('cygwin', (operation, _identity, target, signal) => {
    if (!Number.isSafeInteger(windowsPid) || windowsPid <= 0) return { error: 'unavailable' };
    return probeDirectory(shell, ps, directoryScript, env, windowsPid, operation, target, signal);
  }, isCygwinPath);
  reader.setProcessId = pid => { windowsPid = pid; reader.invalidate(); };
  return { reader, cleanup: reader.close };
}

module.exports = { prepareCygwinDirectoryIntegration };
