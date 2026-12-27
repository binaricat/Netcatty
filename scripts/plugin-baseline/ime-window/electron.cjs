// Same archived Electron forms as ime-probe.cjs, with the macOS input
// method driving the application instead of synthetic composition messages.
const assert = require('node:assert/strict');
const { writeFileSync } = require('node:fs');
const { join } = require('node:path');
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

module.exports = async ({ win, wc, insert, click, run, targets, output, database, pointer }) => {
  const send = require(join(output, '../..', 'pinyin.node'));
  win.show();
  win.focus();
  wc.focus();
  await delay(220);
  const number = Number(win.getMediaSourceId().split(':')[1]);
  assert.ok(number && win.isFocused());
  const records = [];
  const read = async stage => {
    await delay(130);
    const state = await run(() => ({
      values: window.fields.map(n => n.value),
      focused: window.fields.map(n => n.matches(':focus')),
      events: window.ev.splice(0), sent: window.sent.splice(0), targets: window.positions(),
    }));
    state.panelY = send(number, 0);
    records.push({ stage, ...state });
    console.log(stage, state.values, state.focused, state.panelY);
    writeFileSync(join(output, 'system-input.json'), JSON.stringify(records, null, 2));
    return state;
  };
  const keys = async codes => {
    for (const code of codes) {
      assert.ok(win.isFocused() && wc.isFocused());
      send(number, code);
      await delay(65);
    }
  };
  const zhong = [6, 4, 31, 45, 5];
  await click(targets[0]);
  await run(() => window.fields[0].select());
  await insert('🌱');
  assert.deepEqual((await read('seed')).values, ['🌱', '']);
  await keys([...zhong, 13, 14, 45, 49]);
  const selected = await read('space');
  assert.deepEqual(selected.values, ['🌱中文', '']);
  assert.deepEqual(selected.focused, [true, false]);
  await keys(zhong);
  const preedit = await read('before Return');
  assert.deepEqual(preedit.values, ['🌱中文zhong', '']);
  assert.ok(preedit.events.some(e => e.type === 'input' && e.composing));
  if (database) {
    await pointer({ ...preedit.targets[0], type: 'mouseWheel', deltaX: 0, deltaY: 64 });
    const scrolled = await read('scrolled');
    assert.ok(preedit.targets[0].y - scrolled.targets[0].y > 10);
    assert.deepEqual(scrolled.values, preedit.values);
    assert.deepEqual(scrolled.focused, [true, false]);
    assert.ok(!scrolled.events.some(e => e.type === 'compositionend'));
  }
  await keys([36]);
  const committed = await read('after Return');
  assert.deepEqual(committed.values, preedit.values);
  assert.deepEqual(committed.focused, [true, false]);
  assert.equal(committed.events.filter(e => e.type === 'compositionend').length, 1);
  assert.ok(!committed.sent.some(e => e.type === 'submit'));
  await keys([37, 34, 45]);
  const before = await read('before blur');
  assert.ok(before.events.some(e => e.type === 'input' && e.composing));
  await click(before.targets[1]);
  const blurred = await read('after blur');
  assert.deepEqual(blurred.focused, [false, true]);
  assert.deepEqual(blurred.values, ['🌱中文zhonglin', '']);
  assert.deepEqual(blurred.sent.filter(e => e.type === 'change').map(e => e.value), [blurred.values[0]]);
  await click(blurred.targets[0]);
  await run(() => {
    const f = window.fields[0];
    f.setSelectionRange(f.value.length, f.value.length);
  });
  await keys(zhong);
  const returned = await read('returned');
  assert.deepEqual(returned.values, ['🌱中文zhonglinzhong', '']);
  assert.deepEqual(returned.focused, [true, false]);
  assert.ok(returned.events.some(e => e.type === 'input' && e.composing));
  await keys([53]);
  assert.deepEqual((await read('cancelled')).values, blurred.values);
  console.log('PASS: system Pinyin Return, blur and refocus');
};
