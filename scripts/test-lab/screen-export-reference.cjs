const assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path"),cp=require("node:child_process");
const exec=require("node:util").promisify(cp.execFile);
module.exports=async ({web,read,until,win,dir,sessions,requests,exportsSeen,exportResults})=>{
 const x="window.activeXTerm";
 const view=()=>read(`(()=>{const t=${x},b=t.buffer.active,start=b.type==="alternate"?0:b.viewportY;return Array.from({length:Math.min(t.rows,b.length-start)},(_,i)=>b.getLine(start+i).translateToString(true,0,t.cols)).join("\\n")})()`);
 async function click(sel,button="left"){
   const point=await until("available "+sel,()=>read(`(()=>{const e=${sel};if(!e)return;const b=e.getBoundingClientRect(),x=b.left+b.width/2,y=b.top+b.height/2;return e.contains(document.elementFromPoint(x,y))&&{x,y}})()`));
   for(const type of ["mousePressed","mouseReleased"]) await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,button,clickCount:1,...point});
 }
 const item=label=>'[...document.querySelectorAll(\'[role="menuitem"],button\')].find(e=>e.textContent.trim()==='+JSON.stringify(label)+')';
 const termSelector='document.querySelector(".xterm-screen")';
 let measuredSaveItem = false;
 async function menu(){
   // xterm canvas children receive the context gesture inside the terminal.
   const point=await read(`(()=>{const b=${termSelector}.getBoundingClientRect();return {x:b.left+25,y:b.top+28}})()`);
   for(const type of ["mousePressed","mouseReleased"]) await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,button:"right",clickCount:1,...point});
   const action = item("Save current screen");
   if (!measuredSaveItem) {
     const bounds = await until("visible Save current screen item", () =>
       read(`(() => {
         const action = (${action});
         if (!action) return null;
         const { width, height } = action.getBoundingClientRect();
         return { width, height, font: getComputedStyle(action).fontSize };
       })()`),
     );
     console.log("Save current screen menu row", bounds);
     measuredSaveItem = true;
   }
   await click(action);
 }
 async function save(action,dest,decision="save",whenOpen=null) {
   const index=exportsSeen.length;
   await action();const request=await until("export reaches production IPC",()=>exportsSeen[index]);
   const d=new Date(request.startTime),pad=n=>String(n).padStart(2,"0");
   const stamp=d.getFullYear()+"-"+pad(d.getMonth()+1)+"-"+pad(d.getDate())+"T"+pad(d.getHours())+"-"+pad(d.getMinutes())+"-"+pad(d.getSeconds());
   const base=(request.hostLabel||request.hostname||"session").replaceAll(":","_")+"_"+stamp+".txt";
   assert.equal(request.format,"txt");
   if(whenOpen)await whenOpen(request);
   const file=path.join(dir,dest);
   const {stdout}=await exec("/usr/bin/python3",[path.join(__dirname,"screen-export-chooser.py"),base,file,decision],{timeout:24000});
   const result=await until("export finishes",()=>exportResults[index]);
   console.log(stdout.trim(),dest,decision,JSON.stringify(result));
   if(["cancel","decline"].includes(decision))assert.equal(result.canceled,true);
   else{assert.equal(result.success,true);assert.equal(result.filePath,file);}
   win.focus();
   return {request,file};
 }
 await until("live xterm + Bash",async()=> (await read('Boolean(window.activeXTerm?.buffer.active)'))&&requests.length && [...sessions.values()].some(s=>s.pty));
 const live=[...sessions.values()].find(s=>s.pty);const rawParts=[];
 live.pty.onData(data=>rawParts.push(data));
 async function type(cmd){
   await read(x+".focus()");await web.debugger.sendCommand("Input.insertText",{text:cmd});
   for(const type of ["keyDown","keyUp"])await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
 }
 await type("PS1='screen-end$ '; stty -echo; tty > '"+path.join(dir,"tty")+"'");
 await until("Bash tty",()=>fs.existsSync(path.join(dir,"tty")) && fs.readFileSync(path.join(dir,"tty"),"utf8").includes("/dev/pts/"));
 assert.match(fs.readFileSync(path.join(dir,"tty"),"utf8"),/^\/dev\/pts\//);
 if(process.env.NETCATTY_EXPORT_RESIZE==="1"){
   const [wide,height]=win.getContentSize();
   const original=await read(x+".cols");
   win.setContentSize(720,height);
   const narrow=await until("actual xterm narrower",async()=>{const n=await read(x+".cols");return n<original-5?n:0;});
   win.setContentSize(wide,height);
   await until("actual xterm expanded",async()=>await read(x+".cols")===original);
   const prefix="RESIZE-"+"X".repeat(narrow-8);
   await type("PS1=''; printf '\\033[2J\\033[3J\\033[H"+prefix+"    \\r\\nNEXT\\r\\n'");
   await until("wide row and next row",async()=>(await view()).includes(prefix+"    \nNEXT"));
   const snapshot=async(label)=>{
     const out=await save(menu,"resize-"+label+".txt");
     const text=fs.readFileSync(out.file,"utf8");
     assert.equal(text,await view());
     const lines=text.split("\n");
     console.log("RESIZE",label,"cols",await read(x+".cols"),"first rows",JSON.stringify(lines.slice(0,5)));
     return lines;
   };
   assert.deepEqual((await snapshot("wide")).slice(0,2),[prefix+"    ","NEXT"]);
   win.setContentSize(720,height);
   await until("actual shrink to target",async()=>await read(x+".cols")===narrow);
   assert.deepEqual((await snapshot("narrow")).slice(0,3),[prefix+" ","   ","NEXT"]);
   win.setContentSize(wide,height);
   await until("actual regrow to original",async()=>await read(x+".cols")===original);
   assert.deepEqual((await snapshot("regrow")).slice(0,2),[prefix+"    ","NEXT"]);
   return;
 }
 await type("for i in {1..80}; do printf 'HISTORY-%s\\n' \"$i\"; done; printf '\\033[2J\\033[H\\033[31mVISIBLE <&> 中😺  \\033[0m\\n\\nselected-word\\nold\\rnew\\n'");
 await until("real rendered marker",async()=> (await view()).includes("new\nscreen-end$"));
 const screen=await view();assert(screen.includes("VISIBLE <&> 中😺  \n\nselected-word"));assert(!screen.includes("HISTORY-"));assert(!screen.includes("\x1b[31m"));
 await read(`(()=>{const t=${x},b=t.buffer.active;for(let n=b.viewportY;n<b.length;n++)if(b.getLine(n).translateToString(true)==="selected-word"){t.select(0,n,13);break;}return t.getSelection()})()`).then(v=>assert.equal(v,"selected-word"));
 // The snapshot stays frozen while live PTY output changes in the chooser.
 const first=await save(menu,"screen.txt","save", async req=>{assert.equal(req.terminalData,screen);assert.equal(req.plainText,true);live.pty.write("printf 'LATER-OUTPUT\\n'\r");await until("PTY continues during chooser",async()=>(await view()).includes("LATER-OUTPUT"));});
 assert.equal(fs.readFileSync(first.file,"utf8"),screen);
 await read(x+".clearSelection()");const newer=await view();
 const log=await save(menu,"screen.log");assert.equal(fs.readFileSync(log.file,"utf8"),newer);
 const html=await save(menu,"screen.html");const source=fs.readFileSync(html.file,"utf8");assert(source.includes("VISIBLE &lt;&amp;&gt;")&&!source.includes("\u001b[31m"));
 const cancel=await save(menu,"never.txt","cancel");assert(!fs.existsSync(cancel.file));
 fs.writeFileSync(path.join(dir,"existing.txt"),"KEEP");
 await save(menu,"existing.txt","decline");assert.equal(fs.readFileSync(path.join(dir,"existing.txt"),"utf8"),"KEEP");
 await save(menu,"existing.txt","accept");assert.equal(fs.readFileSync(path.join(dir,"existing.txt"),"utf8"),newer);
 await type("for i in {1..100}; do printf 'SAVED-HISTORY-%03d\\n' \"$i\"; done");
 await until("new scrollback exists",async()=>await read(x+".buffer.active.baseY>40"));
 const target=await read(`(()=>{const b=${x}.buffer.active;for(let i=0;i<b.length;i++)if(b.getLine(i).translateToString(true)==='SAVED-HISTORY-020')return i;return -1})()`);
 assert(target>=0);
 await read(x+".scrollToLine("+target+")");
 await until("different scrolled viewport",async()=>(await view()).split("\n")[0]==="SAVED-HISTORY-020");
 const scroll=await view();const sc=await save(menu,"scrolled.txt");assert.equal(fs.readFileSync(sc.file,"utf8"),scroll);assert(!scroll.includes("SAVED-HISTORY-100"));
 await read(x+".scrollToBottom()");
 await type("printf '\\033[?1049h\\033[2J\\033[H'; IFS= read -rsn1 a; printf 'ALT-CURRENT'; IFS= read -rsn1 b; printf '\\033[?1049l'");
 await until("genuine alternate screen",async()=>(await read(x+".buffer.active.type"))==="alternate");
 const blank=await view();assert(/^\n*$/.test(blank));
 const empty=await save(menu,"blank.txt");assert.equal(fs.readFileSync(empty.file,"utf8"),blank);
 await read(x+".focus()");await web.debugger.sendCommand("Input.insertText",{text:"x"});
 await until("real alt content",async()=>(await view()).includes("ALT-CURRENT"));
 const alt=await save(menu,"alternate.txt");assert(fs.readFileSync(alt.file,"utf8").startsWith("ALT-CURRENT"));
 const at=await read(`(()=>{const b=${termSelector}.getBoundingClientRect();return {x:b.left+30,y:b.top+45}})()`);
 await web.debugger.sendCommand("Input.dispatchMouseEvent",{type:"mouseWheel",...at,deltaY:-610,deltaX:0,modifiers:8});
 const overlay=await until("Shift-wheel displayed primary history",()=>read('document.querySelector("[data-terminal-history-preview]")?.textContent'));
 const preview=await save(menu,"history-preview.html");
 assert.equal(preview.request.terminalData,overlay);assert(!overlay.includes("ALT-CURRENT"));
 assert(fs.readFileSync(preview.file,"utf8").includes("SAVED-HISTORY-"));
 const raw=rawParts.join("");assert(raw.includes("\u001b[31mVISIBLE")&&raw.includes("HISTORY-1"));
 await read("window.showRecordedLog("+JSON.stringify(raw)+")");
 const replay=()=>click(item("Export"));
 for(const ext of ["txt","log","html"]) {
   const out=await save(replay,"replay."+ext);
   assert.equal(out.request.terminalData,raw);assert(!out.request.plainText);assert.equal(out.request.hostLabel,"Replay: Bash");
   const value=fs.readFileSync(out.file,"utf8");
   if(ext==="log")assert.equal(value,raw);
   else if(ext==="html")assert(value.includes("&lt;&amp;&gt;")&&!value.includes("\u001b[31m"));
   else assert(!value.includes("\u001b[31m")&&value.includes("new"));
 }
 const no=await save(replay,"cancel-replay.log","cancel");assert(!fs.existsSync(no.file));
 fs.writeFileSync(path.join(dir,"existing-replay.log"),"KEEP");
 await save(replay,"existing-replay.log","decline");assert.equal(fs.readFileSync(path.join(dir,"existing-replay.log"),"utf8"),"KEEP");
 await save(replay,"existing-replay.log","accept");assert.equal(fs.readFileSync(path.join(dir,"existing-replay.log"),"utf8"),raw);
 console.log("Verified live Bash viewport, selection, Unicode/trailing spaces/blank rows, continued connection, scrolled history, raw replay, GTK cancellation and overwrite in both formatters.");
};
