import assert from 'node:assert/strict';
import test from 'node:test';
import { splitChatTextFileOffers } from './chatTextFileOffers';

const offer = (name: string, content: string) => '```netcatty-file\n' + JSON.stringify({ name, content }) + '\n```';

test('only complete top-level text file offers are removed from display markdown', () => {
  const report = offer('report.md', '# Report\nRésumé\n');
  const rows = Array.from({ length: 138 }, (_, i) => `${i + 1},checked`).join('\n');
  const result = splitChatTextFileOffers(`Here are both files:\n\n${report}\n\n${offer('核对表.csv', rows)}`);
  assert.equal(result.markdown.trim(), 'Here are both files:');
  assert.deepEqual(result.files, [
    { name: 'report.md', content: '# Report\nRésumé\n' }, { name: '核对表.csv', content: rows },
  ]);
});

test('unclosed, nested, invalid and disguised file offers stay literal', () => {
  const valid = offer('notes.txt', 'hi');
  for (const markdown of [valid.slice(0, -3), `~~~~example\n${valid}\n~~~~`,
    offer('../notes.txt', 'hi'), offer('report.exe', 'hi'), offer('CON.txt', 'hi'), offer('report.txt', '\0'),
    '```netcatty-file\n{"name":"report.md","path":"D:/private/report.md"}\n```']) {
    assert.deepEqual(splitChatTextFileOffers(markdown), { markdown, files: [] });
  }
});
