// Source citations are only audit pointers. A cited line can still be unimplemented.
const fs = require('node:fs');
const path = require('node:path');

function sourceReferences(directory) {
  const ranges = new Map();
  for (const name of fs.readdirSync(directory).filter(name => /^\d.*\.md$/.test(name)).sort()) {
    for (const row of fs.readFileSync(path.join(directory, name), 'utf8').split('\n')) {
      const columns = /^\|\s*`?([\w.-]+-\d+[\w.-]*)`?\s*\|([^|]*)\|/.exec(row);
      if (!columns) continue;
      const [, id, source] = columns;
      for (const match of source.matchAll(/([\w@./+-]+\.(?:[cm]?[jt]sx?|css|json|html|sh|ps1|cpp|py)):(\d+(?:-\d+)?(?:,\s*\d+(?:-\d+)?)*)/g)) {
        const [, file, spans] = match;
        if (!ranges.has(file)) ranges.set(file, []);
        for (const span of spans.split(',')) {
          const [start, end = start] = span.split('-').map(Number);
          ranges.get(file).push({ start, end, id });
        }
      }
    }
  }
  return (file, start) => [...new Set((ranges.get(file) || [])
    .filter(range => range.start <= start && start <= range.end)
    .map(range => range.id))].join(',') || '—';
}
module.exports = { sourceReferences };
