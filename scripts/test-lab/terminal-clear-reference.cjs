const assert=require("node:assert/strict"), fs=require("node:fs"), path=require("node:path");
module.exports = async ({web,read,until,dir,sessions}) => {
  await until("Bash",()=>[...sessions.values()].some(s=>s.pty));
  const x="window.activeXTerm";
  const key=async(name,code)=>{
    for(const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent",{
      type,key:name,code:name,windowsVirtualKeyCode:code,
    });
  };
  const click=async(selector,button)=>{
    const point=await until("hit target",()=>read(`(()=>{const e=(${selector});if(!e)return; const b=e.getBoundingClientRect();return{x:b.x+Math.min(20,b.width/2),y:b.y+Math.min(20,b.height/2)}})()`));
    for(const type of ["mousePressed","mouseReleased"]) await web.debugger.sendCommand("Input.dispatchMouseEvent",{...point,type,button,clickCount:1});
  };
  for (const which of ["wipe","retain","margin","first","alt"]) {
    const dest=path.join(dir,which);fs.mkdirSync(dest);
    await read("window.menuVariant("+JSON.stringify({scheme:"pc",pane:false,wipe:which!=="retain",custom:{"clear-buffer":{pc:"F8"}}})+")");
    await read(x+".focus()");
    await web.debugger.sendCommand("Input.insertText",{text:"python3 '"+path.join(__dirname,"fixtures","terminal-clear-probe.py")+"' '"+dest+"' "+which});
    await key("Enter",13);
    await until("child and xterm ready "+which,()=>fs.existsSync(path.join(dest,"ready")));
    if (["retain","first","margin"].includes(which)) {
      await click('document.querySelector(".xterm-screen")',"right");
      await click('[...document.querySelectorAll(\'[role="menuitem"]\')].find(x=>x.textContent.startsWith("Clear Buffer"))',"left");
    } else await key("F8",119);
    await read(`new Promise(r=>${x}.write("",r))`);
    const text=await read(`(()=>{const b=${x}.buffer.active;return Array.from({length:b.length},(_,i)=>b.getLine(i).translateToString(true)).join("\\n")})()`);
    if(["wipe","retain"].includes(which)){
      assert(text.includes("PROMPT> typed-SUFFIX")&&!text.includes("BELOWMARK"),text);
      for(const line of ["HISTORYBEGIN","OLD1","OLD2"]) assert.equal(text.includes(line),which==="retain");
    } else {
      assert.equal(text.includes("BELOWMARK"),which!=="margin",text);
      if(which==="margin") assert(text.includes("OLD1")&&!text.includes("PROMPT>"),text);
    }
    await read(x+".focus()");
    await web.debugger.sendCommand("Input.insertText",{text:"z"});
    const result=await until("raw PTY cursor report",()=>fs.existsSync(path.join(dest,"result.json"))&&JSON.parse(fs.readFileSync(path.join(dest,"result.json"))));
    const [before,after,input]=result;
    assert.equal(input,"7a");
    assert.equal(after,which==="alt"||which==="first"?before:before.replace("[3;","[1;"));
    console.log(which,JSON.stringify({before,after,input}));
    await until("Bash resumed",()=>read(x+'.buffer.active.getLine('+x+'.buffer.active.baseY+'+x+'.buffer.active.cursorY).translateToString(true).includes("bash")'));
  }
};
