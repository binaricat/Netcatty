// The recorder and the independent image comparison must agree on the exact
// stage in each language, not just the number and dimensions of the PNGs.
const assert = require('node:assert/strict');

function selection(env) {
  return {
    fleet: env.NETCATTY_BASELINE_FLEET === '1',
    chart: env.NETCATTY_BASELINE_CHART === '1',
    forms: env.NETCATTY_BASELINE_FORMS === '1',
    sample: env.NETCATTY_BASELINE_SAMPLE === '1',
    context: env.NETCATTY_BASELINE_CONTEXT === '1',
    tools: env.NETCATTY_BASELINE_TOOLS === '1',
  };
}

function plan({ fleet = false, chart = false, forms = false, sample = false, tools = false, context = false }) {
  const flags = [forms, sample, tools, context, chart, fleet];
  assert(flags.every(v => typeof v === 'boolean') && flags.filter(Boolean).length <= 1,
    'Choose a single capture scenario');
  if (fleet) {
    const monitor = ['welcome', 'new-panel', 'cards', 'table', 'compare', 'wallboard', 'detail',
      'widgets', 'processes', 'services', 'network', 'health', 'alerts', 'paused', 'resumed']
      .map((page, i) => [['home','dialog'][i] ?? page, String(i + 1).padStart(2, '0') + '-' + page]);
    return { plugins: {monitor}, count: 4 * monitor.length };
  }
  const stages = [['home', '01-welcome']];
  if (tools) stages.push(['tools', '02-tools'], ['history', '03-history'], ['restored', '04-history-closed']);
  else if (context) stages.push(
    ['connected', '03-sqlite-connected'], ['customers', '04-customers-menu'],
    ['outside', '05-outside-closed'], ['reopened', '06-customers-menu'], ['escape', '07-escape-closed'],
  );
  else if (chart) stages.push(
    ['connected', '03-sqlite-connected'], ['query', '03b-query-ready'],
    ['result', '04-sql-result-grid'], ['chart', '05-sql-chart'], ['dashboard', '06-bi-dashboard'],
  );
  else if (sample) stages.push(['connected', '03-sqlite-connected'], ['query', '03b-query-ready']);
  else stages.push(['dialog', '02-connection-picker']);
  if (forms) stages.push(
    ['graph-tab', '03-graph-tab'], ['neo4j', '04-neo4j'], ['neo4j-bottom', '04-neo4j-bottom'],
    ['relational-tab', '05-relational-tab'], ['postgres', '06-postgres'], ['postgres-bottom', '06-postgres-bottom'],
  );
  const plugins = {database: stages};
  if (!flags.some(Boolean)) plugins.monitor = [['home', '01-welcome'], ['dialog', '02-new-panel']];
  return {plugins, count: Object.values(plugins).reduce((sum, list) => sum + list.length * 4, 0)};
}
module.exports = { selection, plan };
