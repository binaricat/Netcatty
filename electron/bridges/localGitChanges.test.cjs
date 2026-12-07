const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { test } = require('node:test');
const { getTempFilePath } = require('./tempDirBridge.cjs');
const { localGitChanges } = require('./localGitChanges.cjs');

const supported = process.platform === 'darwin' || process.platform === 'linux';
const summary = (files, additions, deletions) => ({ kind: 'summary', files, additions, deletions });
const unavailable = { kind: 'unavailable' };

function fixture(t) {
  const temp = fs.mkdtempSync(getTempFilePath('git-changes-'));
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  const root = fs.realpathSync(temp);
  const gitAt = (cwd, ...args) => execFileSync('git', [
    '-C', cwd, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
    '-c', 'commit.gpgSign=false', ...args,
  ], { encoding: 'utf8' }).trim();
  const git = (...args) => gitAt(root, ...args);
  git('init', '--quiet', '--initial-branch=main');
  const write = (file, contents) => fs.writeFileSync(path.join(root, file), contents);
  const read = (refresh = true) => localGitChanges(root, process.env.PATH, root, refresh);
  const commit = () => git('commit', '--quiet', '-m', 'fixture');
  return { root, git, gitAt, write, read, commit };
}

test('Git Changes counts the worktree net against HEAD and does not touch the index', { skip: !supported }, async t => {
  const { root, git, write, read, commit } = fixture(t);
  write('mixed', 'head\nkeep\n');
  write('reverted', 'head\n');
  git('add', '.');
  commit();
  assert.deepEqual(await read(), summary(0, 0, 0));
  write('mixed', 'staged\nkeep\n');
  write('reverted', 'staged\n');
  write('removed-before-commit', 'staged\n');
  git('add', '.');
  write('mixed', 'worktree\nkeep\nextra\n');
  write('reverted', 'head\n');
  fs.unlinkSync(path.join(root, 'removed-before-commit'));
  const indexPath = path.join(root, '.git', 'index');
  const index = fs.readFileSync(indexPath);
  const indexMtime = fs.statSync(indexPath).mtimeMs;
  assert.deepEqual(await read(), summary(1, 2, 1));
  assert.deepEqual(fs.readFileSync(indexPath), index);
  assert.equal(fs.statSync(indexPath).mtimeMs, indexMtime);
});

test('Git Changes handles unborn HEAD, binary, rename, untracked and ignored files', { skip: !supported }, async t => {
  const { git, write, read, commit } = fixture(t);
  assert.deepEqual(await read(), summary(0, 0, 0));
  write('text\told\nname', 'one\ntwo\nthree\nfour\n');
  write('binary', Buffer.from([0, 1]));
  write('.gitignore', 'ignored\n');
  git('add', '.');
  write('text\told\nname', 'one\ntwo\nthree\nfour\nfive\n');
  write('ignored', 'ignored\n');
  write('loose\tfile\n', 'not included in line counts\n');
  assert.deepEqual(await read(), summary(4, 6, 0));
  commit();
  git('mv', 'text\told\nname', 'text\tnew\nname');
  write('text\tnew\nname', 'one\ntwo\nthree\nfour\nchanged\n');
  write('binary', Buffer.from([0, 2]));
  assert.deepEqual(await read(), summary(3, 1, 0));
  git('rm', '-f', 'binary');
  write('binary', Buffer.from([0, 3]));
  assert.deepEqual(await read(), summary(3, 1, 0), 'staged deletion and same-path untracked replacement count once');
});

test('Git Changes uses separate worktree caches and refreshes after HEAD or file changes', { skip: !supported }, async t => {
  const { root, git, gitAt, write, read, commit } = fixture(t);
  write('tracked', 'main\n');
  git('add', '.');
  commit();
  const linked = path.join(root, 'linked');
  git('worktree', 'add', '--quiet', '-b', 'topic', linked);
  write('linked/tracked', 'topic\nextra\n');
  gitAt(linked, 'add', 'tracked');
  gitAt(linked, 'commit', '--quiet', '-m', 'topic');
  write('linked/tracked', 'topic\nextra\nnew\n');
  const readLinked = (refresh = false) => localGitChanges(linked, process.env.PATH, linked, refresh);
  // Keep the linked worktree out of the primary one's untracked files.
  write('.git/info/exclude', 'linked/\n');
  assert.deepEqual(await read(), summary(0, 0, 0));
  assert.deepEqual(await readLinked(), summary(1, 1, 0));
  assert.deepEqual(await localGitChanges(linked, process.env.PATH, root), unavailable);
  write('linked/tracked', 'topic\nextra\nnew\nanother\n');
  assert.deepEqual(await readLinked(), summary(1, 1, 0));
  assert.deepEqual(await readLinked(true), summary(1, 2, 0));
  assert.deepEqual(await read(false), summary(0, 0, 0));
  gitAt(linked, 'restore', 'tracked');
  gitAt(linked, 'switch', '--quiet', '--detach', 'refs/heads/main');
  write('linked/tracked', 'topic\nextra\nnew\n');
  assert.deepEqual(await readLinked(true), summary(1, 3, 1));
});

test('Git Changes does not run external worktree filters', { skip: !supported }, async t => {
  const { root, git, write, read, commit } = fixture(t);
  write('.gitattributes', 'tracked filter=fixture\n');
  write('tracked', 'original\n');
  git('add', '.');
  commit();
  git('config', 'filter.fixture.clean', 'printf invoked > .git/filter-marker; cat');
  git('config', 'filter.fixture.process', 'printf invoked > .git/filter-marker');
  git('config', 'filter.fixture.required', 'true');
  write('tracked', 'changed\nextra\n');
  assert.deepEqual(await read(), summary(1, 2, 1));
  assert.equal(fs.existsSync(path.join(root, '.git', 'filter-marker')), false);
});
