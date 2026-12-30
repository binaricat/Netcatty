// This checks the state transitions and SQLite reads, not exact glyph pixels.
// Original notifications temporarily overlay (but pass through) these buttons.
const assert=require('node:assert/strict');
const {readFileSync,writeFileSync}=require('node:fs');
const {resolve,join}=require('node:path');
const [reference,run]=process.argv.slice(2).map(p=>resolve(p));
const read=p=>JSON.parse(readFileSync(p));
const expected=['rollback:2','rolledback:0','commit:2','committed:2','kept:2','emptied:0','existsKept:1','existsDropped:0'];
const results=[];
for(const locale of ['en','zh-CN']) {
  const dir=join(reference,locale);
  const {records}=read(join(dir,'electron-database','electron.json'));
  for(const theme of ['light','dark']){
    const actions=read(join(dir,'database',theme+'-actions.json'));
    const frames=actions.filter(e=>e.snapshot).map(e=>e.snapshot).filter(name=>expected.some(s=>s.startsWith(name+':')));
    assert.deepEqual(frames,expected.map(m=>m.split(':')[0]));
    const fixture=stage=>read(join(dir,'database',theme,stage+'.json'));
    for(const marker of expected){
      const match=node=>(node.attributes?.['data-plugin-widget']==='data-grid' &&
        node.attributes['data-plugin-widget-props'].includes(marker)) || node.children?.some(match);
      assert(match(fixture(marker.split(':')[0])),marker);
    }
    const log=readFileSync(join(run,locale+'-'+theme+'.log'),'utf8');
    assert.match(log,/test result: ok\. 1 passed;/);
    assert.match(log,/icon sample result created:1/);
    assert.deepEqual([...log.matchAll(/preview read (\w+:\d+)/g)].map(m=>m[1]),expected);
    const events=[];
    for(const action of ['truncate','drop']) for(const mode of ['close','confirm']){
      const stage=action+'-'+mode;
      const i=actions.findIndex(e=>e.snapshot===stage);
      assert(i>0 && actions[i+1].event.type==='click');
      const nodeId=actions[i+1].event.nodeId;
      for(const width of [760,1100]){
        const {hover,clicks}=records.find(r=>r.name===[theme,width,stage].join('-')+'.png').interaction;
        assert(hover.hovered);
        assert.deepEqual(clicks,[nodeId]);
        if(mode==='confirm'){
          assert.equal(hover.filter,'brightness(0) invert(1)');
          if(width===1100){
            const [,x,y]=log.match(new RegExp('preview hit '+stage+' ([0-9.]+) ([0-9.]+)'));
            assert(Math.hypot(Number(x)-hover.x,Number(y)-hover.y)<6,stage+' wrong pointer target');
          }
        }
        events.push({stage,width,nodeId});
      }
    }
    results.push({locale,theme,expected,events});
  }
}
writeFileSync(join(run,'table-actions.json'),JSON.stringify(results,null,2)+'\n');
console.log(results.length+' matching transaction, truncate and drop sequences');
