const repositoryPattern = /^([a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?)\/([a-z0-9_.-]{1,100})$/i;
const githubRemotePrefixes = [
  /^https:\/\/github\.com(?::443)?\//i,
  /^http:\/\/github\.com(?::80)?\//i,
  /^ssh:\/\/git@(?:github\.com(?::22)?|ssh\.github\.com:443)\//i,
  /^git@github\.com:/i,
];

function githubRepository(value) {
  if (typeof value !== 'string' || /[^\x21-\x7e]/.test(value)) return null;
  const match = repositoryPattern.exec(value);
  if (!match || match[2] === '.' || match[2] === '..') return null;
  return value.toLowerCase();
}

function githubRemoteRepository(url) {
  // Match before URL normalization can hide path traversal or extra path segments.
  if (typeof url !== 'string') return null;
  const prefix = githubRemotePrefixes.find(pattern => pattern.test(url));
  return prefix ? githubRepository(url.replace(prefix, '').replace(/\/$/, '').replace(/\.git$/i, '')) : null;
}

function newestMatchingPullRequest(pulls, repository, branch, base) {
  let match = null;
  for (const pull of pulls) {
    if (pull?.state !== 'open' || githubRepository(pull.head?.repo?.full_name) !== repository
        || pull.head?.ref !== branch || githubRepository(pull.base?.repo?.full_name) !== base
        || !Number.isSafeInteger(pull.number) || pull.number <= 0 || typeof pull.draft !== 'boolean') continue;
    if (!match || pull.number > match.number) {
      match = { kind: 'pull-request', number: pull.number, draft: pull.draft, url: `https://github.com/${base}/pull/${pull.number}` };
    }
  }
  return match;
}

module.exports = { githubRepository, githubRemoteRepository, newestMatchingPullRequest };
