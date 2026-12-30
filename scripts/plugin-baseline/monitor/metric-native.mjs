// node scripts/plugin-baseline/monitor/metric-native.mjs "$NETCATTY_TEST_BINARY" "$RUN"
// $RUN is the isolated directory printed by panels.sh --cards. The first
// plot is a dense pointer target. The other three use exact Monitor V1 props
// (short time history at the far right of a 15-minute window is expected).
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
const binary = resolve(process.argv[2]),
  run = resolve(process.argv[3]);
const dir = mkdtempSync(join(run, 'metric-native.'));
console.log(dir);
const host = resolve(process.env.NETCATTY_HOST_ROOT ?? join(import.meta.dirname, '../../..'));
const sdk = join(host, 'packages/plugin-sdk/experiments/react-source');
function params(name, index) {
  const charts = [];
  function walk(n) {
    if (n.attributes?.['data-plugin-widget'] === 'metric-chart')
      charts.push(JSON.parse(n.attributes['data-plugin-widget-props']));
    n.children?.forEach(walk);
  }
  walk(JSON.parse(readFileSync(join(run, 'en-light', name + '.json'), 'utf8')));
  assert.ok(charts[index]);
  return charts[index];
}
const models = [params('05-compare', 0), params('07-detail', 1), params('03-cards', 0)];
assert.deepEqual(
  models.map((m) => m.variant),
  ['line', 'area', 'sparkline'],
);
// The existing native drawing replay drives pointer + wheel with the file
// stem "ridge". Give the test its own ID and isolated package directory.
// Match Hover only when the actual chart tooltip renders that series label.
const probe = join(dir, 'probe');
mkdirSync(join(probe, 'src'), { recursive: true });
const template = readFileSync(join(import.meta.dirname, '../drawing/ridge/netcatty.plugin.json'), 'utf8');
const manifest = JSON.parse(template.replaceAll('ridge-probe', 'metric-probe'));
manifest.description = 'Offline native metrics replay.';
manifest.displayName = manifest.contributes.views[0].title = 'Metrics';
writeFileSync(join(probe, 'netcatty.plugin.json'), JSON.stringify(manifest));
writeFileSync(
  join(probe, 'src/style.css'),
  'section { display:flex; flex-direction:column; width:100%; gap:8px; }',
);
const body = `import css from './style.css';
import {useState} from 'react';
import {DrawingSurface,PluginMetricChart,registerHostReactView} from '@netcatty/plugin-sdk/host-react';
const models=${JSON.stringify(models)};
const series=Array.from({length:2},(_,i)=>({
  label:i?'Gauge B':'Hover 1x',color:i?'emerald':'sky',unit:'%',
  points:Array.from({length:301},(_,j)=>({at:j*1000,value:54+i*5+32*Math.sin(.05*j+i)}))
}));
function Demo(){
 const [scale,setScale]=useState(1);
 return <section>
  <DrawingSurface height={170}
    draw={()=> <PluginMetricChart key={scale} height={165} series={series} showLegend={false} rangeMs={300000/scale} />}
    onWheel={({deltaY})=>setScale(deltaY<0?2:1)}/>
  <span>{'Ready '+scale+'x'}</span>
  {models.map((m,i)=><PluginMetricChart key={i} {...m}/>)}
 </section>
}
export default {activate(ctx){ctx.subscriptions.add(registerHostReactView(ctx.views,'com.netcatty.metric-probe.vault',Demo,css))}};
`;
writeFileSync(join(probe, 'src/index.tsx'), body);
execFileSync(process.execPath, [join(sdk, 'build.mjs'), probe, join(dir, 'ridge.ncpkg')], {
  stdio: 'inherit',
});
for (const [width, theme] of [
  [760, 'light'],
  [1100, 'dark'],
]) {
  const env = {
    ...process.env,
    NETCATTY_SOURCE_PACKAGES: dir,
    NETCATTY_BASELINE_OUT: dir,
    NETCATTY_BASELINE_PLUGIN: 'ridge',
    NETCATTY_BASELINE_LOCALE: 'en',
    NETCATTY_BASELINE_WIDTH: String(width),
    NETCATTY_BASELINE_THEME: theme,
    NETCATTY_BASELINE_EPOCH_MS: '1797681600000',
    TZ: 'UTC',
    SEED: '0',
  };
  execFileSync(binary, ['--ignored', 'native_plugin_viewport', '--test-threads=1', '--nocapture'], {
    env,
    stdio: 'inherit',
  });
  const [home, hover, zoom, reset] = ['home', 'hover', 'zoom', 'reset'].map((state) =>
    readFileSync(join(dir, 'ridge-' + state + '-' + width + '-' + theme + '.png')),
  );
  assert.ok(!home.equals(hover) && !home.equals(zoom), 'missing interactive frame');
  assert.ok(home.equals(reset), 'zoom reset did not restore the original page');
}
