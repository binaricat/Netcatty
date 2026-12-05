const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const { getTempFilePath } = require('./tempDirBridge.cjs');
const { readLocalGitPullRequestContext } = require('./localGitPullRequest.cjs');

const supported = process.platform === 'linux' || process.platform === 'darwin';

test('PR lookup resolves tracking and push branches from the actual local worktree', { skip: !supported }, async t => {
  const root = fs.realpathSync(fs.mkdtempSync(getTempFilePath('git-pr-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const child = path.join(root, 'subdir');
  fs.mkdirSync(child);
  const git = (...args) => execFileSync('git', ['-C', root, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
    '-c', 'commit.gpgSign=false', ...args], { encoding: 'utf8' }).trim();
  const read = (branch = 'topic', expectedRoot = root) => readLocalGitPullRequestContext(child, process.env.PATH, expectedRoot, branch);
  const github = (repository, branch) => ({ kind: 'github', repository, branch });
  git('init', '--quiet', '-b', 'topic');
  git('config', 'push.default', 'simple');
  git('remote', 'add', 'origin', 'https://github.com/base/project.git');
  assert.deepEqual(await read(), { kind: 'unsupported' }, 'unborn branch');
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  const head = git('rev-parse', 'HEAD');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  assert.deepEqual(await read('wrong'), { kind: 'unavailable' });
  assert.deepEqual(await read('topic', child), { kind: 'unavailable' });

  git('remote', 'add', 'fork', 'git@github.com:Fork/Project.git');
  git('update-ref', 'refs/remotes/fork/public-topic', head);
  git('branch', '--set-upstream-to=fork/public-topic');
  assert.deepEqual(await read(), github('fork/project', 'public-topic'));
  git('config', 'push.default', 'current');
  assert.deepEqual(await read(), github('fork/project', 'topic'));
  git('config', 'remote.fork.push', 'refs/heads/topic:refs/heads/review/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'));
  git('config', 'remote.fork.push', 'refs/heads/other:refs/heads/other');
  assert.deepEqual(await read(), github('fork/project', 'public-topic'));
  git('config', '--unset', 'remote.fork.push');
  git('config', 'push.default', 'upstream');
  assert.deepEqual(await read(), github('fork/project', 'public-topic'));
  git('config', 'push.default', 'simple');
  git('remote', 'set-url', '--push', 'fork', 'git@github.com:PushFork/Project.git');
  assert.deepEqual(await read(), github('pushfork/project', 'topic'));
  git('config', 'branch.topic.pushRemote', 'origin');
  git('remote', 'set-url', '--push', 'origin', 'ssh://git@github.com/Another/Project.git');
  git('config', 'remote.origin.push', 'refs/heads/topic:refs/heads/review/topic');
  const config = fs.readFileSync(path.join(root, '.git/config'));
  assert.deepEqual(await read(), github('another/project', 'review/topic'));
  assert.deepEqual(fs.readFileSync(path.join(root, '.git/config')), config);
  assert.equal(git('symbolic-ref', 'HEAD'), 'refs/heads/topic');

  git('remote', 'set-url', '--push', 'origin', 'https://gitlab.com/another/project.git');
  assert.deepEqual(await read(), { kind: 'unsupported' });
  git('switch', '--quiet', '--detach');
  assert.deepEqual(await read(), { kind: 'unavailable' });
});
