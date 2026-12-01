const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { test } = require('node:test');
const { getTempFilePath } = require('./tempDirBridge.cjs');
const { readLocalGitHead } = require('./localGitHead.cjs');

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
