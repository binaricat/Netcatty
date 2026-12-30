// Inject trusted keys only in the hidden, temporary Electron baseline window.
// Replay the same button activations against Database's own disposable runtime,
// since the stock renderer fixture records messages but does not run callbacks.
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';

async function visit() {
  const zh = context.environment.locale === 'zh-CN';
  await clickButton(zh ? '图数据库与向量' : 'Graph & AI', true);
  const tile = () => find(n => isEngineTile(n) && text(n).includes('Neo4j'));
  await settle(tile);
  await fireEvent(tile(), { type: 'click' });
  const color = c => find(n => n.attributes?.['aria-label'] === c);
  const active = c => color(c)?.attributes?.['aria-pressed'] === 'true';
  await settle(() => active('none'));
  await snapshot('03-swatch');
  const buttons = ['none', 'blue', 'emerald', 'amber', 'rose', 'purple'];
  for (const name of [...buttons, ...buttons.reverse()]) {
    await fireEvent(color(name), { type: 'click' });
    await settle(() => active(name));
    assert.deepEqual(buttons.filter(active), [name]);
  }
  await fireEvent(color('blue'), { type: 'keydown', key: 'Escape' });
  await settle(() => !color('none'));
  await snapshot('04-after-escape');
  assert.equal(secrets.size, 0);
}

function observe(content) {
  const fields = content.querySelectorAll('.ndb-form-body .ndb-form-grid input');
  if (fields[0].value !== 'Neo4j Local' || fields[1].placeholder !== 'Production / Local')
    throw Error('Missing form inputs');
  const controls = { name: fields[0], group: fields[1],
    readOnly: content.querySelector('.ndb-form-body input[type="checkbox"]') };
  for (const item of content.querySelectorAll('.ndb-color-swatch'))
    controls[item.getAttribute('aria-label')] = item;
  const keydowns = [], clicks = [], escapes = [];
  content.addEventListener('keydown', e => keydowns.push([e.key, e.isTrusted, e.shiftKey]), true);
  window.swatchEvent = e => {
    if (e.type === 'keydown' && e.key === 'Escape')
      escapes.push(e.nodeId === controls.blue.dataset.netcattyRemoteNode);
    if (e.type === 'click') clicks.push(Object.keys(controls).find(k =>
      controls[k].dataset.netcattyRemoteNode === e.nodeId));
  };
  window.swatchFocus = () => {
    const el = content.activeElement;
    const active = Object.keys(controls).find(k => controls[k] === el);
    return { active, escapes: escapes.splice(0), clicks: clicks.splice(0), keydowns: keydowns.splice(0) };
  };
  window.swatchOrigin = () => {
    const { x, y, width, height } = controls.name.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  };
}

async function sequence(wc, theme, width) {
  const frames = [];
  const take = () => wc.executeJavaScript('window.swatchFocus()');
  const point = await wc.executeJavaScript('window.swatchOrigin()');
  for (const type of ['mousePressed', 'mouseReleased']) {
    await wc.debugger.sendCommand('Input.dispatchMouseEvent', { ...point, type, button: 'left', clickCount: 1 });
  }
  assert.equal((await take()).active, 'name');
  const codes = { Tab: [9, 48], Escape: [27, 53], Space: [32, 49], Enter: [13, 36] };
  async function key(code, target, backwards = false) {
    const [windowsVirtualKeyCode, nativeVirtualKeyCode] = codes[code];
    const key = code === 'Space' ? ' ' : code;
    for (const type of ['keyDown', 'keyUp']) {
      const text = type === 'keyDown' ? ({ Space: ' ', Enter: '\r' }[code] ?? '') : '';
      await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
        type, key, code, windowsVirtualKeyCode, nativeVirtualKeyCode, text, modifiers: backwards ? 8 : 0,
      });
    }
    const state = await take();
    assert.equal(state.active, target, code + ' -> ' + target);
    assert.deepEqual(state.escapes, code === 'Escape' ? [true] : []);
    assert.deepEqual(state.keydowns, [[key, true, backwards]]);
    assert.deepEqual(state.clicks, ['Enter', 'Space'].includes(code) ? [target] : []);
    frames.push(state);
  }
  const colors = ['none', 'blue', 'emerald', 'amber', 'rose', 'purple'];
  await key('Tab', 'group');
  for (const color of colors) {
    await key('Tab', color);
    await key('Space', color);
  }
  await key('Tab', 'readOnly');
  await key('Space', 'readOnly');
  await key('Space', 'readOnly');
  for (const color of colors.reverse()) {
    await key('Tab', color, true);
    await key('Enter', color);
  }
  await key('Tab', 'group', true);
  await key('Tab', 'name', true);
  for (const target of ['group', 'none', 'blue']) await key('Tab', target);
  await wc.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))');
  const png = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
  writeFileSync(join(output, theme + '-' + width + '-before-escape.png'), png);
  await key('Escape', 'blue');
  return frames;
}

await workbenchReference({
  name: 'swatch-focus', cases: ['01-welcome', '02-connection-picker', '03-swatch', '04-after-escape'], clicks: 15,
  scope: 'Database V1 Neo4j connection draft, keyboard only, no save or connection',
  route(upstream) {
    const end = upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(end > 0);
    return upstream.slice(0, end) + '  await (' + visit + ')();';
  },
  adaptRenderer(surface, capture) {
    surface = change(surface, 'onEvent={() => {}}', 'onEvent={e => window.swatchEvent?.(e)}');
    surface = change(surface, '  const mono =',
      "  if (content.querySelector('.ndb-color-swatch')) (" + observe + ")(content);\n  const mono =");
    capture = change(capture, '  const records = [];', `
      wc.debugger.attach('1.3');
      await wc.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true });
      const records = [];`);
    capture = change(capture, '        records.push({ name,',
      "        if (file === '03-swatch.json') state.keyboard = await (" + sequence +
      ")(wc, theme, width);\n        records.push({ name,");
    return { surface, capture };
  },
});
