const fs=require("node:fs"), assert=require("node:assert/strict");
const sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
exports.test=async({makeWindow,until,click,dialIds})=>{
 const dir=process.env.NETCATTY_LAB_EVIDENCE;
 for(const enabled of [false,true]){
   const win=await makeWindow(enabled?"enabled=1":"off=1"),web=win.webContents;
   const model=()=>web.executeJavaScript("window.cold()");
   const button=name=>click(win,`[...document.querySelectorAll("button")].find(e=>e.textContent===${JSON.stringify(name)})`);
   await sleep(500); assert.deepEqual(dialIds,[]);
   await button("Hydrate");
   if(!enabled){await sleep(800);assert.deepEqual(dialIds,[]);assert.deepEqual((await model()).statuses,{});win.destroy();continue;}
   await until("all background ports open",async()=>Object.values((await model()).statuses).filter(s=>s==="connected").length===3);
   assert.equal((await model()).active,"vault");
   assert.deepEqual([...dialIds].sort(),["omitted","serial","telnet"]);
   await until("saved serial startup on its archived device",()=>fs.readFileSync(dir+"/serial").includes("STORED-SERIAL-AFTER-EDIT"));
   assert(!fs.readFileSync(dir+"/omitted").includes("STORED-SERIAL-AFTER-EDIT"));
   for(const [id,btn] of [["telnet","Telnet"],["serial","Saved serial"],["omitted","Deleted serial"]]){
     await button(btn);
     const field=`document.querySelector('[data-session-id="${id}"]:not([inert]) .xterm-helper-textarea')`;
     await until("active terminal "+id,()=>web.executeJavaScript("Boolean("+field+")"));
     await sleep(250);
     await web.executeJavaScript(field+".focus()");
     await web.debugger.sendCommand("Input.insertText",{text:"LINE-"+id});
     for(const type of ["keyDown","keyUp"])await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
     await until("actual bytes on "+id,()=>fs.existsSync(dir+"/"+id)&&fs.readFileSync(dir+"/"+id).includes("LINE-"+id));
   }
   console.log("Official cold terminal lines: no opens before Vault hydration or with restore disabled. Vault active opened a TCP Telnet socket, the saved serial PTY, and the deleted host's archived serial PTY. Each visible terminal delivered its first input to the matching real service.");
   win.destroy();
 }
};
