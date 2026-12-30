const assert=require("node:assert/strict"), {execFileSync}=require("node:child_process");
module.exports=async({web,read,until,button,remote})=>{
  const overlay='document.querySelector(\'[data-section="script-execution-overlay"]\')';
  const files=(tag,kind)=>execFileSync("docker",["exec",remote.container,"sh","-c","cat /tmp/"+tag+"-"+kind+" 2>/dev/null || true"],{encoding:"utf8"});
  const runs=()=>read("window.scriptRuns()");
  async function click(js){
    const p=await until("button rect",()=>read(`(()=>{let el=${js};if(!el)return;const r=el.getBoundingClientRect();return r.width && {x:r.x+r.width/2,y:r.y+r.height/2}})()`));
    for(const type of ["mousePressed","mouseReleased"]){await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,button:"left",clickCount:1,...p});}
  }
  await until("remote shell prompt",()=>read("window.state?.status === 'connected'"));
  assert.deepEqual(await runs(),[]); assert.equal(await read("!!"+overlay),false);
  const panel='document.querySelector("[data-test=script-panel]")';
  async function tabSpace(label) {
    for(let i=0;i<95;i++){
      if(await read(`document.activeElement?.matches('[data-test="script-panel"] button[aria-label="${label}"]')`))break;
      web.sendInputEvent({type:'keyDown',keyCode:'Tab'}); web.sendInputEvent({type:'keyUp',keyCode:'Tab'});
      await new Promise(r=>setTimeout(r,15));
    }
    assert.ok(await read(`document.activeElement?.matches('[data-test="script-panel"] button[aria-label="${label}"]')`),label);
    web.sendInputEvent({type:'keyDown',keyCode:'Space'});web.sendInputEvent({type:'keyUp',keyCode:'Space'});
  }
  await click("[...document.querySelectorAll('[data-test=script-panel] button')].find(e=>e.textContent==='Running')");
  for(const tag of ["stop","finish","pause"]){
    await button("Run "+tag);
    await until("start marker "+tag,()=>files(tag,"start")==="ready");
    const el=await until("actual script overlay",()=>read(`${overlay}?.textContent`));assert.ok(el.includes("script-"+tag));
    const id=await read("window.scriptRuns().find(r=>r.scriptId==='"+tag+"').runId");
    const status=()=>read("window.scriptRuns().find(r=>r.runId==='"+id+"')?.status");
    const buttonAt=i=>overlay+".querySelectorAll('button')["+i+"]";
    if(tag==="stop"){
      const panelText=()=>read(panel+".textContent");
      assert.ok((await panelText()).includes("script-stop")); await button("Panel other"); assert.ok(!(await panelText()).includes("script-stop"));
      await button("Panel all"); assert.ok((await panelText()).includes("script-stop"));
      await button("Panel here"); console.log("production ScriptsSidePanel restricted other session and preserved unscoped history");
    }
    if(tag==="stop"){await click(buttonAt(1));await until("stopped",async()=>await status()==="failed");}
    if(tag==="pause"){await click(buttonAt(0));await until("paused",async()=>await status()==="paused");await tabSpace("Resume");await until("resumed",async()=>await status()==="running");}
    if(tag==="finish") {
      await button("Toggle panel");
      assert.equal(await read("Boolean("+panel+")"),false);
      assert.ok(await read("Boolean("+overlay+")"));
    }
    if(tag!=="stop"){await until("final marker "+tag,()=>files(tag,"end")==="done");await until("completed",async()=>await status()==="completed");}
    const final=await read(overlay+"?.textContent");
    if(tag==="finish"){
      await until("automatic dismissal",()=>read("!"+overlay));
      await button("Toggle panel");
      await click("[...document.querySelectorAll('[data-test=script-panel] button')].find(e=>e.textContent==='Running')");
      assert.ok((await read(panel+".textContent")).includes("script-finish"));
      console.log("production panel closed while SSH script completed; history retained");
    }
    else {await click(buttonAt(0));await until("manual dismissal",()=>read("!"+overlay));}
    console.log(JSON.stringify({tag,id,status:await status(),final,manual:tag!=="finish",runningCount:(await runs()).length}));
  }
  assert.equal(files("stop","end"),"");assert.equal((await runs()).length,3);
};
