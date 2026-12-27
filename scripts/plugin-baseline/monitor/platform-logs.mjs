// Exercise the GPUI worker, transport and log viewer with platform-specific
// SSH replies. No request sent by the client is executed on this machine.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

const [sdk, packages, binary, only] = process.argv.slice(2);
assert(sdk && packages && binary);
const host = createRequire(resolve(sdk, 'package.json'));
const { Server, utils } = host('ssh2');
const c = host('tsx/cjs/api').require(resolve(packages, 'monitor/src/domain/collectors.ts'), import.meta.filename);
const families = ['windows', 'freebsd', 'openbsd', 'netbsd'];
if (only) assert(families.includes(only));

for (const family of only ? [only] : families) {
  const windows = family === 'windows';
  const root = mkdtempSync(resolve(tmpdir(), 'nc-monitor-platform-'));
  const home = resolve(root, 'home');
  const clients = new Set();
  const reads = [];
  let server, samples = 0, probes = 0, services = 0, denied = 0;
  const expected = windows
    ? [['warn', 120, 'nc-event-warning-告警'], ['err', 120, 'nc-event-error'],
       ['all', 120, 'nc-event-all'], ['all', 50, 'nc-event-limited'],
       ['all', 50, null], ['all', 50, 'nc-event-recovered-恢复']]
    : [['syslog', 120, 'nc-' + family + '-文件'], ['dmesg', 120, 'nc-' + family + '-kernel'],
       ['syslog', 120, 'nc-' + family + '-文件-恢复']];
  function answer(cmd) {
    if (cmd === c.buildPrimaryStatsCommand()) {
      probes++;
      if (windows) return [1, '', "'{' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n"];
      samples++;
      return [0, 'OSFAM:' + family + '|CPU:14.2|CORES:4|MEMINFO:8192 3000 0 0 1024 1024|DISKS:/:10.0:50.0:20:/dev/sd0a|NET:vio0:1000:500|HOST:test|OS:' + family + '|KERNEL:7.6|UPTIME:90000|LOAD:0.15 0.12 0.10'];
    }
    if (windows && probes && cmd === c.buildWindowsStatsCommand()) {
      samples++;
      return [0, 'OSFAM:windows|CPU:28|CORES:4|MEMINFO:8192 4096 0 0 0 0|DISKS:C::50.0:200.0:25:NTFS|HOST:WIN-01|OS:Windows Server 2022|KERNEL:10.0|UPTIME:1200'];
    }
    if (cmd === c.buildServicesAndContainersCommand(family)) {
      services++;
      return [0, windows ? '__NC_WINSVC__\n' : '__NC_BSDSVC__\n'];
    }
    const entry = expected[reads.length];
    if (!entry) return;
    const [source, lines, value] = entry;
    if (cmd !== c.buildSystemLogsCommand(windows ? 'windows' : source, lines, windows ? source : 'warn', family)) return;
    if (windows) {
      const levels = { all: '', warn: ';Level=1,2,3', err: ';Level=1,2' };
      if (!cmd.includes("Get-WinEvent -FilterHashtable @{LogName='System'" + levels[source] + '} -MaxEvents ' + lines + ' -ErrorAction Stop')) return;
    } else if (!cmd.includes(source === 'syslog' ? '/var/log/messages' : 'dmesg')) return;
    reads.push(source + ':' + lines);
    return value === null ? [1, '', 'Access is denied.'] : [0, value + '\n'];
  }
  function key(name) {
    const file = resolve(root, name);
    execFileSync('/usr/bin/ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'temporary', '-f', file]);
    return utils.parseKey(readFileSync(file + '.pub'));
  }
  try {
    mkdirSync(home);
    writeFileSync(resolve(root, 'platform-logs'), family);
    copyFileSync(resolve(packages, 'monitor.ncpkg'), resolve(root, 'monitor.ncpkg'));
    const identity = key('identity');
    key('host');
    server = new Server({ hostKeys: [readFileSync(resolve(root, 'host'))] }, client => {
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
        accept().on('exec', (open, reject, request) => {
          const response = answer(request.command);
          if (!response) { denied++; return reject(); }
          const [status, out, error] = response;
          const channel = open();
          channel.on('error', () => channel.destroy());
          if (out) channel.write(out);
          if (error) channel.stderr.write(error);
          channel.exit(status);
          channel.end();
        });
      }));
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    writeFileSync(resolve(root, 'port'), String(server.address().port));
    const test = 'shell::plugin_settings_tests::source_monitor::live_ssh::original_monitor_live_ssh';
    const child = spawn(binary, ['--ignored', '--exact', test, '--nocapture', '--test-threads=1'], {
      env: { HOME: home, CFFIXED_USER_HOME: home, TMPDIR: home, PATH: process.env.PATH, NETCATTY_MONITOR_LIVE: root },
      timeout: 60000, stdio: ['ignore', 'pipe', 'inherit'],
    });
    let output = '';
    child.stdout.setEncoding('utf8').on('data', text => { output += text; process.stdout.write(text); });
    const [code] = await once(child, 'close');
    console.log(family, { probes, samples, services, reads, denied });
    assert.equal(code, 0);
    assert.match(output, /test result: ok\. 1 passed;/);
    assert(samples && services && (!windows || probes === 1));
    assert.equal(denied, 0);
    assert.equal(reads.length, expected.length);
  } finally {
    for (const client of clients) client.end();
    server?.close();
    rmSync(root, { recursive: true, force: true });
  }
}
