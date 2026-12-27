#!/usr/bin/env node
// node scripts/plugin-baseline/database/picker-reference.mjs [v1-source-directory]
import assert from 'node:assert/strict';
import { change, workbenchReference } from '../db/workbench-reference.mjs';

const stages = ['02-connection-picker', '03-picker-2', '04-picker-3', '05-picker-4'];

// Run in a disposable copy of the upstream test harness. Keep all original
// data and handlers. Never select a tile or start a connection.
async function paginate() {
  const next = context.environment.locale === 'zh-CN' ? '下一步' : 'Next';
  for (let page = 2; page <= 4; page++) {
    await clickButton(next, true);
    await settle(() => text(tree).includes(page + ' / 4'));
    assert.equal(findAll(isEngineTile).length, page === 4 ? 4 : 24);
    await snapshot('0' + (page + 1) + '-picker-' + page);
  }
  assert.equal(secrets.size, 0);
}

// Invoked in the original Electron renderer, in its closed shadow root.
function measure(content) {
  const body = content.querySelector('.ndb-drawer-body');
  if (!body) return null;
  const box = node => {
    const { x, y, width, height } = node.getBoundingClientRect();
    return { x, y, width, height };
  };
  return {
    body: box(body), scrollTop: body.scrollTop, max: body.scrollHeight - body.clientHeight,
    pager: box(body.querySelector('.ndb-picker-pager')),
    tiles: Array.from(body.querySelectorAll('.ndb-engine-tile'), button => {
      const image = button.querySelector('img');
      const label = button.querySelector('.ndb-engine-tile-name');
      if (!image?.complete || !image.naturalWidth) throw Error('Missing icon: ' + label.textContent);
      return { label: label.textContent, tile: box(button), image: box(image), text: box(label) };
    }),
  };
}

await workbenchReference({
  name: 'picker', cases: ['01-welcome', ...stages], bottom: stages.map(stage => stage + '-bottom'),
  scope: 'Original V1 paginated engine chooser without connections', clicks: 4,
  route(upstream) {
    const start = upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(start > 0);
    return upstream.slice(0, start) + '  await (' + paginate.toString() + ')();';
  },
  adaptRenderer(surface, capture) {
    surface = change(surface, '  const rendered = [...content.children]', `
      const measure = ${measure.toString()};
      const picker = measure(content);
      window.scrollPicker = async () => {
        const body = content.querySelector('.ndb-drawer-body');
        body.scrollTop = body.scrollHeight;
        await delay(100);
        return measure(content);
      };
      const rendered = [...content.children]`);
    surface = change(surface, '    theme: preset.id,', '    picker, theme: preset.id,');
    capture = change(capture, '        console.log(name);', `
      console.log(name);
      if (index !== 0) {
        assert.equal(state.picker.scrollTop, 0);
        const picker = await wc.executeJavaScript('window.scrollPicker()');
        assert.ok(Math.abs(picker.max - picker.scrollTop) <= 1);
        assert.equal(picker.tiles.length, file.includes('picker-4') ? 4 : 24);
        assert.ok(picker.pager.y + picker.pager.height <= picker.body.y + picker.body.height + 1);
        const bottom = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
        const bottomName = name.replace('.png', '-bottom.png');
        writeFileSync(join(output, bottomName), bottom);
        records.push({ name: bottomName, ...state, picker, fixture: hash(raw), image: hash(bottom) });
      }`);
    return { surface, capture };
  },
});
