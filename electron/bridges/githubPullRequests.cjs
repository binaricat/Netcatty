const { githubRepository, newestMatchingPullRequest } = require('../../domain/terminalPullRequest.cjs');
const { resolveFetch } = require('./oauthHttpHelper.cjs');

const offline = Object.freeze({ kind: 'offline' });
const unavailable = Object.freeze({ kind: 'unavailable' });
const rateLimited = Object.freeze({ kind: 'rate-limited' });
const none = Object.freeze({ kind: 'none' });
const RESULT_TTL_MS = 5 * 60_000;
const ERROR_TTL_MS = 30_000;
const REPO_TTL_MS = 30 * 60_000;
const MAX_CACHE_ENTRIES = 64;
const MAX_CONCURRENT_LOOKUPS = 4;
const MAX_RESPONSE_BYTES = 2 * 1024 * 1024;
const PAGE_SIZE = 20;

function cacheValue(cache, key, value, expiresAt) {
  cache.delete(key);
  cache.set(key, { value, expiresAt });
  if (cache.size > MAX_CACHE_ENTRIES) cache.delete(cache.keys().next().value);
  return value;
}

async function readJson(response) {
  if (!response.body || Number(response.headers.get('content-length')) > MAX_RESPONSE_BYTES) {
    await response.body?.cancel();
    throw new Error('Invalid GitHub response size');
  }
  const reader = response.body.getReader();
  const chunks = [];
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > MAX_RESPONSE_BYTES) throw new Error('GitHub response exceeded size limit');
      chunks.push(value);
    }
    return JSON.parse(Buffer.concat(chunks).toString('utf8'));
  } finally {
    await reader.cancel();
  }
}

function createGitHubPullRequestReader({ fetchImpl = fetch, isOnline = () => true, now = Date.now } = {}) {
  const results = new Map();
  const repositories = new Map();
  const repositoryRequests = new Map();
  const lookups = new Map();
  let rateLimitedUntil = 0;

  async function githubJson(path, signal) {
    if (now() < rateLimitedUntil) throw rateLimited;
    const response = await fetchImpl(`https://api.github.com${path}`, {
      signal, redirect: 'error', credentials: 'omit', referrerPolicy: 'no-referrer',
      headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'Netcatty' },
    });
    if (!response.ok) {
      const exhausted = response.headers.get('x-ratelimit-remaining') === '0';
      const retryAfter = response.headers.get('retry-after');
      let limited = response.status === 429 || (response.status === 403 && (exhausted || Boolean(retryAfter)));
      if (response.status === 403 && !limited) {
        // Secondary limits may only be identified by GitHub's error message.
        const body = await readJson(response).catch(() => null);
        limited = typeof body?.message === 'string' && /secondary rate limit/i.test(body.message);
      } else {
        await response.body?.cancel();
      }
      if (!limited) throw unavailable;
      const time = now();
      const reset = exhausted ? Number(response.headers.get('x-ratelimit-reset')) * 1000 - time : 0;
      const wait = Math.max(60_000, (Number(retryAfter) || 0) * 1000, reset || 0);
      rateLimitedUntil = Math.max(rateLimitedUntil, time + Math.min(wait, 60 * 60_000));
      throw rateLimited;
    }
    return readJson(response);
  }

  function readBases(repository) {
    const stored = repositories.get(repository);
    if (stored && stored.expiresAt > now()) return Promise.resolve(stored.value);
    const pending = repositoryRequests.get(repository);
    if (pending) return pending;
    const request = (async () => {
      const repo = await githubJson(`/repos/${repository}`, AbortSignal.timeout(3500));
      if (repo?.private !== false || githubRepository(repo.full_name) !== repository) throw unavailable;
      const bases = [repo.parent, repo.source]
        .filter(candidate => candidate?.private === false)
        .map(candidate => githubRepository(candidate.full_name)).filter(Boolean);
      return cacheValue(repositories, repository, [...new Set([...bases, repository])], now() + REPO_TTL_MS);
    })().finally(() => repositoryRequests.delete(repository));
    repositoryRequests.set(repository, request);
    return request;
  }

  async function query(repository, branch) {
    const bases = await readBases(repository);
    const signal = AbortSignal.timeout(4500);
    const params = new URLSearchParams({
      state: 'open', head: `${repository.split('/')[0]}:${branch}`, sort: 'created', direction: 'desc', per_page: String(PAGE_SIZE),
    });
    for (const base of bases) {
      const pulls = await githubJson(`/repos/${base}/pulls?${params}`, signal);
      if (!Array.isArray(pulls)) throw unavailable;
      const match = newestMatchingPullRequest(pulls, repository, branch, base);
      if (match) return match;
      // If GitHub has more candidates, absence on this page does not establish no match.
      if (pulls.length >= PAGE_SIZE) throw unavailable;
    }
    return none;
  }

  async function readRepository(repository, branch) {
    if (githubRepository(repository) !== repository) return unavailable;
    if (!isOnline()) return offline;
    const key = JSON.stringify([repository, branch]);
    const entry = results.get(key);
    if (entry && entry.expiresAt > now()) return entry.value;
    if (now() < rateLimitedUntil) return rateLimited;
    const pending = lookups.get(key);
    if (pending) return pending;
    if (lookups.size >= MAX_CONCURRENT_LOOKUPS) return unavailable;
    const lookup = (async () => {
      try {
        return cacheValue(results, key, await query(repository, branch), now() + RESULT_TTL_MS);
      } catch (error) {
        if (!isOnline() || error?.message?.includes('ERR_INTERNET_DISCONNECTED')
            || ['ENETDOWN', 'ENETUNREACH'].includes(error?.cause?.code ?? error?.code)) return offline;
        if (error === rateLimited) return rateLimited;
        return cacheValue(results, key, unavailable, now() + ERROR_TTL_MS);
      }
    })().finally(() => lookups.delete(key));
    lookups.set(key, lookup);
    return lookup;
  }

  return async ({ targets }) => {
    if (!Array.isArray(targets) || !targets.length) return unavailable;
    let firstError;
    for (const target of targets) {
      const { repository, branch } = target ?? {};
      const result = typeof branch === 'string' && branch ? await readRepository(repository, branch) : unavailable;
      if (result.kind === 'pull-request' || result.kind === 'rate-limited') return result;
      if (result.kind !== 'none') firstError ??= result;
    }
    return firstError ?? none;
  };
}

let reader;
function lookupGitHubPullRequest(context) {
  if (!reader) {
    const { net } = require('electron');
    reader = createGitHubPullRequestReader({ fetchImpl: resolveFetch({ net }), isOnline: () => net?.isOnline?.() !== false });
  }
  return reader(context);
}

module.exports = { createGitHubPullRequestReader, lookupGitHubPullRequest };
