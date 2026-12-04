import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, realpathSync, rmSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { getTempFilePath } from '../electron/bridges/tempDirBridge.cjs';
import { gitDeleteBranchCommand, gitSwitchCommand, scopeGitBranchDraft } from './terminalGitHead';

test('the branch command stays inside the selected worktree with another repository in the shell environment', {
  skip: process.platform !== 'darwin' && process.platform !== 'linux',
}, t => {
  const fixture = realpathSync(mkdtempSync(getTempFilePath('git-switch-')));
  t.after(() => rmSync(fixture, { recursive: true, force: true }));
  const selected = path.join(fixture, "selected repo's worktree");
  const other = path.join(fixture, 'other');
  const branch = "topic/it's-ready";
  const git = (cwd: string, ...args: string[]) =>
    execFileSync('git', ['-C', cwd, ...args], { encoding: 'utf8' }).trim();

  for (const repo of [selected, other]) {
    mkdirSync(repo);
    git(repo, 'init', '--quiet', '--initial-branch=main');
    git(repo, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', '-c', 'commit.gpgSign=false',
      'commit', '--quiet', '--allow-empty', '-m', 'seed');
    git(repo, 'branch', branch);
  }
  const linked = path.join(fixture, 'linked worktree');
  git(selected, 'worktree', 'add', '--quiet', '--detach', linked);
  const command = gitSwitchCommand(linked, branch);
  assert.ok(command);
  execFileSync('/bin/sh', ['-c', command], {
    cwd: linked, env: { ...process.env, GIT_DIR: path.join(other, '.git'), GIT_WORK_TREE: other },
  });
  assert.equal(git(linked, 'branch', '--show-current'), branch);
  assert.equal(git(selected, 'branch', '--show-current'), 'main');
  assert.equal(git(other, 'branch', '--show-current'), 'main');
});

test('branch deletion stays in the selected worktree and applies Git deletion checks', {
  skip: process.platform !== 'darwin' && process.platform !== 'linux',
}, t => {
  const fixture = realpathSync(mkdtempSync(getTempFilePath('git-delete-')));
  t.after(() => rmSync(fixture, { recursive: true, force: true }));
  const selected = path.join(fixture, "selected repo's worktree");
  const other = path.join(fixture, 'other');
  const merged = "topic/it's-merged";
  const git = (cwd: string, ...args: string[]) =>
    execFileSync('git', ['-C', cwd, ...args], { encoding: 'utf8' }).trim();
  const commit = (cwd: string) => git(cwd, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
    '-c', 'commit.gpgSign=false', 'commit', '--quiet', '--allow-empty', '-m', 'fixture');
  for (const repo of [selected, other]) {
    mkdirSync(repo);
    git(repo, 'init', '--quiet', '--initial-branch=main');
    commit(repo);
    git(repo, 'branch', merged);
  }
  git(selected, 'switch', '--quiet', '-c', 'unmerged');
  commit(selected);
  git(selected, 'switch', '--quiet', 'main');
  const linked = path.join(fixture, 'linked');
  git(selected, 'worktree', 'add', '--quiet', '-b', 'occupied', linked);
  const deleteBranch = (branch: string, worktree = selected, force = false) => {
    const draft = gitDeleteBranchCommand(branch);
    assert.ok(draft);
    const text = scopeGitBranchDraft(worktree, force ? draft.replace(' -d ', ' -D ') : draft);
    assert.ok(text);
    return execFileSync('/bin/sh', ['-c', text], {
      cwd: worktree, stdio: 'pipe',
      env: { ...process.env, GIT_DIR: path.join(other, '.git'), GIT_WORK_TREE: other, GIT_COMMON_DIR: path.join(other, '.git') },
    });
  };
  assert.throws(() => deleteBranch('main'), /checked out|used by worktree/);
  assert.throws(() => deleteBranch('unmerged'), /not fully merged/);
  assert.throws(() => deleteBranch('occupied'), /checked out|used by worktree/);
  deleteBranch(merged, linked);
  assert.deepEqual(git(selected, 'branch', '--format=%(refname:short)').split('\n'), ['main', 'occupied', 'unmerged']);
  assert.equal(git(other, 'branch', '--list', merged), merged);
  deleteBranch('unmerged', selected, true);
  assert.equal(git(selected, 'branch', '--list', 'unmerged'), '');
});
