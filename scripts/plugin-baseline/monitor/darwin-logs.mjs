// Only execute locally assembled, subsystem-scoped queries. Never execute
// a plugin-supplied command or expose unrelated machine logs to the worker.
import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';
import { promisify } from 'node:util';

export function startDarwinLogs(mode, checks, collectors, root) {
  assert(['original-darwin', 'darwin'].includes(mode));
  const original = mode === 'original-darwin';
  const scope = 'org.netcatty.test.' + randomUUID();
  const bin = original ? 'log' : '/usr/bin/log';
  const seen = [];
  checks.set(collectors.buildServicesAndContainersCommand('macos'), { kind: 'services' });
  for (const [level, predicate] of [['warn', 'messageType >= 1'], ['all', ''], ['err', 'messageType >= 16']]) {
    const prefix = bin + ' show --last 5m --style compact ';
    const suffix = ' 2>&1 | tail -n 120';
    const expected = prefix + (predicate ? "--predicate '" + predicate + "'" : '') + suffix;
    assert.equal(collectors.buildSystemLogsCommand('macos', 120, level, 'macos'), expected);
    const filter = 'subsystem == "' + scope + '"' + (predicate ? ' AND ' + predicate : '');
    checks.set(expected, { kind: 'unified', level, scoped: prefix + "--predicate '" + filter + "'" + suffix });
  }

  if (!original) {
    const command = 'tail -n 120 /var/log/system.log 2>&1';
    assert.equal(collectors.buildSystemLogsCommand('syslog', 120, 'err', 'macos'), command);
    checks.set(command, { kind: 'unified', level: 'file' });
  }

  function emit(type, text) {
    execFileSync('/usr/bin/log', ['emit', '-S', scope, '-c', 'test', '-t', type, '-p', text], { timeout: 3000 });
  }
  return {
    async read({ kind, level, scoped }) {
      if (kind === 'services') return '__NC_SYSTEMD__\n__NC_LAUNCHD__\n__NC_OPENRC__\n__NC_BSDSVC__\n__NC_DOCKER__\n__NC_PODMAN__\n';
      seen.push(level);
      if (level === 'file') {
        // Exercise the file fallback on a dedicated file, never /var/log.
        const file = join(root, 'system.log');
        writeFileSync(file, 'nc-system-log-独立文件\n', { flag: 'wx', mode: 0o600 });
        return execFileSync('/usr/bin/tail', ['-n', '120', file], { encoding: 'utf8', timeout: 3000 });
      }
      if (!original && seen.length === 1) {
        emit('default', 'nc-darwin-default');
        emit('error', 'nc-darwin-error');
      }
      const fresh = seen.length === 4;
      if (fresh) emit('error', 'nc-darwin-追加');
      for (let i = 0; i < 15; i++) {
        const { stdout } = await promisify(execFile)('/bin/zsh', ['-fc', scoped], {
          timeout: 4000, maxBuffer: 32768, env: { PATH: '/usr/bin:/bin', LC_ALL: 'C' },
        });
        if (original) {
          assert.match(stdout, /too many arguments/);
          return stdout;
        }
        if (stdout.includes(fresh ? 'nc-darwin-追加' : 'nc-darwin-error')) {
          assert.equal(stdout.includes('nc-darwin-default'), level === 'all');
          for (const line of stdout.trim().split('\n')) {
            assert(line.startsWith('Timestamp') || (line.includes(scope) && line.includes('nc-darwin-')));
          }
          return stdout;
        }
        await sleep(150);
      }
      throw new Error('Scoped test messages did not appear');
    },
    verify() {
      assert.deepEqual(seen, original ? ['warn', 'warn'] : ['warn', 'all', 'err', 'err', 'file', 'err']);
      console.log('Darwin zsh log requests', mode, seen);
    },
  };
}
