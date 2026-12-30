// Apply the browser's value and click events to the original V1 worker.
// Re-select nodes by role on remount because the previous IDs are dead.
import assert from 'node:assert/strict';
import {readFile, writeFile} from 'node:fs/promises';
import {join} from 'node:path';

export async function replayRules({t,nodes,buttons,text,click,advance,storage,flush,receive,snapshot,
  trace,locale,theme,out}) {
  const {language,theme:recorded,width=760,actions,targets}=JSON.parse(await readFile(trace));
  assert.equal(width,Number(process.env.NETCATTY_BASELINE_WIDTH || 760));
  assert.equal(language,locale);
  assert.equal(recorded,theme);
  const key='monitor:thresholds';
  assert(!storage.has(key));
  const fields=()=>nodes().filter(n=>n.element==='input'&&n.attributes?.type==='number');
  const warning=()=>Number(fields()[0].attributes.value);
  const button=label=>buttons().find(n=>text(n).trim()===t(label));
  const tab=async label=>click(t(label),buttons().find(n=>n.attributes?.role==='tab'&&text(n).trim()===t(label)));
  const send=async (node,event)=>{
    await flush(()=>receive('host-ui.event',{event:{...event,nodeId:node.id}}));
    await advance(0);
  };
  const writes=[];
  const originalSet=storage.set;
  storage.set=function(k,v){
    if(k===key) writes.push(structuredClone(v));
    return originalSet.call(this,k,v);
  };
  const steps=[];
  try {
    for(const item of [...actions,{name:'restored'}]){
      const {name,input,action}=item;
      const start=warning();
      assert.equal(fields().length,19);
      if(input){
        assert.equal(input.nodeId,targets.field.id);
        await send(fields()[0],input);
        assert.equal(warning(),Number(input.value));
      }
      if(action){
        const reset=name==='reset';
        assert.equal(action.nodeId,targets[reset?'reset':'save'].id);
        await send(button(reset?'resetDefaults':'saveThresholds'),action);
      }
      const shown=warning();
      await snapshot('rule-'+name,t('saveThresholds'));
      const ids=new Set(fields().map(n=>n.id));
      await tab('tabHealthChecks');
      assert(!nodes().some(n=>ids.has(n.id)));
      steps.push({name,start,shown,writes:writes.length,stored:storage.get(key)??null});
      await tab('tabAlerts');
    }
    assert.deepEqual(steps.map(({name,start,shown,writes})=>[name,start,shown,writes]),[
      ['discard',80,71,0],['save',80,73,1],['clamp',73,10,2],['reset',10,80,3],['restored',80,80,3],
    ]);
    assert.deepEqual(writes.map(v=>[v.cpuWarning,v.cpuCritical]),[[73,95],[10,95],[80,95]]);
    await writeFile(join(out,'rule-steps.json'),JSON.stringify(steps,null,2));
  } finally {
    delete storage.set;
  }
}
