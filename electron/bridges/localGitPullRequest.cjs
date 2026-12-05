const { githubRemoteRepository } = require('../../domain/terminalPullRequest.cjs');
const { createGitRunner, readHead } = require('./localGitHead.cjs');
const { isPosixDirectoryPath } = require('./sessionPosixDirectoryReader.cjs');

const unavailable = Object.freeze({ kind: 'unavailable' });
const unsupported = Object.freeze({ kind: 'unsupported' });
const branchPrefix = 'refs/heads/';
const matchingPush = Symbol('matching push');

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
    const selector = source.match(/^@\{([^}]+)\}/);
    const base = selector
      ? (/^(?:-\d+|u|upstream|push)$/.test(selector[1]) ? selector[0] : 'HEAD')
      : source.match(/^(.+?)(?:[~^]|@\{)/)?.[1];
    if (!base || await lookupRef(base) !== branchRef) return false;
    await git(root, ['rev-parse', '--verify', '--quiet', '--end-of-options', `${source}^{commit}`]);
    return true;
  } catch (error) {
    if (error.code !== 1) throw error;
    return false;
  }
}

async function resolveConfiguredPush(git, root, branchRef, pushRef, refspecs) {
  const exclusions = refspecs.filter(spec => spec.startsWith('^')).map(spec => spec.slice(1));
  function accepts(destination) {
    const qualified = destination.startsWith('refs/') ? destination : branchPrefix + destination;
    // Git filters the destination ref after matching push rules.
    return !exclusions.some(pattern => matchRefspecSource(pattern, qualified) !== undefined);
  }

  const destinations = new Set();
  if (pushRef && accepts(pushRef)) destinations.add(pushRef);
  let wildcardDestination;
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
      if (matched !== undefined && wildcardDestination === undefined) {
        wildcardDestination = destination?.replace('*', () => matched) ?? branchRef;
      }
    } else if (await isBranchPushSource(git, root, branchRef, source)) {
      const ref = destination ?? branchRef;
      if (accepts(ref)) destinations.add(ref);
    }
  }
  // Git applies the first relevant wildcard in addition to explicit rules.
  if (wildcardDestination !== undefined) {
    if (accepts(wildcardDestination)) destinations.add(wildcardDestination);
  } else if (refspecs.some(spec => spec === ':' || spec === '+:') && accepts(branchRef)) {
    destinations.add(matchingPush);
  }
  return [...destinations];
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

async function readConfiguredMergeRefs(git, root, branch, branchRemote) {
  // Fetch refspecs can hide the upstream atoms even when branch.merge is set.
  if (!branchRemote) return [];
  const merge = await readGitConfig(git, root, `branch.${branch}.merge`, ['--null', '--get-all']);
  return merge === undefined ? [] : merge.slice(0, -1).split('\0');
}

async function resolveDefaultPush(git, root, branch, remote, branchRemote, defaultRemote) {
  const branchRef = branchPrefix + branch;
  if (await readGitBoolean(git, root, `remote.${remote}.mirror`)) return branchRef;

  const mode = await readGitConfig(git, root, 'push.default') ?? 'simple';
  if (mode === 'current') return branchRef;
  if (mode === 'matching') return matchingPush;

  const simple = mode === 'simple';
  if (!simple && mode !== 'upstream' && mode !== 'tracking') return '';
  if (remote !== (branchRemote || defaultRemote)) return simple ? branchRef : '';

  const refs = await readConfiguredMergeRefs(git, root, branch, branchRemote);
  if (!refs.length) return await readGitBoolean(git, root, 'push.autoSetupRemote') ? branchRef : '';
  if (refs.length !== 1 || (simple && refs[0] !== branchRef)) return '';
  return refs[0];
}

async function readTargetBranch(git, root, ref) {
  if (!ref.startsWith('refs/')) {
    // Infer an abbreviated destination's namespace from the local branch.
    ref = branchPrefix + ref;
    try {
      await git(root, ['check-ref-format', ref]);
    } catch (error) {
      if (error.code === 1) return undefined;
      throw error;
    }
  }
  if (!ref.startsWith(branchPrefix)) return undefined;
  const branch = ref.slice(branchPrefix.length);
  return branch && Buffer.byteLength(branch) <= 1024 ? branch : undefined;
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

    let pushRefs = [];
    if (remotes.includes(remote)) {
      const configuredPush = await readGitConfig(git, expectedRoot, `remote.${remote}.push`, ['--null', '--get-all']);
      if (configuredPush !== undefined) {
        pushRefs = await resolveConfiguredPush(git, expectedRoot, branchRef, pushRef, configuredPush.split('\0'));
      } else {
        const ref = await resolveDefaultPush(git, expectedRoot, head.name, remote, branchRemote, defaultRemote);
        if (ref) pushRefs = [ref];
      }
    }

    const targets = [];
    if (pushRefs.length) {
      const branches = new Set();
      for (const ref of pushRefs) {
        const branch = await readTargetBranch(git, expectedRoot, ref === matchingPush ? branchRef : ref);
        if (branch) branches.add(branch);
      }
      if (branches.size) {
        const urls = await git(expectedRoot, ['remote', 'get-url', '--push', '--all', '--', remote]);
        const repositories = new Set(urls.split('\n').map(githubRemoteRepository).filter(Boolean));
        for (const repository of repositories) {
          for (const branch of branches) targets.push({ repository, branch });
        }
      }
    }

    // With matching pushes, local refs cannot establish whether a branch
    // exists at the push URL. Keep the tracking target as a lookup fallback.
    if ((!pushRefs.length || pushRefs.includes(matchingPush)) && remotes.includes(fallbackRemote)) {
      const upstreamRef = trackingRef || (await readConfiguredMergeRefs(git, expectedRoot, head.name, branchRemote))[0];
      const branch = await readTargetBranch(git, expectedRoot, upstreamRef || branchRef);
      if (branch) {
        const url = await git(expectedRoot, ['remote', 'get-url', '--', fallbackRemote]);
        const repository = githubRemoteRepository(url);
        if (repository && !targets.some(target => target.repository === repository && target.branch === branch)) {
          targets.push({ repository, branch });
        }
      }
    }
    return targets.length ? { kind: 'github', targets } : unsupported;
  } catch {
    return unavailable;
  }
}

module.exports = { readLocalGitPullRequestContext };
