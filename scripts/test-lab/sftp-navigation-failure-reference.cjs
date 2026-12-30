const {execFileSync}=require("node:child_process");
const assert=require("node:assert/strict");
module.exports=async function verifyNavigationFailures({c,js,web,key,deadline,snap,pause}) {
 const bar='#right [data-section="terminal-sftp-path"]', inp=bar+" input", base="/home/nctclone";
 const select=async value=>{
  await pause(350);await c(bar,2);
  await deadline(()=>js('(()=>{const e=document.querySelector('+JSON.stringify(inp)+');return e&&e.selectionStart===0&&e.selectionEnd===e.value.length;})()'));
  await web.insertText(value);await deadline(()=>js('document.querySelector('+JSON.stringify(inp)+')?.value==='+JSON.stringify(value)));
 };
 const enter=async value=>{await select(value);key("Return");await deadline(()=>js('!document.querySelector('+JSON.stringify(inp)+')'));};
 const observe=async(tag,cwd,file)=>{
  await pause(350);await deadline(()=>js('Boolean(window.statusNow().error)'));const s=await snap();
  console.log(tag,s.right,s.rightFiles.includes(file));assert.equal(s.right,cwd);assert(s.rightFiles.includes(file));
 };
 const change=(...args)=>execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,...args]);
 await enter(base+"/missing");await observe("typed missing",base,"proof.txt");
 change("touch",base+"/appeared-on-retry");
 await deadline(()=>js('(()=>{const e=[...document.querySelectorAll("#confirmed-folder-error button")].find(b=>b.textContent.trim()==="Retry");if(!e)return false;e.id="retry-confirmed-folder";e.scrollIntoView({block:"nearest"});return true;})()'));
 await c("#retry-confirmed-folder");
 await deadline(async()=> (await snap()).rightFiles.includes("appeared-on-retry"));
 assert.equal((await snap()).right,base);console.log("Real Retry refreshed the previous directory while missing remained absent.");
 await select("locked");await c(bar+" button");await observe("candidate",base,"proof.txt");
 await c('#right [data-name="locked"] [data-section]',2);await observe("folder double-click",base,"proof.txt");
 await enter(base+"/history");await deadline(async()=> (await snap()).rightFiles.includes("history-proof"));
 await enter(base+"/working");await deadline(async()=> (await snap()).rightFiles.includes("working-proof"));
 change("chmod","000",base+"/history");await pause(10400);
 const nav='#right [data-section="terminal-sftp-nav-history"] button';
 await c(nav+':first-of-type');await observe("history back",base+"/working","working-proof");
 change("chmod","755",base+"/history");await c(nav+':first-of-type');await deadline(async()=> (await snap()).rightFiles.includes("history-proof"));
 change("chmod","000",base+"/working");await c(nav+':nth-of-type(2)');await observe("history forward",base+"/history","history-proof");
 change("chmod","755",base+"/working");await c(nav+':nth-of-type(2)');await deadline(async()=> (await snap()).rightFiles.includes("working-proof"));
 change("chmod","755",base+"/locked");change("touch",base+"/locked/unlocked-proof");await enter(base+"/locked");
 await deadline(async()=> (await snap()).rightFiles.includes("unlocked-proof"));console.log("Retried on the same endpoint.");
 const transport=process.env.NETCATTY_SFTP_DISCONNECT==="transport";
 const procs=change("ps","-eo","pid=,ppid=,comm=").toString().trim().split("\n").map(l=>l.trim().split(/\s+/));
 const workers=procs.filter(([_,__,name])=>name==="sftp-server");
 assert.equal(workers.length,1);
 const [subsystem,parent]=workers[0];
 change("kill","-TERM",transport?parent:subsystem);
 const requested=base+"/missing-after-disconnect";
 await enter(requested);
 const stop=Date.now()+12500;
 let state;
 do {
   state=await js("window.statusNow()");
   if(state.error && !state.rloading) break;
   await pause(100);
 } while(Date.now()<stop);
 assert(state.rfiles.includes("unlocked-proof"),state);
 if(state.error && !state.rloading){
   assert.equal(state.rpath,base+"/locked");
   console.log(transport?"SSH transport":"SFTP subsystem","reported an error and restored the confirmed directory and file.");
 } else {
   assert.equal(state.rpath,requested);
   assert.equal(state.rloading,true);
   console.log(transport?"SSH transport":"SFTP subsystem","remained pending for 12.5s with the last confirmed file visible.");
 }
};
