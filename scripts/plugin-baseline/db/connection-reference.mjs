#!/usr/bin/env node
// Standalone V1 form baselines. Runs the same deterministic database replay and
// Electron surface as reference.sh. All test adaptations are disposable copies.
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';

const cases = ['01-welcome', '02-connection-picker', '03-graph-tab', '04-neo4j', '05-relational-tab', '06-postgres'];
// Inserted into the original regression between its engine picker and teardown.
// No connection is opened. No changes to the real plugin or the original test.
async function visitForms() {
  const zh = context.environment.locale === 'zh-CN';
  const cls = (n, name) => n.attributes?.class?.split(/\s+/).includes(name);
  const tabs = () => findAll(n => cls(n, 'ndb-pill-tab') && cls(n, 'is-active')).map(text);
  const hasTile = label => find(n => isEngineTile(n) && text(n).includes(label));
  const graph = zh ? '图数据库与向量' : 'Graph & AI';
  const relational = zh ? '关系型' : 'Relational';

  async function category(label, engine, other, name) {
    await clickButton(label, true);
    await settle(() => hasTile(engine) && !hasTile(other));
    assert.deepEqual(tabs(), [label]);
    await snapshot(name);
  }

  async function form(engine, port, name) {
    await fireEvent(hasTile(engine), { type: 'click' });
    await settle(() => Boolean(find(n => cls(n, 'ndb-form-body'))));
    const banner = find(n => cls(n, 'ndb-selected-engine-info'));
    assert.ok(text(banner).startsWith(engine), text(banner));
    const ports = findAll(n => n.element === 'input' && n.attributes?.type === 'number');
    assert.deepEqual(ports.map(n => String(n.attributes.value)), [String(port)]);
    assert.equal(findAll(n => cls(n, 'ndb-color-swatches')).length, 1);
    assert.equal(findAll(n => n.element === 'input' && n.attributes?.type === 'password').length, 1);
    assert.ok(text(tree).includes(zh ? '只读安全模式' : 'Read-Only Mode'));
    await snapshot(name);
  }

  await category(graph, 'Neo4j', 'PostgreSQL', '03-graph-tab');
  await form('Neo4j', 7687, '04-neo4j');
  const back = find(n => n.element === 'button' && n.attributes?.['aria-label'] === (zh ? '返回' : 'Back'));
  await fireEvent(back, { type: 'click' });
  await settle(() => hasTile('Neo4j'));
  assert.deepEqual(tabs(), [graph]);
  await category(relational, 'PostgreSQL', 'Neo4j', '05-relational-tab');
  await form('PostgreSQL', 5432, '06-postgres');
  assert.equal(secrets.size, 0);
}

await workbenchReference({
  name: 'connection', cases, clicks: 6,
  scope: 'V1 engine tabs and connection forms only',
  bottom: ['04-neo4j-bottom', '06-postgres-bottom'],
  route(upstream) {
    const start = upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(start > 0);
    return upstream.slice(0, start) + '  await (' + visitForms.toString() + ')();';
  },
  adaptRenderer(surface, capture) {
    // Reuse the closed shadow root already observed by the official runner.
    // Scroll the real, mounted form, without changing its styles or state.
    surface = change(surface, '  const rendered = [...content.children]', `
    window.scrollForm = async () => {
      const body = content.querySelector('.ndb-form-body');
      if (!body || body.scrollTop !== 0) throw Error('Form not at top');
      body.scrollTop = 1200;
      await delay(100);
      const { scrollTop, scrollHeight, clientHeight } = body;
      if (scrollTop <= 0 || Math.abs(scrollHeight - clientHeight - scrollTop) > 1)
        throw Error('Form did not reach bottom: ' + [scrollTop, scrollHeight, clientHeight]);
      return { scrollTop, scrollHeight, clientHeight };
    };
    const rendered = [...content.children]`);
    capture = change(capture, 'index < 0 ? null :', `index < 0 ?
          (file.endsWith('-tab.json') ? (language === 'en' ? 'Select Database Engine' : '选择数据库引擎')
            : (language === 'en' ? 'Read-Only Mode' : '只读安全模式')) :`);
    capture = change(capture, '        console.log(name);', `
          console.log(name);
          if (['04-neo4j.json', '06-postgres.json'].includes(file)) {
            const scroll = await wc.executeJavaScript('window.scrollForm()');
            const bottom = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
            assert.equal(bottom.readUInt32BE(16), width * 2);
            assert.equal(bottom.readUInt32BE(20), 1520);
            assert.notEqual(hash(bottom), hash(png));
            const bottomName = name.replace('.png', '-bottom.png');
            writeFileSync(join(output, bottomName), bottom);
            records.push({ name: bottomName, ...state, ...scroll, fixture: hash(raw), image: hash(bottom) });
            console.log(bottomName, scroll.scrollTop);
          }`);
    return { surface, capture };
  },
});
