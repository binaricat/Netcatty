import assert from 'node:assert/strict';
import test from 'node:test';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { createTerminalDirectoryIO } from './terminalDirectory';
import { createTerminalDirectoryController } from '../../application/state/terminalDirectoryController';
import { terminalCwdStore } from '../../application/state/terminalCwdStore';
import { directoryChangeCommand } from '../../domain/directoryPicker';
import { sameDirectoryPath } from '../../domain/directoryPath';

const require = createRequire(import.meta.url);
const quote = (value: string) => "'" + value.replace(/['\u2018\u2019\u201a\u201b]/g, quote => quote + quote) + "'";
// Real ConPTY is opt-in, like the existing PTY live fixtures. Use
// --test-force-exit because node-pty's Windows conout worker can retain a pipe
// after its process-exit event; every fixture still awaits shell exit/cleanup.
const enabled = process.platform === 'win32' && process.env.NETCATTY_DIRECTORY_WINDOWS_LIVE === '1';
const shells = enabled ? ['powershell.exe', process.env.NETCATTY_TEST_PWSH || 'pwsh.exe'] : [];

for (const executable of shells) {
  let shell: string | null = null;
  try { shell = fs.existsSync(executable) ? executable : execFileSync('where.exe', [executable], { encoding: 'utf8' }).split(/\r?\n/)[0].trim(); } catch { /* Optional PS7 install. */ }
  test(`native ConPTY Directory Picker: ${executable}`, { skip: !shell, timeout: 60000 }, async t => {
    const tempDir = require('../../electron/bridges/tempDirBridge.cjs');
    const { preparePowerShellDirectoryIntegration } = require('../../electron/bridges/powerShellDirectoryIntegration.cjs');
    const { readLocalSessionCwd } = require('../../electron/bridges/localSessionCwd.cjs');
    const pty = require('node-pty') as typeof import('node-pty');
    tempDir.ensureTempDir();
    const fixture = fs.realpathSync.native(fs.mkdtempSync(tempDir.getTempFilePath('native-powershell-directory-')));
    const name = "space ' [$]`;&!% \u2018\u2019\u201a\u201b 中文";
    const target = path.join(fixture, name);
    fs.mkdirSync(target);
    const plan = preparePowerShellDirectoryIntegration(shell, ['-NoLogo', '-NoProfile']);
    assert.ok(plan);
    // A controlled custom prompt in the managed fixture; no user profile edit.
    const script = plan.args.at(-1)!.slice(3, -1).replace(/''/g, "'");
    const source = fs.readFileSync(script, 'utf8').replace(/^\ufeff/, '');
    fs.writeFileSync(script, '\ufeff' + `function global:prompt { $global:PromptSuccess = $?; $global:PromptExit = $global:LASTEXITCODE; 'CUSTOM_READY> ' }\n` + source, 'utf8');
    const proc = pty.spawn(shell!, plan.args, {
      cwd: fixture, env: { ...process.env, ...plan.env }, cols: 160, rows: 40, useConptyDll: true,
    });
    const exited = new Promise<void>(resolve => { proc.onExit(() => resolve()); });
    plan.reader.setProcessId(proc.pid);
    let ready = false;
    let output = '';
    let lastRevision = 0;
    const subscription = proc.onData(data => {
      output += plan.reader.consume(data);
      const state = plan.reader.read().directoryState;
      if (state && state.revision > lastRevision) { lastRevision = state.revision; ready = true; }
    });
    const waitFor = async (condition: () => boolean, description: string) => {
      const deadline = Date.now() + 10000;
      while (!condition() && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 25));
      assert.ok(condition(), description + '\n' + output.slice(-2000));
    };
    const send = async (command: string) => {
      const revision = lastRevision;
      ready = false; plan.reader.invalidate(); proc.write(command + '\r');
      await waitFor(() => lastRevision > revision, 'original runspace reported its next prompt');
    };
    const id = 'conpty-' + executable;
    const writes: string[] = [];
    const io = createTerminalDirectoryIO({
      getSessionPwd: async () => readLocalSessionCwd({ pty: proc, directoryIntegration: plan.reader }),
      listLocalDir: async value => (await fs.promises.readdir(value, { withFileTypes: true })).map(entry => ({
        name: entry.name, type: entry.isDirectory() ? 'directory' : 'file', size: '', lastModified: '',
      })),
      realpathLocal: async value => fs.promises.realpath(value),
      writeToSession: (sessionId, data) => {
        assert.equal(sessionId, id); writes.push(data); ready = false; plan.reader.invalidate(); proc.write(data);
      },
    } as unknown as NetcattyBridge, id, { local: true, hostname: '', username: '', pathFlavor: 'win32' });
    const controller = createTerminalDirectoryController({
      sessionId: id, io, target: { authority: 'local:' + proc.pid, pathFlavor: 'win32' },
      buildChangeCommand: value => directoryChangeCommand(value, 'powershell', 'win32'),
      isCurrent: () => true, isReady: () => ready,
      publish: cwd => terminalCwdStore.setCwd(id, cwd, 'backend-strict'),
    });
    t.after(async () => {
      controller.dispose(); subscription.dispose(); proc.kill();
      let timer: ReturnType<typeof setTimeout> | undefined;
      await Promise.race([exited, new Promise<void>(resolve => { timer = setTimeout(resolve, 5000); })]);
      clearTimeout(timer); plan.cleanup();
      await fs.promises.rm(fixture, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
    });
    await waitFor(() => ready, 'PowerShell integration loaded under the existing execution policy');
    assert.ok(output.includes('CUSTOM_READY>'), 'original prompt survived');
    assert.ok(!output.includes('NetcattyDirectory='), 'private report never enters visible output');
    assert.equal(await controller.refresh(), fixture);
    assert.deepEqual((await io.list(fixture)).entries.map(entry => entry.name), [name]);
    await controller.change(target, new AbortController().signal, () => {}, fixture);
    assert.equal(await io.cwd(), target);
    assert.equal(writes.length, 1);
    await send(`Set-Location -LiteralPath ${quote(fixture)}`);
    assert.equal(await controller.refresh(), fixture, 'manual cd uses the same runspace');
    await send(`Start-Sleep -Milliseconds 350; Set-Location -LiteralPath ${quote(target)}`);
    assert.equal(await controller.refresh(), target, 'delayed cd follows the next prompt');
    await send('Set-Location HKLM:\\SOFTWARE');
    await assert.rejects(controller.refresh(), { code: 'nonFilesystem' });
    assert.equal(terminalCwdStore.getCwd(id), null, 'provider change clears the previous filesystem cwd');
    await assert.rejects(controller.list(fixture, new AbortController().signal), { code: 'nonFilesystem' });
    await send(`Set-Location -LiteralPath ${quote(fixture)}`);
    assert.equal(await controller.refresh(), fixture);
    await send('cmd.exe /c exit 7');
    await send('Write-Output ("PROMPT_STATUS:" + $global:PromptSuccess + ":" + $global:PromptExit)');
    assert.ok(output.includes('PROMPT_STATUS:False:7'), 'original prompt sees command status and LASTEXITCODE');
    await send('Set-Location -LiteralPath "C:\\netcatty-nonexistent-directory-98235"');
    assert.equal(await controller.refresh(), fixture, 'failed manual cd never reports the requested directory');
    await send(`New-PSDrive -Name NetcattyTest -PSProvider FileSystem -Root ${quote(fixture)} | Out-Null; Set-Location NetcattyTest:\\`);
    assert.ok(sameDirectoryPath(await controller.refresh(), fixture, 'win32'), 'PSDrive paths report the underlying native ProviderPath');
    if (process.env.NETCATTY_TEST_UNC) {
      await send(`Set-Location -LiteralPath ${quote(process.env.NETCATTY_TEST_UNC)}`);
      assert.equal(await controller.refresh(), process.env.NETCATTY_TEST_UNC, 'UNC remains a native filesystem authority');
      await io.list(process.env.NETCATTY_TEST_UNC);
    }
    await send('Set-Location Env:');
    await assert.rejects(controller.refresh(), { code: 'nonFilesystem' });
    await send(`Set-Location -LiteralPath ${quote(fixture)}`);
    ready = false; plan.reader.invalidate();
    proc.write('function global:prompt { "REPLACED_PROMPT> " }\r');
    await waitFor(() => output.includes('REPLACED_PROMPT>'), 'user prompt replacement remains usable');
    assert.equal(plan.reader.read().success, false, 'replaced integration cannot keep the old report alive');
  });

  test(`execution policy blocks directory integration without bypass: ${executable}`, {
    skip: !shell, timeout: 20000,
  }, async t => {
    const tempDir = require('../../electron/bridges/tempDirBridge.cjs');
    const { preparePowerShellDirectoryIntegration } = require('../../electron/bridges/powerShellDirectoryIntegration.cjs');
    const pty = require('node-pty') as typeof import('node-pty');
    tempDir.ensureTempDir();
    const fixture = fs.realpathSync.native(fs.mkdtempSync(tempDir.getTempFilePath('restricted-powershell-directory-')));
    const plan = preparePowerShellDirectoryIntegration(shell, ['-NoLogo', '-NoProfile']);
    // Apply Restricted to this test child; product startup honors user policy.
    const proc = pty.spawn(shell!, ['-ExecutionPolicy', 'Restricted', ...plan.args], {
      cwd: fixture, env: { ...process.env, ...plan.env }, cols: 160, rows: 40, useConptyDll: true,
    });
    plan.reader.setProcessId(proc.pid);
    const exited = new Promise<void>(resolve => { proc.onExit(() => resolve()); });
    let output = '';
    const subscription = proc.onData(data => { output += plan.reader.consume(data); });
    t.after(async () => {
      subscription.dispose(); proc.kill();
      let timer: ReturnType<typeof setTimeout> | undefined;
      await Promise.race([exited, new Promise<void>(resolve => { timer = setTimeout(resolve, 5000); })]);
      clearTimeout(timer); plan.cleanup();
      await fs.promises.rm(fixture, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
    });
    proc.write("[Console]::WriteLine('__NETCATTY_POLICY_ALIVE__'); foreach ($record in $Error) { [Console]::WriteLine($record.Exception.GetType().FullName) }\r");
    const deadline = Date.now() + 10000;
    const policyBlocked = () => output.includes('PSSecurityException')
      || output.includes('Do you want to run software from this untrusted publisher?');
    while (!policyBlocked() && Date.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    // PS7 may first ask whether its signed PSReadLine format file is trusted.
    // Preserve the native trust decision for the user.
    assert.ok(policyBlocked(), output.slice(-2000));
    assert.equal(plan.reader.read().success, false, 'blocked script cannot claim native directory support');
  });
}

test('real Windows terminal bridge strips reports and invalidates runspace cwd on submitted input', {
  skip: !enabled, timeout: 30000,
}, async t => {
  const bridge = require('../../electron/bridges/terminalBridge.cjs');
  const tempDir = require('../../electron/bridges/tempDirBridge.cjs');
  const { readLocalSessionCwd } = require('../../electron/bridges/localSessionCwd.cjs');
  tempDir.ensureTempDir();
  const fixture = fs.realpathSync.native(fs.mkdtempSync(tempDir.getTempFilePath('bridge-powershell-directory-')));
  const sessions = new Map();
  let output = '';
  const sender = Object.assign(new EventEmitter(), { id: 112, isDestroyed: () => false,
    send(channel: string, payload: { data?: string }) { if (channel === 'netcatty:data') output += payload.data ?? ''; } });
  bridge.init({ sessions, electronModule: { webContents: { fromId: () => sender } } });
  await bridge.startLocalSession({ sender }, { sessionId: 'bridge-native-ps', shell:
    path.join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe'),
    shellArgs: ['-NoLogo'], cwd: fixture });
  const session = sessions.get('bridge-native-ps');
  assert.ok(session.directoryIntegration);
  const exited = new Promise<void>(resolve => { session.proc.onExit(() => resolve()); });
  t.after(async () => {
    session.proc.kill();
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([exited, new Promise<void>(resolve => { timer = setTimeout(resolve, 5000); })]);
    clearTimeout(timer);
    await fs.promises.rm(fixture, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  });
  const waitFor = async (condition: () => boolean) => {
    const deadline = Date.now() + 8000;
    while (!condition() && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 25));
    assert.ok(condition(), output.slice(-2000));
  };
  await waitFor(() => session.directoryIntegration.read().success);
  assert.equal((await readLocalSessionCwd(session)).cwd, fixture);
  bridge.writeToSession({}, { sessionId: 'bridge-native-ps', data: 'Start-Sleep -Milliseconds 500; Set-Location Env:\r' });
  assert.equal((await readLocalSessionCwd(session)).success, false, 'accepted input invalidates the old prompt report immediately');
  await waitFor(() => session.directoryIntegration.read().directoryState?.provider === 'Environment');
  assert.equal((await readLocalSessionCwd(session)).success, false);
  await new Promise(resolve => setTimeout(resolve, 100));
  assert.equal(output.includes('NetcattyDirectory='), false);
  assert.equal(String(session.lastIdlePrompt).includes('NetcattyDirectory='), false);
  session.proc.write(`Set-Location -LiteralPath ${quote(fixture)}\r`);
  assert.equal(session.directoryIntegration.read().success, false, 'direct AI/snippet PTY writes invalidate reports too');
  await waitFor(() => session.directoryIntegration.read().success);
});

test('native CMD lists and changes directories through the original ConPTY session', {
  skip: !enabled, timeout: 60000,
}, async t => {
  const bridge = require('../../electron/bridges/terminalBridge.cjs');
  const tempDir = require('../../electron/bridges/tempDirBridge.cjs');
  const { readLocalSessionCwd } = require('../../electron/bridges/localSessionCwd.cjs');
  tempDir.ensureTempDir();
  const fixture = fs.realpathSync.native(fs.mkdtempSync(tempDir.getTempFilePath('native-cmd-directory-')));
  const id = 'bridge-native-cmd';
  const target = path.join(fixture, 'space & (parentheses) ^ \u4e2d');
  const expandable = path.join(fixture, '%PATH%!');
  fs.mkdirSync(target);
  fs.mkdirSync(expandable);
  const sessions = new Map();
  let output = '';
  let proc: import('node-pty').IPty | undefined;
  let exited = Promise.resolve();
  t.after(async () => {
    proc?.kill();
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([exited, new Promise<void>(resolve => { timer = setTimeout(resolve, 5000); })]);
    clearTimeout(timer);
    await fs.promises.rm(fixture, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  });
  const sender = Object.assign(new EventEmitter(), { id: 113, isDestroyed: () => false,
    send(channel: string, payload: { data?: string }) { if (channel === 'netcatty:data') output += payload.data ?? ''; } });
  bridge.init({ sessions, electronModule: { webContents: { fromId: () => sender } } });
  await bridge.startLocalSession({ sender }, { sessionId: id, shell: process.env.ComSpec || 'cmd.exe',
    shellArgs: ['/d', '/e:on', '/v:on'], cwd: fixture, cols: 250 });
  const session = sessions.get(id);
  proc = session.proc;
  exited = new Promise<void>(resolve => { proc!.onExit(() => resolve()); });
  const read = () => readLocalSessionCwd(session);
  const waitFor = async (condition: () => boolean | Promise<boolean>) => {
    const deadline = Date.now() + 12000;
    while (Date.now() < deadline) {
      if (await condition()) return;
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    assert.fail(output.slice(-2000));
  };
  const send = (data: string) => bridge.writeToSession({}, { sessionId: id, data });
  const io = createTerminalDirectoryIO({
    getSessionPwd: async () => read(),
    listLocalDir: async (cwd: string) => fs.readdirSync(cwd, { withFileTypes: true }).map(entry => ({ name: entry.name, type: entry.isDirectory() ? 'directory' : 'file' })),
    realpathLocal: async (cwd: string) => fs.realpathSync.native(cwd),
    writeToSession: (_id: string, data: string) => send(data),
  } as unknown as NetcattyBridge, id, { local: true, hostname: 'localhost', username: '', pathFlavor: 'win32', windowsShell: 'cmd' });
  const controller = createTerminalDirectoryController({ sessionId: id, io, isCurrent: () => true, isReady: () => true,
    target: { authority: id, pathFlavor: 'win32' }, publish: () => {},
    buildChangeCommand: value => directoryChangeCommand(value, 'cmd', 'win32') });
  const signal = new AbortController().signal;
  t.after(() => controller.dispose());
  await waitFor(async () => (await read()).cwd === fixture);
  const outputStart = output.length;
  send('doskey cd=echo CMD_ALIAS\r');
  await waitFor(async () => output.slice(outputStart).includes(fixture + '>') && (await read()).cwd === fixture);
  assert.deepEqual((await controller.list(fixture, signal)).entries.map(entry => entry.path).sort(), [expandable, target].sort());
  await assert.rejects(controller.change(expandable, signal, () => assert.fail('unsafe path was sent')), { code: 'unsupportedPath' });
  await controller.change(target, signal, () => {});
  assert.equal(await controller.refresh(), target);
  await controller.change(fixture, signal, () => {});
  assert.equal(await controller.refresh(), fixture);

  // A nested CMD inherits the private prompt, but cannot authorize operations.
  send('cmd /d\r');
  const nestedStart = output.length;
  await waitFor(() => output.slice(nestedStart).includes('(c) Microsoft Corporation'));
  await waitFor(() => output.slice(nestedStart).includes(fixture + '>'));
  assert.equal((await read()).success, false);
  await assert.rejects(io.list(fixture), { code: 'cmdIntegrationUnavailable' });
  send('exit\r');
  await waitFor(async () => (await read()).cwd === fixture);
  assert.ok(!output.includes('NetcattyCmdDirectory='));

  // A temporary drive proves that /d switches the active drive as well as cwd.
  const drive = 'ZYXWVUT'.split('').map(letter => letter + ':').find(candidate => !fs.existsSync(candidate + '\\'));
  assert.ok(drive, 'available temporary drive');
  execFileSync('subst.exe', [drive, fixture]);
  try {
    await controller.change(drive + '\\', signal, () => {});
    assert.equal(await controller.refresh(), drive + '\\');
    await controller.change(fixture, signal, () => {});
  } finally { execFileSync('subst.exe', [drive, '/d']); }
});

test('Git Bash ConPTY lists and changes directories in the original shell', { skip: !enabled, timeout: 60000 }, async t => {
  const { discoverShells } = require('../../electron/bridges/shellDiscovery.cjs');
  const gitBash = discoverShells().find((shell: { id: string }) => shell.id === 'git-bash');
  if (!gitBash) return t.skip('Git for Windows is required');
  const { prepareGitBashDirectoryIntegration } = require('../../electron/bridges/gitBashDirectoryIntegration.cjs');
  const tempDir = require('../../electron/bridges/tempDirBridge.cjs');
  const pty = require('node-pty') as typeof import('node-pty');
  tempDir.ensureTempDir();
  const fixture = fs.realpathSync.native(fs.mkdtempSync(tempDir.getTempFilePath('git-bash-directory-')));
  const name = "space ' [$]`;&!% \u4e2d\u6587";
  const target = path.join(fixture, name);
  fs.mkdirSync(target);
  const plan = prepareGitBashDirectoryIntegration(gitBash.command, gitBash.args, process.env, gitBash.command);
  assert.ok(plan);
  const proc = pty.spawn(gitBash.command, gitBash.args, {
    cwd: fixture, env: { ...process.env, TERM: 'xterm-256color' }, cols: 140, rows: 40, useConptyDll: true,
  });
  const exited = new Promise<void>(resolve => { proc.onExit(() => resolve()); });
  t.after(async () => {
    try { proc.kill(); } catch { /* The shell may already have exited. */ }
    await exited;
    fs.rmSync(fixture, { recursive: true, force: true });
  });
  plan.reader.setProcessId(proc.pid);
  let output = '';
  proc.onData(data => { output += data; });
  const send = (data: string) => { plan.reader.invalidate(); proc.write(data); };
  const io = createTerminalDirectoryIO({
    getSessionPwd: () => plan.reader.read(),
    listLocalDir: async (value: string) => fs.readdirSync(value, { withFileTypes: true }).map(entry => ({
      name: entry.name, type: entry.isDirectory() ? 'directory' : 'file',
    })),
    realpathLocal: async (value: string) => fs.realpathSync.native(value),
    writeToSession: (_id: string, data: string) => send(data),
  } as unknown as NetcattyBridge, 'git-bash', { local: true, hostname: '', username: '', pathFlavor: 'win32', windowsShell: 'git-bash' });
  const waitFor = async (check: () => boolean | Promise<boolean>) => {
    const deadline = Date.now() + 12000;
    while (Date.now() < deadline) {
      if (await check()) return;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    assert.fail(output.slice(-2000));
  };
  const at = (value: string) => async () => sameDirectoryPath(await io.cwd().catch(() => ''), value, 'win32');
  await waitFor(() => output.includes('$ '));
  await waitFor(at(fixture));
  assert.deepEqual((await io.list(fixture)).entries.map(entry => entry.name), [name]);
  const controller = createTerminalDirectoryController({ sessionId: 'git-bash', io,
    target: { authority: 'local:' + proc.pid, pathFlavor: 'win32' }, publish: () => {},
    isCurrent: () => true, isReady: () => true,
    buildChangeCommand: value => directoryChangeCommand(value, 'git-bash', 'win32'),
  });
  t.after(() => controller.dispose());
  const signal = new AbortController().signal;
  await controller.change(target, signal, () => {});
  await waitFor(at(target));
  await controller.change(fixture, signal, () => {});
  await waitFor(at(fixture));
  const nestedStart = output.length;
  send("PS1='NETCATTY-NESTED> ' bash --noprofile --norc -i\r");
  await waitFor(() => output.slice(nestedStart).endsWith('NETCATTY-NESTED> '));
  await assert.rejects(io.list(fixture), { code: 'gitBashIntegrationUnavailable' });
  send('exit\r');
  await waitFor(at(fixture));
  send('exit\r');
});

test('Cygwin ConPTY browses POSIX paths and follows directory links in the original Bash', { skip: !enabled, timeout: 90000 }, async t => {
  const { discoverShells } = require('../../electron/bridges/shellDiscovery.cjs');
  const cygwin = discoverShells().find((shell: { id: string }) => shell.id === 'cygwin');
  if (!cygwin) return t.skip('Cygwin is required');
  const { prepareCygwinDirectoryIntegration } = require('../../electron/bridges/cygwinDirectoryIntegration.cjs');
  const tempDir = require('../../electron/bridges/tempDirBridge.cjs');
  const pty = require('node-pty') as typeof import('node-pty');
  tempDir.ensureTempDir();
  const fixture = fs.mkdtempSync(tempDir.getTempFilePath('cygwin-directory-'));
  const name = "space ' [$]`;&!% \u4e2d\u6587";
  fs.mkdirSync(path.join(fixture, name));
  fs.mkdirSync(path.join(fixture, '.hidden'));
  const args = ['--noprofile', '--norc', '-i'];
  const env = { ...process.env, TERM: 'xterm-256color', LC_ALL: 'C.UTF-8', PS1: 'CYGWIN-READY> ' };
  const plan = prepareCygwinDirectoryIntegration(cygwin.command, args, env, cygwin.command);
  assert.ok(plan);
  execFileSync(path.join(path.dirname(cygwin.command), 'ln.exe'), ['-s', name, 'link'], { cwd: fixture, env });
  execFileSync(path.join(path.dirname(cygwin.command), 'ln.exe'), ['-s', 'loop', 'loop'], { cwd: fixture, env });
  const proc = pty.spawn(cygwin.command, args, { cwd: fixture, env, cols: 140, rows: 40, useConptyDll: true });
  const exited = new Promise<void>(resolve => { proc.onExit(() => resolve()); });
  t.after(async () => {
    plan.cleanup();
    try { proc.kill(); } catch { /* The shell may already have exited. */ }
    await exited;
    fs.rmSync(fixture, { recursive: true, force: true });
  });
  const other = pty.spawn(cygwin.command, args, { cwd: fixture, env, cols: 140, rows: 40, useConptyDll: true });
  const otherExited = new Promise<void>(resolve => { other.onExit(() => resolve()); });
  t.after(async () => {
    try { other.kill(); } catch { /* The shell may already have exited. */ }
    await otherExited;
  });
  let otherReady = false;
  other.onData(data => { otherReady ||= data.includes('CYGWIN-READY> '); });
  plan.reader.setProcessId(proc.pid);
  let output = '';
  proc.onData(data => { output += data; });
  const send = (data: string) => { plan.reader.invalidate(); proc.write(data); };
  const io = createTerminalDirectoryIO({
    getSessionPwd: () => plan.reader.read(),
    readLocalSessionDirectory: (_id: string, operation: string, target: string) => plan.reader.readPath(operation, target),
    writeToSession: (_id: string, data: string) => send(data),
  } as unknown as NetcattyBridge, 'cygwin', { local: true, hostname: '', username: '', windowsShell: 'cygwin' });
  const waitFor = async (check: () => boolean | Promise<boolean>) => {
    const deadline = Date.now() + 12000;
    while (Date.now() < deadline) {
      if (await check()) return;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    assert.fail(output.slice(-2000));
  };
  const cwd = execFileSync(path.join(path.dirname(cygwin.command), 'cygpath.exe'), ['-au', '.'], { cwd: fixture, env, encoding: 'utf8' }).trim().replace(/\/$/, '');
  const at = (target: string) => async () => await io.cwd().catch(() => '') === target;
  await waitFor(() => otherReady && output.includes('CYGWIN-READY> '));
  const first = await plan.reader.read();
  assert.equal(first.cwd, cwd, JSON.stringify(first));
  assert.deepEqual((await io.list(cwd)).entries.map(entry => entry.name).sort(), ['.hidden', 'link', name]);
  const controller = createTerminalDirectoryController({ sessionId: 'cygwin', io,
    target: { authority: 'cygwin:' + proc.pid, pathFlavor: 'posix' }, publish: () => {},
    isCurrent: () => true, isReady: () => true,
    buildChangeCommand: value => directoryChangeCommand(value, 'cygwin', 'posix'),
  });
  t.after(() => controller.dispose());
  const signal = new AbortController().signal;
  await controller.change(cwd + '/link', signal, () => {});
  await waitFor(at(cwd + '/' + name));
  await controller.change(cwd, signal, () => {});
  await waitFor(at(cwd));
  const driveRoot = '/' + cwd.split('/').slice(1, 3).join('/');
  await controller.change(driveRoot, signal, () => {});
  await waitFor(at(driveRoot));
  assert.ok((await io.list(driveRoot)).entries.length > 0);
  await controller.change(cwd, signal, () => {});
  await waitFor(at(cwd));
  const nestedStart = output.length;
  send("PS1='CYGWIN-NESTED> ' /bin/bash --noprofile --norc -i\r");
  await waitFor(() => output.slice(nestedStart).includes('CYGWIN-NESTED> '));
  await assert.rejects(io.cwd(), { code: 'cygwinIntegrationUnavailable' });
  await assert.rejects(io.list(cwd), { code: 'unavailable' });
  send('exit\r');
  await waitFor(at(cwd));
  other.write('exit\r');
  send('exit\r');
});
