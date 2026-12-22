const { summarizeGitChanges } = require('../../domain/terminalGitChanges.cjs');
const { createGitRunner, readWorktree } = require('./localGitHead.cjs');
const { isPosixDirectoryPath } = require('./sessionPosixDirectoryReader.cjs');

const unavailable = Object.freeze({ kind: 'unavailable' });
const CACHE_TTL_MS = 1000;
const MAX_CACHED_WORKTREES = 32;
const MAX_CONCURRENT_READS = 4;
const cache = new Map();
const inFlight = new Map();
const scanOptions = { encoding: 'buffer', maxBuffer: 4 * 1024 * 1024 };
// Porcelain diff can rewrite the index's stat cache even without staging.
const readOnlyConfig = ['-c', 'core.fsmonitor=false', '-c', 'diff.autoRefreshIndex=false'];

async function readBaseline(git, root) {
  return git(root, ['rev-parse', '--verify', '--quiet', 'HEAD']).catch(error => {
    if (error.code !== 1) throw error;
    // POSIX /dev/null supplies an empty tree without writing a Git object.
    return git(root, ['hash-object', '-t', 'tree', '/dev/null']);
  });
}

async function disableExternalFilters(git, root) {
  // Git may run a clean or process filter even with external diff disabled.
  // Keep built-in normalization and diff attributes, but never ask these
  // configured programs to rewrite content during a background read.
  const keys = await git(root, ['config', '--null', '--name-only', '--get-regexp',
    '^filter\\..*\\.(clean|process|required)$']).catch(error => {
    if (error.code !== 1) throw error;
    return '';
  });
  return [...new Set(keys.split('\0').filter(Boolean))].flatMap(key => {
    if (key.includes('=')) throw new Error('Cannot override Git filter key');
    return ['-c', `${key}=${key.endsWith('.required') ? 'false' : ''}`];
  });
}

async function scan(git, root) {
  try {
    const [baseline, filterOverrides] = await Promise.all([
      readBaseline(git, root), disableExternalFilters(git, root),
    ]);
    if (!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(baseline)) return unavailable;
    const [numstat, untracked] = await Promise.all([
      git(root, [...readOnlyConfig, ...filterOverrides, 'diff', '--numstat', '-z', '--no-ext-diff', '--no-textconv',
        '--no-relative', '--no-color', '--ignore-submodules=dirty', '--find-renames=50%', '-l200', baseline, '--'], scanOptions),
      git(root, [...readOnlyConfig, 'ls-files', '--others', '--exclude-standard', '-z', '--'], scanOptions),
    ]);
    return { kind: 'summary', ...summarizeGitChanges(numstat, untracked) };
  } catch {
    return unavailable;
  }
}

async function localGitChanges(cwd, pathOverride, expectedRoot, refresh = false) {
  if (!isPosixDirectoryPath(cwd) || !isPosixDirectoryPath(expectedRoot)) return unavailable;
  const git = await createGitRunner(pathOverride);
  if (!git) return unavailable;
  const worktree = await readWorktree(git, cwd);
  if (worktree.worktreeRoot !== expectedRoot) return unavailable;

  const key = JSON.stringify([expectedRoot, git.searchPath]);
  const pending = inFlight.get(key);
  if (pending) return pending;
  const cached = cache.get(key);
  cache.delete(key);
  if (!refresh && cached && cached.expires > performance.now()) {
    cache.set(key, cached);
    return cached.result;
  }
  if (inFlight.size >= MAX_CONCURRENT_READS) return unavailable;
  const read = scan(git, expectedRoot).then(result => {
    if (result.kind === 'summary') {
      cache.set(key, { result, expires: performance.now() + CACHE_TTL_MS });
      if (cache.size > MAX_CACHED_WORKTREES) cache.delete(cache.keys().next().value);
    }
    return result;
  }).finally(() => inFlight.delete(key));
  inFlight.set(key, read);
  return read;
}

module.exports = { localGitChanges };
