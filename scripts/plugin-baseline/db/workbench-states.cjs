// Compare the same V1 checkpoints after the language switch and graph gesture.
// Image differences locate defects. They are not a pixel-equality gate.
const { app, nativeImage } = require('electron');
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync, writeFileSync, mkdtempSync, rmSync } = require('node:fs');
const { join } = require('node:path');
const [root, out] = process.argv.slice(2);
const profile = mkdtempSync(join(out, '.compare-'));
app.setPath('userData', profile);
app.dock?.hide();
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const load = (...parts) => readFileSync(join(...parts));
const json = (...parts) => JSON.parse(load(...parts));

function compare(a, b, width, file) {
  const size = { width: width * 2, height: 1520 };
  const [left, right] = [a, b].map(bytes => {
    const image = nativeImage.createFromBuffer(bytes);
    assert.deepEqual(image.getSize(), size);
    return image.toBitmap();
  });
  const delta = Buffer.alloc(left.length, 255);
  let sum = 0;
  for (let i = 0; i < left.length; i += 4) {
    const d = Math.max(Math.abs(left[i] - right[i]), Math.abs(left[i+1] - right[i+1]),
      Math.abs(left[i+2] - right[i+2]));
    sum += d;
    delta[i] = delta[i+1] = delta[i+2] = d;
  }
  const png = nativeImage.createFromBitmap(delta, size).toPNG();
  writeFileSync(file, png);
  return {reference: sha(a), actual: sha(b), diff: sha(png), meanDelta: sum / (size.width * size.height)};
}

function* walk(node) {
  yield node;
  for (const child of node.children ?? []) yield* walk(child);
}

// The panning test centers Bob's disc in the stage. Check the glyphs
// below it too: a full accessible name can still paint as a single B… .
function checkCaption(bytes, width, theme, graph) {
  const bounds = graph.match(/pan stage=Bounds .*?x: ([.0-9]+)px, y: ([.0-9]+)px.*?Size \{ ([.0-9]+)px × ([.0-9]+)px/);
  assert.ok(bounds, 'missing graph bounds');
  const [x, y, w, h] = bounds.slice(1).map(Number);
  const cx = Math.round(x * 2 + w), cy = Math.round(y * 2 + h);
  const image = nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 });
  const pixels = image.toBitmap();
  const middle = (cy * width * 2 + cx) * 4;
  assert.ok(pixels[middle + 2] > Math.max(pixels[middle], pixels[middle + 1]) + 65,
    'panned node not in the center of the stage');
  const columns = new Set();
  for (let dy = 48; dy < 82; dy++) {
    for (let dx = -84; dx <= 84; dx++) {
      const i = ((cy + dy) * width * 2 + cx + dx) * 4;
      const hi = Math.max(pixels[i], pixels[i+1], pixels[i+2]);
      const lo = Math.min(pixels[i], pixels[i+1], pixels[i+2]);
      if (theme === 'dark' ? lo > 175 : hi < 120) columns.add(dx);
    }
  }
  assert.ok(columns.size >= 45 && Math.min(...columns) < -34 && Math.max(...columns) > 34,
    'name missing or truncated below centered node');
  return { columns: columns.size, image: sha(bytes) };
}

function run() {
  const report = [];
  for (const locale of ['en','zh-CN']) {
    const target = locale === 'en' ? 'zh-CN' : 'en';
    const ref = join(root, locale, 'electron-database');
    const fixtures = join(root, locale, 'database');
    const {records} = json(ref, 'electron.json');
    for (const theme of ['light','dark']) {
      const actions = json(fixtures, theme + '-actions.json');
      assert.deepEqual(actions.filter(a => a.event?.widgetEvent === 'sortChange').map(a => a.event.detail),
        ['asc','desc'].map(direction => ({column:'email', direction})));
      const table = [...walk(json(fixtures, theme, '08-customers-sort-desc.json'))]
        .find(n => n.attributes?.['data-plugin-widget'] === 'data-grid');
      const grid = JSON.parse(table.attributes['data-plugin-widget-props']);
      assert.deepEqual(grid.sort, { column:'email', direction:'desc' });
      assert.deepEqual(grid.rows.map(r => r[2]), ['lin@example.com','grace@example.com','ada@example.com']);
      for (const width of [760,1100]) {
        const dir = join(out, [locale,width,theme].join('-'));
        const log = load(dir, 'live.log').toString();
        assert.ok(log.includes('dashboard ' + locale + ' -> ' + target + ', chart preserved'));
        const descending = log.match(/email ↓ (\[.*\])/u);
        assert.ok(descending, 'missing native email sort result');
        assert.deepEqual(JSON.parse(descending[1]), grid.rows.map(r => r[2]));
        const graph = load(dir, 'graph.log').toString();
        const zoom = graph.match(/wheel (\d+)% -> (\d+)%/);
        assert.ok(zoom && zoom[1] === '100');
        const graphTree = json(fixtures, theme, '02b-synthetic-graph.json');
        const readout = [...walk(graphTree)].find(n =>
          n.attributes?.class?.split(/\s+/).includes('ndb-graph-zoom-readout'));
        assert.equal(zoom[2] + '%', readout.children[0].data);
        assert.ok(graph.includes('pan: all 6 nodes, selected Bob Patel, verified properties and closed inspector'));
        const frame = key => load(dir, 'database-' + key + '-' + width + '-' + theme + (locale === 'en' ? '' : '-zh-CN') + '.png');
        const caption = checkCaption(frame('panned'), width, theme, graph);
        const inspector = sha(frame('inspector'));
        for (const [stage,key] of [['07-live-locale','live-locale'], ['08-customers-sort-desc','live-desc'], ['02b-synthetic-graph','synthetic']]) {
          const name = theme + '-' + width + '-' + stage + '.png';
          const row = records.find(r => r.name === name);
          assert.equal(row.locale, key === 'synthetic' ? locale : target);
          assert.equal(row.fixture, sha(load(fixtures,theme,stage+'.json')));
          const a = load(ref, name);
          assert.equal(row.image, sha(a));
          const b = frame(key);
          const metrics = compare(a,b,width,join(dir,'diff-' + key + '.png'));
          report.push({locale, displayed:row.locale, width, theme, stage, name, ...metrics,
            ...(key === 'synthetic' ? {zoom:zoom[0], caption, inspector} : {})});
        }
      }
    }
  }
  assert.equal(report.length,24);
  writeFileSync(join(out,'report.json'), JSON.stringify(report,null,2));
  console.log('Compared 24 frames. Zoom, panning, caption visibility and inspector checked in 8 combinations.');
}
app.whenReady().then(run).then(() => 0, error => {
  console.error(error);
  return 1;
}).then(code => {
  rmSync(profile, { recursive: true, force: true });
  app.exit(code);
});
