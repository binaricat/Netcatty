// Latin-1 preserves the bytes of POSIX filenames that are not valid UTF-8.
// Split on NUL first so tabs and newlines inside filenames remain literal.
function summarizeGitChanges(numstat, untracked) {
  const paths = new Set();
  const records = numstat.toString('latin1').split('\0');
  let files = 0;
  let additions = 0;
  let deletions = 0;
  for (let i = 0; i < records.length - 1; i++) {
    const match = /^(\d+|-)\t(\d+|-)\t([\s\S]*)$/.exec(records[i]);
    if (!match) throw new Error('Invalid git numstat record');
    const [, added, deleted, file] = match;
    if (file) {
      paths.add(file);
    } else {
      // Rename records contain an empty path followed by the old and new paths.
      // Only the new path overlaps the final worktree's untracked paths.
      const oldPath = records[++i];
      const newPath = records[++i];
      if (!oldPath || !newPath) throw new Error('Invalid git numstat rename');
      paths.add(newPath);
    }
    files++;
    if (added !== '-') additions += Number(added);
    if (deleted !== '-') deletions += Number(deleted);
  }
  for (const file of untracked.toString('latin1').split('\0')) {
    if (file && !paths.has(file)) files++;
  }
  return { files, additions, deletions };
}

module.exports = { summarizeGitChanges };
