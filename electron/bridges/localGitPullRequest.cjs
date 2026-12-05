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
  function accepts(destination) {
    const qualified = destination.startsWith('refs/') ? destination : branchPrefix + destination;
    // Git filters the destination ref after matching push rules.
    return !exclusions.some(pattern => matchRefspecSource(pattern, qualified) !== undefined);
  }

  if (pushRef && accepts(pushRef)) return pushRef;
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
        if (accepts(ref)) return ref;
      }
      continue;
    }
    if (await isBranchPushSource(git, root, branchRef, source)) {
      const ref = destination ?? branchRef;
      if (accepts(ref)) return ref;
    }
  }
  if (refspecs.some(spec => spec === ':' || spec === '+:') && await hasFetchedBranch(git, root, remote, branchRef)
    && accepts(branchRef)) {
    return branchRef;
  }
  return '';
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

async function resolveDefaultPush(git, root, branch, remote, branchRemote, defaultRemote) {
  const branchRef = branchPrefix + branch;
  if (await readGitBoolean(git, root, `remote.${remote}.mirror`)) return branchRef;

  const mode = await readGitConfig(git, root, 'push.default') ?? 'simple';
  if (mode === 'current') return branchRef;
  if (mode === 'matching') return await hasFetchedBranch(git, root, remote, branchRef) ? branchRef : '';

  const simple = mode === 'simple';
  if (!simple && mode !== 'upstream' && mode !== 'tracking') return '';
  if (remote !== (branchRemote || defaultRemote)) return simple ? branchRef : '';

  // Use the configured remote branch, even if the fetch refspec does not map it.
  const merge = branchRemote ? await readGitConfig(git, root, `branch.${branch}.merge`, ['--null', '--get-all']) : undefined;
  if (merge === undefined) return await readGitBoolean(git, root, 'push.autoSetupRemote') ? branchRef : '';
  const refs = merge.slice(0, -1).split('\0');
  if (refs.length !== 1 || (simple && refs[0] !== branchRef)) return '';
  return refs[0];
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
    const defaultRemote = remotes.length === 1 ? remotes[0] : 'origin';
    const branchRemote = trackingRemote || await readGitConfig(git, expectedRoot, `branch.${head.name}.remote`);
    const fallbackRemote = branchRemote || defaultRemote;
    const remote = pushRemote || fallbackRemote;

    let remotePushRef = '';
    if (remotes.includes(remote)) {
      const configuredPush = await readGitConfig(git, expectedRoot, `remote.${remote}.push`, ['--null', '--get-all']);
      if (configuredPush !== undefined) {
        remotePushRef = await resolveConfiguredPush(git, expectedRoot, remote, branchRef, pushRef, configuredPush.split('\0'));
      } else {
        remotePushRef = await resolveDefaultPush(git, expectedRoot, head.name, remote, branchRemote, defaultRemote);
      }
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
    const targetRemote = remotePushRef ? remote : fallbackRemote;
    if (!remotes.includes(targetRemote)) return unsupported;
    const remoteRef = remotePushRef || trackingRef || branchRef;
    if (!remoteRef.startsWith(branchPrefix)) return unsupported;
    const branch = remoteRef.slice(branchPrefix.length);
    if (!branch || Buffer.byteLength(branch) > 1024) return unsupported;
    const args = remotePushRef ? ['--push', '--all', '--', targetRemote] : ['--', targetRemote];
    const output = await git(expectedRoot, ['remote', 'get-url', ...args]);
    const urls = remotePushRef ? output.split('\n') : [output];
    const repositories = [...new Set(urls.map(githubRemoteRepository).filter(Boolean))];
    return repositories.length ? { kind: 'github', repositories, branch } : unsupported;
  } catch {
    return unavailable;
  }
}

module.exports = { readLocalGitPullRequestContext };
