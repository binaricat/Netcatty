const assert=require('node:assert/strict');
const {execFileSync}=require('node:child_process');
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
module.exports=async({web,until,read,button,remote})=>{
  const remoteCmd=(...args)=>execFileSync('docker',['exec',remote.container,...args],{encoding:'utf8'}).trim();
  const file=name=>remoteCmd('sh','-c','cat /tmp/'+name+' 2>/dev/null || true');
  const get=idx=>`document.querySelector('[data-pane="${idx}"] [data-section="script-execution-overlay"]')`;
  const banner=(idx)=>read(`${get(idx)}?.textContent`);
  async function click(idx,btn) {
    const point=await read(`(()=>{const rect=${get(idx)}.querySelectorAll('button')[${btn}].getBoundingClientRect();return {x:rect.x+rect.width/2,y:rect.y+rect.height/2};})()`);
    for(const type of ['mousePressed','mouseReleased']) await web.debugger.sendCommand('Input.dispatchMouseEvent',{type,button:'left',clickCount:1,...point});
  }
  await until('two connected SSH sessions',()=>read("Object.values(window.state.statuses).filter(s=>s==='connected').length===2"));
  assert.equal(await banner(0),undefined);
  await button('Run A');
  await until('script-reported determinate progress and terminal wait',async()=>(await banner(0))?.includes('3/5')&&(await banner(0)).includes('BANNER-READY'));
  const waiting=await banner(0);assert.ok(!waiting.includes("Sent:"));
  const start=await read("window.scriptRuns()[0]");assert.equal(start.progressCurrent,3);assert.equal(start.progressTotal,5);assert.equal(start.stepIndex,2);
  await delay(1400); console.log('waiting elapsed snapshot',waiting,await banner(0));
  await click(0,0);await until('paused',async()=>(await banner(0)).includes('Paused'));
  await click(0,0);await until('resumed',async()=>!(await banner(0)).includes('Paused'));
  if (process.env.SCRIPT_BANNER_STOP === '1') {
    for(let attempt=0; attempt<90; attempt++){
      if(await read(`document.activeElement===${get(0)}?.querySelectorAll('button')[1]`)) break;
      web.sendInputEvent({type:'keyDown',keyCode:'Tab'});
      web.sendInputEvent({type:'keyUp',keyCode:'Tab'});
      await delay(12);
    }
    assert.ok(await read(`document.activeElement===${get(0)}?.querySelectorAll('button')[1]`));
    await read("window.keyProbe=[];for(const type of ['keydown','keypress','keyup','click'])document.addEventListener(type,e=>window.keyProbe.push([type,e.key,e.target?.tagName,e.target?.textContent?.slice(0,30)]),true);void 0");
    web.sendInputEvent({type:'keyDown',keyCode:'Space'});web.sendInputEvent({type:'keyUp',keyCode:'Space'});
    await delay(250);
    console.log('accessible overlay button keys',await read("window.keyProbe"),(await read("window.scriptRuns()")).map(r=>[r.runId,r.status,r.error]));
    await until('keyboard Stop cancels waiting script',async()=>(await banner(0))?.includes('Stopped by user'));
    remoteCmd('touch','/tmp/release-A');
    await delay(800);
    assert.equal(file('banner-A-finish'),'');
    assert.equal(await read("window.scriptRuns().find(r=>r.scriptId==='A').status"),'failed');
    console.log('real keyboard Stop cancels waiting OpenSSH script; second remote write absent',await banner(0));
    return;
  }
  await button('Run B');
  await until('compact banner and redaction',async()=>(await banner(1))?.includes('[sensitive]'));
  const live=await banner(1);assert.ok(!live.includes('fake-private'));assert.ok(!live.toLowerCase().includes('sleep'));
  for(const idx of [0,1]){
    const box=await read(`(()=>{const el=${get(idx)},r=el.getBoundingClientRect(),p=el.offsetParent.getBoundingClientRect(),btn=el.querySelector('button').getBoundingClientRect(),css=getComputedStyle(el);return {top:r.top-p.top,left:r.left-p.left,right:p.right-r.right,button:[btn.width,btn.height],height:r.height,font:getComputedStyle(el.querySelector('.text-\\\\[11px\\\\]')||el.children[0].firstChild).fontSize,padding:[css.paddingLeft,css.paddingTop]}})()`);
    assert.deepEqual([box.top,box.left,box.right],[idx===0?34:8,8,8]);assert.deepEqual(box.button,[28,28]);console.log('pane box',idx,JSON.stringify(box));
  }
  await until('independent PTYs',()=>file('banner-A-tty') && file('banner-B-tty'));
  assert.notEqual(file('banner-A-tty'),file('banner-B-tty'));
  await until('real failed script',async()=>(await banner(1))?.includes('remote script failed its check'));
  assert.ok((await banner(0)).includes('3/5'));
  console.log('real error',await banner(1));
  await click(1,0);await until('manual dismissal only in B',async()=>!(await banner(1)));
  remoteCmd('touch','/tmp/release-A');
  await until('remote A finished',()=>file('banner-A-finish')==='ack');
  await until('A can dismiss',()=>read(`${get(0)}?.querySelectorAll('button').length===1`));
  const began=Date.now();
  assert.ok(!(await banner(0)).includes('3/5'));
  await delay(2600);await button('Run C');await until('unrelated real run',()=>file('banner-C-finish')==='unrelated');
  await until('A auto dismisses despite B updates',async()=>!(await banner(0)));
  const elapsed=Date.now()-began;assert.ok(elapsed>=4200 && elapsed<6600,String(elapsed));
  assert.ok((await banner(1)).includes('Script C'));console.log('A auto dismiss elapsed',elapsed);
  assert.equal((await read('window.scriptRuns()')).length,3);
};
