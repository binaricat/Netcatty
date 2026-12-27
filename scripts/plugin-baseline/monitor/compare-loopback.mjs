// Replay the GPUI comparison test with optional private Linux guests. Only exact fixture requests
// from the pinned source are allowed. Optional SIGHUP targets a test child. No shell, PTY,
// forwarding, password login, user profile or external listener is involved.
import assert from 'node:assert/strict';
import { startKernel } from './kernel-fixture.mjs';
import { startWorker } from './container-fixture.mjs';
import { startSystemd } from './systemd-fixture.mjs';
import { collectorsFor, metrics } from './collector-fixture.mjs';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import {
  appendFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync,
  readFileSync, rmSync, writeFileSync,
} from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const [sdk, packages, binary] = process.argv.slice(2);
assert(sdk && packages && binary, 'Run via NETCATTY_MONITOR_LOOPBACK=1 bash scripts/test-plugin-react-source.sh');
const reuse = process.env.NETCATTY_MONITOR_PROCESS_REUSE;
if (reuse) assert(['original', 'repaired', 'paused'].includes(reuse));
const recheck = reuse ? reuse !== 'original' : existsSync(resolve(packages, 'monitor/src/domain/processSelection.ts'));
let staleSignals = 0;
const outage = process.env.NETCATTY_MONITOR_OUTAGE;
if (outage) assert(['original', 'repaired'].includes(outage));
const soak = Number(process.env.NETCATTY_MONITOR_SOAK ?? 0);
assert(Number.isSafeInteger(soak) && soak >= 0 && soak <= 2400, 'Expected 0–2400 Monitor samples');
if (soak) assert.equal(process.platform, 'darwin', 'Memory sampling requires macOS');
const host = createRequire(resolve(sdk, 'package.json'));
const { Server, utils } = host('ssh2');
const approved = collectorsFor(host, packages);
const test = 'shell::plugin_settings_tests::source_monitor::compare::original_monitor_switches_comparison_pairs';
// Never run the requested command. Only Alpha has detail data. Verify
// refreshing each grid via changed rows, not just the visibility of a label.
const collectors = host('tsx/cjs/api').require(
  resolve(packages, 'monitor/src/domain/collectors.ts'), import.meta.filename,
);
const { buildHealthCheckCommand } = host('tsx/cjs/api').require(
  resolve(packages, 'monitor/src/domain/healthChecks.ts'), import.meta.filename,
);
const health = (kind, target, port) => buildHealthCheckCommand(
  { kind, target, port, name: 'fixture' }, 'linux',
);
const details = new Map([
  [health('http', 'http://fixture.invalid/ready'), 'http'],
  [health('tcp', 'queue.invalid', 8041), 'tcp'],
  [health('process', 'worker.service'), 'unit'],
  [collectors.buildProcessesCommand(150, 'linux'), 'processes'],
  [collectors.buildServicesAndContainersCommand('linux'), 'services'],
  [collectors.buildPortsCommand('linux'), 'ports'],
  [collectors.buildSystemAuditCommand('linux'), 'audit'],
]);
// Compare exact action strings only. The server has no command runner.
// Even an allowed verb is denied without the matching one-use approval.
const actions = new Map([
  [collectors.buildContainerActionCommand('docker', 'deadbeef1234', 'restart'), 'container'],
  [collectors.buildServiceActionCommand('cache.service', 'reload'), 'service'],
]);
const liveSignal = process.env.NETCATTY_MONITOR_SIGNAL_CHILD === '1';
let target, systemd, worker, kernel;
const podman = process.env.NETCATTY_MONITOR_PODMAN === '1';
const docker = process.env.NETCATTY_MONITOR_DOCKER === '1';
assert(!(podman && docker), 'Choose one container engine per run');
const engine = podman ? 'podman' : 'docker';
const workerActions = ['stop', 'start', 'restart'].map(verb => engine + '-' + verb);
const raceLogs = process.env.NETCATTY_MONITOR_LOG_RACE === '1';
if (raceLogs) assert.equal(process.env.NETCATTY_MONITOR_SYSTEMD, '1');
const systemReads = [];
const lifecycle = ['stop', 'start', 'restart'];
const signals = [];
// Keep the OS target out of the SSH protocol. Never parse or execute an
// incoming command, and never use a PID supplied by the caller for delivery.
async function startTarget() {
  target = spawn(process.execPath, ['-e', `
    process.title = 'monitor-signal-fixture';
    process.on('SIGHUP', () => process.send(['SIGHUP', process.pid]));
    process.on('SIGTERM', () => process.send(['SIGTERM', process.pid]));
    process.on('disconnect', () => process.exit(0));
    process.send(['ready', process.pid]);
  `], { stdio: ['ignore', 'ignore', 'inherit', 'ipc'], env: {} });
  const [ready] = await once(target, 'message', { signal: AbortSignal.timeout(5000) });
  assert.deepEqual(ready, ['ready', target.pid]);
  target.on('message', message => signals.push(message));
  writeFileSync(resolve(root, 'signal-child'), String(target.pid));
}
async function signalTarget() {
  assert.deepEqual(signals, []);
  assert.equal(target.exitCode, null);
  assert.equal(target.signalCode, null);
  const reply = once(target, 'message', { signal: AbortSignal.timeout(3000) });
  assert(target.kill('SIGHUP'));
  const [message] = await reply;
  assert.deepEqual(message, ['SIGHUP', target.pid]);
  console.log('Monitor child acknowledged SIGHUP', target.pid);
}
const received = [];
const reads = { processes: 0, services: 0, ports: 0, audit: 0, http: 0, tcp: 0, unit: 0 };
function detailReply(kind) {
  const first = ++reads[kind] === 1;
  switch (kind) {
    case 'http': return first ? 'HTTP:200 0.014' : 'HTTP:204 0.025';
    case 'tcp': return first ? 'TCP:CLOSED' : 'TCP:OPEN';
    case 'unit': return first ? 'PROC:DOWN:0' : 'PROC:UP:systemd';
    case 'processes':
      return [
        ` ${target?.pid ?? 101} alice 5.0 1.2 12000 R 10:00 ${target ? 'monitor-signal-fixture' : '/opt/cache'}`,
        ' 102 ' + (first ? 'bruno' : 'claire') + ' 3.0 0.8 8000 Ss 04:00 /opt/worker' +
          (reuse && !first ? ' --name "新任务  2"' : ''),
      ].join('\n');
    case 'services': {
      // Container actions also refresh systemd rows, before manual refresh.
      const serviceRead = Math.max(1, reads.services - (worker ? workerActions.length : 0));
      const rows = worker?.rows(reads.services);
      if (rows && reads.services <= 4) {
        const [, cpu, mem, percent] = rows[2].split('\t');
        const expected = reads.services === 2 ? '' : ` · CPU ${cpu} · MEM ${mem}`;
        writeFileSync(resolve(root, 'worker-metrics-' + reads.services), expected);
        const cell = expected ? `${mem} (${percent})` : '--';
        writeFileSync(resolve(root, 'worker-grid-' + reads.services), cell);
      }
      return [
        '__NC_SYSTEMD__',
        ...(systemd ? systemd.rows(serviceRead) : [
          'cache.service loaded active running Cache',
          (serviceRead === 1 ? 'worker' : 'updated') + '.service loaded active running Worker',
        ]),
        '__NC_DOCKER__',
        ...(docker ? rows : podman ? [] : ['deadbeef1234\tqueue-worker\timg:1\trunning\tUp 6 minutes\t']),
        '__NC_PODMAN__',
        ...(podman ? rows : []),
      ].join('\n');
    }
    case 'ports':
      return [
        '__NC_PORTS__', 'tcp LISTEN 0 128 127.0.0.1:8041 0.0.0.0:* users:(("cache",pid=101,fd=3))',
        'tcp LISTEN 0 128 127.0.0.1:' + (first ? '8042' : '8043') + ' 0.0.0.0:* users:(("worker",pid=102,fd=4))',
        '__NC_SOCKSUMMARY__', 'LISTEN:2',
      ].join('\n');
    case 'audit':
      return '__NC_FD__\n1200:65536\n__NC_REBOOT__\n0';
  }
}

const root = mkdtempSync(resolve(tmpdir(), 'gpui-monitor-'));
const servers = [];
const clients = new Set();

function generate(file) {
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'temporary', '-f', file]);
  return utils.parseKey(readFileSync(file + '.pub'));
}

async function listen(label, cpu, identity) {
  const dir = resolve(root, label);
  const audit = resolve(dir, 'audit');
  mkdirSync(audit, { recursive: true });
  writeFileSync(resolve(audit, 'events'), '');
  const log = event => appendFileSync(resolve(audit, 'events'), event + '\n');
  generate(resolve(dir, 'host'));
  let count = 0;
  let dropped = false;
  const server = new Server({ hostKeys: [readFileSync(resolve(dir, 'host'))] }, client => {
    clients.add(client);
    client.on('close', () => clients.delete(client));
    client.on('error', () => client.end());
    client.on('authentication', auth => {
      if (auth.method !== 'publickey' || auth.username !== 'testuser'
          || !auth.key.data.equals(identity.getPublicSSH())) return auth.reject(['publickey']);
      if (auth.signature && identity.verify(auth.blob, auth.signature) !== true) return auth.reject();
      auth.accept();
    });
    client.on('ready', () => client.on('session', accept => {
      accept().on('exec', async (open, reject, request) => {
        // A stale approval is evidence only. Never execute this request.
        if (reuse && label === 'Alpha' && request.command === 'kill -s SIGHUP 102') {
          staleSignals++;
          const channel = open();
          channel.on('error', () => channel.destroy());
          channel.stderr.write('fixture rejected stale signal');
          channel.exit(1);
          channel.end();
          return;
        }
        const action = actions.get(request.command);
        if (action) {
          const marker = resolve(root, 'approved-action');
          if (label !== 'Alpha' || !existsSync(marker) || readFileSync(marker, 'utf8') !== action) {
            log('denied');
            return reject();
          }
          rmSync(marker);
          received.push(action);
          log(action);
          const channel = open();
          channel.on('error', () => channel.destroy());
          try {
            if (action === 'signal' && target) await signalTarget();
            if (workerActions.includes(action)) channel.write(worker.act(action));
            if (action === 'container') channel.stderr.write('fixture refused restart');
            if (action === 'service') {
              if (systemd) await systemd.act('reload');
              else channel.write('fixture reloaded cache');
            } else if (lifecycle.includes(action)) {
              await systemd.act(action);
            }
          } catch (error) {
            console.error(error);
            log('denied');
            channel.exit(1);
            channel.end();
            return;
          }
          channel.exit(action === 'container' ? 1 : 0);
          channel.end();
          return;
        }
        const kind = approved.get(request.command)
          ?? (label === 'Alpha' && details.get(request.command));
        if (!kind) {
          if (outage === 'original' && dropped
              && request.command === collectors.buildWindowsStatsCommand()) {
            console.log('Bravo attempted Windows detection after losing a Linux session');
            log('windows-fallback');
            return reject();
          }
          log('denied');
          return reject();
        }
        const channel = open();
        channel.on('error', () => channel.destroy());
        log(kind);
        let held = false;
        let reply = '';
        if (kind === 'primary') {
          const n = ++count;
          const gate = resolve(audit, 'outage');
          if (outage && label === 'Bravo' && existsSync(gate)) {
            if (readFileSync(gate, 'utf8') === 'hold') {
              log('outage-hold');
              for (let i = 0; i < 900 && existsSync(gate) && readFileSync(gate, 'utf8') === 'hold'; i++) {
                await sleep(10);
              }
            }
            if (!existsSync(audit)) return;
            dropped = true;
            log('outage-drop');
            return client.end();
          }
          dropped = false;
          // The test closes the window while Bravo has an outstanding request.
          if (existsSync(resolve(audit, 'hold'))) {
            log('waiting');
            let revoked = false;
            if (label === 'Alpha') channel.once('close', () => {
              if (existsSync(audit) && !existsSync(resolve(audit, 'release'))) {
                revoked = true;
                log('revoked-close');
              }
            });
            // ssh2 defers server-side close until the readable side emits end.
            // The collector sends no stdin, so drain it even while withholding stdout.
            if (label === 'Alpha') channel.resume();
            for (let i = 0; i < 150 && !existsSync(resolve(audit, 'release')); i++) {
              await sleep(100);
              if (revoked || !existsSync(audit)) return;
            }
            log('late');
          }
          reply = metrics(label, cpu, n);
          if (outage && label === 'Bravo') reply = reply.replace('524288 4194304|', '524288 2097152|');
        } else if (kind === 'disk') {
          reply = 'DISKS:/:40.0:100.0:40:fs=ext4:/dev/sda1\n';
        } else if (kind.startsWith('kernel:')) {
          reply = kernel.read(kind.slice('kernel:'.length));
        } else if (kind === 'worker-logs') {
          reply = worker.logs();
        } else if (kind.startsWith('system:')) {
          const source = kind.slice('system:'.length);
          systemReads.push(source);
          reply = await systemd.systemLog(source);
          held = raceLogs && systemReads.length === 3 && source === 'all';
          if (held) {
            writeFileSync(resolve(root, 'holding-journal'), '');
            for (let n = 0; n < 900; n++) {
              if (existsSync(resolve(root, 'release-journal'))) break;
              if (!channel.writable || !existsSync(root)) return;
              await sleep(10);
            }
            assert(existsSync(resolve(root, 'release-journal')), 'syslog was not displayed');
          }
          console.log('Guest system logs', source, 'delayed', held);
        } else if (kind.startsWith('journal:')) {
          reply = await systemd.journal(kind.slice('journal:'.length));
        } else if (Object.hasOwn(reads, kind)) {
          reply = detailReply(kind) + '\n';
        }
        if (channel.writable) {
          channel.write(reply);
          channel.exit(0);
          channel.end();
          if (held) writeFileSync(resolve(root, 'journal-sent'), '');
          if (worker && kind === 'services' && reads.services >= 2 && reads.services <= 4) {
            writeFileSync(resolve(root, workerActions[reads.services - 2]), '');
          }
        }
      });
    }));
  });
  servers.push(server);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  writeFileSync(resolve(dir, 'port'), String(server.address().port));
}

try {
  if (process.env.NETCATTY_MONITOR_SYSTEMD === '1') {
    assert.equal(collectors.buildServiceActionCommand('cache.service', 'reload'),
      "SYSTEMCTL_PAGER= systemctl --no-ask-password reload -- 'cache.service' 2>&1");
    for (const verb of lifecycle) {
      const command = collectors.buildServiceActionCommand('cache.service', verb);
      assert.equal(command, `SYSTEMCTL_PAGER= systemctl --no-ask-password ${verb} -- 'cache.service' 2>&1`);
      actions.set(command, verb);
    }
    for (const [priority, limit] of [['all', 120], ['all', 50], ['all', 500], ['warn', 500], ['err', 500]]) {
      const command = collectors.buildServiceLogsCommand('cache.service', limit, priority);
      const flag = { all: '', warn: '-p warning ', err: '-p err ' }[priority];
      assert.equal(command, `LC_ALL=C journalctl -u 'cache.service' ${flag}-n ${limit} --no-pager --output=short-iso 2>&1`);
      details.set(command, `journal:${priority}${limit}`);
    }
    for (const level of ['warn', 'err', 'all']) {
      details.set(collectors.buildSystemLogsCommand('journald', 500, level, 'linux'), 'system:' + level);
    }
    details.set(collectors.buildSystemLogsCommand('syslog', 500, 'all', 'linux'), 'system:syslog');
    if (raceLogs) writeFileSync(resolve(root, 'race-logs'), '');
    systemd = await startSystemd();
    writeFileSync(resolve(root, 'live-systemd'), '');
  }
  const variant = process.env.NETCATTY_MONITOR_KERNEL;
  if (variant) {
    assert(!systemd && !docker && !podman, 'Run kernel log checks separately');
    kernel = startKernel(variant, collectors, details);
    writeFileSync(resolve(root, 'live-kernel'), variant);
    if (variant === 'original-busybox') writeFileSync(resolve(root, variant), '');
  }
  if (docker || podman) {
    worker = await startWorker(engine);
    actions.delete(collectors.buildContainerActionCommand('docker', 'deadbeef1234', 'restart'));
    for (const key of workerActions) {
      const verb = key.slice(engine.length + 1);
      const command = collectors.buildContainerActionCommand(engine, worker.id, verb);
      assert.equal(command, `${engine} ${verb} -- '${worker.id}' 2>&1`);
      actions.set(command, key);
    }
    const logs = collectors.buildContainerLogsCommand(engine, worker.id, 120);
    assert.equal(logs, `${engine} logs --tail 120 --timestamps -- '${worker.id}' 2>&1`);
    details.set(logs, 'worker-logs');
    writeFileSync(resolve(root, 'live-' + engine), worker.id);
  }
  if (liveSignal) await startTarget();
  const pid = target?.pid ?? 101;
  const signalCommand = collectors.buildProcessSignalCommand(pid, 'SIGHUP', 'linux');
  assert.equal(signalCommand, `kill -s SIGHUP ${pid}`);
  actions.set(signalCommand, 'signal');
  const home = resolve(root, 'home');
  mkdirSync(home);
  writeFileSync(resolve(root, 'revoke-probe'), '');
  writeFileSync(resolve(root, 'host-tabs'), '');
  if (reuse) writeFileSync(resolve(root, 'process-reuse'), reuse);
  const gridReplay = process.env.NETCATTY_MONITOR_GRID_REPLAY;
  if (gridReplay) {
    assert(['control', 'fixed'].includes(gridReplay));
    writeFileSync(resolve(root, 'grid-replay'), gridReplay);
  }
  if (outage) writeFileSync(resolve(root, 'outage-mode'), outage);
  const identity = generate(resolve(root, 'identity'));
  copyFileSync(resolve(packages, 'monitor.ncpkg'), resolve(root, 'monitor.ncpkg'));
  for (const [label, cpu] of [['Alpha', 21], ['Bravo', 47], ['Charlie', 69]]) {
    await listen(label, cpu, identity);
  }
  const child = spawn(binary, ['--ignored', '--exact', test, '--nocapture', '--test-threads=1'], {
    env: { HOME: home, TMPDIR: home, CFFIXED_USER_HOME: home, PATH: process.env.PATH,
      NETCATTY_MONITOR_COMPARE: root,
      ...(soak ? { NETCATTY_MONITOR_SOAK: String(soak) } : {}) },
    timeout: 120000 + 10000 * soak,
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  let report = '';
  child.stdout.setEncoding('utf8').on('data', text => { report += text; process.stdout.write(text); });
  const [code] = await once(child, 'close');
  console.log('Alpha detail reads', reads);
  assert.equal(code, 0);
  const portsReport = readFileSync(resolve(root, 'ports.md'), 'utf8');
  assert.match(portsReport, /^# Host Diagnostic Report — Alpha$/m);
  assert.match(portsReport, /^## Listening Ports \(2\)$/m);
  assert.match(portsReport, /\| 8041 \| cache \|/);
  assert.match(portsReport, /\| 8043 \| worker \|/);
  assert.doesNotMatch(portsReport, /\| 8042 \||hb_/);
  if (target) {
    assert(target.connected);
    assert.deepEqual(signals, [['SIGHUP', target.pid]]);
  }
  if (reuse) {
    console.log('Requests for replaced PID 102:', staleSignals);
    assert.equal(staleSignals, reuse === 'original' ? 1 : 0);
  }
  systemd?.verify();
  kernel?.verify();
  worker?.verify();
  assert.deepEqual(systemReads, systemd ? ['warn', 'err', 'all', 'syslog', 'all'] : []);
  const approvedServices = ['service', ...(systemd ? lifecycle : [])];
  assert.deepEqual(received, ['signal', ...(worker ? workerActions : ['container']), ...approvedServices]);
  // Initial read, manual refresh and one reload after each successful
  // operation. The failed container request must not cause a reload.
  // An orphaned six-second process timer would add another read.
  assert.deepEqual(reads, { processes: recheck ? 4 : 3, services: 2 + approvedServices.length + (worker ? workerActions.length : 0), ports: 2, audit: 2, http: 3, tcp: 2, unit: 2 });
  for (const label of ['Alpha', 'Bravo', 'Charlie']) {
    const events = readFileSync(resolve(root, label, 'audit/events'), 'utf8').split('\n');
    assert(!events.includes('denied'));
    if (outage) {
      const bravo = label === 'Bravo';
      assert.equal(events.filter(event => event === 'outage-hold').length, bravo ? 1 : 0);
      assert.equal(events.filter(event => event === 'outage-drop').length, bravo ? 2 : 0);
    }
    // A refresh before the operation is not proof of a post-action reload.
    const changes = events.filter(event => ['processes', 'services', 'worker-logs', ...received].includes(event));
    assert.deepEqual(changes, label === 'Alpha' ? [
      'processes', 'processes', ...(recheck ? ['processes'] : []), 'signal', 'processes',
      'services',
      ...(worker ? [...workerActions.flatMap(action => [action, 'services']), 'worker-logs'] : ['container']),
      'services', ...approvedServices.flatMap(action => [action, 'services']),
    ] : []);
  }
  assert.match(report, /test result: ok\. 1 passed;/);
} finally {
  for (const client of clients) client.end();
  for (const server of servers) server.close();
  rmSync(root, { recursive: true, force: true });
  kernel?.close();
  worker?.close();
  systemd?.close();
  if (target?.connected) {
    const exited = once(target, 'exit', { signal: AbortSignal.timeout(5000) });
    target.disconnect();
    const [status] = await exited;
    assert.equal(status, 0);
    console.log('Monitor signal child exited cleanly');
  }
}
