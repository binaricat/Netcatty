// Compare the two original dialogs at the positions measured by Electron.
// GPUI logs logical bounds for the field, IME anchor and painted caret.
const assert = require('node:assert/strict');
const { readFileSync, readdirSync, writeFileSync } = require('node:fs');
const { join, resolve } = require('node:path');
const { app, nativeImage } = require('electron');
const out = resolve(process.argv[2]);
app.setPath('userData', out);
app.dock?.hide();

function topEdge(file, width, target) {
  const image = nativeImage.createFromBuffer(readFileSync(file));
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 }, file);
  const pixels = image.toBitmap();
  const center = Math.round(target.y * 2) * width * 2 + Math.round(target.x * 2);
  // Sample across the top border, well away from the rounded corners.
  return Array.from({ length: 20 }, (_, i) =>
    pixels.readUInt32LE(4 * (center - (i + 22) * width * 2)) & 0xffffff);
}

function compareField(ref, frame) {
  const { plugin, width, language, theme, states } = frame;
  const name = [plugin, language, width, theme].join('-');
  const log = readFileSync(join(out, name + '.log'), 'utf8');
  const delta = [], anchor = {}, caretDiff = [];
  for (const step of states) {
    if (step.stage === 'blur') continue;
    const line = log.split('\n').find(l => (' ' + l).includes(' ' + step.stage + ': field='));
    assert(line, name + ' missing ' + step.stage);
    const rect = /x: ([\d.]+)px, y: ([\d.]+)px }, size: Size { ([\d.]+)px × ([\d.]+)px/g;
    const [field, a, c] = Array.from(line.matchAll(rect), m => m.slice(1).map(Number));
    assert(field && a && c, line);
    delta.push(Math.abs(field[0] + field[2] / 2 - step.targets[0].x),
      Math.abs(field[1] + field[3] / 2 - step.targets[0].y));
    caretDiff.push(Math.abs(a[0] - c[0]), Math.abs(a[1] + a[3] / 2 - c[1] - c[3] / 2));
    anchor[step.stage] = a.slice(0, 2);
  }
  const fieldMax = Math.max(...delta), caretMax = Math.max(...caretDiff);
  assert(delta.length && fieldMax <= 1 && caretMax <= 1, name);
  assert.ok(anchor.enter && anchor['before-enter'], name);
  assert.deepEqual(anchor.enter, anchor['before-enter'], name + ' Enter should leave the pending composition intact');
  const scroll = anchor.scroll ? anchor.preedit[1] - anchor.scroll[1] : null;
  assert.equal(scroll, plugin === 'database' ? 64 : null, name);
  const commits = JSON.parse(log.match(/^commits including late unmarks: (.*)$/m)[1]);
  assert.deepEqual(commits, ['🌱中文', '🌱中文lin']);
  const released = Number(log.match(/^released (\d+) form inputs/m)[1]);
  assert(released > 0 && log.includes('test result: ok. 1 passed;'), name);
  if (plugin === 'database') {
    // Check the settled frames on both sides of the focus change.
    for (const stage of ['before-blur', 'blur']) {
      const target = states.find(s => s.stage === stage).targets[0];
      const stem = [plugin, 'ime', stage, width, theme].join('-');
      const expected = topEdge(join(ref, stem + '.png'), width, target);
      const actual = topEdge(join(out, stem + (language === 'en' ? '' : '-' + language) + '.png'), width, target);
      const accent = theme === 'light' ? 0x0088ff : 0x38bdff;
      assert.equal(expected.filter(color => color === accent).length, stage === 'blur' ? 0 : 4, name);
      assert.deepEqual(actual, expected, name + ' focus edge at ' + stage);
    }
  }
  return { plugin, language, width, theme, fieldMax, caretMax, scroll, released, commits };
}

app.whenReady().then(() => {
  const results = [];
  for (const source of readdirSync(out).filter(n => /^(monitor|database)-ime\./.test(n))) {
    for (const locale of ['en', 'zh-CN']) {
      const ref = join(out, source, locale);
      for (const frame of JSON.parse(readFileSync(join(ref, 'ime.json')))) {
        assert.equal(frame.language, locale);
        results.push(compareField(ref, frame));
      }
    }
  }
  assert.equal(results.length, 16);
  assert.equal(new Set(results.map(r => [r.plugin, r.language, r.width, r.theme].join('-'))).size, 16);
  writeFileSync(join(out, 'ime-comparison.json'), JSON.stringify(results, null, 2) + '\n');
  console.log('Verified 16 dialog pairs, 16 focus edges and', results.reduce((n, r) => n + r.released, 0), 'released inputs');
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
