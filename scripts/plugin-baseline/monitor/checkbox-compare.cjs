// Use the instrumented Electron reference's real control bounds. Compare the
// clipped region, not decorative blue swatches or charts nearby. Screenshots
// use both supported widths at 2x. Report residual subpixel and stroke differences.
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const { app, nativeImage } = require('electron');
const [monitor, database, gpui] = process.argv.slice(2);
app.setPath('userData', process.env.NETCATTY_CHECKBOX_PROFILE);
app.dock?.hide();

function readFrame(root, plugin, theme, stage, width, language) {
  const suffix = root === gpui && language !== 'en' ? '-' + language : '';
  const file = join(root, [plugin, stage, width, theme].join('-') + suffix + '.png');
  const img = nativeImage.createFromBuffer(readFileSync(file));
  assert.deepEqual(img.getSize(), { width: 2 * width, height: 1520 }, file);
  return { data: img.toBitmap(), stride: width * 2 };
}

function inspect({ data, stride }, { x, y, width, height }) {
  const xs = [], ys = [], center = new Map();
  const left = Math.round(x * 2), top = Math.round(y * 2);
  for (let row = -3; row < height * 2 + 3; row++) {
    for (let col = -3; col < width * 2 + 3; col++) {
      const i = ((top + row) * stride + left + col) * 4;
      const b = data[i], g = data[i + 1], r = data[i + 2];
      if (b - r > 80 && b > 162) {
        xs.push(left + col);
        ys.push(top + row);
      }
      if (row >= 3 && row < height * 2 - 3 && col >= 3 && col < width * 2 - 3) {
        const color = ((r << 16) | (g << 8) | b).toString(16).padStart(6, '0');
        center.set(color, 1 + (center.get(color) || 0));
      }
    }
  }
  const [[fill], [mark, solid] = []] = [...center].sort((a, b) => b[1] - a[1]);
  if (!xs.length) return { checked: false, fill };
  const bounds = [Math.min(...xs), Math.min(...ys), Math.max(...xs) + 1, Math.max(...ys) + 1];
  return { checked: true, fill, mark, solid, bounds: bounds.map(v => v / 2) };
}

// The browser can draw an automatic outline beyond the normal box. Keep
// this a separate measurement. A focus ring is never part of the tick.
function focusInk({ data: pointer, stride }, { data: keyboard }, { x, y, width, height }) {
  const left = Math.round(x * 2), top = Math.round(y * 2);
  let count = 0;
  for (let row = -10; row < height * 2 + 10; row++) {
    for (let col = -10; col < width * 2 + 10; col++) {
      if (row >= 0 && row < height * 2 && col >= 0 && col < width * 2) continue;
      const i = ((top + row) * stride + left + col) * 4;
      if ([0, 1, 2].some(k => Math.abs(pointer[i + k] - keyboard[i + k]) > 60)) count++;
    }
  }
  return count;
}

// Align to the checked square in each renderer first. A half-pixel layout
// difference is checked separately by the edge assertions below.
function focusProfile(checked, {data: keyboard, stride}, field) {
  const { bounds: [x, y, right, bottom] } = inspect(checked, field);
  return Array.from({ length: 4 }, (_, side) => {
    const line = [];
    for (let distance = 1; distance <= 8; distance++) {
      const col = side === 0 ? 2 * x - distance : side === 1 ? 2 * right + distance - 1 : x + right;
      const row = side === 2 ? 2 * y - distance : side === 3 ? 2 * bottom + distance - 1 : y + bottom;
      const index = (row * stride + col) * 4;
      line.push(keyboard.subarray(index, index + 3).toString('hex'));
    }
    return line;
  });
}

function compare() {
  const report = [], outlines = [];
  for (const language of ['en', 'zh-CN']) for (const [plugin, root] of [['monitor', monitor], ['database', database]]) {
    const source = join(root, language);
    const refs = JSON.parse(readFileSync(join(source, 'checkboxes.json')));
    assert.deepEqual(refs.map(r => [r.theme, r.width]), [
      ['light', 1100], ['light', 760], ['dark', 1100], ['dark', 760],
    ]);
    assert(refs.every(row => row.plugin === plugin && row.language === language));
    const widgets = plugin === 'monitor';
    for (const { theme, width, fields, changes, focus } of refs) {
      const frame = (folder, stage) => readFrame(folder, plugin, theme, stage, width, language);
      const scenario = [plugin, language, width, theme].join(' ');
      assert.deepEqual(changes, widgets ? [false, true, false, true] : [true, false, true, false, true]);
      assert(focus.keyboard.focused && focus.keyboard.visible);
      const first = fields[0];
      const ink = folder => focusInk(frame(folder, widgets ? 'unchecked' : 'checked'),
        frame(folder, 'keyboard'), first);
      const outline = { plugin, language, width, theme, electron: ink(source), gpui: ink(gpui) };
      outlines.push(outline);
      console.log('Keyboard focus outer pixels', outline);
      assert(outline.electron > 0 && Math.abs(outline.gpui - outline.electron) <= outline.electron * 0.02,
        scenario + ' keyboard outline area');
      const profile = folder => focusProfile(frame(folder, 'checked'),
        frame(folder, 'keyboard'), first);
      assert.deepEqual(profile(gpui), profile(source), scenario + ' ring and gap');
      const toggles = widgets ? [['label-on', true]] : [['label-off', false], ['label-on', true]];
      for (const [stage, checked] of toggles) {
        assert(focus[stage].focused && !focus[stage].visible);
        const reference = inspect(frame(source, stage), first);
        assert.equal(reference.checked, checked);
        const restored = inspect(frame(gpui, stage), first);
        assert.equal(restored.checked, checked, stage);
        assert.equal(restored.fill, reference.fill, stage);
      }
      for (const stage of ['checked', 'unchecked']) {
        const ref = frame(source, stage);
        const current = frame(gpui, stage);
        const restored = stage === 'checked' ? 'label-on' : widgets ? 'reopened' : 'discarded';
        const replay = frame(gpui, restored);
        for (const [i, box] of fields.slice(0, widgets ? 7 : 1).entries()) {
          const expected = inspect(ref, box);
          const actual = inspect(current, box);
          const again = inspect(replay, box);
          assert.equal(expected.checked, i !== 0 || stage === 'checked');
          for (const match of [actual, again]) {
            const label = [scenario, stage, box.name].join(' ');
            assert.equal(match.checked, expected.checked, label);
            assert.equal(match.fill, expected.fill, label);
            if (!match.checked) continue;
            assert.equal(match.mark, expected.mark, label);
            // At most one device pixel per edge and a small antialias fringe.
            assert(match.bounds.every((v, edge) => Math.abs(v - expected.bounds[edge]) <= 0.5), label);
            assert(Math.abs(match.solid - expected.solid) <= 0.15 * expected.solid, label);
          }
          report.push({ plugin, language, width, theme, stage, name: box.name, expected, actual, again });
        }
      }
    }
  }
  assert.equal(report.length, 128);
  assert.equal(outlines.length, 16);
  writeFileSync(join(gpui, 'checkbox-outlines.json'), JSON.stringify(outlines, null, 2));
  writeFileSync(join(gpui, 'checkbox-pixels.json'), JSON.stringify(report, null, 2));
  console.log('128 control comparisons, 128 restored states and 16 focus profiles passed');
}
app.whenReady().then(compare).then(() => app.exit(0), e => { console.error(e); app.exit(1); });
