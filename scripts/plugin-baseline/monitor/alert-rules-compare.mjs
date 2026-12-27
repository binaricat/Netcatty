// Compare the values that crossed the storage boundary, not just the field
// contents. The original form saves the entire set of 19 numeric thresholds and the offline flag.
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const out=resolve(process.argv[2]);
const width=Number(process.env.NETCATTY_BASELINE_WIDTH || 760);
assert([760,1100].includes(width));
const results=[];
for(const locale of ['en','zh-CN']) for(const theme of ['light','dark']){
  const source=join(out,'original',locale);
  const report=JSON.parse(readFileSync(join(source,theme+'-run.json')));
  assert.deepEqual(report.afterClose,{timers:0,observers:0,receivers:0,environment:0});
  assert(report.collectedRoots>=report.rounds-2);
  const steps=JSON.parse(readFileSync(join(source,theme,'rule-steps.json')));
  const log=readFileSync(join(out,locale+'-'+theme+'.log'),'utf8');
  assert.match(log,/test result: ok\. 1 passed;/);
  const native=[...log.matchAll(/rules step (\w+) (\d+) (\d+) (\d+) released (\d+)/g)];
  assert.equal(native.length,5);
  assert.equal(steps.length,5);
  for(const [i,step] of steps.entries()){
    const {name,start,shown,writes,stored}=step;
    assert.deepEqual(native[i].slice(1),[name,start,shown,writes,19].map(String));
    const journal=[...log.matchAll(new RegExp('rules stored '+name+' (.*)','g'))];
    assert.equal(journal.length,stored?2:0);
    if(stored){
      assert.equal(Object.keys(stored).length,20);
      for(const entry of journal) assert.deepEqual(JSON.parse(entry[1]),{count:writes,value:stored});
    }
    const suffix=locale==='en'?'':'-'+locale;
    const png=readFileSync(join(out,'monitor-rule-'+name+'-'+width+'-'+theme+suffix+'.png'));
    assert.equal(png.readUInt32BE(16),width*2);
    assert.equal(png.readUInt32BE(20),1520);
  }
  results.push({locale,theme,width,steps,afterClose:report.afterClose,rounds:report.rounds,
    collectedRoots:report.collectedRoots,releasedInputs:native.length*19});
}
writeFileSync(join(out,'rules-report.json'),JSON.stringify(results,null,2)+'\n');
console.log(results.length+' matching sequences, '+results.length*95+' inputs released');
