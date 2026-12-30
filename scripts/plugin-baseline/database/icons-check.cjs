// Test recognition and activation, not antialiasing. Measure the glyph at the
// actual hit position in both the reference and the native 2x viewport.
const { app, nativeImage } = require('electron');
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync, mkdtempSync, rmSync } = require('node:fs');
const { resolve, join } = require('node:path');

const out = resolve(process.argv[2]);
const profile = mkdtempSync(join(out, '.icon-check-'));
app.setPath('userData', profile);
app.dock?.hide();

const delta = (a,b) => Math.max(...a.map((v,i) => Math.abs(v-b[i])));
function glyph(file, {x,y}, {width,theme,name}) {
  const image = nativeImage.createFromPath(file);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 }, file);
  const bytes = image.toBitmap();
  const pixel = (dx,dy) => {
    const i = 4 * ((Math.round(y*2)+dy) * width * 2 + Math.round(x*2)+dx);
    return [bytes[i+2],bytes[i+1],bytes[i]];
  };
  const bg = pixel(-16,-16);
  const points = [];
  for (let j=-13; j<=13; ++j) for (let i=-13; i<=13; ++i) {
    const color = pixel(i,j);
    if (delta(color,bg) >= 28) points.push({i,j,color});
  }
  assert(points.length >= 24, 'Missing glyph: ' + file);
  if (name === 'primary') {
    assert(points.some(({i,j,color}) => Math.abs(i)<=5 && Math.abs(j)<=3 &&
      (theme === 'light' ? Math.min(...color)>220 : Math.max(...color)<45)), 'Plus color: '+file);
    const span = key => Math.max(...points.map(p=>p[key])) - Math.min(...points.map(p=>p[key]));
    assert(span('i') >= 12 && span('j') >= 12 && points.length < 210, 'Plus cross: '+file);
  } else {
    const mean = part => {
      const rows = points.filter(p => part(p.j));
      assert(rows.length, 'Missing chevron segment: '+file);
      return rows.reduce((sum,p)=>sum+p.i,0)/rows.length;
    };
    const middle = mean(j=>Math.abs(j)<=1);
    assert(middle+2 < Math.min(mean(j=>j<=-5),mean(j=>j>=5)), 'Not a left arrow: '+file);
  }
  return {bg, ink:points.length};
}

function check() {
  const report = [];
  for (const locale of ['en','zh-CN']) {
    const dir = join(out,'electron',locale);
    const records = JSON.parse(readFileSync(join(dir,'icons.json')));
    for (const width of [760,1100]) for (const theme of ['light','dark']) {
      const run = join(out,'native');
      const log = readFileSync(join(run,[locale,width,theme].join('-')+'.log'),'utf8');
      assert.match(log,/icon activated by pointer: new, back/);
      assert.match(log,/icon activated by keyboard: back and form fields released/);
      assert.match(log,/test result: ok/);
      const hits = [...log.matchAll(/icon-hit (\{.*\})/g)].map(m=>JSON.parse(m[1]));
      for (const name of ['primary','back']) {
        const record = records.find(r=>r.width===width && r.theme===theme && r.name===name);
        const {before,hover,after} = record;
        assert.deepEqual(after.clicks,[before.imageId]);
        assert(!before.hovered && hover.hovered);
        assert.equal(before.display,'flex');
        assert.equal(before.vertical,'middle');
        if (name === 'primary') {
          assert.equal(before.filter,theme==='light'?'brightness(0) invert(1)':'brightness(0.14) contrast(1.5)');
          assert.equal(hover.buttonFilter,'brightness(1.06)');
        } else assert.equal(before.transform,'matrix(-1, 0, 0, -1, 0, 0)');
        const hit = hits.find(h=>h.stage===name+'-hover');
        assert(Math.hypot(hit.x-before.x,hit.y-before.y)<4,'Pointer missed reference image');
        const samples = [];
        for (const suffix of ['', '-hover']) {
          const base = name+suffix;
          const native = base==='primary'?'home':base;
          const ref = glyph(join(dir,[base,width,theme].join('-')+'.png'),before,record);
          const gpui = glyph(join(run,['database',native,width,theme,...(locale==='en'?[]:[locale])].join('-')+'.png'),hit,record);
          assert(delta(ref.bg,gpui.bg)<12, 'Button background: '+base);
          samples.push({ref,gpui});
        }
        for (const side of ['ref','gpui']) assert(delta(samples[0][side].bg,samples[1][side].bg)>2,side+' hover '+name);
        report.push({locale,width,theme,name,samples});
      }
    }
  }
  writeFileSync(join(out,'check.json'),JSON.stringify(report,null,2)+'\n');
  console.log(report.length+' icon interactions verified in both renderers');
}
app.whenReady().then(check).catch(e=>{ console.error(e); process.exitCode=1; }).finally(()=>{
  rmSync(profile,{recursive:true,force:true});
  app.exit(process.exitCode??0);
});
