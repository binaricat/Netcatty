// Check both renderers' screenshots around the real pointer coordinates.
// The three counts come from SQLite schema reads, never from tree labels.
const { app, nativeImage } = require('electron');
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync, mkdtempSync, rmSync } = require('node:fs');
const { resolve, join } = require('node:path');

const [reference, output] = process.argv.slice(2).map(p => resolve(p));
const profile = mkdtempSync(join(output, '.icons-danger-check-'));
app.setPath('userData', profile);
app.dock?.hide();

const read = p => JSON.parse(readFileSync(p));
const delta = (a,b) => Math.max(...a.map((v,i) => Math.abs(v-b[i])));
const markers = ['created:1', 'cancelled:1', 'confirmed:0'];
function inspect(file, width, {x,y}, active) {
  const image = nativeImage.createFromPath(file);
  assert.deepEqual(image.getSize(), {width:width*2,height:1520}, file);
  const pixels = image.toBitmap();
  const pixel = (dx,dy) => {
    const i = 4*((Math.round(2*y)+dy)*width*2+Math.round(2*x)+dx);
    return [pixels[i+2],pixels[i+1],pixels[i]];
  };
  const bg = pixel(-16,-16);
  let ink = 0, white = 0;
  const rows = [];
  for (let j=-15;j<=15;j++) {
    const row = [];
    for (let i=-15;i<=15;i++) {
      const rgb = pixel(i,j);
      if (delta(bg,rgb)<35) continue;
      ink++;
      if (Math.min(...rgb)>210) {
        white++;
        row.push(i);
      }
    }
    if (row.length) rows.push({y:j,right:Math.max(...row)});
  }
  assert(ink>60 && ink<380, 'Missing or obscured icon: '+file);
  if (active) {
    assert(bg[0]>bg[1]+80 && bg[0]>bg[2]+80 && white>50, 'Expected white on red: '+file);
    const edge = predicate => Math.max(...rows.filter(r=>predicate(r.y)).map(r=>r.right));
    const tip = edge(y=>Math.abs(y)<3);
    const top = edge(y=>y<=-8), bottom = edge(y=>y>=8);
    assert(Number.isFinite(top+bottom) && tip>Math.max(top,bottom)+4, 'Expected right-pointing play icon: '+file);
  }
  return {bg,ink,white};
}
function check() {
  const records = [];
  for (const locale of ['en','zh-CN']) {
    const electron = join(reference,locale,'electron-database');
    const native = join(output,'native');
    const images = read(join(electron,'electron.json')).records;
    for (const theme of ['light','dark']) {
      const fixtures = join(reference,locale,'database');
      const events = read(join(fixtures,theme+'-actions.json'));
      for (const marker of markers) {
        const tree = read(join(fixtures,theme,marker.split(':')[0]+'.json'));
        const hasMarker = node => (node.attributes?.['data-plugin-widget']==='data-grid' &&
          node.attributes['data-plugin-widget-props'].includes(marker)) || node.children?.some(hasMarker);
        assert(hasMarker(tree), marker);
      }
      for (const width of [760,1100]) {
        const log = readFileSync(join(native,[locale,width,theme].join('-')+'.log'),'utf8');
        assert.match(log,/test result: ok/);
        assert.deepEqual([...log.matchAll(/icon sample result (\w+:\d+)/g)].map(m=>m[1]),markers);
        const [,x,y] = log.match(/danger hit ([\d.]+) ([\d.]+)/);
        const gpui = {x:Number(x),y:Number(y)};
        const frame = action => images.find(r=>r.name===[theme,width,action].join('-')+'.png');
        for (const action of ['cancel','danger']) {
          const target = events.findIndex(e=>e.snapshot===action);
          assert(target>0);
          const {hover,before,clicks} = frame(action).interaction;
          assert(hover.hovered && !before.hovered);
          assert.deepEqual(clicks,[events[target+1].event.nodeId]);
        }
        const {hover,before} = frame('danger').interaction;
        assert.equal(before.filter,'none');
        assert.equal(hover.filter,'brightness(0) invert(1)');
        assert(Math.hypot(gpui.x-hover.x,gpui.y-hover.y)<4,'Different image hit positions');
        const samples = [false,true].map(active=>{
          const action = active?'danger-hover':'danger';
          const ref = inspect(join(electron,[theme,width,action].join('-')+'.png'),width,hover,active);
          const shot = ['database',action,width,theme,...(locale==='en'?[]:[locale])].join('-')+'.png';
          const host = inspect(join(native,shot),width,gpui,active);
          assert(delta(ref.bg,host.bg)<12,'Different background: '+shot);
          return {ref,host};
        });
        records.push({locale,theme,width,markers,gpui,hover,samples});
      }
    }
  }
  writeFileSync(join(output,'danger-check.json'),JSON.stringify(records,null,2)+'\n');
  console.log(records.length+' cancel and confirm paths verified in each renderer');
}
app.whenReady().then(check).catch(error=>{console.error(error);process.exitCode=1;}).finally(()=>{
  rmSync(profile,{recursive:true,force:true});
  app.exit(process.exitCode??0);
});
