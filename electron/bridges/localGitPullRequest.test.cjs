const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const { getTempFilePath } = require('./tempDirBridge.cjs');
const { readLocalGitPullRequestContext } = require('./localGitPullRequest.cjs');

const supported = process.platform === 'linux' || process.platform === 'darwin';

function createWorktree(t) {
  const root = fs.realpathSync(fs.mkdtempSync(getTempFilePath('git-pr-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const child = path.join(root, 'subdir');
  fs.mkdirSync(child);
  const git = (...args) => execFileSync('git', ['-C', root, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
    '-c', 'commit.gpgSign=false', ...args], { encoding: 'utf8' }).trim();
  const read = (branch = 'topic', expectedRoot = root) => readLocalGitPullRequestContext(child, process.env.PATH, expectedRoot, branch);
  git('init', '--quiet', '-b', 'topic');
  git('config', 'push.default', 'simple');
  git('remote', 'add', 'origin', 'https://github.com/base/project.git');
  return { root, child, git, read };
}

const githubTargets = (...pairs) => ({ kind: 'github', targets: pairs.map(([repository, branch]) => ({ repository, branch })) });
const github = (repository, branch) => githubTargets([repository, branch]);

test('PR lookup retains all destinations of one branch across all GitHub push URLs', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', '--add', 'remote.origin.push', 'refs/heads/topic:refs/heads/review/one');
  git('config', '--add', 'remote.origin.push', 'refs/heads/topic:refs/heads/review/two');
  git('config', '--add', 'remote.origin.pushurl', 'https://github.com/fork/project');
  git('config', '--add', 'remote.origin.pushurl', 'https://github.com/other/project');
  assert.deepEqual(await read(), githubTargets(
    ['fork/project', 'review/one'], ['fork/project', 'review/two'],
    ['other/project', 'review/one'], ['other/project', 'review/two'],
  ));

  git('config', '--add', 'remote.origin.push', 'HEAD:review/two');
  git('config', '--add', 'remote.origin.push', 'HEAD:refs/tags/review/three');
  git('config', '--add', 'remote.origin.push', '^refs/heads/review/one');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'review/two'], ['other/project', 'review/two']));

  git('config', '--add', 'remote.origin.push', ':');
  git('config', '--add', 'remote.origin.push', 'refs/heads/*:refs/heads/first/*');
  git('config', '--add', 'remote.origin.push', 'refs/heads/*:refs/heads/second/*');
  assert.deepEqual(await read(), githubTargets(
    ['fork/project', 'review/two'], ['fork/project', 'first/topic'],
    ['other/project', 'review/two'], ['other/project', 'first/topic'],
  ));
});

test('PR lookup includes same-name matching branches when their refs were not fetched', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'remote.origin.fetch', '+refs/heads/public-topic:refs/remotes/origin/public-topic');
  git('update-ref', 'refs/remotes/origin/public-topic', 'HEAD');
  git('branch', '--set-upstream-to=origin/public-topic');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  git('config', 'push.default', 'matching');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'topic'], ['base/project', 'public-topic']));
  git('config', 'remote.origin.push', '+:');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'topic'], ['base/project', 'public-topic']));
});

test('PR lookup resolves tracking and push branches from the actual local worktree', { skip: !supported }, async t => {
  const { root, child, git, read } = createWorktree(t);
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
  git('config', 'remote.fork.fetch', '+refs/heads/main:refs/remotes/fork/main');
  git('config', 'push.default', 'upstream');
  assert.deepEqual(await read(), github('fork/project', 'public-topic'), 'upstream mode does not require a fetch mapping');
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
  assert.deepEqual(await read(), github('fork/project', 'public-topic'), 'simple requires the same branch name on the upstream remote');
  git('config', 'branch.topic.pushRemote', 'origin');
  git('remote', 'set-url', '--push', 'origin', 'ssh://git@github.com:22/Another/Project.git');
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

test('PR lookup keeps the tracking fallback for matching pushes even with a fetched ref', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'remote.origin.fetch', '+refs/heads/*:refs/remotes/custom/*');
  git('config', 'branch.topic.remote', 'origin');
  git('config', 'branch.topic.merge', 'refs/heads/public-topic');
  git('config', 'push.default', 'matching');
  git('update-ref', 'refs/remotes/custom/public-topic', 'HEAD');
  assert.deepEqual(await read(), githubTargets(['base/project', 'topic'], ['base/project', 'public-topic']));

  git('update-ref', 'refs/remotes/custom/topic', 'HEAD');
  assert.deepEqual(await read(), githubTargets(['base/project', 'topic'], ['base/project', 'public-topic']));
  git('config', 'remote.origin.push', 'refs/heads/topic:refs/heads/review/topic');
  assert.deepEqual(await read(), github('base/project', 'review/topic'));
  git('config', 'remote.origin.push', 'refs/heads/other:refs/heads/other');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
});

test('PR lookup applies push exclusions and ignores fetch exclusions for matching candidates', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'remote.origin.fetch', '+refs/heads/*:refs/remotes/custom/*');
  git('config', 'branch.topic.remote', 'origin');
  git('config', 'branch.topic.merge', 'refs/heads/public-topic');
  git('update-ref', 'refs/remotes/custom/public-topic', 'HEAD');
  git('config', 'remote.origin.push', ':');
  assert.deepEqual(await read(), githubTargets(['base/project', 'topic'], ['base/project', 'public-topic']));

  git('update-ref', 'refs/remotes/custom/topic', 'HEAD');
  assert.deepEqual(await read(), githubTargets(['base/project', 'topic'], ['base/project', 'public-topic']));
  git('config', 'remote.origin.push', '+:');
  git('config', '--add', 'remote.origin.fetch', '^refs/heads/top*');
  assert.deepEqual(await read(), githubTargets(['base/project', 'topic'], ['base/project', 'public-topic']));
  git('config', '--add', 'remote.origin.push', '^refs/heads/top*');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
});

test('PR lookup uses the inferred push remote URL without an upstream', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  assert.deepEqual(await read(), github('base/project', 'topic'), 'simple without an upstream');

  git('config', 'push.default', 'current');
  assert.deepEqual(await read(), github('fork/project', 'topic'));
  git('config', 'remote.origin.fetch', '+refs/heads/main:refs/remotes/origin/main');
  assert.deepEqual(await read(), github('fork/project', 'topic'), 'current mode needs no fetch mapping for the branch');
  git('config', 'remote.origin.push', 'refs/heads/topic:refs/heads/review/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'));
  git('config', 'remote.origin.push', 'refs/heads/other:refs/heads/other');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  git('config', '--unset', 'remote.origin.push');
  git('remote', 'rename', 'origin', 'sole');
  assert.deepEqual(await read(), github('fork/project', 'topic'), 'sole non-origin remote');
});

test('PR lookup uses the tracked remote when the push remote only maps another branch', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('branch', 'other');
  git('update-ref', 'refs/remotes/origin/public-topic', 'HEAD');
  git('branch', '--set-upstream-to=origin/public-topic');
  git('remote', 'add', 'fork', 'git@github.com:Fork/Project.git');
  git('config', 'branch.topic.pushRemote', 'fork');
  git('config', 'remote.fork.push', 'refs/heads/other:refs/heads/other');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
});

test('PR lookup selects a push remote only when the default mode determines a destination', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('update-ref', 'refs/remotes/origin/public-topic', 'HEAD');
  git('branch', '--set-upstream-to=origin/public-topic');
  git('remote', 'add', 'fork', 'git@github.com:Fork/Project.git');
  git('config', 'branch.topic.pushRemote', 'fork');

  for (const policy of ['nothing', 'upstream']) {
    git('config', 'push.default', policy);
    assert.deepEqual(await read(), github('base/project', 'public-topic'), policy);
  }
  git('config', 'push.default', 'matching');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'topic'], ['base/project', 'public-topic']));
  git('config', 'push.default', 'simple');
  assert.deepEqual(await read(), github('fork/project', 'topic'), 'simple to a different remote');
  git('config', 'push.default', 'nothing');
  git('config', 'remote.fork.push', 'refs/heads/topic:refs/heads/review/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'), 'an explicit refspec takes precedence');
});

test('PR lookup honors push auto-setup without an upstream', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  git('config', 'push.autoSetupRemote', 'yes');
  assert.deepEqual(await read(), github('fork/project', 'topic'), 'explicit simple mode');
  git('config', '--unset', 'push.default');
  assert.deepEqual(await read(), github('fork/project', 'topic'), 'implicit simple mode');

  for (const mode of ['upstream', 'tracking', 'current']) {
    git('config', 'push.default', mode);
    assert.deepEqual(await read(), github('fork/project', 'topic'), mode);
  }
  git('config', 'push.default', 'nothing');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  git('config', 'push.default', 'matching');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'topic'], ['base/project', 'topic']));
  git('config', 'push.default', 'simple');
  git('config', 'remote.origin.push', 'refs/heads/other:refs/heads/other');
  assert.deepEqual(await read(), github('base/project', 'topic'), 'explicit push refspecs take precedence');
  git('config', '--unset', 'remote.origin.push');
  git('config', 'push.autoSetupRemote', 'false');
  assert.deepEqual(await read(), github('base/project', 'topic'));
});

test('PR lookup uses the configured upstream when the fetch mapping omits it', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'branch.topic.remote', 'origin');
  git('config', 'branch.topic.merge', 'refs/heads/public-topic');
  git('config', 'remote.origin.fetch', '+refs/heads/main:refs/remotes/origin/main');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  git('config', 'push.default', 'nothing');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
  git('config', 'remote.origin.push', 'refs/heads/other:refs/heads/other');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
  git('config', 'remote.origin.push', ':');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'topic'], ['base/project', 'public-topic']));
});

test('PR lookup ignores a merge setting without a branch remote', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'branch.topic.merge', 'refs/heads/public-topic');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  git('config', 'push.default', 'upstream');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  git('config', 'push.autoSetupRemote', 'true');
  assert.deepEqual(await read(), github('fork/project', 'topic'));
});

test('PR lookup collects distinct GitHub push URLs in Git configuration order', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'push.default', 'current');
  git('config', '--add', 'remote.origin.url', 'git@github.com:Fork/Project.git');
  assert.deepEqual(await read(), githubTargets(['base/project', 'topic'], ['fork/project', 'topic']));

  for (const url of ['https://gitlab.com/third/project', 'git@github.com:Fork/Project.git',
    'https://github.com/fork/project', 'ssh://git@github.com:22/Other/Project.git']) {
    git('config', '--add', 'remote.origin.pushurl', url);
  }
  assert.deepEqual(await read(), githubTargets(['fork/project', 'topic'], ['other/project', 'topic']));
  git('config', 'push.default', 'nothing');
  assert.deepEqual(await read(), github('base/project', 'topic'), 'fallback uses the first fetch URL');
});

test('PR lookup preserves the upstream branch when the push URL differs', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('config', 'remote.origin.fetch', '+refs/heads/*:refs/remotes/custom/*');
  git('config', 'branch.topic.remote', 'origin');
  git('config', 'branch.topic.merge', 'refs/heads/public-topic');
  git('update-ref', 'refs/remotes/custom/public-topic', 'HEAD');
  git('config', 'push.default', 'upstream');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');

  assert.deepEqual(await read(), github('fork/project', 'public-topic'));
  git('config', 'push.default', 'current');
  assert.deepEqual(await read(), github('fork/project', 'topic'));
});

test('PR lookup expands an unqualified push destination from a branch source', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  git('config', 'remote.origin.push', 'refs/heads/topic:review/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'));

  git('config', 'remote.origin.push', 'refs/heads/topic:refs/tags/review/topic');
  assert.deepEqual(await read(), { kind: 'unsupported' });
});

test('PR lookup expands a wildcard push source with no destination', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('update-ref', 'refs/remotes/origin/public-topic', 'HEAD');
  git('branch', '--set-upstream-to=origin/public-topic');

  git('config', 'remote.origin.push', 'refs/heads/*');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  git('config', 'remote.origin.push', '+refs/heads/*ic');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  git('config', 'remote.origin.push', 'refs/heads/review/*');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
});

test('PR lookup applies negative push refspecs to the selected destination', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('update-ref', 'refs/remotes/origin/public-topic', 'HEAD');
  git('branch', '--set-upstream-to=origin/public-topic');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');

  function setPush(...refspecs) {
    git('config', '--replace-all', 'remote.origin.push', refspecs[0]);
    for (const refspec of refspecs.slice(1)) git('config', '--add', 'remote.origin.push', refspec);
  }

  setPush('refs/heads/*', '^refs/heads/topic');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
  setPush('^refs/heads/top*', 'refs/heads/*');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));
  setPush('refs/heads/*:refs/heads/review/*', '^refs/heads/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'), 'Git excludes destinations, not sources');
  setPush('refs/heads/*:refs/heads/review/*', '^refs/heads/review/*');
  assert.deepEqual(await read(), github('base/project', 'public-topic'), 'Git atoms can still report an excluded destination');
  setPush('HEAD:refs/heads/review/topic', '^refs/heads/review/*', 'HEAD:refs/heads/allowed/topic');
  assert.deepEqual(await read(), github('fork/project', 'allowed/topic'));

  git('remote', 'add', 'fork', 'git@github.com:Fork/Project.git');
  git('config', 'branch.topic.pushRemote', 'fork');
  git('config', '--add', 'remote.fork.push', 'refs/heads/*');
  git('config', '--add', 'remote.fork.push', '^refs/heads/topic');
  assert.deepEqual(await read(), github('base/project', 'public-topic'), 'fallback uses the tracked remote');
});

test('PR lookup favors the mirror destination over the default push mode', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('update-ref', 'refs/remotes/origin/public-topic', 'HEAD');
  git('branch', '--set-upstream-to=origin/public-topic');
  git('config', 'push.default', 'upstream');
  assert.deepEqual(await read(), github('base/project', 'public-topic'));

  git('config', 'remote.origin.mirror', 'on');
  assert.deepEqual(await read(), github('base/project', 'topic'));
  git('config', 'remote.origin.push', 'refs/heads/topic:refs/heads/mirror-topic');
  assert.deepEqual(await read(), github('base/project', 'mirror-topic'), 'mirror remotes may define explicit refspecs');
});

test('PR lookup resolves push revisions rooted in the current branch', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'base');
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('branch', 'other');
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');

  for (const expression of ['HEAD^0', 'HEAD~1', 'topic^{commit}', 'HEAD@{0}', '@{0}', '@{now}', '@{now}~1']) {
    git('config', 'remote.origin.push', `${expression}:refs/heads/review/topic`);
    assert.deepEqual(await read(), github('fork/project', 'review/topic'), expression);
  }
  git('switch', '--quiet', 'other');
  git('switch', '--quiet', 'topic');
  for (const expression of ['other^0', '@{-1}^0', 'HEAD~2', 'HEAD^{tree}', git('rev-parse', 'HEAD')]) {
    git('config', 'remote.origin.push', `${expression}:refs/heads/review/topic`);
    assert.deepEqual(await read(), github('base/project', 'topic'), expression);
  }
});

test('PR lookup resolves configured push sources by branch identity', { skip: !supported }, async t => {
  const { git, read } = createWorktree(t);
  git('commit', '--quiet', '--allow-empty', '-m', 'fixture');
  git('branch', 'other'); // Same commit as topic, but a different source ref.
  git('remote', 'set-url', '--push', 'origin', 'git@github.com:Fork/Project.git');
  git('config', 'remote.origin.push', 'refs/heads/other:refs/heads/review/other');
  assert.deepEqual(await read(), github('base/project', 'topic'));

  git('config', '--add', 'remote.origin.push', 'HEAD:refs/heads/review/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'));

  git('config', '--unset-all', 'remote.origin.push');
  git('config', 'remote.origin.push', '+@:review/topic');
  assert.deepEqual(await read(), github('fork/project', 'review/topic'));
  git('config', '--add', 'remote.origin.push', 'refs/heads/topic:refs/heads/explicit');
  assert.deepEqual(await read(), githubTargets(['fork/project', 'explicit'], ['fork/project', 'review/topic']), 'prefer the destination reported by Git');

  git('config', '--unset-all', 'remote.origin.push');
  git('config', 'remote.origin.push', 'HEAD');
  assert.deepEqual(await read(), github('fork/project', 'topic'));

  git('symbolic-ref', 'refs/heads/alias', 'refs/heads/topic');
  git('config', 'remote.origin.push', 'refs/heads/alias:refs/heads/review/alias');
  assert.deepEqual(await read(), github('fork/project', 'review/alias'));
});
