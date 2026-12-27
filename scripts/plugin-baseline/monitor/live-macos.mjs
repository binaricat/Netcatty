// Disposable loopback SSH. Execute only pinned local health checks and pinned
// collectors from Monitor 0.2.6, never the text supplied by the SSH client.
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createServer } from 'node:http';
import {
  appendFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync,
  readFileSync, rmSync, writeFileSync,
} from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { promisify } from 'node:util';
import { collectorsFor } from './collector-fixture.mjs';

const [sdk, packages, binary] = process.argv.slice(2);
assert.equal(process.platform, 'darwin');
assert(sdk && packages && binary);
const host = createRequire(resolve(sdk, 'package.json'));
const { Server, utils } = host('ssh2');
const primary = [...collectorsFor(host, packages)].find(([, kind]) => kind === 'primary')[0];
assert.equal(createHash('sha256').update(primary).digest('hex'),
  '7aeb2461119fe8c493b8f82f20ea79d7da71947fe294fa98d153bbc7ba1dfee0');
const root = mkdtempSync(resolve(tmpdir(), 'gpui-darwin-'));
const home = resolve(root, 'home');
const audit = resolve(root, 'audit');
const log = event => appendFileSync(resolve(audit, 'events'), event + '\n');
const offline = () => existsSync(resolve(root, 'offline'));
const clients = new Set();
const authenticated = new Set();
const pending = new Set();
let server;
let success = 0;
let outages = 0;
let failures = 0;
const gates = ['slow', 'timeout', 'retry'];
const started = new Set();

function key(name) {
  const file = resolve(root, name);
  execFileSync('/usr/bin/ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'temporary', '-f', file]);
  return utils.parseKey(readFileSync(file + '.pub'));
}

// Pin templates before inserting the kernel-assigned port or the unique
// alphanumeric process label. Neither value comes from the SSH client.
const { buildHealthCheckCommand } = host('tsx/cjs/api').require(
  resolve(packages, 'monitor/src/domain/healthChecks.ts'), import.meta.filename,
);
const checks = new Map();
const logMode = process.env.NETCATTY_MONITOR_DARWIN_LOGS;
let darwinLogs;
const outcomes = [];
let tcpChecks = 0;
const workerLabel = 'gpui' + randomBytes(6).toString('hex');
const processChecks = [];
let worker;
async function startWorker() {
  assert(!worker);
  worker = spawn('/bin/sleep', ['180'], { argv0: workerLabel, stdio: 'ignore' });
  await once(worker, 'spawn');
  const pid = execFileSync('/usr/bin/pgrep', ['-f', '--', workerLabel], { encoding: 'utf8' });
  assert.equal(pid.trim(), String(worker.pid));
}
async function stopWorker() {
  if (!worker) return;
  if (worker.exitCode === null && worker.signalCode === null) {
    const stopped = once(worker, 'close');
    worker.kill('SIGTERM');
    await stopped;
  }
  worker = undefined;
}
const local = createServer((req, res) => {
  assert.equal(req.method, 'GET');
  assert.equal(req.url, '/ready');
  const code = outcomes.length === 0 ? 503 : 204;
  outcomes.push(code);
  res.writeHead(code, { Connection: 'close' });
  res.end();
});
function allowCheck(kind, target, digest) {
  const template = buildHealthCheckCommand({ name: 'check', kind, target, port: 12345 }, 'macos');
  assert.equal(createHash('sha256').update(template).digest('hex'), digest);
  const command = kind === 'process'
    ? template.replaceAll('puiworker479', workerLabel.slice(1))
    : template.replaceAll('12345', String(local.address().port));
  checks.set(command, { kind, command });
}

// An explicit opt-in exercises the real Darwin process collector. Only a row
// belonging to this fixture may cross the SSH boundary, even on failure.
const liveProcess = process.env.NETCATTY_MONITOR_LIVE_PROCESS === '1';
const beforeSignal = existsSync(resolve(packages, 'monitor/src/domain/processSelection.ts'))
  ? ['listed', 'listed', 'listed'] : ['listed', 'listed'];
const transitions = [];
let childProcess;
const childCode = 'alarm 45; while(1){for(1..1500000){} select undef,undef,undef,.08}';
function enableProcessTest() {
  const { buildProcessesCommand } = host('tsx/cjs/api').require(
    resolve(packages, 'monitor/src/domain/collectors.ts'), import.meta.filename,
  );
  const command = buildProcessesCommand(150, 'macos');
  assert.equal(createHash('sha256').update(command).digest('hex'),
    '29d2cda6c176924f49c9c145a739a9663d02db335875008213aac2c6bd0bb3c2');
  checks.set(command, { kind: 'list', command });
  writeFileSync(resolve(root, 'live-process'), '');
}

async function processReply(check) {
  if (!childProcess) {
    assert.equal(check.kind, 'list');
    // A sleeping process alone need not be in the top 150. Do a little
    // work between sleeps and cap the lifetime even if the harness dies.
    childProcess = spawn('/usr/bin/perl', ['-e', childCode], { cwd: home, stdio: 'ignore', env: {} });
    await once(childProcess, 'spawn');
    assert(childProcess.pid > 1);
    await sleep(400);
  }
  const pid = String(childProcess.pid);
  const signal = 'kill -s SIGTERM ' + pid;
  if (check.kind === 'terminate') {
    const approval = resolve(root, 'terminate-child');
    assert.equal(readFileSync(approval, 'utf8'), pid);
    assert.deepEqual(transitions, beforeSignal);
    rmSync(approval);
    checks.delete(signal);
    const exit = once(childProcess, 'exit', { signal: AbortSignal.timeout(3000) });
    assert(childProcess.kill('SIGTERM'));
    assert.deepEqual(await exit, [null, 'SIGTERM']);
    transitions.push('SIGTERM');
    return '';
  }
  const { stdout } = await promisify(execFile)('/bin/sh', ['-c', check.command], {
    cwd: home, timeout: 5000, maxBuffer: 4 * 1024 * 1024,
    env: { HOME: home, TMPDIR: home, PATH: '/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL: 'C' },
  });
  const row = stdout.split('\n').find(line => line.trimStart().startsWith(pid + ' '));
  if (childProcess.signalCode === 'SIGTERM') {
    assert(!row);
    transitions.push('absent');
    return '';
  }
  assert(row && row.endsWith('/usr/bin/perl -e ' + childCode));
  assert.equal(childProcess.exitCode, null);
  assert.equal(childProcess.signalCode, null);
  writeFileSync(resolve(root, 'process-row'), pid + '\n/usr/bin/perl -e ' + childCode);
  transitions.push('listed');
  if (transitions.length === 2) {
    checks.set(signal, { kind: 'terminate' });
    writeFileSync(resolve(root, 'child-still-live'), '');
  }
  return row.trim().replace(/^(\d+\s+)\S+/, '$1fixtureuser') + '\n';
}

async function runCheck(channel, check) {
  channel.on('error', () => channel.destroy());
  channel.resume();
  if (check.kind === 'services' || check.kind === 'unified') {
    const reply = await darwinLogs.read(check);
    channel.write(reply);
    channel.exit(0);
    channel.end();
    return;
  }
  if (check.kind === 'list' || check.kind === 'terminate') {
    const reply = await processReply(check);
    log(check.kind);
    if (reply) channel.write(reply);
    channel.exit(0);
    channel.end();
    return;
  }
  const { stdout } = await promisify(execFile)('/bin/sh', ['-c', check.command], {
    cwd: home, timeout: 8000, maxBuffer: 1024,
    env: { HOME: home, TMPDIR: home, PATH: '/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL: 'C' },
  });
  if (check.kind === 'process') {
    assert.equal(stdout.trim(), worker ? 'PROC:UP:1' : 'PROC:DOWN:0');
    processChecks.push(stdout.trim());
    // Complete each transition before the window can start another round.
    if (processChecks.length === 1) await stopWorker();
    if (processChecks.length === 2) await startWorker();
  } else if (check.kind === 'tcp') {
    assert.equal(stdout.trim(), 'TCP:OPEN');
    tcpChecks++;
  } else {
    assert(stdout.startsWith('HTTP:' + outcomes.at(-1) + ' '));
  }
  log(check.kind);
  channel.write(stdout);
  channel.exit(0);
  channel.end();
}

const startupProbes = new Set([
  '1d6453a03daa4aaec80b78b8e40e151fb9b02fee21c277724099d1a306a6962e',
  '39a7553221d1ab8644e75216467eb39a270ba5f02dd1899157aca7ee8b40c938',
]);
const card = process.env.NETCATTY_MONITOR_CARD_CHECKS;
if (card) assert(['1', 'terminal', 'sftp'].includes(card));
let sessions = 0;
let verified = false;

// Implement only a fixed echo and a virtual directory. Never run input or open local files.
function cardSession(session) {
  const track = channel => {
    console.log('Authenticated transports at session start', authenticated.size);
    sessions++;
    channel.on('error', () => channel.destroy());
    channel.once('close', () => log('session-closed'));
    return channel;
  };
  if (card === 'terminal') {
    session.on('pty', accept => accept?.());
    session.on('shell', open => {
      const channel = track(open());
      let pending = '';
      channel.on('data', data => {
        pending = (pending + data.toString('ascii')).slice(-128);
        if (!verified && pending.includes('monitor-reconnected')) {
          verified = true;
          channel.write('reply-monitor-reconnected\r\n');
        }
      });
      channel.write('fixture-ready\r\n');
    });
  }
  if (card === 'sftp') session.on('sftp', open => {
    const stream = track(open());
    const directory = { mode: 0o40755, size: 0, uid: 1000, gid: 1000, atime: 1, mtime: 1 };
    const handle = Buffer.from('dir');
    const valid = path => ['.', '/', '/fixture', '/fixture/'].includes(path);
    stream.on('REALPATH', (id, path) => valid(path)
      ? stream.name(id, [{ filename: '/fixture', longname: '/fixture', attrs: directory }])
      : stream.status(id, 2));
    for (const kind of ['STAT', 'LSTAT']) {
      stream.on(kind, (id, path) => valid(path) ? stream.attrs(id, directory) : stream.status(id, 2));
    }
    let sent = false;
    stream.on('OPENDIR', (id, path) => {
      if (!valid(path)) return stream.status(id, 2);
      sent = false;
      stream.handle(id, handle);
    });
    stream.on('READDIR', (id, token) => {
      if (!handle.equals(token)) return stream.status(id, 4);
      if (sent) return stream.status(id, 1);
      verified = sent = true;
      stream.name(id, [{ filename: 'monitor-reconnected.txt',
        longname: '-rw-r--r-- 1 testuser users 7 Jan 1 00:00 monitor-reconnected.txt',
        attrs: { ...directory, mode: 0o100644, size: 7 } }]);
    });
    stream.on('CLOSE', (id, token) => stream.status(id, handle.equals(token) ? 0 : 4));
  });
}

async function collect(channel) {
  channel.on('error', () => channel.destroy());
  channel.resume();
  const gate = gates.find(name => !started.has(name) && existsSync(resolve(audit, name)));
  if (gate) started.add(gate);
  log('primary');
  const { stdout } = await promisify(execFile)('/bin/sh', ['-c', primary], {
    cwd: home, timeout: 8000, maxBuffer: 128 * 1024,
    env: { HOME: home, TMPDIR: home, PATH: '/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL: 'C' },
  });
  const cpu = /^OSFAM:macos\|CPU:(\d+(?:\.\d+)?)\|/.exec(stdout);
  assert(cpu && Number(cpu[1]) <= 100 && /\|MEMINFO:[1-9]\d* /.test(stdout));
  assert(/\|DISKS:\/:/.test(stdout) && /\|UPTIME:[1-9]\d*\|/.test(stdout));
  const memory = /\|MEMINFO:(\d+) (\d+) (\d+) (\d+) /.exec(stdout);
  assert(memory);
  const [, total, free, buffers, cache] = memory.map(Number);
  const used = Math.max(0, total - free - buffers - cache);
  const metrics = Number(cpu[1]).toFixed(1) + '% ' + (used / total * 100).toFixed(1) + '%';
  writeFileSync(resolve(audit, 'metrics'), metrics);
  appendFileSync(resolve(audit, 'export-samples'), JSON.stringify([Number(cpu[1]), total, used]) + '\n');
  success++;
  // Keep real metrics in flight while the original workbench clock advances.
  if (gate) {
    log(gate + '-waiting');
    const release = resolve(audit, gate + '-release');
    for (let i = 0; i < 250 && !existsSync(release); i++) await sleep(100);
    assert(existsSync(release));
    if (gate === 'timeout') console.log('Expired SSH channel writable at release', channel.writable);
    log(gate + '-released');
  }
  if (existsSync(resolve(audit, 'hold'))) {
    log('waiting');
    for (let i = 0; i < 150 && !existsSync(resolve(audit, 'release')); i++) await sleep(100);
    assert(existsSync(resolve(audit, 'release')));
    log('late');
  }
  if (channel.writable) {
    // Do not put the real hostname or other volume names into diagnostics.
    channel.write(stdout.replace(/\|HOST:[^|]*/, '|HOST:Disposable SSH')
      .replace(/\|DISKS:([^,|]+)[^|]*/, '|DISKS:$1'));
    channel.exit(0);
    channel.end();
  }
}

try {
  mkdirSync(home);
  mkdirSync(audit);
  if (liveProcess) enableProcessTest();
  if (logMode) {
    const { startDarwinLogs } = await import('./darwin-logs.mjs');
    const collectors = host('tsx/cjs/api').require(
      resolve(packages, 'monitor/src/domain/collectors.ts'), import.meta.filename,
    );
    darwinLogs = startDarwinLogs(logMode, checks, collectors, root);
    writeFileSync(resolve(root, 'live-darwin-logs'), logMode);
  }
  writeFileSync(resolve(root, 'darwin'), '');
  if (card) {
    writeFileSync(resolve(root, 'check-card-actions'), card);
  }
  if (process.env.NETCATTY_MONITOR_EXPORT_CHECKS === '1') {
    writeFileSync(resolve(root, 'check-report-privacy'), '');
  }
  local.listen(0, '127.0.0.1');
  await once(local, 'listening');
  writeFileSync(resolve(root, 'health-port'), String(local.address().port));
  writeFileSync(resolve(root, 'health-worker'), workerLabel);
  allowCheck('process', 'gpuiworker479',
    'f6b6793b3671bf92c8a867bf727180295da6acf1c31368ed5daf4bb2cff9e6a7');
  await startWorker();
  allowCheck('http', 'http://127.0.0.1:12345/ready',
    '5cd765b81de15ac77ce6c94ce7f2b20813a70df2bf88e03afc57ba2f8ac3166a');
  allowCheck('tcp', '127.0.0.1',
    '2a43ae96f30747f4e179395712c58dc62fae25113eb7f06cf6b8d41f0202b23a');
  copyFileSync(resolve(packages, 'monitor.ncpkg'), resolve(root, 'monitor.ncpkg'));
  const identity = key('identity');
  key('host');
  server = new Server({ hostKeys: [readFileSync(resolve(root, 'host'))] }, client => {
    clients.add(client);
    client.on('ready', () => authenticated.add(client));
    client.on('close', () => {
      authenticated.delete(client);
      clients.delete(client);
    });
    client.on('error', () => client.end());
    if (offline()) return client.end();
    client.on('authentication', auth => {
      if (auth.method !== 'publickey' || auth.username !== 'testuser'
        || !auth.key.data.equals(identity.getPublicSSH())) return auth.reject(['publickey']);
      if (auth.signature && identity.verify(auth.blob, auth.signature) !== true) return auth.reject();
      auth.accept();
    });
    client.on('ready', () => client.on('session', accept => {
      const session = accept();
      if (card) cardSession(session);
      session.on('exec', (open, reject, request) => {
        const check = checks.get(request.command);
        if (!check && request.command !== primary) {
          // Reject the native terminal's startup probes without executing them.
          if (card === 'terminal' && startupProbes.has(
            createHash('sha256').update(request.command).digest('hex'))) {
            console.log('Rejected known terminal startup probe');
            return reject();
          }
          log('denied');
          failures++;
          return reject();
        }
        if (offline()) {
          outages++;
          reject();
          client.end();
          return;
        }
        const channel = open();
        const task = (check ? runCheck(channel, check) : collect(channel)).catch(() => {
          failures++;
          log('invalid');
          channel.destroy();
        }).finally(() => pending.delete(task));
        pending.add(task);
      });
    }));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  writeFileSync(resolve(root, 'port'), String(server.address().port));
  const test = 'shell::plugin_settings_tests::source_monitor::live_ssh::original_monitor_live_ssh';
  const child = spawn(binary, ['--ignored', '--exact', test, '--nocapture', '--test-threads=1'], {
    env: { HOME: home, CFFIXED_USER_HOME: home, TMPDIR: home, PATH: process.env.PATH,
      NETCATTY_MONITOR_LIVE: root },
    timeout: 120000, stdio: ['ignore', 'pipe', 'inherit'],
  });
  const done = once(child, 'close');
  let report = '';
  child.stdout.setEncoding('utf8').on('data', text => { report += text; process.stdout.write(text); });
  const [code] = await done;
  console.log('Darwin primary samples', success, 'outages', outages, 'invalid or denied', failures);
  if (liveProcess) {
    console.log('Darwin process transitions', transitions);
    assert.deepEqual(transitions, [...beforeSignal, 'SIGTERM', 'absent']);
  }
  assert.equal(code, 0);
  darwinLogs?.verify();
  assert.match(report, /test result: ok\. 1 passed;/);
  assert(success >= 6 && outages > 0);
  assert.deepEqual([...started], gates);
  assert.deepEqual(outcomes, [503, 204, 204, 204]);
  assert.equal(tcpChecks, 3);
  assert.deepEqual(processChecks, ['PROC:UP:1', 'PROC:DOWN:0', 'PROC:UP:1']);
  console.log('Local worker status sequence', processChecks);
  console.log('Local HTTP status sequence', outcomes, 'TCP open', tcpChecks);
  if (card === 'terminal' || card === 'sftp') {
    assert.equal(sessions, 1);
    assert(verified);
    console.log('Verified single interactive session', card);
  }
  assert.equal(failures, 0);
  assert.equal(pending.size, 0);
  assert.equal(clients.size, 0);
} finally {
  for (const client of clients) client.end();
  server?.close();
  local.close();
  await Promise.allSettled(pending);
  if (childProcess && childProcess.exitCode === null && childProcess.signalCode === null) {
    const exit = once(childProcess, 'exit');
    childProcess.kill('SIGTERM');
    await exit;
  }
  await stopWorker();
  rmSync(root, { recursive: true, force: true });
}
