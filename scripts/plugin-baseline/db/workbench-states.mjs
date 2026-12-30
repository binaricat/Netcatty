// Replay the stock synthetic graph, then change language on the live dashboard.
// Localize the test harness only. Do not edit the original package or its CSS.
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';
const opposite = lang => lang === 'en' ? 'zh-CN' : 'en';
const cases = ['01-welcome', '02-connection-picker', '02b-synthetic-graph', '03-sqlite-connected',
  '04-sql-result-grid', '05-sql-chart', '06-bi-dashboard', '07-live-locale', '08-customers-sort-desc'];

await workbenchReference({
  name: 'workbench-states', scope: 'V1 graph fixture, live language switch and SQLite email sort',
  cases, clicks: 9,
  stageLocale: (lang, name) => cases.indexOf(name) >= 7 ? opposite(lang) : lang,
  route(upstream) {
    // Keep the picker close, skip the unrelated back-and-forth engine test.
    const a = upstream.indexOf('  // Switch engines (SQLite');
    const b = upstream.indexOf('  // Close drawer');
    const end = upstream.lastIndexOf('  assert.deepEqual(errors, []);');
    assert.ok(a > 0 && b > a && end > b);
    let code = upstream.slice(0, a) +
      "  const hasClass = (n, cls) => String(n.attributes?.class ?? '').split(/\\s+/).includes(cls);\n" +
      upstream.slice(b, end);
    code = change(code, "context.environment.locale = 'zh-CN';",
      "context.environment.locale = context.environment.locale === 'en' ? 'zh-CN' : 'en';");
    code = change(code, "await snapshot('07-zh-cn');", "await snapshot('07-live-locale');");
    code = change(code, "text(tree).includes('BI 看板') && text(tree).includes('工具')",
      "text(tree).includes('BI Dashboard') && text(tree).includes('Tools')");
    code = change(code, "await clickButton('Run');", "await clickButton('Run', true);");
    // The drawer uses t('Close'), but the stock tab label is always English.
    code = code.replace(".includes('Close')", ".includes(context.environment.locale === 'en' ? 'Close' : '关闭')");
    for (const [en, zh] of [['Graph result canvas','图查询结果画布'],
      ['Synthetic Fixture','模拟数据'],['Run','运行'],['Chart','图表'],['Pin to BI Dashboard','固定到 BI 看板'],
      ['BI Dashboard','BI 看板'],['Tools','工具'],['Ask Catty Agent','询问 Catty Agent']]) {
      code = code.replaceAll("'" + en + "'", "(context.environment.locale === 'en' ? '" + en + "' : '" + zh + "')");
    }
    return code;
  },
  adaptRenderer: (surface, capture) => ({surface, capture}),
});
