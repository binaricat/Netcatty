const { githubRemoteRepository } = require('../../domain/terminalPullRequest.cjs');
const { createGitRunner, readHead } = require('./localGitHead.cjs');
const { isPosixDirectoryPath } = require('./sessionPosixDirectoryReader.cjs');

const unavailable = Object.freeze({ kind: 'unavailable' });
const unsupported = Object.freeze({ kind: 'unsupported' });
const branchPrefix = 'refs/heads/';

async function readGitConfig(git, root, key) {
  try {
    return await git(root, ['config', '--get', key]);
  } catch (error) {
    if (error.code !== 1) throw error;
    return undefined;
  }
}

async function readLocalGitPullRequestContext(cwd, pathOverride, expectedRoot, expectedBranch) {
  if (!isPosixDirectoryPath(expectedRoot) || typeof expectedBranch !== 'string') return unavailable;
  try {
    const git = await createGitRunner(pathOverride);
    if (!git) return unavailable;
    const head = await readHead(git, cwd);
    if (head.kind !== 'branch' || head.worktreeRoot !== expectedRoot || head.name !== expectedBranch) return unavailable;

    const branchRef = branchPrefix + head.name;
    const refs = await git(expectedRoot, ['for-each-ref',
      '--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(push:remotename)%00%(push:remoteref)',
      '--', branchRef]);
    const row = refs.split('\n').find(line => line.startsWith(branchRef + '\0'));
    if (!row) return unsupported; // Unborn HEAD.
    const [, trackingRemote, trackingRef, pushRemote, pushRef] = row.split('\0');
    const remotes = (await git(expectedRoot, ['remote'])).split('\n').filter(Boolean);
    const remote = pushRemote || trackingRemote || (remotes.includes('origin') ? 'origin' : remotes.length === 1 ? remotes[0] : '');
    if (!remotes.includes(remote)) return unsupported; // Includes the local-tracking remote '.'.

    const fetchUrl = await git(expectedRoot, ['remote', 'get-url', '--', remote]);
    const fetchRepository = githubRemoteRepository(fetchUrl);
    const pushRepository = pushRemote
      ? githubRemoteRepository(await git(expectedRoot, ['remote', 'get-url', '--push', '--', remote]))
      : null;
    let usePush = Boolean(pushRemote && (pushRef || pushRemote !== trackingRemote || pushRepository !== fetchRepository));
    // Git can omit %(push:remoteref) when push.default supplies the refspec.
    // An explicit remote push refspec overrides that policy, even when it does
    // not include this branch.
    if (!usePush && pushRemote && trackingRef && trackingRef !== branchRef
      && await readGitConfig(git, expectedRoot, 'push.default') === 'current'
      && await readGitConfig(git, expectedRoot, `remote.${pushRemote}.push`) === undefined) {
      usePush = true;
    }
    const remoteRef = (usePush ? pushRef : trackingRef) || branchRef;
    if (!remoteRef.startsWith(branchPrefix)) return unsupported;
    const branch = remoteRef.slice(branchPrefix.length);
    if (!branch || Buffer.byteLength(branch) > 1024) return unsupported;
    const repository = usePush ? pushRepository : fetchRepository;
    return repository ? { kind: 'github', repository, branch } : unsupported;
  } catch {
    return unavailable;
  }
}

module.exports = { readLocalGitPullRequestContext };
