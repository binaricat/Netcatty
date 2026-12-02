const unavailable = Object.freeze({ success: false, error: 'unavailable' });
const isPosixDirectoryPath = value => typeof value === 'string' && value.startsWith('/') && value.length <= 8192
  && !/[\x00-\x1f\x7f]|[\uD800-\uDFFF]/u.test(value);

function createSessionPosixDirectoryReader(shellKind, probe, validatePath = isPosixDirectoryPath) {
  let identity = '';
  let revision = 0;
  let pendingRead;
  let generation = new AbortController();
  let closed = false;

  async function query(operation, target = '') {
    const { signal } = generation;
    if (closed) return unavailable;
    try {
      const result = await probe(operation, identity, target, signal);
      if (signal.aborted) return unavailable;
      if (result.error) return ['readFailed', 'accessDenied'].includes(result.error)
        ? { success: false, error: result.error } : unavailable;
      if (!/^\d+:\d+$/.test(result.identity) || (identity && identity !== result.identity) || !validatePath(result.cwd)) {
        return unavailable;
      }
      identity = result.identity;
      const home = validatePath(result.home) ? result.home : null;
      if (operation === 'list') return { success: true, files: result.files, home };
      if (operation === 'realpath') return validatePath(result.path) ? { success: true, path: result.path } : unavailable;
      const cwd = result.cwd;
      return { success: true, cwd, directoryState: { cwd, home, provider: 'FileSystem',
        revision: ++revision, shellKind, pathFlavor: 'posix' } };
    } catch {
      return signal.aborted ? unavailable : { success: false, error: 'readFailed' };
    }
  }

  function invalidate() {
    generation.abort();
    generation = new AbortController();
    pendingRead = undefined;
  }

  return {
    invalidate,
    close() { closed = true; invalidate(); },
    read() {
      if (pendingRead) return pendingRead;
      const result = query('cwd').finally(() => { if (pendingRead === result) pendingRead = undefined; });
      pendingRead = result;
      return result;
    },
    readPath(operation, target) {
      if (!['list', 'realpath'].includes(operation) || !validatePath(target)) return unavailable;
      return query(operation, target);
    },
  };
}

module.exports = { createSessionPosixDirectoryReader, isPosixDirectoryPath };
