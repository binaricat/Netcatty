const { githubRemoteRepository } = require('../../domain/terminalPullRequest.cjs');
const { createGitRunner, readHead } = require('./localGitHead.cjs');
const { isPosixDirectoryPath } = require('./sessionPosixDirectoryReader.cjs');

const unavailable = Object.freeze({ kind: 'unavailable' });
const unsupported = Object.freeze({ kind: 'unsupported' });
const branchPrefix = 'refs/heads/';

async function readGitConfig(git, root, key, flags = ['--get']) {
  try {
    return await git(root, ['config', ...flags, key]);
  } catch (error) {
    if (error.code !== 1) throw error;
    return undefined;
  }
}

async function readGitBoolean(git, root, key) {
  return await readGitConfig(git, root, key, ['--type=bool', '--get']) === 'true';
}

async function isBranchPushSource(git, root, branchRef, source) {
  const lookupRef = name => git(root, ['rev-parse', '--symbolic-full-name', '--verify', '--quiet', '--end-of-options', name]);
  try {
    const symbolic = await lookupRef(source);
    if (symbolic) return symbolic === branchRef;

    // Revision expressions return an object rather than a symbolic name. Resolve
    // the starting ref separately to preserve branch identity.
    const base = /^@\{\d+\}/.test(source) ? 'HEAD' : source.match(/^(.+?)(?:[~^]|@\{)/)?.[1];
    if (!base || await lookupRef(base) !== branchRef) return false;
    await git(root, ['rev-parse', '--verify', '--quiet', '--end-of-options', `${source}^{commit}`]);
    return true;
  } catch (error) {
    if (error.code !== 1) throw error;
    return false;
  }
}

async function resolveConfiguredPush(git, root, remote, branchRef, pushRef, refspecs) {
  const exclusions = refspecs.filter(spec => spec.startsWith('^')).map(spec => spec.slice(1));
  let excluded = false;
  function accepts(destination) {
    const qualified = destination.startsWith('refs/') ? destination : branchPrefix + destination;
    // Git filters the destination ref after matching push rules.
    if (!exclusions.some(pattern => matchRefspecSource(pattern, qualified) !== undefined)) return true;
    excluded = true;
    return false;
  }

  if (pushRef && accepts(pushRef)) return { ref: pushRef, excluded: false };
  for (const refspec of refspecs) {
    if (refspec.startsWith('^')) continue;
    // Git's push atoms can omit symbolic, abbreviated, or source-only rules.
    const rule = refspec.replace(/^\+/, '');
    const separator = rule.lastIndexOf(':');
    const source = separator < 0 ? rule : rule.slice(0, separator);
    const destination = separator < 0 ? undefined : rule.slice(separator + 1);
    if (!source) continue;
    if (source.includes('*')) {
      const matched = matchRefspecSource(source, branchRef);
      if (matched !== undefined) {
        const ref = destination?.replace('*', () => matched) ?? branchRef;
        if (accepts(ref)) return { ref, excluded: false };
      }
      continue;
    }
    if (await isBranchPushSource(git, root, branchRef, source)) {
      const ref = destination ?? branchRef;
      if (accepts(ref)) return { ref, excluded: false };
    }
  }
  if (refspecs.some(spec => spec === ':' || spec === '+:') && await hasFetchedBranch(git, root, remote, branchRef)
    && accepts(branchRef)) {
    return { ref: branchRef, excluded: false };
  }
  return { ref: '', excluded };
}

function matchRefspecSource(source, ref) {
  const star = source.indexOf('*');
  if (star === -1) return source === ref ? '' : undefined;
  const prefix = source.slice(0, star);
  const suffix = source.slice(star + 1);
  if (ref.length < prefix.length + suffix.length || !ref.startsWith(prefix) || !ref.endsWith(suffix)) {
    return undefined;
  }
  return ref.slice(prefix.length, ref.length - suffix.length);
}

async function hasLocalRef(git, root, ref) {
  try {
    await git(root, ['show-ref', '--verify', '--quiet', '--', ref]);
    return true;
  } catch (error) {
    if (error.code !== 1) throw error;
    return false;
  }
}

async function hasFetchedBranch(git, root, remote, branchRef) {
  // Matching needs a same-name branch on the remote. Use its locally fetched
  // ref as evidence, including repositories with a custom fetch namespace.
  const fetch = await readGitConfig(git, root, `remote.${remote}.fetch`, ['--null', '--get-all']);
  const refspecs = fetch?.split('\0') ?? [];
  if (refspecs.some(spec => spec.startsWith('^') && matchRefspecSource(spec.slice(1), branchRef) !== undefined)) {
    return false;
  }
  for (const spec of refspecs) {
    const [source, destination] = spec.replace(/^\+/, '').split(':', 2);
    if (!destination) continue;
    const matched = matchRefspecSource(source, branchRef);
    if (matched === undefined) continue;
    const trackingRef = destination.replace('*', () => matched);
    if (await hasLocalRef(git, root, trackingRef)) return true;
  }
  return false;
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
      '--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream)%00%(push:remotename)%00%(push:remoteref)%00%(push)',
      '--', branchRef]);
    const row = refs.split('\n').find(line => line.startsWith(branchRef + '\0'));
    if (!row) return unsupported; // Unborn HEAD.
    const [, trackingRemote, trackingRef, upstreamTrackingRef, pushRemote, pushRef, pushTrackingRef] = row.split('\0');
    const remotes = (await git(expectedRoot, ['remote'])).split('\n').filter(Boolean);
    const fallbackRemote = trackingRemote || (remotes.includes('origin') ? 'origin' : remotes.length === 1 ? remotes[0] : '');
    const remote = pushRemote || fallbackRemote;
    if (!remotes.includes(remote)) return unsupported; // Includes the local-tracking remote '.'.

    const configuredPush = await readGitConfig(git, expectedRoot, `remote.${remote}.push`, ['--null', '--get-all']);
    let remotePushRef = pushRef;
    let pushExcluded = false;
    if (configuredPush !== undefined) {
      const configured = await resolveConfiguredPush(git, expectedRoot, remote, branchRef, pushRef, configuredPush.split('\0'));
      remotePushRef = configured.ref;
      pushExcluded = configured.excluded;
    }
    if (remotePushRef && !remotePushRef.startsWith('refs/')) {
      // The push atom is for a local branch, so infer its destination namespace
      // from the source when the remote's refs are not available locally.
      remotePushRef = branchPrefix + remotePushRef;
      try {
        await git(expectedRoot, ['check-ref-format', remotePushRef]);
      } catch (error) {
        if (error.code === 1) return unsupported;
        throw error;
      }
    }
    if (!remotePushRef && configuredPush === undefined && await readGitBoolean(git, expectedRoot, `remote.${remote}.mirror`)) {
      remotePushRef = branchRef;
    }
    if (!remotePushRef && configuredPush === undefined) {
      // The push sub-atoms can be empty for Git's inferred targets. The plain
      // push atom gives the local tracking ref, even when it does not exist yet.
      const pushDefault = await readGitConfig(git, expectedRoot, 'push.default') ?? 'simple';
      const pushesUpstream = pushDefault === 'upstream' || pushDefault === 'tracking';
      if (pushDefault === 'current') {
        remotePushRef = branchRef;
      } else if (pushesUpstream && remote === trackingRemote && trackingRef
        && pushTrackingRef && pushTrackingRef === upstreamTrackingRef) {
        remotePushRef = trackingRef;
      } else if (pushDefault === 'matching' && pushTrackingRef && await hasLocalRef(git, expectedRoot, pushTrackingRef)) {
        remotePushRef = branchRef;
      } else if (!pushRemote && !trackingRef && (pushDefault === 'simple' || pushesUpstream)
        && await readGitBoolean(git, expectedRoot, 'push.autoSetupRemote')) {
        // An inferred remote can receive a new branch even with no upstream
        // or push atom when Git is configured to set up that upstream.
        remotePushRef = branchRef;
      }
    }

    const fetchRemote = pushExcluded ? fallbackRemote : remote;
    if (!remotes.includes(fetchRemote)) return unsupported;
    const fetchUrl = await git(expectedRoot, ['remote', 'get-url', '--', fetchRemote]);
    const fetchRepository = githubRemoteRepository(fetchUrl);
    const pushRepository = !pushExcluded && (pushRemote || remotePushRef)
      ? githubRemoteRepository(await git(expectedRoot, ['remote', 'get-url', '--push', '--', remote]))
      : null;
    const usePush = !pushExcluded && (remotePushRef || (pushRemote && (pushRemote !== trackingRemote || pushRepository !== fetchRepository)));
    const remoteRef = (usePush ? remotePushRef : trackingRef) || branchRef;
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
