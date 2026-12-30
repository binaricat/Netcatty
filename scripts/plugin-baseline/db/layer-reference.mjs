// Compare original React behavior and real hit testing separately. All drafts
// exist only in the V1 test harness. No passwords, requests or live databases.
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';

async function exercise() {
  const zh = context.environment.locale === 'zh-CN';
  const cls = (node, name) => String(node.attributes?.class ?? '').split(/\s+/).includes('ndb-' + name);
  const item = name => find(node => cls(node, name));
  const click = node => fireEvent(node, { type: 'click' });
  const form = async () => {
    await settle(() => findAll(isEngineTile).length > 0);
    await clickButton(zh ? '图数据库与向量' : 'Graph & AI', true);
    const tile = () => find(n => isEngineTile(n) && text(n).includes('Neo4j'));
    await settle(tile);
    await click(tile());
    await settle(() => item('form-body'));
  };
  const save = async count => {
    const buttons = nodes(item('drawer-footer')).filter(n => n.element === 'button');
    assert.equal(buttons.length, 3);
    assert.match(text(buttons[1]).trim(), /^(Save|保存)$/);
    await click(buttons[1]);
    await settle(() => !item('drawer-layer') && findAll(n => cls(n, 'toast')).length === count);
    assert.ok(text(item('toast-stack')).includes('Saved connection: Neo4j Local'));
  };
  await form();
  await snapshot('03-form');
  await click(item('palette-trigger'));
  await settle(() => item('palette-backdrop'));
  await snapshot('04-covered');
  await click(item('palette-backdrop'));
  await settle(() => !item('palette-backdrop'));
  assert.ok(item('form-body'));
  await save(1);
  await click(nodes(item('sidebar-actions')).find(n => n.element === 'button'));
  await form();
  await snapshot('05-notice');
  await save(2);
  assert.equal(secrets.size, 0);
}

function observe(content) {
  const get = name => content.querySelector('.ndb-' + name);
  const form = get('form-body');
  const close = get('drawer-header').querySelectorAll('button');
  const save = get('drawer-footer').querySelectorAll('button')[1];
  const center = el => {
    const b = el.getBoundingClientRect();
    return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  };
  const wheel = center(get('uri-box').querySelector('button'));
  const cover = get('palette-backdrop');
  const notice = get('toast');
  let point;
  if (cover) point = center(close[close.length - 1]);
  if (notice) {
    const a = save.getBoundingClientRect(), b = notice.getBoundingClientRect();
    const left = Math.max(a.left, b.left), right = Math.min(a.right, b.right);
    const top = Math.max(a.top, b.top), bottom = Math.min(a.bottom, b.bottom);
    if (right <= left || bottom <= top) throw Error('No physical overlap with Save');
    point = { x: (left + right) / 2, y: (top + bottom) / 2 };
  }
  const expected = cover || save;
  const clicks = [];
  window.layerEvent = e => {
    if (e.type === 'click') clicks.push(e.nodeId === expected.dataset.netcattyRemoteNode);
  };
  window.layerProbe = () => ({ point, wheel, clicks, offset: form.scrollTop });
}

async function probe(wc, file) {
  const state = () => wc.executeJavaScript('window.layerProbe()');
  const { wheel, point, offset } = await state();
  assert.equal(offset, 0);
  const mouse = params => wc.debugger.sendCommand('Input.dispatchMouseEvent', params);
  if (file !== '05-notice.json') {
    await mouse({ type: 'mouseWheel', ...wheel, deltaX: 0, deltaY: 60 });
    await new Promise(resolve => setTimeout(resolve, 180));
    const moved = (await state()).offset;
    if (file === '03-form.json') assert.ok(moved > 0, 'Wheel did not move form');
    else assert.equal(moved, 0, 'Wheel escaped the modal');
  }
  if (point) {
    for (const type of ['mousePressed', 'mouseReleased'])
      await mouse({ type, ...point, button: 'left', clickCount: 1 });
    assert.deepEqual((await state()).clicks, [true]);
  }
  return state();
}

await workbenchReference({
  name: 'layers', cases: ['01-welcome', '02-connection-picker', '03-form', '04-covered', '05-notice'],
  clicks: 10, scope: 'V1 palette over unsaved connection, then two offline draft saves',
  route(upstream) {
    const end = upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(end > 0);
    return upstream.slice(0, end) + '  await (' + exercise + ')();';
  },
  adaptRenderer(surface, capture) {
    surface = change(surface, 'onEvent={() => {}}', 'onEvent={e => window.layerEvent?.(e)}');
    surface = change(surface, '  const mono =',
      "  if (content.querySelector('.ndb-form-body')) (" + observe + ")(content);\n  const mono =");
    capture = change(capture, '  const records = [];', "  wc.debugger.attach('1.3');\n  const records = [];");
    capture = change(capture, '        records.push({ name,',
      '        if (index < 0) state.layer = await (' + probe + ')(wc, file);\n        records.push({ name,');
    return { surface, capture };
  },
});
