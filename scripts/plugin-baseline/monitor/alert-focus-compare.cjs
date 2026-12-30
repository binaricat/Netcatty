// Browser fields include borders and padding, whereas GPUI reports the
// editing bounds inside each input. Compare reachable controls and values,
// not exact scroll offsets or centering policies.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const [electron, native] = process.argv.slice(2);
const width = Number(process.env.NETCATTY_BASELINE_WIDTH || 760);
assert([760, 1100].includes(width));
function checkFrame(path) {
  const frame = readFileSync(path);
  assert.deepEqual([frame.readUInt32BE(16), frame.readUInt32BE(20)], [width * 2, 1520], path);
}
for (const locale of ['en', 'zh-CN']) {
  for (const theme of ['light', 'dark']) {
    const suffix = locale === 'en' ? '' : '-' + locale;
    for (const [step, field] of [[18, 'last'], [36, 'first']]) {
      checkFrame(join(electron, locale, theme + '-focus-' + step + '.png'));
      checkFrame(join(native, 'monitor-alert-' + field + '-' + width + '-' + theme + suffix + '.png'));
    }
    const baseline = JSON.parse(readFileSync(join(electron, locale, theme + '-focus.json'), 'utf8'));
    const log = readFileSync(join(native, locale + '-' + theme + '.log'), 'utf8');
    assert.match(log, /alert-tab click /);
    if (locale === 'en' && width === 760) {
      const tab = JSON.parse(readFileSync(join(electron, locale, theme + '-tab.json')));
      assert.match(log, /alert-tab scrolled /);
      assert(tab.initial.left >= width && tab.visible.right <= width);
      assert.deepEqual(tab.clicks, [tab.visible.id]);
      checkFrame(join(electron, locale, theme + '-tab-scrolled.png'));
      checkFrame(join(native, 'monitor-alert-tab-scrolled-760-' + theme + '.png'));
    }
    const trace = [...log.matchAll(/alert-focus (\{.*\})/g)].map(match => JSON.parse(match[1]));
    assert.match(log, /released 19 alert fields and focus handles/);
    assert.match(log, /test result: ok\. 1 passed;/);
    assert.equal(trace.length, 37);
    assert.equal(baseline.length, 37);
    for (let i = 0; i < 37; i++) {
      const expected = baseline[i];
      const actual = trace[i];
      const where = [locale, theme, 'step', i].join(' ');
      assert.equal(expected.index, i <= 18 ? i : 36 - i, where);
      assert(expected.visible, where);
      assert.equal(actual.index, expected.index, where);
      assert.equal(actual.value, expected.value, where);
      assert(actual.top >= 0 && actual.bottom > actual.top && actual.bottom <= 760, where);
    }
    console.log(locale, theme, '37 matched focus positions; last active field at',
      trace[18].top, 'to', trace[18].bottom, 'of 760; released all 19 fields and focus handles');
  }
}
