import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';

const root = resolve(process.argv[2]);
assert.equal(execFileSync('git', ['-C', root, 'rev-parse', 'HEAD'], {encoding:'utf8'}).trim(),
  'd0d5de342863b78ce067ddef3f9f5012a597ad74');
const load = name => import(pathToFileURL(resolve(root, `infrastructure/ai/harness/${name}.ts`)));
const {prepareStepContext, prepareTurnContext} = await load('contextManager');
const {computeCompactionThreshold, computeTotalInputTokens} = await load('contextBudget');
const {estimateUnknownTokens} = await load('tokenEstimator');
const user = content => ({role: 'user', content});
const assistant = content => ({role: 'assistant', content});
const call = (id, name='read', input={}) => ({type:'tool-call',toolCallId:id,toolName:name,input});
const result = ({toolCallId,toolName}, value, type='text') => ({role:'tool',content:[
  {type:'tool-result',toolCallId,toolName,output:{type,value}},
]});
const vision = {type:'file',filename:'fixture.png',mediaType:'image/png',data:'YQ=='};
const imageGoal = user([{type:'text',text:'goal'}, vision]);
const history = Array.from({length:20}, (_, i)=>(i%2 ? assistant : user)(
  `${i===0?'oldest':'prior'}:${'猫 '.repeat(500)}`));
const defaults = {contextWindow:8000, maxOutputTokens:1024, providerId:'openai',
  reservedTokens:0, protectRecentMessages:10, toolOutputMaxChars:24000};
const examples = [];
async function sample(name,messages,options={},turn=false,stepNumber=0) {
  const input={...defaults,...options,messages,stepNumber};
  const original=structuredClone(messages);
  let summaryCount=0;
  const prepared=turn ? await prepareTurnContext({...input,backend:'catty',trigger:'pre-turn',
    maxToolResultChars:input.toolOutputMaxChars,
    summarize:async older=>{summaryCount=older.length;return 'Prior context.';}})
    : await prepareStepContext(input);
  assert.deepEqual(original,messages);
  const threshold=computeCompactionThreshold(input);
  const before=computeTotalInputTokens(input);
  const after=computeTotalInputTokens({...input,messages:prepared.messages});
  console.error(name, {threshold,before,after,in:messages.length,out:prepared.messages.length,summaryCount});
  examples.push({name,input:{...input,messages:original},threshold,before,after,turn,summaryCount,expected:prepared.messages});
  return prepared.messages;
}
const reserve=400+estimateUnknownTokens({systemPrompt:'',toolNames:['read'],openAIChatAssistantFields:[]},'openai');
const full=[...history,imageGoal];
await sample('pre-turn',full,{reservedTokens:reserve},true);
const chain={...defaults,reservedTokens:reserve};
let {messages:tail}=await prepareTurnContext({...chain,messages:full,backend:'catty',
  trigger:'pre-turn',maxToolResultChars:chain.toolOutputMaxChars});
for(let i=0;i<3;i++){
  await sample(`step-${i}`,[...full],{reservedTokens:reserve},false,i);
  tail=(await prepareStepContext({...chain,messages:tail,stepNumber:i})).messages;
  const snapshot=computeTotalInputTokens({providerId:chain.providerId,messages:tail,toolNames:['read']});
  console.error('continuous-step',i,{rows:tail.length,snapshot});
  assert.equal(tail.length,[7,7,9][i]);
  assert.equal(snapshot,[4344,4210,4822][i]);
  const c=call(`id-${i}`);
  full.push(assistant([c]),result(c,'step '.repeat(600)));
  // The live HTTP fixture includes a step index after the first call.
  const wireCall = call(`id-${i}`, 'read', i === 0 ? {} : {n:i});
  tail=[...tail,assistant([wireCall]),result(wireCall,'step '.repeat(600))];
}
const calls=Array.from({length:6},(_,i)=>call(`job-${i}`,'terminal_poll',{jobId:`job-${i}`}));
await sample('parallel',[assistant(calls),...calls.map(c=>result(c,'output '.repeat(4000))),user('summarize')]);
await sample('safe-split',[...history,assistant(calls),...calls.map(c=>result(c,'ok')),user('goal')],
  {protectRecentMessages:3},true);
await sample('crop',[user([{type:'text',text:'猫🐈 crop=1'},vision]), imageGoal],{providerId:'anthropic'});
await sample('typed-head',[user([vision]),user('猫 '.repeat(750)), imageGoal],
  {contextWindow:5000,protectRecentMessages:2,providerId:'google'});
await sample('typed-text',[user('go '.repeat(3010)),assistant('a\n'.repeat(5000))],{contextWindow:128000});
const read=call('a','sftp_read',{sessionId:'alpha',path:'/fixture'});
const read2={...read,toolCallId:'b'};
await sample('read-pressure',[assistant([read]),result(read,'猫 '.repeat(5000)),assistant([read2]),result(read2,'fresh'),user('next')],
  {contextWindow:4000});
await sample('read-no-pressure',[assistant([read]),result(read,'猫 '.repeat(5000)),assistant([read2]),result(read2,'fresh'),user('next')],
  {contextWindow:128000});
await sample('tool-image',[assistant([read]),result(read,[{type:'text',text:'image'},vision],'content')]);
await sample('tool-envelope',[assistant([read]),result(read,'hello '.repeat(1200))],
  {toolOutputMaxChars:2000,contextWindow:128000});
const tiny=[user('a'),assistant('b'),user('c')];
const edge=computeCompactionThreshold(defaults)-computeTotalInputTokens({...defaults,messages:tiny});
await sample('below',tiny,{reservedTokens:edge-1});
await sample('at',tiny,{reservedTokens:edge});
const terminal=[];
for(let i=0;i<3;i++){
  const c=call(`t${i}`,'terminal_execute',{sessionId:'alpha',command:`synthetic ${i}`});
  terminal.push(assistant([c]),result(c,i===0?'old '.repeat(1700):'recent'));
}
await sample('terminal-window',terminal,{contextWindow:4000});
const stale=call('old','snippets_get');
await sample('old-read',[assistant([stale]),result(stale,'data '.repeat(1600)),
  ...Array.from({length:11},()=>user('next'))],{contextWindow:4000});
await sample('shorten',[assistant([stale]),result(stale,'猫'.repeat(6800)),
  user('one'),user('two'),user('three')],{contextWindow:4000});
await sample('frame-cap',[...Array.from({length:3},()=>user([
  {type:'text',text:'[Captured remote desktop frame: synthetic]'},vision])),imageGoal],
  {contextWindow:128000});
const prior = user('[Previous conversation summary]\n\n' + '猫 '.repeat(6400));
const ack = assistant('I understand the previous conversation summary and will continue from the recent messages.');
await sample('summary-pair-only',[prior,ack,user('next')],{},true);
await sample('summary-lookalike',[prior,assistant('other'),user('next')],{},true);
await sample('summary-advance',[prior,ack,user('older'),assistant('done'),user('new')],{},true);
console.log(JSON.stringify(examples));
