const test = require('node:test');
const assert = require('node:assert/strict');
const { EventEmitter } = require('node:events');
const { spawnSync } = require('node:child_process');
const path = require('node:path');
const { trackSessionIdlePrompt, getFreshIdlePrompt, getVisibleIdlePrompt, computeOsc133ReadyState } = require('./shellUtils.cjs');
const { startPtyJob, resolveEffectiveShellKind } = require('./ptyExec.cjs');
const { classifyShellReadiness } = require('./shellReadinessState.cjs');
const { inspectLocalForegroundShell } = require('./localForegroundShell.cjs');

const A = '\x1b]133;A\x07';
const B = '\x1b]133;B\x07';
const C = '\x1b]133;C\x07';
const D = '\x1b]133;D;0\x1b\\';
const ready = session => getFreshIdlePrompt(session) || getVisibleIdlePrompt(session);

class TestPty extends EventEmitter {
  writes = [];
  write(data) {
    this.writes.push(data);
    const marker = String(data).match(/(__NCMCP_[a-z0-9]+_[0-9a-f]+__)/i)?.[1];
    if (marker) queueMicrotask(() => this.emit('data', `${marker}_S\nOK\n${marker}_E:0\n`));
  }
}

test('OSC prompts reject pending input and continuations without writing any bytes', async () => {
  for (const prompt of ['review@local:~$ ', 'custom λ ', '> ']) {
    for (const pending of ['echo half-typed', ' ', 'echo "unfinished\r\n> ']) {
      const session = {};
      trackSessionIdlePrompt(session, A + prompt + B);
      assert.equal(ready(session), prompt);
      trackSessionIdlePrompt(session, pending);
      assert.equal(ready(session), '', JSON.stringify({ prompt, pending }));
      const pty = new TestPty();
      const result = await startPtyJob(pty, 'echo OK', {
        shellKind: 'posix', getReadyPrompt: () => ready(session), promptWaitTimeoutMs: 5, timeoutMs: 200,
      }).resultPromise;
      assert.equal(result.code, 'SHELL_NOT_READY');
      assert.deepEqual(pty.writes, []);
    }
  }
});

test('OSC B remains the input boundary when ZLE paints a right prompt and returns', () => {
  const paint = '\x1b[K\x1b[40C\x1b[32m项目 ✓\x1b[0m\x1b[46D\x1b[?2004h';
  const prompt = A + 'workspace\r\nbranch\r\ncustom λ ' + B;
  const session = {};
  for (const ch of prompt + paint) trackSessionIdlePrompt(session, ch);
  assert.equal(ready(session), 'custom λ ');
  trackSessionIdlePrompt(session, 'x\b');
  assert.equal(ready(session), '');
  trackSessionIdlePrompt(session, '\r' + prompt + paint);
  assert.equal(ready(session), '', 'redraw must not hide pending input');
  trackSessionIdlePrompt(session, C + D + prompt + paint);
  assert.equal(ready(session), 'custom λ ');
  for (const extra of [{ busy: true }, { waitingForInput: true }]) {
    assert.equal(ready({ ...session, ...extra }), '');
  }

  for (const suffix of [' ' + paint, 'x\b' + paint, paint.replace('46D', '45D'),
    paint.slice(0, -1), paint + ' ', paint + '\r\nPassword: ', paint + C, paint + D,
    '\x1b[K\x1b[40CPassword: \x1b[50D\x1b[?2004h', paint + A + 'dquote> ' + B + 'pending']) {
    const edited = {};
    trackSessionIdlePrompt(edited, prompt + suffix);
    assert.equal(ready(edited), '', JSON.stringify(suffix));
  }
});

test('OSC prompt start alone does not revive a stale cached prompt', () => {
  const session = {};
  trackSessionIdlePrompt(session, 'PS C:\\Users\\review> ');
  trackSessionIdlePrompt(session, A);
  assert.equal(ready(session), '');
  trackSessionIdlePrompt(session, '❯ ' + B);
  assert.equal(getFreshIdlePrompt(session), '');
  assert.equal(ready(session), '❯ ');
  assert.equal(resolveEffectiveShellKind('', ready(session), { loginShellHint: 'posix' }), 'posix');
});

test('OSC custom prompts need prompt-end B before arbitrary text can qualify', () => {
  const session = {};
  trackSessionIdlePrompt(session, A + 'custom λ ');
  assert.equal(ready(session), '');
  trackSessionIdlePrompt(session, B);
  assert.equal(ready(session), 'custom λ ');
});

test('A-only prompts remain ready after A is evicted from the rolling tail', () => {
  for (const split of [false, true]) {
    const session = {};
    const output = A + 'x'.repeat(4200) + '\r\nreview@local:~$ ';
    for (const chunk of split ? [...output] : [output]) trackSessionIdlePrompt(session, chunk);
    assert.equal(session.osc133Ready, true);
    assert.equal(session._promptTrackTail.length, 4096);
    assert.equal(getFreshIdlePrompt(session), 'review@local:~$ ');
    assert.equal(getVisibleIdlePrompt(session), 'review@local:~$ ');
    trackSessionIdlePrompt(session, 'x'.repeat(4200) + '\r\nroot@local:~# ');
    assert.equal(ready(session), 'root@local:~# ', 'subsequent evictions remain post-A');
    trackSessionIdlePrompt(session, 'pending');
    assert.equal(ready(session), '', 'eviction does not bypass pending-input checks');
  }
  const custom = {};
  trackSessionIdlePrompt(custom, A + 'x'.repeat(4200) + '\r\ncustom prompt ');
  assert.equal(ready(custom), '', 'A-only eviction still requires a whitelisted prompt');
});

test('A-only eviction preserves alternate-screen state at the retained tail start', () => {
  const session = {};
  trackSessionIdlePrompt(session, A + '\x1b[?1049h' + 'x'.repeat(4200) + '\r\nreview@local:~$ ');
  assert.equal(getVisibleIdlePrompt(session), '');
  assert.equal(ready(session), '', 'worker must not accept cached prompt text from a full-screen app');
  trackSessionIdlePrompt(session, '\x1b[?1049l\r\nreview@local:~$ ');
  assert.equal(getVisibleIdlePrompt(session), 'review@local:~$ ');
});

test('tail eviction never revives B-boundary input, redraws, or continuations', () => {
  for (const suffix of ['pending', 'echo "\r\n> ', 'x\r' + A + 'review@local:~$ ']) {
    const session = {};
    trackSessionIdlePrompt(session, A + 'review@local:~$ ' + B + suffix);
    trackSessionIdlePrompt(session, 'x'.repeat(4200) + '\r\nreview@local:~$ ');
    assert.equal(ready(session), '', JSON.stringify(suffix));
    assert.equal(classifyShellReadiness(session), 'busy');
  }
});

function localShellSession() {
  let foreground = { tpgid: 100, comm: 'bash', isInteractiveShell: true };
  const session = { type: 'local', _inspectForegroundShell: () => foreground };
  trackSessionIdlePrompt(session, A + 'root@pve:~# ' + B);
  assert.equal(session._osc133OwnerTpgid, 100);
  return { session, setForeground: value => { foreground = value; } };
}

test('local OSC owner survives C/D handoff races when entering or leaving a subshell', () => {
  const prompt = '# root @ pve in ~ [16:51:18]\n$ ';
  for (const tpgid of [200, 50]) {
    for (const read of [getFreshIdlePrompt, getVisibleIdlePrompt, classifyShellReadiness]) {
      const { session, setForeground } = localShellSession();
      setForeground({ tpgid, comm: 'zsh', isInteractiveShell: true });
      trackSessionIdlePrompt(session, C + D + '\r\n' + prompt);
      assert.equal(session._osc133OwnerTpgid, 100, 'C/D must not adopt the child/outer shell');
      assert.equal(session.osc133Ready, false);
      read(session);
      assert.equal(session.osc133Ready, null);
      assert.equal(session._osc133OwnerTpgid, null);
      assert.equal(session._osc133PromptStart, -1);
      assert.equal(session._osc133PromptEnd, -1);
      assert.equal(session._osc133PromptLine, null);
      assert.equal(session._osc133PromptColumn, 0);
      assert.equal(session._osc133PromptRedrawPending, false);
      assert.equal(session._osc133PromptContinued, false);
      assert.equal(getFreshIdlePrompt(session), prompt);
    }
  }
});

test('local foreground commands cannot clear OSC busy state with fake prompts', () => {
  for (const comm of ['cat', 'sleep', 'python3', 'vim', 'sudo', 'passwd', 'zsh']) {
    const { session, setForeground } = localShellSession();
    setForeground({ tpgid: 200, comm, isInteractiveShell: false });
    trackSessionIdlePrompt(session, C + D + '\r\nroot@pve:~# ');
    assert.equal(ready(session), '', comm);
    assert.equal(classifyShellReadiness(session), 'busy', comm);
    assert.equal(session.osc133Ready, false, comm);
    assert.equal(session._osc133OwnerTpgid, 100, comm);
  }
});

test('shell epoch changes still require recognized prompts and preserve blocking-input checks', () => {
  for (const tail of ['custom prompt ', 'Password: ', 'root@pve:~# pending']) {
    const { session, setForeground } = localShellSession();
    trackSessionIdlePrompt(session, C + '\r\n' + tail);
    setForeground({ tpgid: 200, comm: 'zsh', isInteractiveShell: true });
    assert.equal(ready(session), '', tail);
    assert.equal(session.osc133Ready, null);
    assert.equal(classifyShellReadiness(session), tail === 'Password: ' ? 'busy' : 'unknown');
  }
});

test('OSC epochs remain unchanged for same-owner shells, unavailable inspectors, and remote sessions', () => {
  for (const inspect of [
    () => ({ tpgid: 100, comm: 'zsh', isInteractiveShell: true }),
    () => null,
    () => { throw new Error('EACCES'); },
  ]) {
    const { session } = localShellSession();
    session._inspectForegroundShell = inspect;
    trackSessionIdlePrompt(session, C + '\r\nroot@pve:~# ');
    assert.equal(ready(session), '');
    assert.equal(classifyShellReadiness(session), 'busy');
    assert.equal(session.osc133Ready, false);
  }
  const remote = { protocol: 'ssh', proc: { pid: 100 }, _inspectForegroundShell: () => {
    assert.fail('must not inspect a remote session');
  } };
  trackSessionIdlePrompt(remote, A + 'root@pve:~# ' + B + C);
  assert.equal(remote._osc133OwnerTpgid, undefined);
  assert.equal(ready(remote), '');
});

test('B and ownerless C/D can establish a local OSC owner', () => {
  for (const marker of [B, C, D]) {
    const session = { protocol: 'local', _inspectForegroundShell: () => ({ tpgid: 100 }) };
    trackSessionIdlePrompt(session, marker);
    assert.equal(session._osc133OwnerTpgid, 100);
  }
});

test('Linux foreground inspection rejects noninteractive commands and handles inaccessible or changing processes', () => {
  const stat = (pid, comm, tpgid) => `${pid} (${comm}) S 1 ${pid} 1 34816 ${tpgid} 0 0`;
  const inspect = (comm, argv, { status = 'SigIgn:\t0000000000384004\n', ...options } = {}) => inspectLocalForegroundShell(50, {
    platform: 'linux',
    readFile: file => file === '/proc/50/stat' ? stat(50, 'outer (shell)', 200)
      : file.endsWith('/stat') ? stat(200, comm, 200)
        : file === '/proc/200/status' ? status : argv.join('\0') + '\0',
    ...options,
  });
  for (const argv of [['zsh'], ['/bin/zsh', '-l'], ['-zsh'], ['bash', '--login']]) {
    const comm = path.basename(argv[0]).replace(/^-/, '');
    assert.deepEqual(inspect(comm, argv), { tpgid: 200, comm, isInteractiveShell: true });
  }
  for (const [comm, argv] of [
    ['cat', ['cat']], ['sleep', ['sleep', '10']], ['zsh', ['zsh', '-c', 'sleep 10']],
    ['zsh', ['zsh', '-lic', 'sleep 10']], ['bash', ['bash', '--command=sleep 10']],
    ['bash', ['bash', 'script.sh']], ['bash', ['bash', '']], ['zsh', []],
  ]) assert.equal(inspect(comm, argv).isInteractiveShell, false, argv.join(' '));
  for (const status of ['Name:\tbash\n', 'SigIgn:\tinvalid\n',
    'SigIgn:\t0000000000300000\n', 'SigIgn:\t0000000000280000\n', 'SigIgn:\t0000000000180000\n']) {
    assert.equal(inspect('bash', ['bash'], { status }).isInteractiveShell, false, status);
  }
  assert.equal(inspect('bash', ['bash'], { status: 'SigIgn:\t8000000000384004\n' }).isInteractiveShell, true);
  for (const code of ['EACCES', 'ENOENT']) {
    assert.equal(inspect('zsh', ['zsh'], { readFile: () => { throw Object.assign(new Error(code), { code }); } }), null);
    assert.equal(inspect('bash', ['bash'], { readFile: file => {
      if (file === '/proc/200/status') throw Object.assign(new Error(code), { code });
      return file === '/proc/50/stat' ? stat(50, 'bash', 200)
        : file.endsWith('/stat') ? stat(200, 'bash', 200) : 'bash\0';
    } }), null);
  }
  assert.equal(inspect('zsh', ['zsh'], { platform: 'darwin', readFile: () => assert.fail('non-Linux') }), null);
  for (const pid of [undefined, null, -1, 0, NaN]) {
    assert.equal(inspectLocalForegroundShell(pid, { platform: 'linux', readFile: () => assert.fail('missing PID') }), null);
  }
  assert.equal(inspect('zsh', ['zsh'], { readFile: () => 'invalid stat' }), null);
  let rootReads = 0;
  assert.equal(inspect('zsh', ['zsh'], { readFile: file => file === '/proc/50/stat'
    ? stat(50, 'zsh', ++rootReads === 1 ? 200 : 300)
    : file.endsWith('/stat') ? stat(200, 'zsh', 200)
      : file === '/proc/200/status' ? 'SigIgn:\t0000000000384004\n' : 'zsh\0' }), null);
});

test('forked Bash subshell with inherited option-only argv cannot clear OSC busy state', () => {
  const foreground = inspectLocalForegroundShell(100, {
    platform: 'linux',
    readFile: file => {
      if (file === '/proc/100/stat') return '100 (bash) S 1 100 1 34816 200 0 0';
      if (file === '/proc/200/stat') return '200 (bash) S 100 200 1 34816 200 0 0';
      if (file === '/proc/200/cmdline') return 'bash\0--login\0';
      if (file === '/proc/200/status') return 'SigIgn:\t0000000000000000\n';
      assert.fail(`unexpected read: ${file}`);
    },
  });
  assert.deepEqual(foreground, { tpgid: 200, comm: 'bash', isInteractiveShell: false });
  const { session, setForeground } = localShellSession();
  setForeground(foreground);
  trackSessionIdlePrompt(session, C + D + '\r\nroot@pve:~# ');
  assert.equal(session.osc133Ready, false);
  assert.equal(ready(session), '');
  assert.equal(classifyShellReadiness(session), 'busy');
  assert.equal(session.osc133Ready, false);
  assert.equal(session._osc133OwnerTpgid, 100);
});

test('OSC busy and finished states survive 4KB tail eviction until a new prompt', () => {
  for (const marker of [C, D]) {
    const session = {};
    trackSessionIdlePrompt(session, A + 'review@local:~$ ' + B + marker);
    trackSessionIdlePrompt(session, 'x'.repeat(4200) + '\r\nreview@local:~$ ');
    assert.equal(session.osc133Ready, false);
    assert.equal(ready(session), '');
    trackSessionIdlePrompt(session, '\r\n' + A + 'custom λ ' + B);
    assert.equal(ready(session), 'custom λ ');
  }
});

test('OSC busy marker is retained even when it arrives inside one oversized chunk', () => {
  const session = {};
  trackSessionIdlePrompt(session, C + 'x'.repeat(4200) + '\r\nreview@local:~$ ');
  assert.equal(session.osc133Ready, false);
  assert.equal(ready(session), '');
});

test('OSC parser accepts complete BEL/ST parameterized markers but rejects prefixes and invalid opcodes', () => {
  for (const tail of ['\x1b]133;A', '\x1b]133;Aardvark\x07', '\x1b]133;C-more\x07']) {
    assert.equal(computeOsc133ReadyState(tail), null, JSON.stringify(tail));
  }
  assert.equal(computeOsc133ReadyState('\x1b]133;A;cl=m\x1b\\'), true);
  assert.equal(computeOsc133ReadyState(C + '\x1b]133;A'), false);
});

test('OSC secondary prompt markers never make unfinished input ready', () => {
  for (const prompt of ['> ', 'review@local:~$ ']) {
    const session = {};
    trackSessionIdlePrompt(session, A + 'custom λ ' + B + 'echo "\r\n');
    trackSessionIdlePrompt(session, '\x1b]133;A;k=s\x07' + prompt + B);
    assert.equal(session.osc133Ready, false);
    assert.equal(ready(session), '');
    assert.equal(computeOsc133ReadyState('\x1b]133;A;k=s\x07'), false);
  }
});

test('OSC markers and custom prompts survive every one-byte PTY split', () => {
  const session = {};
  for (const byte of '\x1b]133;A;cl=m\x1b\\custom λ \x1b]133;B\x1b\\') {
    trackSessionIdlePrompt(session, byte);
  }
  assert.equal(ready(session), 'custom λ ');
  for (const byte of C) trackSessionIdlePrompt(session, byte);
  assert.equal(ready(session), '');
});

test('OSC prompt recovery after erased input accepts only the original empty prompt', () => {
  const session = {};
  trackSessionIdlePrompt(session, A + 'custom λ ' + B + 'partial');
  assert.equal(ready(session), '');
  trackSessionIdlePrompt(session, '\r\x1b[2Kcustom λ ');
  assert.equal(ready(session), 'custom λ ');
  trackSessionIdlePrompt(session, 'echo "\r\n> ');
  trackSessionIdlePrompt(session, '\r\x1b[2Kcustom λ ');
  assert.equal(ready(session), '', 'continuation requires a new prompt cycle');
  trackSessionIdlePrompt(session, '\r\n' + A + 'custom λ ' + B);
  assert.equal(ready(session), '', 'newline and A/B do not prove cancellation');
  trackSessionIdlePrompt(session, C + D + A + 'custom λ ' + B);
  assert.equal(ready(session), 'custom λ ');
});

test('ambiguous backspace-space-backspace output never authorizes command injection', async () => {
  for (const prompt of ['review@local:~$ ', 'custom \u03bb ']) {
    for (const erased of ['x\b \b', 'xy\b \b\b \b',
      'hello' + '\b'.repeat(5) + ' '.repeat(5) + '\b'.repeat(5)]) {
      const session = {};
      trackSessionIdlePrompt(session, A + prompt + B);
      trackSessionIdlePrompt(session, erased);
      assert.equal(ready(session), '', JSON.stringify({ prompt, erased }));
      const pty = new TestPty();
      const result = await startPtyJob(pty, 'echo OK', {
        shellKind: 'posix', getReadyPrompt: () => ready(session), promptWaitTimeoutMs: 5, timeoutMs: 200,
      }).resultPromise;
      assert.equal(result.code, 'SHELL_NOT_READY');
      assert.deepEqual(pty.writes, []);
      trackSessionIdlePrompt(session, ' ');
      assert.equal(ready(session), '', 'a new space advances the input cursor');
      trackSessionIdlePrompt(session, '\b');
      assert.equal(ready(session), '', 'moving left must not erase a genuinely pending space');
      trackSessionIdlePrompt(session, ' \b');
      assert.equal(ready(session), '', 'moving right and left across a blank must remain pending');
    }
  }
});

test('real Bash line editing keeps ambiguous deletion and pending blanks gated', (t) => {
  if (process.platform === 'win32') return t.skip('requires a POSIX Bash PTY');
  const probe = spawnSync('python3', ['-c', 'import pty']);
  if (probe.error?.code === 'ENOENT') return t.skip('python3 is unavailable');
  assert.equal(probe.status, 0, probe.stderr?.toString());
  for (const args of [[], ['--wide-prompt']]) {
    const result = spawnSync('python3', [path.resolve(__dirname, '../../../scripts/fixtures/osc133-erase-input.py'), ...args],
      { encoding: 'utf8', timeout: 10_000 });
    if (result.status === 77) return t.skip('a UTF-8 locale is unavailable');
    assert.equal(result.status, 0, result.stderr);
    const scenarios = JSON.parse(result.stdout);
    assert.equal(scenarios.length, 27);
    const word = scenarios.find(({ name }) => name === 'Ctrl-W whole word');
    assert.ok(word.states.at(-1).raw.includes('\b'.repeat(5) + ' '.repeat(5) + '\b'.repeat(5)));
    const forward = scenarios.find(({ name }) => name === 'mixed forward delete');
    const kill = scenarios.find(({ name }) => name === 'indistinguishable mixed line kill');
    // The first leaves a genuine blank; the second empties input. Identical
    // output cannot certify which happened, so both must stay conservatively gated.
    assert.equal(forward.states.slice(1).map(({ raw }) => raw).join(''),
      kill.states.slice(1).map(({ raw }) => raw).join(''));
    for (const scenario of scenarios) {
      const session = {}, splitSession = {};
      for (const { step, raw, ready: expected } of scenario.states) {
        trackSessionIdlePrompt(session, raw);
        for (const ch of raw) {
          trackSessionIdlePrompt(splitSession, ch);
          if (!expected) assert.equal(Boolean(ready(splitSession)), false,
            `intermediate byte of ${scenario.name}: ${step}`);
        }
        assert.equal(Boolean(ready(session)), expected, `${scenario.name}: ${step}`);
        assert.equal(Boolean(ready(splitSession)), expected, `byte-split ${scenario.name}: ${step}`);
      }
    }
  }
});

test('real Bash vi replacement and multiline Ctrl-L remain unready through every packet boundary', async (t) => {
  if (process.platform === 'win32') return t.skip('requires a POSIX Bash PTY');
  const probe = spawnSync('python3', ['-c', 'import pty']);
  if (probe.error?.code === 'ENOENT') return t.skip('python3 is unavailable');
  assert.equal(probe.status, 0, probe.stderr?.toString());
  const result = spawnSync('python3', [path.resolve(__dirname, '../../../scripts/fixtures/osc133-erase-input.py'), '--risk-probes'],
    { encoding: 'utf8', timeout: 10_000 });
  if (result.status === 77) return t.skip('a UTF-8 locale is unavailable');
  assert.equal(result.status, 0, result.stderr);
  const scenarios = JSON.parse(result.stdout);
  assert.equal(scenarios.length, 2);
  assert.equal(scenarios[0].readline_line, ' ', 'commented readline buffer confirms vi replacement leaves real input');
  assert.equal(scenarios[0].states.slice(1).map(({ raw }) => raw).join(''), 'x\b \b');
  assert.equal(scenarios[1].readline_line, 'echo pending');
  const redraw = scenarios[1].states.at(-1).raw;
  assert.ok(redraw.includes(A + 'header\r\r\n'));
  assert.ok(redraw.includes(B), 'Ctrl-L redraw includes the input boundary before re-echo');
  for (const scenario of scenarios) {
    const session = {};
    for (const { step, raw, ready: expected } of scenario.states) {
      for (const ch of raw) {
        trackSessionIdlePrompt(session, ch);
        if (!expected) assert.equal(ready(session), '', `${scenario.name}: ${step}, intermediate packet`);
      }
      assert.equal(Boolean(ready(session)), expected, `${scenario.name}: ${step}`);
    }
    const pty = new TestPty();
    const result = await startPtyJob(pty, 'echo OK', {
      shellKind: 'posix', getReadyPrompt: () => ready(session), promptWaitTimeoutMs: 5, timeoutMs: 200,
    }).resultPromise;
    assert.equal(result.code, 'SHELL_NOT_READY');
    assert.deepEqual(pty.writes, []);
    // Repeated redraws, their own newlines, and secondary prompts cannot reset
    // uncertain input. Only a completed command lifecycle permits recovery.
    for (const text of ['\r\n' + A + 'header\r\nreview@local:~$ ' + B,
      '\x1b]133;A;k=s\x07> ' + B + A + 'custom ' + B]) {
      for (const ch of text) {
        trackSessionIdlePrompt(session, ch);
        assert.equal(ready(session), '');
      }
    }
    trackSessionIdlePrompt(session, C + D + A + 'custom ' + B);
    assert.equal(ready(session), 'custom ');
  }
});

test('same-row OSC redraw stays gated until a fresh prompt lifecycle', () => {
  const session = {}, prompt = 'review@local:~$ ';
  trackSessionIdlePrompt(session, A + prompt + B + 'x ');
  for (const ch of '\r' + A + prompt + B) {
    trackSessionIdlePrompt(session, ch);
    assert.equal(ready(session), '');
  }
  trackSessionIdlePrompt(session, '\r\n' + A + prompt + B);
  assert.equal(ready(session), '', 'a newline cannot clear the redraw latch');
  trackSessionIdlePrompt(session, 'x' + '\r' + A + prompt + B);
  assert.equal(ready(session), '');
  trackSessionIdlePrompt(session, C + D + A + prompt + B);
  assert.equal(ready(session), prompt);
});

test('OSC repeats complete execution and prompt cycles without stale prompt state', async () => {
  const session = {};
  for (const prompt of ['custom λ ', 'other ❯ ', 'review@local:~$ ']) {
    trackSessionIdlePrompt(session, '\r\n' + A + prompt + B);
    const pty = new TestPty();
    const result = await startPtyJob(pty, 'echo OK', {
      shellKind: 'posix', getReadyPrompt: () => ready(session), promptWaitTimeoutMs: 5, timeoutMs: 200,
    }).resultPromise;
    assert.equal(result.ok, true);
    assert.equal(pty.writes.length, 1);
    trackSessionIdlePrompt(session, C + 'output' + D);
    assert.equal(ready(session), '');
  }
});
