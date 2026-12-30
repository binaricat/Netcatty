"use strict";
const path = require('node:path'),
  fs = require('node:fs'),
  os = require('node:os'),
  assert = require('node:assert/strict');
const cp = require('node:child_process');
const {
  once
} = require('node:events');
const delay = ms => new Promise(r => setTimeout(r, ms));
if (!process.argv[2] || process.argv.length > 4) {
  throw Error("Usage: node scripts/test-lab/session-log-live-pty.cjs ELECTRON_SOURCE [DOMAIN_TEST_BINARY]");
}
const source = path.resolve(process.argv[2]);
function domainTestBinary() {
  const repo = path.resolve(__dirname, '../..');
  const args = ['test', '--locked', '-p', 'netcatty-domain', '--lib', '--no-run', '--message-format=json-render-diagnostics'];
  const events = cp.execFileSync('cargo', args, {
    cwd: repo,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit']
  });
  const binary = events.trim().split('\n').map(x => JSON.parse(x)).find(x => x.target?.name === 'netcatty_domain' && x.executable)?.executable;
  if (!binary) throw Error('Cargo did not produce a netcatty-domain test binary');
  return binary;
}
const binary = process.argv[3] ? path.resolve(process.argv[3]) : domainTestBinary();
const manager = require(path.join(source, 'electron/bridges/sessionLogStreamManager.cjs')),
  pty = require(path.join(source, 'node_modules/node-pty'));
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'netcatty-log-live-'));
const native = cp.spawn(binary, ['--ignored', '--exact', 'session_log::live::tests::record_reference_pty', '--nocapture'], {
  env: {
    ...process.env,
    NETCATTY_OWNED_LOG_TEST_DIR: root
  }
});
const done = once(native, 'exit');
native.stdin.on('error', () => {});
let nativeOutput = '';
native.stdout.on('data', b => nativeOutput += b);
native.stderr.on('data', b => nativeOutput += b);
const submit = (...v) => native.stdin.write(JSON.stringify(v) + '\n');
const child = pty.spawn('/bin/bash', ['--noprofile', '--norc', '-i'], {
  cwd: root,
  cols: 150,
  rows: 25,
  env: {
    ...process.env,
    TERM: 'dumb',
    PS1: 'NETCATTY_VERIFIED$ ',
    HISTFILE: '/dev/null'
  }
});
const cfg = [['log', 'raw'], ['txt', 'txt'], ['html', 'html']];
let output = '',
  enabled = false,
  time = 1700000000000;
child.onData(s => {
  output += s;
  if (enabled) {
    time += 113;
    submit('output', s, time);
    for (const [k] of cfg) manager.appendData(k, s);
  }
});
async function wait(label, f) {
  let d = Date.now() + 6000;
  do {
    if (f()) return;
    await delay(15);
  } while (Date.now() < d);
  throw Error(label);
}
async function cmd(s) {
  output = '';
  child.write(s + '\r');
  await wait('shell prompt', () => output.endsWith('NETCATTY_VERIFIED$ '));
}
async function run() {
  await wait('writer ready', () => nativeOutput.includes('SESSION_LOG_READY'));
  await wait('shell ready', () => output.endsWith('NETCATTY_VERIFIED$ '));
  await cmd("sudo () { printf '%s' \"$2\"; IFS= read -rs value; printf '\\nSAFE_DONE\\n'; }");
  const tokens = cfg.map(([ext, format]) => manager.startStreamToFile(ext, {
    filePath: path.join(root, 'stock.' + ext),
    format,
    hostLabel: '<probe>',
    startTime: time,
    timestampsEnabled: true,
    timestampProvider: () => time
  }).token);
  enabled = true;
  const command = ": private_α_value; printf '\\033[31m界<&>\\033[0m\\n'";
  submit('mask', command, ': [protected]');
  for (const [k] of cfg) manager.registerProgrammaticCommandLogRewrite(k, {
    sentCommand: command,
    displayCommand: ': [protected]'
  });
  await cmd(command);
  const marker = '__NETCATTY_SUDO_live1__',
    prepared = "sudo -p '[sudo] password for %p: " + marker + "' fixture";
  submit('sudo', prepared);
  for (const [k] of cfg) manager.registerSudoAutofillInput(k, prepared);
  output = '';
  child.write(prepared + '\r');
  await wait('no-echo input', () => output.endsWith(marker));
  child.write('synthetic_secret_never_echoed\r');
  await wait('confirmed prompt', () => output.endsWith('NETCATTY_VERIFIED$ '));
  await cmd("printf 'AUTO-XONE\\033[4D\\033[P\\nabc\\033[2D\\033[2@!\\n'");
  await cmd("printf 'A界B\\033[3D\\033[2X\\033[2aZ\\n'");
  await cmd("printf 'UI_PERIODIC_MARK\\n'");
  // No explicit snapshot/stop until this content physically appears through the periodic flush.
  await wait('three live files updated by timer', () => cfg.every(([k]) => fs.readFileSync(path.join(root, 'native.' + k), 'utf8').includes('UI_PERIODIC_MARK')));
  enabled = false;
  native.stdin.end();
  assert.equal((await done)[0], 0, nativeOutput);
  for (const [i, [k]] of cfg.entries()) {
    await manager.stopStream(k, tokens[i]);
    const read = p => {
      const s = fs.readFileSync(path.join(root, p + '.' + k), 'utf8');
      return k === 'html' ? s.split('<div class="content">')[1].split('</div>\n</body>')[0] : s;
    };
    assert.equal(read('native'), read('stock'), k);
    assert(!read('native').includes('synthetic_secret_never_echoed'));
    assert(!read('native').includes('private_α_value'));
  }
  assert(fs.readFileSync(path.join(root, 'native.html'), 'utf8').includes('&lt;probe&gt;'));
  console.log('Real Bash PTY: 3 live files updated before stop and matched official bytes/content after finalization; no-echo input, protected command, sudo marker, CJK/color/HTML, timestamped rows checked.');
}
run().catch(e => {
  console.error(e);
  process.exitCode = 1;
}).finally(async () => {
  enabled = false;
  child.kill();
  native.kill();
  await manager.cleanupAll();
  fs.rmSync(root, {
    recursive: true,
    force: true
  });
});
