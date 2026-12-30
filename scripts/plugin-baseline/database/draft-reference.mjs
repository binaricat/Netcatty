#!/usr/bin/env node
// Original V1 offline form replay. Use only unsaved, non-secret example values.
import assert from 'node:assert/strict';
import { change, workbenchReference } from '../db/workbench-reference.mjs';

async function draft() {
  const zh = context.environment.locale === 'zh-CN';
  const graph = zh ? '图数据库与向量' : 'Graph & AI';
  const neo = () => find(n => isEngineTile(n) && text(n).includes('Neo4j'));
  const header = label => find(n => n.element === 'button' && n.attributes?.['aria-label'] === label);
  const form = () => find(n => n.attributes?.class?.includes('ndb-form-body'));
  const group = () => find(n => n.attributes?.placeholder === 'Production / Local');
  const field = value => find(n => n.element === 'input' && n.attributes.value === value);
  const click = node => fireEvent(node, { type: 'click' });
  for (const stage of ['03-initial', '06-reselected', '08-reopened']) {
    if (stage !== '06-reselected') await clickButton(graph, true);
    await settle(neo);
    await click(neo());
    await settle(() => form() && field('Neo4j Local') && field('7687'));
    assert.equal(group().attributes.value, stage === '06-reselected' ? 'QA / Demo' : '');
    await snapshot(stage);
    if (stage === '03-initial') {
      for (const [node, value] of [[field('Neo4j Local'), 'Draft 临时'], [group(), 'QA / Demo'], [field('7687'), '8765']]) {
        await fireEvent(node, { type: 'input', value, selectionStart: value.length, selectionEnd: value.length });
        await settle(() => field(value));
      }
      await snapshot('04-edited');
      await click(header(zh ? '返回' : 'Back'));
      await settle(() => neo() && !form());
      await snapshot('05-back');
    } else {
      await click(header(zh ? '关闭' : 'Close'));
      await settle(() => !form() && !neo());
      if (stage === '06-reselected') {
        await snapshot('07-closed');
        await clickButton(zh ? '新建连接' : 'New Connection');
        await settle(() => findAll(isEngineTile).length === 24);
      }
    }
  }
  assert.equal(secrets.size, 0);
}

function measure(content) {
  const form = content.querySelector('.ndb-form-body');
  if (!form) return null;
  const box = node => {
    const { x, y, width, height } = node.getBoundingClientRect();
    return { x, y, width, height };
  };
  const fields = [...form.querySelectorAll('input:not([type=checkbox])')].map(el => {
    const rect = box(el), style = getComputedStyle(el);
    const inset = side => parseFloat(style['padding' + side]) + parseFloat(style['border' + side + 'Width']);
    const left = inset('Left'), right = inset('Right'), top = inset('Top'), bottom = inset('Bottom');
    const inner = { x: rect.x + left, y: rect.y + top, width: rect.width - left - right, height: rect.height - top - bottom };
    return { ...rect, inner, hint: el.placeholder, value: el.value };
  });
  const drawer = form.closest('aside');
  const buttons = [...drawer.querySelectorAll('.ndb-drawer-footer button')].map(el => ({ ...box(el), title: el.textContent }));
  const chosen = form.querySelector('.ndb-color-swatch.is-chosen');
  const ring = { ...box(chosen), color: getComputedStyle(chosen).outlineColor };
  const parse = box(form.querySelector('.ndb-uri-box button'));
  const protocol = box(form.querySelector('select.ndb-mono'));
  return { fields, buttons, ring, parse, protocol, body: box(form), drawer: box(drawer), footer: box(drawer.querySelector('footer')),
    offset: form.scrollTop, max: form.scrollHeight - form.clientHeight };
}

await workbenchReference({
  name: 'draft', clicks: 10, scope: 'V1 unsaved Neo4j draft without connecting or saving',
  cases: ['01-welcome','02-connection-picker','03-initial','04-edited','05-back','06-reselected','07-closed','08-reopened'],
  bottom: ['04-edited-bottom'],
  route(upstream) {
    const start = upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(start > 0);
    return upstream.slice(0, start) + '  await (' + draft.toString() + ')();';
  },
  adaptRenderer(surface, capture) {
    surface = change(surface, '  const rendered = [...content.children]', `
      const measure = ${measure.toString()};
      const form = measure(content);
      window.scrollDraft = async () => {
        const body = content.querySelector('.ndb-form-body');
        body.scrollTop = body.scrollHeight;
        await delay(100);
        return measure(content);
      };
      const rendered = [...content.children]`);
    surface = change(surface, '    theme: preset.id,', '    form, theme: preset.id,');
    capture = change(capture, '        console.log(name);', `
      if (state.form) {
        assert.equal(state.form.offset, 0);
        assert.equal(state.form.fields.length, 8);
        assert.equal(state.form.buttons.length, 3);
      }
      if (file === '04-edited.json') {
        const form = await wc.executeJavaScript('window.scrollDraft()');
        assert.ok(form.offset > 0 && Math.abs(form.offset - form.max) <= 1);
        const bottom = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
        const bottomName = name.replace('.png', '-bottom.png');
        writeFileSync(join(output, bottomName), bottom);
        records.push({ name: bottomName, ...state, form, fixture: hash(raw), image: hash(bottom) });
      }`);
    return { surface, capture };
  },
});
