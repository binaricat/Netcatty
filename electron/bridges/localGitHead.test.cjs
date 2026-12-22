const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { test } = require('node:test');
const { getTempFilePath } = require('./tempDirBridge.cjs');
const { readLocalGitHead, localGitBranches } = require('./localGitHead.cjs');

const supported = process.platform === 'darwin' || process.platform === 'linux';

test('local Git probe keeps HEAD attached to the selected worktree', { skip: !supported }, async t => {
  const fixture = fs.mkdtempSync(getTempFilePath('git-head-'));
  t.after(() => fs.rmSync(fixture, { recursive: true, force: true }));
  const outside = fs.realpathSync(fixture);
  const primary = path.join(outside, 'primary repo');
  const linked = path.join(outside, 'linked worktree');
  fs.mkdirSync(primary);
  const git = (...args) => execFileSync('git', ['-C', primary, ...args], { encoding: 'utf8' }).trim();
  git('init', '--quiet', '--initial-branch=main');
  assert.deepEqual(await readLocalGitHead(primary), { kind: 'branch', worktreeRoot: primary, name: 'main' });
  git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', '-c', 'commit.gpgSign=false',
    'commit', '--quiet', '--allow-empty', '-m', 'seed');
  git('worktree', 'add', '--quiet', '-b', 'topic/linked', linked);
  const child = path.join(linked, "child ' [$]");
  fs.mkdirSync(child);
  assert.deepEqual(await readLocalGitHead(child), { kind: 'branch', worktreeRoot: linked, name: 'topic/linked' });
  const hash = git('rev-parse', '--short', 'HEAD');
  execFileSync('git', ['-C', linked, 'switch', '--quiet', '--detach']);
  assert.deepEqual(await readLocalGitHead(child), { kind: 'detached', worktreeRoot: linked, hash });
  assert.deepEqual(await readLocalGitHead(primary), { kind: 'branch', worktreeRoot: primary, name: 'main' });
  assert.deepEqual(await readLocalGitHead(outside), { kind: 'outside-worktree' });
});

test('local Git probe finds login-shell Git with a restricted desktop PATH', { skip: !supported }, async t => {
  const { invalidateShellEnvCache } = require('./ai/shellUtils.cjs');
  const fixture = fs.mkdtempSync(getTempFilePath('git-login-path-'));
  const repo = fs.realpathSync(fixture);
  const loginShell = path.join(repo, 'login-shell');
  const loginBin = path.join(repo, 'login-bin');
  const desktopBin = path.join(repo, 'desktop-bin');
  const gitSelected = path.join(repo, 'git-selected');
  const git = execFileSync('/bin/sh', ['-c', 'command -v git'], { encoding: 'utf8' }).trim();
  execFileSync(git, ['init', '--quiet', '--initial-branch=main', repo]);
  fs.mkdirSync(loginBin);
  fs.mkdirSync(desktopBin);
  fs.writeFileSync(loginShell, '#!/bin/sh\nprintf "PATH=%s\\n" "$NETCATTY_TEST_LOGIN_BIN"\n', { mode: 0o700 });
  fs.writeFileSync(path.join(loginBin, 'git'), '#!/bin/sh\n: > "$NETCATTY_TEST_GIT_SELECTED"\nexec "$NETCATTY_TEST_ORIGINAL_GIT" "$@"\n', { mode: 0o700 });
  const fixtureEnv = {
    SHELL: loginShell,
    PATH: desktopBin,
    NETCATTY_TEST_LOGIN_BIN: loginBin,
    NETCATTY_TEST_GIT_SELECTED: gitSelected,
    NETCATTY_TEST_ORIGINAL_GIT: git,
  };
  const savedEnv = Object.fromEntries(Object.keys(fixtureEnv).map(key => [key, process.env[key]]));
  t.after(() => {
    for (const [key, value] of Object.entries(savedEnv)) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
    invalidateShellEnvCache();
    fs.rmSync(fixture, { recursive: true, force: true });
  });
  Object.assign(process.env, fixtureEnv);
  invalidateShellEnvCache();

  assert.deepEqual(await readLocalGitHead(repo), { kind: 'branch', worktreeRoot: repo, name: 'main' });
  assert.equal(fs.existsSync(gitSelected), true);
  fs.unlinkSync(gitSelected);
  assert.deepEqual(await readLocalGitHead(repo, desktopBin), { kind: 'unavailable' });
  assert.equal(fs.existsSync(gitSelected), false);
});

test('local branch menu lists local refs and reads the selected worktree HEAD', { skip: !supported }, async t => {
  const fixture = fs.mkdtempSync(getTempFilePath('git-branches-'));
  t.after(() => fs.rmSync(fixture, { recursive: true, force: true }));
  const primary = fs.realpathSync(fixture);
  const linked = path.join(primary, 'linked worktree');
  const git = (cwd, ...args) => execFileSync('git', ['-C', cwd, ...args], { encoding: 'utf8' }).trim();
  const commit = (message) => git(primary, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
    '-c', 'commit.gpgSign=false', 'commit', '--quiet', '-m', message);
  git(primary, 'init', '--quiet', '--initial-branch=main');
  assert.deepEqual(await localGitBranches(primary, undefined, primary), {
    kind: 'branches', head: { kind: 'branch', name: 'main', worktreeRoot: primary }, branches: [],
  });
  fs.writeFileSync(path.join(primary, 'tracked'), 'main\n');
  git(primary, 'add', 'tracked');
  commit('seed');
  git(primary, 'worktree', 'add', '--quiet', '-b', 'linked', linked);
  git(primary, 'switch', '--quiet', '-c', "topic/it's-$special");
  fs.writeFileSync(path.join(primary, 'tracked'), 'topic\n');
  git(primary, 'add', 'tracked');
  commit('topic');
  git(primary, 'update-ref', 'refs/remotes/origin/remote-only', 'HEAD');
  git(primary, 'switch', '--quiet', 'main');
  const expected = { kind: 'branch', name: 'linked', worktreeRoot: linked };
  assert.deepEqual(await localGitBranches(linked, undefined, linked), {
    kind: 'branches', head: expected, branches: ['linked', 'main', "topic/it's-$special"],
  });
  assert.deepEqual(await localGitBranches(linked, undefined, primary), { kind: 'unavailable' });
  git(linked, 'switch', '--quiet', '--detach');
  const detached = await localGitBranches(linked, undefined, linked);
  assert.equal(detached.kind, 'branches');
  assert.equal(detached.head.kind, 'detached');
});
