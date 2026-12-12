const fs = require('node:fs');
const path = require('node:path');
const { randomBytes } = require('node:crypto');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');

const { createSessionPosixDirectoryReader } = require('./sessionPosixDirectoryReader.cjs');

const run = promisify(execFile);
const marker = 'NETCATTY_WSL_DIRECTORY_SESSION';

function getWslDirectoryArgs(args, discovered) {
  // A named distro is required so the helper cannot follow a changed default.
  if (!['-d', '--distribution'].includes(args[0]) || args[1] !== discovered || !discovered) return null;
  const target = ['--distribution', discovered];
  for (let index = 2; index < args.length; index += 2) {
    const option = args[index];
    const value = args[index + 1];
    if (option === '--cd' && value && !value.startsWith('-')) continue;
    if (['-u', '--user'].includes(option) && /^[a-z_][a-z0-9_.-]*\$?$/i.test(value ?? '')
      && !target.includes('--user')) {
      target.push('--user', value);
    } else return null;
  }
  return target;
}

function createWslDirectoryReader(probe) {
  return createSessionPosixDirectoryReader('wsl', probe);
}

function prepareWslDirectoryIntegration(shell, args, env, discovered) {
  if (process.platform !== 'win32' || !discovered || shell.toLowerCase() !== discovered.command.toLowerCase()) return null;
  const target = getWslDirectoryArgs(args, discovered.args?.[1]);
  if (!target) return null;
  let script;
  try { script = fs.readFileSync(path.join(__dirname, 'shellIntegration', 'directory-wsl.py'), 'utf8'); }
  catch { return null; }
  const nonce = randomBytes(24).toString('hex');
  const wslEnvKey = Object.keys(env).find(key => key.toUpperCase() === 'WSLENV') || 'WSLENV';
  const forwarded = (env[wslEnvKey] || '').split(':').filter(entry => entry && entry.split('/')[0] !== marker);
  const reader = createWslDirectoryReader(async (operation, identity, targetPath, signal) => {
    // Encode the path as data. Only the fixed Python program is executable.
    const encoded = Buffer.from(targetPath, 'utf8').toString('base64');
    const { stdout } = await run(shell, [...target, '--cd', '/', '--exec', '/usr/bin/python3', '-I', '-c',
      script, operation, nonce, identity, encoded], { encoding: 'utf8', windowsHide: true,
      timeout: 2500, maxBuffer: 512 * 1024, signal, env });
    return JSON.parse(stdout);
  });
  return { reader, env: { [wslEnvKey]: [...forwarded, `${marker}/u`].join(':'), [marker]: nonce }, cleanup: reader.close };
}

module.exports = { prepareWslDirectoryIntegration, createWslDirectoryReader, getWslDirectoryArgs };
