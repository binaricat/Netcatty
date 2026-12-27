// Only fixed commands in disposable offline VMs, never a host kernel or the SSH input.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';

export function startKernel(variant, collectors, details) {
  assert(['original-busybox', 'busybox', 'debian', 'original-restricted', 'restricted'].includes(variant));
  const original = variant.startsWith('original-');
  const restricted = variant.endsWith('restricted');
  const debian = variant === 'debian';
  const image = debian ? 'docker.io/library/debian:bookworm-slim' : 'docker.io/library/alpine:latest';
  const name = 'nc-kernel-' + randomUUID();
  const cli = (...args) => execFileSync('container', args, {
    encoding: 'utf8', timeout: 15000, stdio: ['ignore', 'pipe', 'pipe'],
  });
  const guest = command => cli('exec', name, 'sh', '-ec', command);
  const [meta] = JSON.parse(cli('image', 'inspect', image));
  assert.equal(meta.configuration.descriptor.digest, debian ?
    'sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c' :
    'sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc');
  const commands = new Map();
  for (const [source, lines] of [['journald', 120], ['dmesg', 120], ['dmesg', 50]]) {
    const key = source + lines;
    const cmd = source === 'journald'
      ? 'if command -v journalctl >/dev/null 2>&1; then LC_ALL=C journalctl -p warning -n 120 --no-pager --output=short-iso 2>&1; else tail -n 120 /var/log/syslog 2>/dev/null || tail -n 120 /var/log/messages 2>/dev/null || ' +
          (original ? 'dmesg 2>/dev/null' : 'LC_ALL=C.UTF-8 dmesg 2>&1') + ' | tail -n 120; fi'
      : original
        ? `LC_ALL=C dmesg -T 2>/dev/null | tail -n ${lines} || dmesg 2>/dev/null | tail -n ${lines}`
        : `(LC_ALL=C.UTF-8 dmesg -T 2>/dev/null || LC_ALL=C.UTF-8 dmesg 2>&1) | tail -n ${lines}`;
    assert.equal(collectors.buildSystemLogsCommand(source, lines, 'warn', 'linux'), cmd);
    commands.set(key, cmd);
    details.set(cmd, 'kernel:' + key);
  }
  if (restricted) {
    const syslog = 'if [ -r /var/log/syslog ]; then tail -n 120 /var/log/syslog 2>&1; elif [ -r /var/log/messages ]; then tail -n 120 /var/log/messages 2>&1; else echo "System log file (/var/log/syslog or /var/log/messages) is not readable."; fi';
    assert.equal(collectors.buildSystemLogsCommand('syslog', 120, 'warn', 'linux'), syslog);
    commands.set('syslog120', syslog);
    details.set(syslog, 'kernel:syslog120');
  }
  const boot = restricted ? ['--kernel-arg', 'sysctl.kernel.dmesg_restrict=1'] : [];
  cli('run', '--network', 'none', ...boot, '--name', name, '--cpus', '1', '-m', '512M',
    '-d', image, 'sleep', '300');
  function close() {
    try { cli('stop', name); } catch { cli('stop', name); }
    cli('delete', name);
    process.off('exit', close);
  }
  process.once('exit', close);
  try {
    if (restricted) {
      // Only the guest supervisor owns the fixture files. All collector
      // invocations run as nobody, including after the permission changes.
      const read = cmd => cli('exec', '--user', '65534:65534', name, 'sh', '-ec', cmd);
      const denied = 'dmesg: klogctl: Operation not permitted';
      assert.equal(read('id -u').trim(), '65534');
      assert.equal(read('cat /proc/sys/kernel/dmesg_restrict').trim(), '1');
      assert.equal(read('dmesg 2>&1 | tail -n 1').trim(), denied);
      guest('umask 077; echo protected >/var/log/messages; chmod 600 /var/log/messages');
      const steps = [
        ['journald120', original ? '' : denied],
        ['dmesg120', original ? '' : denied],
        ['syslog120', 'System log file (/var/log/syslog or /var/log/messages) is not readable.'],
        ['syslog120', 'messages-可读', 'echo messages-可读 >/var/log/messages; chmod 644 /var/log/messages'],
        ['syslog120', 'syslog-优先', 'echo syslog-优先 >/var/log/syslog; chmod 644 /var/log/syslog'],
        ['syslog120', 'messages-恢复', 'chmod 600 /var/log/syslog; echo messages-恢复 >/var/log/messages'],
      ];
      let index = 0;
      return {
        close,
        read(key) {
          const [expected, value, setup] = steps[index++];
          assert.equal(key, expected);
          if (setup) guest(setup);
          const text = read(commands.get(key));
          assert.equal(text.trim(), value);
          console.log('Guest restricted', variant, key, value || '(empty)');
          return text;
        },
        verify() { assert.equal(index, steps.length); },
      };
    }
    guest('i=1; while [ "$i" -le 130 ]; do echo "nc-kernel-$i" >/dev/kmsg; i=$((i+1)); done');
    const expected = ['journald120', 'dmesg120', ...(original ? [] : ['dmesg50', 'dmesg50'])];
    let index = 0;
    return {
      close,
      read(key) {
        assert.equal(key, expected[index++]);
        const fresh = index === 4;
        if (fresh) guest('echo nc-kernel-追加 >/dev/kmsg');
        const text = guest(commands.get(key));
        const rows = text.trimEnd().split('\n').filter(Boolean);
        const empty = original && index === 2;
        assert.equal(rows.length, empty ? 0 : index <= 2 ? 120 : 50);
        if (!empty) {
          assert(rows[0].endsWith('nc-kernel-' + (index <= 2 ? 11 : fresh ? 82 : 81)));
          assert(rows.at(-1).endsWith(fresh ? 'nc-kernel-追加' : 'nc-kernel-130'));
          if (index > 1) assert.match(rows[0], debian ? /^\[[A-Za-z]{3} / : /^\[\s*\d+\./);
        } else {
          assert(guest('dmesg | tail -n 1').includes('nc-kernel-130'));
        }
        console.log('Guest kernel', variant, key, rows.length, fresh ? 'refreshed' : '');
        return text;
      },
      verify() { assert.equal(index, expected.length); },
    };
  } catch (error) {
    close();
    throw error;
  }
}
