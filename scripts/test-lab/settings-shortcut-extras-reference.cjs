const assert = require("node:assert/strict");

module.exports = async ({main,settings,attach,until,click,el,row,read,mainKey,xdo,xid,quick,delay,pid,dimensions}) => {
  const id="quick-switch", quickRow=index=>quick+".parentElement.children["+String(index+1)+"]";
  const add=quick+".querySelector('[aria-label=\"Add shortcut\"]')";
  const edit=index=>quickRow(index)+".querySelector('button')";
  const remove=index=>quickRow(index)+".querySelector('button:last-child')";
  const key=chord=>xdo("windowfocus","--sync",xid,"key","--clearmodifiers",chord);
  const extras=async page=>(await read(page)).bindings?.[id]?.extra??[];
  async function expectExtras(expected){
    await until("same saved slots "+JSON.stringify(expected),async()=>
      [await extras(main),await extras(settings)].every(value=>JSON.stringify(value)===JSON.stringify(expected)));
  }
  async function listen(button, chord){
    await click(button);
    const recording=await settings("("+button+").innerText");
    assert.match(recording,/press/i);
    assert.equal(await settings("document.activeElement===("+button+")"),true);
    key(chord);
    await until("recording finished",async()=>!(await settings("("+button+")?.innerText?.includes('Press')")));
  }
  async function pickScheme(label){
    await click("document.querySelector('[data-state=active] [role=combobox]')");
    await click("[...document.querySelectorAll('[role=option]')].find(o=>o.innerText.includes("+JSON.stringify(label)+"))");
  }
  const session={id:"extra-peer",protocol:"local",hostId:"local-extra",hostLabel:"Secondary shortcut observer",hostname:"localhost",username:"",localShell:"/bin/sh",status:"connected"};
  assert.equal((await main("window.netcatty.openSessionInNewWindow("+JSON.stringify({title:"Secondary shortcut observer",sourceSession:session,localShellType:"posix"})+")")).success,true);
  const peer=await attach("#/session-window");
  await until("live peer has main tabs",()=>peer("!!document.querySelector('[data-tab-id=vault]')"));
  await peer("document.title='Extra observer';true");
  const peerId=await until("extra peer XID",()=>{try{return xdo("search","--all","--onlyvisible","--pid",pid,"--name","^Extra observer$").split(/\s+/)[0]}catch{}});
  const quickInput="!!document.querySelector('input[placeholder=\"Search hosts or tabs\"]')";
  async function peerKey(chord,want){
    xdo("windowraise",peerId,"windowfocus","--sync",peerId);
    const xy=await peer("(()=>{const r=document.querySelector('[data-tab-id=vault]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()");
    for(const type of ["mouseMoved","mousePressed","mouseReleased"])await peer.send("Input.dispatchMouseEvent",{type,x:xy[0],y:xy[1],button:type==="mouseMoved"?"none":"left",clickCount:1});
    await delay(250);
    await peer("window.extraKeyTrace=[];window.addEventListener('keydown',ev=>window.extraKeyTrace.push(ev.code),{once:true,capture:true});true");
    xdo("key","--clearmodifiers",chord);
    await delay(350);
    const actual=await peer(quickInput);
    console.log("peer",chord,"expected",want,"actual",actual,"raw",JSON.stringify(await extras(peer)),"trace",await peer("window.extraKeyTrace"),"focus",await peer("document.activeElement.tagName"));
    assert.equal(actual,want);
    if(want){xdo("key","Escape");await until("observer Quick Switch closed",async()=>!(await peer(quickInput)));}
  }
  async function peerTerminalSearch(quickWins){
    xdo("windowraise",peerId,"windowfocus","--sync",peerId);
    async function press(select) {
      const xy=await until("visible peer "+select,()=>peer("(()=>{const r=("+select+")?.getBoundingClientRect();return r?.width&&[Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()"));
      xdo("mousemove","--window",peerId,...xy,"click",1);
    }
    await press("[...document.querySelectorAll('[data-tab-id]')].find(n=>!['vault','sftp'].includes(n.dataset.tabId))");
    await press("[...document.querySelectorAll('.xterm-screen')].find(n=>n.getBoundingClientRect().width)");
    xdo("key","--clearmodifiers","ctrl+f");
    const search="document.querySelector('[data-terminal-search-input]')";
    await delay(350);
    await until("Ctrl+F chose "+(quickWins?"Quick Switch":"Terminal Search"),()=>peer(quickWins?quickInput:"!!("+search+")"));
    assert.equal(await peer(quickInput),quickWins);
    assert.equal(await peer("!!("+search+")"),!quickWins);
    xdo("key","Escape");
    await until("peer overlays closed",()=>peer("!("+search+") && !("+quickInput+")"));
    console.log("physical Ctrl+F on live terminal opened",quickWins?"Quick Switch":"Terminal Search");
  }
  await click(add);
  await peerKey("F6",false);
  assert.match(await settings("("+add+").innerText"),/press/i);
  await expectExtras([]);
  key("Escape");
  await until("recorder cancelled after blur",async()=>!(await settings("("+add+").innerText")));
  await peer("window.netcatty.openSettingsWindow()");
  await until("same settings window received focus",()=>xdo("getwindowfocus")===xid);
  assert.equal(xdo("search","--all","--onlyvisible","--pid",pid,"--name","^netcatty Settings$"),xid);
  console.log("Window switch kept recording armed without taking peer keys; reopening Settings from the peer focused the original settings window.");
  await listen(add,"Escape");
  await expectExtras([]);
  await click(add);
  await click(el("span","Quick Switch"));
  await expectExtras([]);
  assert(!(await settings("("+add+").innerText")));
  await listen(add,"ctrl+shift+F9");
  const f9={pc:"Ctrl + Shift + F9"};
  await expectExtras([f9]);
  console.log("Add shortcut, let it display an existing chord, and Remove shortcut", await dimensions(add), await dimensions(edit(0)), await dimensions(remove(0)));
  await listen(add,"ctrl+shift+F9");
  await expectExtras([f9,f9]);
  await mainKey("ctrl+shift+F9",true);
  await peerKey("ctrl+shift+F9",true);
  console.log("PC kept two equal chords in distinct slots; Escape/outside click cancelled without saving.");
  await listen(edit(0),"ctrl+f");
  const cf={pc:"Ctrl + F"};
  await expectExtras([cf,f9]);
  assert.match(await settings(row("Open Terminal Search")+".innerText"),/Disabled/);
  await mainKey("ctrl+f",true);
  await peerTerminalSearch(true);
  await pickScheme("Mac");
  const macSlot=await settings(edit(0)+".innerText");
  assert.match(macSlot,/None/i);
  await listen(edit(0),"ctrl+shift+F10");
  const combined=(await extras(main))[0];
  assert.equal(combined.pc,"Ctrl + F");
  assert.match(combined.mac,/F10$/);
  await expectExtras([combined,f9]);
  await mainKey("ctrl+shift+F10",true);
  await listen(edit(0),"Escape");
  await expectExtras([combined,f9]);
  await click(remove(0));
  await expectExtras([f9]);
  await mainKey("ctrl+shift+F10",false);
  await pickScheme("PC");
  await peerTerminalSearch(false);
  assert.match(await settings(row("Open Terminal Search")+".innerText"),/Ctrl \+ F/);
  await mainKey("ctrl+shift+F9",true);
  console.log("Mac re-record kept PC field; Mac removal removed that entire slot; PC original search returned.");
  await click(remove(0));
  await expectExtras([]);
  assert.equal((await read(main)).bindings?.[id],undefined);
  await mainKey("ctrl+shift+F9",false);
  await peerKey("ctrl+shift+F9",false);
  await listen(add,"ctrl+j");
  await expectExtras([{pc:"Ctrl + J"}]);
  assert.match(await settings(quick+".innerText"),/Disabled/);
  await mainKey("ctrl+j",true);
  await click(remove(0));
  await expectExtras([]);
  assert.match(await settings(quick+".innerText"),/Ctrl \+ J/);
  console.log("Self-shadowed default primary displayed Disabled; extra still dispatched the same action. Last removal pruned empty override.");
};
