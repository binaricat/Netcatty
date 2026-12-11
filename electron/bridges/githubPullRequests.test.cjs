const assert = require('node:assert/strict');
const { test } = require('node:test');
const { createGitHubPullRequestReader } = require('./githubPullRequests.cjs');
const { githubRemoteRepository } = require('../../domain/terminalPullRequest.cjs');

const topicBranch = 'topic/a+b';
function lookup(...repositories) {
  return { targets: repositories.map(repository => ({ repository, branch: topicBranch })) };
}
const context = lookup('fork/abc');
const parent = { full_name: 'ForkParent/abc', private: false };
const source = { full_name: 'Original/abc', private: false };
const repo = { full_name: 'Fork/ABC', private: false, parent, source };
function pull(number, repository = 'Fork/ABC', branch = topicBranch, base = source.full_name, draft = false) {
  return { number, state: 'open', draft, head: { repo: { full_name: repository }, ref: branch },
    base: { repo: { full_name: base } }, html_url: 'https://untrusted.example/ignored' };
}

test('GitHub remotes accept HTTPS and GitHub SSH and reject non-repository paths', () => {
  for (const url of ['https://GITHUB.com/Fork/ABC.git', 'https://github.com:443/Fork/ABC.git', 'http://github.com:80/Fork/ABC.git',
    'git@github.com:Fork/ABC', 'ssh://git@github.com/Fork/ABC.git/',
    'ssh://git@github.com:22/Fork/ABC.git', 'ssh://git@ssh.github.com:443/Fork/ABC.git']) {
    assert.equal(githubRemoteRepository(url), 'fork/abc', url);
  }
  for (const url of ['https://user:secret@github.com/fork/abc', 'https://github.com:123/fork/abc', 'https://github.com.evil/fork/abc',
    'https://github.com/foo/../fork/abc', 'https://github.com/foo/..', 'https://github.com/fork/abc?token=1', 'git@alias:fork/abc',
    'ssh://git@github.com:2222/Fork/ABC.git', 'ssh://git@ssh.github.com:22/Fork/ABC.git',
    'ssh://git@github.com:22/Fork/../ABC.git', 'ssh://git@github.com:22@other.example/Fork/ABC.git']) {
    assert.equal(githubRemoteRepository(url), null, url);
  }
});

test('fork lookup verifies the exact head and base, prefers parent over source, and picks the newest PR in its base', async () => {
  const calls = [];
  const requests = createGitHubPullRequestReader({ fetchImpl: async (value, options) => {
    const url = new URL(value);
    calls.push(url.pathname);
    assert.equal(url.origin, 'https://api.github.com');
    assert.equal(options.credentials, 'omit');
    assert.equal(options.headers.Authorization, undefined);
    assert.equal(options.redirect, 'error');
    if (url.pathname === '/repos/fork/abc') return Response.json(repo);
    assert.equal(url.searchParams.get('head'), 'fork:topic/a+b');
    assert.equal(url.searchParams.get('state'), 'open');
    if (url.pathname === '/repos/forkparent/abc/pulls') return Response.json([
      pull(99, 'fork/unrelated', topicBranch, parent.full_name),
      pull(98, 'fork/abc', 'topic/A+B', parent.full_name),
      pull(97, 'fork/abc', topicBranch, 'wrong/abc'),
      pull(22, 'fork/abc', topicBranch, parent.full_name),
      pull(23, 'fork/abc', topicBranch, parent.full_name, true),
    ]);
    assert.fail(`Unexpected request: ${url.pathname}`);
  } });
  assert.deepEqual(await requests(context), { kind: 'pull-request', number: 23, draft: true, url: 'https://github.com/forkparent/abc/pull/23' });
  assert.deepEqual(calls, ['/repos/fork/abc', '/repos/forkparent/abc/pulls']);
});

test('lookups share in-flight results and cache by repository and branch with expiry', async () => {
  let now = 0;
  const paths = [];
  const read = createGitHubPullRequestReader({ now: () => now, fetchImpl: async value => {
    const { pathname } = new URL(value);
    paths.push(pathname);
    if (pathname === '/repos/fork/abc') return Response.json(repo);
    if (pathname === '/repos/original/abc/pulls') return Response.json([pull(7)]);
    return Response.json([]);
  } });
  const [a, b] = await Promise.all([read(context), read(context)]);
  assert.deepEqual(a, b);
  assert.equal(a.number, 7);
  assert.deepEqual(paths, ['/repos/fork/abc', '/repos/forkparent/abc/pulls', '/repos/original/abc/pulls']);
  assert.equal((await read({ targets: [{ repository: 'fork/abc', branch: 'other' }] })).kind, 'none');
  assert.equal(paths.length, 6);
  assert.deepEqual(await read(context), a);
  assert.equal(paths.length, 6);
  now += 5 * 60_000 + 1;
  assert.deepEqual(await read(context), a);
  assert.equal(paths.length, 8);
  assert.equal(paths.filter(path => path === '/repos/fork/abc').length, 1);
});

test('ordered GitHub push targets can find a match after a failed or empty repository lookup', async () => {
  const paths = [];
  const read = createGitHubPullRequestReader({ fetchImpl: async value => {
    const { pathname } = new URL(value);
    paths.push(pathname);
    if (pathname === '/repos/private/abc') return Response.json({ full_name: 'private/abc', private: true });
    if (pathname === '/repos/empty/abc') return Response.json({ full_name: 'empty/abc', private: false });
    if (pathname === '/repos/empty/abc/pulls') return Response.json([]);
    if (pathname === '/repos/fork/abc') return Response.json({ full_name: 'fork/abc', private: false });
    if (pathname === '/repos/fork/abc/pulls') return Response.json([pull(7, 'fork/abc', topicBranch, 'fork/abc')]);
    assert.fail(`Unexpected request: ${pathname}`);
  } });
  const result = await read(lookup('private/abc', 'empty/abc', 'fork/abc', 'later/abc'));
  assert.equal(result.number, 7);
  assert.deepEqual(paths, ['/repos/private/abc', '/repos/empty/abc', '/repos/empty/abc/pulls', '/repos/fork/abc', '/repos/fork/abc/pulls']);
  assert.equal((await read(lookup('empty/abc', 'private/abc'))).kind, 'unavailable');
  assert.equal((await read(lookup('empty/abc'))).kind, 'none');
});

test('ordered targets look up distinct branches of the same repository', async () => {
  const branches = [];
  const read = createGitHubPullRequestReader({ fetchImpl: async value => {
    const url = new URL(value);
    if (url.pathname === '/repos/fork/abc') return Response.json({ full_name: 'fork/abc', private: false });
    assert.equal(url.pathname, '/repos/fork/abc/pulls');
    const head = url.searchParams.get('head');
    branches.push(head);
    return Response.json(head === 'fork:review/two' ? [pull(7, 'fork/abc', 'review/two', 'fork/abc')] : []);
  } });
  const ordered = { targets: ['review/one', 'review/two', 'review/three'].map(branch => ({ repository: 'fork/abc', branch })) };
  assert.equal((await read(ordered)).number, 7);
  assert.deepEqual(branches, ['fork:review/one', 'fork:review/two']);
  assert.equal((await read({ targets: [ordered.targets[0]] })).kind, 'none');
  assert.deepEqual(branches, ['fork:review/one', 'fork:review/two']);
});

test('offline, HTTP errors, private repositories and rate limits are distinct from no PR', async () => {
  let now = 0;
  let online = false;
  let response = () => new Response(null, { status: 404 });
  let requests = 0;
  const read = createGitHubPullRequestReader({ now: () => now, isOnline: () => online, fetchImpl: async () => {
    requests++;
    return response();
  } });
  assert.equal((await read(context)).kind, 'offline');
  assert.equal(requests, 0);
  online = true;
  assert.equal((await read(context)).kind, 'unavailable');
  response = () => Response.json({ ...repo, private: true });
  now += 30_001;
  assert.equal((await read(context)).kind, 'unavailable');
  assert.equal(requests, 2, 'private repository metadata must not lead to a branch lookup');
  response = () => new Response(null, { status: 403, headers: { 'x-ratelimit-remaining': '0', 'retry-after': '120' } });
  now += 30_001;
  assert.equal((await read(context)).kind, 'rate-limited');
  assert.equal((await read({ targets: [{ repository: 'fork/abc', branch: 'other' }] })).kind, 'rate-limited');
  assert.equal(requests, 3);
  now += 120_001;
  response = () => new Response(null, { status: 500 });
  assert.equal((await read(context)).kind, 'unavailable');
  assert.equal(requests, 4);
});

test('a headerless secondary rate limit stops ordered lookups for at least one minute', async () => {
  let now = 0;
  const paths = [];
  const read = createGitHubPullRequestReader({ now: () => now, fetchImpl: async value => {
    const { pathname } = new URL(value);
    paths.push(pathname);
    if (pathname === '/repos/private/abc') return Response.json({ message: 'Resource not accessible' }, { status: 403 });
    if (pathname === '/repos/fork/abc') return Response.json(repo);
    if (pathname === '/repos/forkparent/abc/pulls' && now < 60_000) {
      return Response.json({ message: 'You have exceeded a secondary rate limit. Please wait a few minutes before you try again.' }, {
        status: 403, headers: { 'x-ratelimit-remaining': '49' },
      });
    }
    if (pathname === '/repos/forkparent/abc/pulls') return Response.json([pull(7, 'fork/abc', topicBranch, parent.full_name)]);
    assert.fail(`Unexpected request: ${pathname}`);
  } });
  assert.equal((await read(lookup('private/abc', 'fork/abc', 'later/abc'))).kind, 'rate-limited');
  const initialPaths = ['/repos/private/abc', '/repos/fork/abc', '/repos/forkparent/abc/pulls'];
  assert.deepEqual(paths, initialPaths);
  now += 59_999;
  assert.equal((await read(context)).kind, 'rate-limited');
  assert.deepEqual(paths, initialPaths);
  now++;
  assert.equal((await read(context)).number, 7);
  assert.deepEqual(paths, [...initialPaths, '/repos/forkparent/abc/pulls']);
});
