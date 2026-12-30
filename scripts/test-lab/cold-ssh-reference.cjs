const net=require("node:net"), assert=require("node:assert/strict");
const {execFileSync}=require("node:child_process");
const sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
exports.test=async({makeWindow,click,until,dialIds})=>{
 const host=JSON.parse(process.env.NETCATTY_CWD_FIXTURE), container=process.env.NETCATTY_CWD_SERVER;
 const serverData=file=>execFileSync("docker",["exec",container,"sh","-c",'test ! -f "$1" || cat "$1"',"sh",file],{encoding:"utf8"});
 const starts=()=>serverData("/tmp/netcatty-cold-starts").trim().split("\n").filter(Boolean);
 const auth=()=>serverData("/tmp/remote-copy-sshd.log").split("\n").filter(l=>l.includes("Accepted password for nctclone"));
 const sockets=new Set();
 let failures=0, recoverFailed=false;
 const relay=client=>{
   const peer=net.connect(host.port,"127.0.0.1");
   const pair={client,peer};sockets.add(pair);
   for(const [from,to] of [[client,peer],[peer,client]]){
     from.on("error",()=>{});
     from.on("close",()=>{sockets.delete(pair);to.destroy();});
     from.pipe(to);
   }
 };
 const proxy=net.createServer(relay);
 const failed=net.createServer(client=>{failures++;if(recoverFailed)relay(client);else client.destroy();});
 for(const s of [proxy,failed]) await new Promise(resolve=>s.listen(0,"127.0.0.1",resolve));
 const ports={server:proxy.address().port,failed:failed.address().port};
 const release=()=>{for(const {client,peer} of [...sockets]){client.destroy();peer.destroy();}};
 try {
  for(const scene of ["off","multi","retry","noRetry"]){
   const q=new URLSearchParams(ports);q.set(scene,"1");
   recoverFailed=false;dialIds.length=0;const numAuth=auth().length, startupCount=starts().length;
   const win=await makeWindow(q.toString()), web=win.webContents;
   const model=()=>web.executeJavaScript("window.cold()");
   const button=name=>click(win,`[...document.querySelectorAll("button")].find(e=>e.textContent===${JSON.stringify(name)})`);
   const read=expr=>web.executeJavaScript(expr);
   await sleep(750);
   try{
    assert.equal(dialIds.length,0,"backend dialed before Vault hydration");
    assert.equal(auth().length,numAuth);
    await button("Hydrate");
    if(scene==="off"){await sleep(900);assert.deepEqual((await model()).statuses,{});assert.deepEqual(dialIds,[]);continue;}
    const expected=scene==="multi"?["solo","duplicate","focus-1","focus-2","split-1","split-2"]:["solo"];
    await until("all saved sessions connected",async()=>{const s=(await model()).statuses;return expected.every(id=>s[id]==="connected");});
    await until("saved host commands",()=>starts().length===startupCount+expected.length);
    assert.equal((await model()).active,"vault");
    assert.equal(auth().length-numAuth,expected.length);
    assert.equal(new Set(starts().slice(startupCount).map(l=>l.split(" ")[1])).size,expected.length);
    const initialFailedDials=dialIds.filter(id=>id==="failed").length;
    assert(initialFailedDials>0);
    await sleep(6200);
    assert.equal(dialIds.filter(id=>id==="failed").length,initialFailedDials,"initial failure entered network retry loop");
    console.log("Cold",scene,"Vault active; hydrated authenticated sessions",expected,"actual TCP/TTY records",starts().slice(startupCount),"first failed dials",initialFailedDials);
    if(scene==="multi"){
      for(const name of ["Focus","Split","Solo","Orphan"]) await button(name);
      assert.equal(auth().length,numAuth+expected.length);
      const pass=`document.querySelector('[data-session-id="orphan"] input[type="password"]')`;
      await click(win,pass);
      await web.debugger.sendCommand("Input.insertText",{text:host.password});
      for(const type of ["keyDown","keyUp"])await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      await until("orphan authenticated after visible password input",async()=>(await model()).statuses.orphan==="connected");
      assert.equal(auth().length,numAuth+expected.length+1);
      assert.equal(starts().length,startupCount+expected.length);
      recoverFailed=true;
      await button("Retry failed");
      await until("failed session explicitly recovered",async()=>(await model()).statuses.failed==="connected");
      assert.equal(auth().length,numAuth+expected.length+2);
      console.log("Cold multi orphan and manual retry established separate authenticated sessions");
      continue;
    }
    const before=dialIds.filter(id=>id==="solo").length;
    release();
    if(scene==="retry"){
      await until("transport drop retries and successfully authenticates",()=>auth().length===numAuth+2);
      await until("reconnected shell",async()=>(await model()).statuses.solo==="connected");
      assert.equal(starts().length,startupCount+1,"automatic retry replayed startup");
      await button("Solo");
      await until("solo pane interactive",()=>read(`Boolean(document.querySelector('[data-session-id="solo"]:not([inert]) .xterm-helper-textarea'))`));
      await sleep(550);
      const field=`document.querySelector('[data-session-id="solo"] .xterm-helper-textarea')`;
      await read(field+".focus()");
      assert(await read("document.activeElement === "+field));
      await web.debugger.sendCommand("Input.insertText",{text:"echo explicit-exit >/tmp/netcatty-explicit-exit; exit 0"});
      for(const type of ["keyDown","keyUp"])await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      await until("shell received explicit exit command",()=>serverData("/tmp/netcatty-explicit-exit").trim()==="explicit-exit");
      await until("normal shell exit",async()=>(await model()).statuses.solo==="disconnected");
      await sleep(6200);
      assert.equal(auth().length,numAuth+2,"ordinary shell exit restarted");
    }else{
      await until("drop settles disconnected",async()=>(await model()).statuses.solo==="disconnected");
      await sleep(6200);
      assert.equal(auth().length,numAuth+1);assert.equal(dialIds.filter(id=>id==="solo").length,before);
    }
   }catch(error){console.error("Cold state",scene,await model(),dialIds,auth().length-numAuth,failures);throw error;}finally{win.destroy();release();await sleep(250);}
  }
  console.log("Electron cold SSH matrix passed: settings, hydration, six background terminals, duplicate, deleted host, failure versus transport drop, shell exit.");
 }finally{release();proxy.close();failed.close();}
};
