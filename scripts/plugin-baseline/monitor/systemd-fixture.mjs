// Only fixed argv go to a disposable guest. No SSH text is passed to the CLI.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

export async function startSystemd() {
  const name = 'nc-monitor-' + randomUUID();
  const image = 'docker.io/library/debian:bookworm-slim';
  function cli(args, timeout = 5000) {
    return execFileSync('container', args, {
      encoding: 'utf8', timeout, stdio: ['ignore', 'pipe', 'pipe'],
    });
  }
  const guest = (...args) => cli(['exec', name, ...args]);
  const control = (...args) => guest('systemctl', ...args);
  const config = readFileSync(new URL('./systemd-fixture.sh', import.meta.url), 'utf8');
  cli(['image', 'inspect', image]);
  cli(['run', '-d', '--name', name, '--cpus', '1', '-m', '512M',
    '--tmpfs', '/run', '--tmpfs', '/run/lock', image, '/bin/sh', '-c', config], 30000);
  function close() {
    cli(['delete', '--force', name], 20000);
    process.off('exit', close);
  }
  process.once('exit', close);
  try {
    for (let i = 0; i < 120; i++) {
      if (guest('sh', '-c', 'if test -s /run/ready; then echo ready; fi').trim()) break;
      await sleep(1000);
    }
    let pid = guest('cat', '/run/ready').trim();
    assert.match(pid, /^[1-9][0-9]*$/);
    const property = key => control('show', '-p', key, '--value', 'cache.service').trim();
    const initialPid = pid;
    let invocation = property('InvocationID');
    assert.match(invocation, /^[a-f0-9]{32}$/);
    function check() {
      assert.equal(property('MainPID'), pid);
      assert.equal(property('InvocationID'), invocation);
      assert.equal(control('is-active', 'cache.service').trim(), 'active');
    }
    const signals = () => guest('sh', '-c', 'if test -f /run/reloaded; then cat /run/reloaded; fi');
    check();
    assert.equal(signals(), '');
    control('start', 'worker.service');
    console.log('Monitor guest', name, control('--version').split('\n')[0], 'cache PID', pid);
    const steps = ['reload', 'stop', 'start', 'restart'];
    const logSteps = ['all120', 'all50', 'all500', 'warn500', 'err500', 'err500'];
    let logCount = 0;
    let completed = 0;
    function stopped() {
      assert.equal(property('MainPID'), '0');
      assert.equal(property('ActiveState'), 'inactive');
      assert.equal(property('SubState'), 'dead');
    }
    function newInstance() {
      const previous = pid;
      const previousInvocation = invocation;
      pid = guest('cat', '/run/ready').trim();
      invocation = property('InvocationID');
      assert.match(pid, /^[1-9][0-9]*$/);
      assert.match(invocation, /^[a-f0-9]{32}$/);
      assert.notEqual(pid, previous);
      assert.notEqual(invocation, previousInvocation);
      guest('test', '!', '-d', '/proc/' + previous);
      check();
    }
    return {
      close,
      rows(read) {
        if (read === 2) {
          control('stop', 'worker.service');
          control('start', 'updated.service');
        }
        const rows = guest('env', 'LC_ALL=C', 'systemctl', 'list-units', '--type=service',
          '--all', '--no-pager', '--no-legend', '--plain').split('\n')
          .filter(row => /^(cache|worker|updated)\.service\s/.test(row));
        assert.deepEqual(rows.map(row => row.split(/\s/)[0]).sort(),
          ['cache.service', read === 1 ? 'worker.service' : 'updated.service']);
        assert.equal(completed, Math.max(0, read - 2));
        for (const row of rows) {
          if (read === 4 && row.startsWith('cache.service ')) {
            assert.match(row, /\sloaded\s+inactive\s+dead\s/);
          } else {
            assert.match(row, /\sloaded\s+active\s+running\s/);
          }
        }
        return rows;
      },
      async act(verb) {
        // Use the next fixed operation only, never caller-provided arguments.
        const expected = steps[completed];
        assert(expected);
        assert.equal(verb, expected);
        if (expected === 'start') stopped();
        else check();
        assert.equal(signals(), completed ? initialPid + '\n' : '');
        const reply = guest('env', 'SYSTEMCTL_PAGER=', 'systemctl', '--no-ask-password',
          expected, '--', 'cache.service');
        assert.equal(reply, '');
        if (expected === 'reload') {
          for (let i = 0; i < 30 && !signals(); i++) await sleep(100);
          check();
        } else if (expected === 'stop') {
          stopped();
          guest('test', '!', '-d', '/proc/' + pid);
        } else {
          for (let i = 0; i < 30 && guest('cat', '/run/ready').trim() === pid; i++) await sleep(100);
          newInstance();
        }
        assert.equal(signals(), initialPid + '\n');
        completed++;
        console.log('Monitor systemd', expected, property('ActiveState'), property('MainPID'),
          property('InvocationID'));
      },
      async systemLog(source) {
        assert.equal(completed, steps.length);
        assert.equal(logCount, logSteps.length);
        if (source === 'syslog') {
          control('start', 'nc-syslog.service');
          for (let i = 0; i < 40; i++) {
            if (guest('sh', '-c', 'if test -S /run/nc-syslog; then echo ready; fi').trim()) break;
            await sleep(100);
          }
          guest('logger', '-u', '/run/nc-syslog', '-t', 'nc-file', 'nc-file-独立日志');
          for (let i = 0; i < 40; i++) {
            const text = guest('sh', '-c', 'if test -r /var/log/syslog; then tail -n 500 /var/log/syslog; fi');
            if (text.includes('nc-file-独立日志')) return text;
            await sleep(100);
          }
          throw Error('Missing isolated syslog message');
        }
        if (source === 'warn') {
          for (const priority of ['info', 'warning', 'err']) {
            guest('systemd-cat', '-t', 'nc-system', '-p', priority, '/bin/echo', 'nc-system-' + priority);
          }
          guest('journalctl', '--sync');
        }
        const flags = { all: [], warn: ['-p', 'warning'], err: ['-p', 'err'] }[source];
        const text = guest('env', 'LC_ALL=C', 'journalctl', ...flags, '-n', '500', '--no-pager', '--output=short-iso');
        assert(text.includes('nc-system-err'));
        assert.equal(text.includes('nc-system-warning'), source !== 'err');
        assert.equal(text.includes('nc-system-info'), source === 'all');
        assert(!text.includes('nc-file-独立日志'));
        return text;
      },
      async journal(key) {
        assert.equal(completed, steps.length);
        const expected = logSteps[logCount++];
        assert.equal(key, expected);
        const priority = expected.startsWith('warn') ? ['-p', 'warning']
          : expected.startsWith('err') ? ['-p', 'err'] : [];
        const lines = expected.replace(/^[a-z]+/, '');
        function read() {
          return guest('env', 'LC_ALL=C', 'journalctl', '-u', 'cache.service', ...priority,
            '-n', lines, '--no-pager', '--output=short-iso');
        }
        const fresh = logCount === logSteps.length;
        if (fresh) control('kill', '--kill-who=main', '--signal=USR1', 'cache.service');
        let reply = read();
        for (let i = 0; fresh && i < 30 && !reply.includes('nc-fresh-追加'); i++) {
          await sleep(100);
          reply = read();
        }
        assert.equal(reply.includes('nc-fresh-追加'), fresh);
        assert.equal(reply.match(/nc-err-错误/g)?.length, 3);
        assert.equal(reply.includes('nc-warn-警告'), !expected.startsWith('err'));
        assert.equal(reply.includes('nc-info-启动'), priority.length === 0);
        console.log('Journal', key, reply.trimEnd().split('\n').length, 'lines');
        return reply;
      },
      verify() {
        assert.equal(logCount, logSteps.length);
        assert.equal(completed, steps.length);
        check();
        assert.equal(signals(), initialPid + '\n');
        console.log('Monitor systemd lifecycle verified, single HUP to', initialPid);
      },
    };
  } catch (err) {
    try { console.error(cli(['logs', name]).slice(-800)); } finally { close(); }
    throw err;
  }
}
