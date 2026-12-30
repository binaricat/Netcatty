#!/usr/bin/env node
// Offline V1 0.3.6 sample. Uses the bundled in-memory SQLite demo, the
// upstream SQL regression's exact query, and the actual host render surface.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { readFile } from 'node:fs/promises';
import { change, workbenchReference } from './workbench-reference.mjs';

const cases = ['01-welcome', '03-sqlite-connected', '03b-query-ready', '04-sql-result-grid'];
const bi = process.env.NETCATTY_BASELINE_CHART === '1';
if (bi) cases.push('05-sql-chart', '06-bi-dashboard');
function widgets(tree, kind) {
  const result = [];
  function visit(node) {
    if (node.attributes?.['data-plugin-widget'] === kind)
      result.push(JSON.parse(node.attributes['data-plugin-widget-props']));
    for (const child of node.children || []) visit(child);
  }
  visit(tree);
  return result;
}

await workbenchReference({
  name: bi ? 'bi' : 'sample', cases, clicks: bi ? 4 : 2,
  scope: 'V1 offline SQLite demo, navigator, SQL editor and query grid',
  route(upstream) {
    const welcome = upstream.indexOf('  // 2. Open New Connection');
    const sample = upstream.indexOf('  // 3. Launch live Sample SQLite');
    const chart = upstream.indexOf('  // 4. Switch to inline SQL Chart');
    assert.ok(welcome > 0 && sample > welcome && chart > sample);
    const end = upstream.indexOf('  // 6. Switch live locale');
    assert.ok(end > chart);
    let code = upstream.slice(0, welcome) + upstream.slice(sample, bi ? end : chart);
    if (bi) {
      for (const [en, zh] of [['Chart', '图表'], ['Pin to BI Dashboard', '固定到 BI 看板'],
        ['BI Dashboard', 'BI 看板'], ['Ask Catty Agent', '询问 Catty Agent']]) {
        code = code.replaceAll("'" + en + "'", "(context.environment.locale === 'en' ? '" + en + "' : '" + zh + "')");
      }
    }
    return change(code, "await clickButton('Run');", `
      await snapshot('03b-query-ready');
      await clickButton(context.environment.locale === 'en' ? 'Run' : '运行', true);`);
  },
  adaptRenderer(surface, capture) {
    capture = change(capture, 'const pairedLabels = {', `const pairedLabels = {
      '03-sqlite-connected.json': [['New Connection', '新建连接'], ['Ready', '就绪']],`);
    capture = change(capture, 'index < 0 ? null :', "index < 0 ? file === '06-bi-dashboard.json' ? (language === 'en' ? 'BI Dashboard' : 'BI 看板') : (language === 'en' ? 'Run' : '运行') :");
    // The editor container can exist while Monaco is still spinning. Require
    // its visible text, the loaded icons and all six live grid cells before
    // capturing. In a hidden window, also allow the compositor to present.
    capture = change(capture, 'const data = { tree,', 'const data = { stage: file, tree,');
    surface = change(surface, 'async ({ tree,', 'async ({ stage, tree,');
    surface = change(surface, '    if (!editor || hasEditor()) break;', `
    const line = hasEditor()?.querySelector('.view-lines .view-line');
    const sql = line?.textContent?.replaceAll(String.fromCharCode(160), ' ') ?? '';
    const expected = stage === '03-sqlite-connected.json' ? '-- Connected to Sample SQLite' : 'SELECT c.tier';
    const rows = Array.from(surface.querySelectorAll('[data-plugin-widget-host="data-grid"] [role=gridcell]'));
    const grid = stage !== '04-sql-result-grid.json' || (rows.length === 6 &&
      rows.some(cell => cell.textContent === 'enterprise') && rows.some(cell => cell.textContent === 'pro'));
    const icons = [...content.querySelectorAll('img')].filter(image => image.getBoundingClientRect().width > 0);
    const images = icons.length > 0 && icons.every(image => image.complete && image.naturalWidth > 0);
    const chart = !stage.startsWith('05-') && !stage.startsWith('06-') ||
      surface.querySelector('[data-plugin-widget-host="bi-chart"] svg rect, [data-plugin-widget-host="bi-chart"] svg path');
    const isReady = chart && (!editor || (line?.getBoundingClientRect().height && sql.includes(expected))) && grid && images;
    if (isReady) break;
    if (attempt === 99) throw Error('Incomplete ' + stage + ' ' + JSON.stringify({ sql, grid, images, cells: rows.length }));`);
    capture = change(capture, '        const shot = await wc.capturePage();', `
        wc.invalidate();
        await wc.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))');
        const shot = await wc.capturePage();`);
    if (bi && process.env.NETCATTY_BASELINE_SCROLLBARS === '1') {
      capture = change(capture, '        console.log(name);', `
        console.log(name);
        if (file === '06-bi-dashboard.json') {
          const input = async (type, x, y, button) => {
            wc.sendInputEvent({ type, x, y, ...(button && {button, clickCount:1}) });
            wc.invalidate();
            await wc.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))');
          };
          const captureStep = async step => {
            const frame = await wc.capturePage();
            const bytes = frame.toPNG({ scaleFactor: 2 });
            assert.equal(bytes.readUInt32BE(16), width * 2);
            assert.equal(bytes.readUInt32BE(20), 1520);
            writeFileSync(join(output, theme + '-' + width + '-scroll-' + step + '.png'), bytes);
          };
          await input('mouseMove', width - 12, 200);
          await captureStep('enter');
          await input('mouseMove', width - 3, 200);
          await captureStep('thumb');
          await input('mouseDown', width - 3, 200, 'left');
          await input('mouseMove', width - 3, 300, 'left');
          await input('mouseUp', width - 3, 300, 'left');
          await captureStep('drag');
          await input('mouseMove', 2, 2);
          await captureStep('leave');
        }`);
    }
    return { surface, capture };
  },
  async verify({ actions, fixtures, theme }) {
    const changeEvents = actions.filter(step => step.event?.widgetEvent === 'change');
    assert.equal(changeEvents.length, 1);
    const sql = changeEvents[0].event.detail.value;
    assert.match(sql, /^SELECT c\.tier, COUNT\(\*\) AS cnt, SUM\(o\.total_amount\) AS revenue FROM orders/);
    for (const stage of cases.slice(1)) {
      const tree = JSON.parse(await readFile(join(fixtures, theme, stage + '.json')));
      if (stage === '05-sql-chart' || stage === '06-bi-dashboard') {
        const charts = widgets(tree, 'bi-chart');
        assert.equal(charts.length, 1);
        assert.equal(charts[0].type, 'combo');
        assert.deepEqual(charts[0].categories, ['enterprise', 'pro']);
        assert.equal(widgets(tree, 'data-grid').length, stage === '06-bi-dashboard' ? 1 : 0);
        continue;
      }
      const editors = widgets(tree, 'code-editor');
      assert.equal(editors.length, 1);
      const [editor] = editors;
      assert.deepEqual(editor.completionSchema.tables.slice(0, 3).map(table => table.name), ['customers', 'orders', 'products']);
      if (stage === '03-sqlite-connected') assert.match(editor.value, /^-- Connected to Sample SQLite/);
      else assert.equal(editor.value, sql);
      const grids = widgets(tree, 'data-grid');
      if (stage !== '04-sql-result-grid') {
        assert.equal(grids.length, 0);
        continue;
      }
      assert.equal(grids.length, 1);
      assert.deepEqual(grids[0].columns.map(col => col.name), ['tier', 'cnt', 'revenue']);
      assert.deepEqual(grids[0].rows, [['pro', 1, 239.49], ['enterprise', 2, 239.49]]);
      assert.equal(grids[0].editable, false);
    }
  },
});
