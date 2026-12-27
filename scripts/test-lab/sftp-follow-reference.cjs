const {execFileSync}=require("node:child_process"),assert=require("node:assert/strict");
module.exports=async({js,press,deadline,pause,web})=>{
 const status=()=>js("window.statusNow()"),remote=()=>execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,"sh","-c","cat /tmp/follow-cur 2>/dev/null || true"],{encoding:"utf8"}).trim();
 await deadline(()=>js("!!document.querySelector('#connect')"));await press("#connect");
 await deadline(async()=> (await status()).files.includes("draft.txt"));
 const home=(await status()).cwd;
 await press("#cd-a");await deadline(()=>remote()===home+"/shell-a");
 console.log("toolbar",await js("Array.from(document.querySelectorAll('button')).map(n=>[n.textContent,n.getAttribute('aria-label'),n.querySelector('svg')?.getAttribute('class')])"));
 const button=async(cls)=>{const selector=await js("(()=>{let b=Array.from(document.querySelectorAll('button')).find(n=>"+cls+");if(!b)return '';b.id='tested-action';return '#tested-action'})()");assert.ok(selector,cls);await press(selector);await js("document.querySelector('#tested-action')?.removeAttribute('id')");};
 await button("n.querySelector('svg.lucide-square-terminal,svg.lucide-terminal-square')");await deadline(async()=> (await status()).files.includes("only-a"));
 assert.equal((await status()).follow,false);console.log("GO while off",await status());
 if(process.env.NETCATTY_SFTP_FOLLOW_CASE==="renderer"){
  const dimensions=()=>js("Array.from(document.querySelectorAll('#toolbar-width button')).map(n=>[n,n.querySelector('svg.lucide-square-terminal,svg.lucide-terminal-square,svg.lucide-folder-sync')]).filter(([n,i])=>i && n.getBoundingClientRect().width>0).map(([n,i])=>[i.getAttribute('class'),n.offsetWidth,n.offsetHeight,i.getBoundingClientRect().width,i.getBoundingClientRect().height])");
  for(const width of [820,320]){
   await js("document.getElementById('toolbar-width').style.width='"+width+"px'");await pause(250);
   const actual=await dimensions();assert.equal(actual.length,2);console.log("release toolbar",width,JSON.stringify(actual));
   for(const row of actual)assert.deepEqual(row.slice(1),[24,24,14,14]);
  }
  await press("#cd-b");await deadline(()=>remote()===home+"/shell-b");await press("#signal-other");await deadline(async()=>(await status()).live===home+"/shell-a");
  await press("#manual");await deadline(async()=>(await status()).files.includes("only-manual"));
  const before=(await status()).calls.length;
  await button("n.querySelector('svg.lucide-square-terminal,svg.lucide-terminal-square')");await deadline(async()=>(await status()).files.includes("only-a"));
  await button("n.hasAttribute('aria-pressed') && n.getAttribute('aria-label')?.toLowerCase().includes('terminal')");
  await deadline(async()=> (await status()).follow);
  await pause(500);const calls=(await status()).calls.slice(before);assert.ok(calls.length);assert.ok(calls.every(c=>!c.usedBackend && c.result===home+"/shell-a"));
  assert.equal(remote(),home+"/shell-b");console.log("manual Go and Follow accepted reported A while shell stayed at B",JSON.stringify(calls));return;
 }
 if(process.env.NETCATTY_SFTP_FOLLOW_CASE==="retry"){
 const toggle=()=>button("n.hasAttribute('aria-pressed') && n.getAttribute('aria-label')?.toLowerCase().includes('terminal')");
 await press("#manual");await deadline(async()=> (await status()).files.includes("only-manual"));
 await press("#pause-shell");
 await deadline(()=>execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,"sh","-c","test -f /tmp/foreground-started && echo yes || true"],{encoding:"utf8"}).trim()==="yes");
 await pause(200);const before=(await status()).calls.length;
 await toggle();await deadline(async()=> (await status()).calls.length >= before+3);
 const exhausted=await status();console.log("exhausted",JSON.stringify(exhausted));assert.deepEqual(exhausted.calls.slice(before).map(c=>c.result),[null,null,null]);assert.ok(exhausted.files.includes("only-manual"));
 await pause(850);assert.equal((await status()).calls.length,before+3);
 console.log("three unsuccessful strict probes retained original directory");return;
 }
 await button("n.hasAttribute('aria-pressed') && n.getAttribute('aria-label')?.toLowerCase().includes('terminal')");
 await deadline(async()=> (await status()).follow);
 if(process.env.NETCATTY_SFTP_FOLLOW_CASE==="commands"){
 await pause(850);
 const based=(await status()).post.length;
 await press("#no-marker-b");await deadline(async()=>(await status()).files.includes("only-b"));
 const first=(await status()).post.slice(based);assert.equal(first.length,1);assert.ok(first[0].elapsed>=140);
 assert.deepEqual(first[0].opts,{allowHomeFallback:false,allowLoginShellFallback:false});
 console.log("unmarked cd",JSON.stringify(first));
 await press("#with-marker-a");await deadline(async()=>(await status()).files.includes("only-a"));await pause(300);
 assert.equal((await status()).post.length,based+1);console.log("OSC 7 canceled scheduled backend request");
 const server=process.env.NETCATTY_REFERENCE_CONTAINER;
 const sh=cmd=>execFileSync("docker",["exec",server,"sh","-c",cmd],{encoding:"utf8"});
 sh("rm -f /tmp/netcatty-probe-log; touch /tmp/netcatty-park-probe");await press("#no-marker-b");
 try{await deadline(()=>sh("test ! -s /tmp/netcatty-probe-log || echo pending").trim()==="pending");
   await press("#signal-other");await deadline(async()=> (await status()).live===home+"/shell-a");
 }finally{sh("rm -f /tmp/netcatty-park-probe")}
 await deadline(async()=> (await status()).post.at(-1).cwd===home+"/shell-b");await pause(350);
 assert.equal((await status()).cwd,home+"/shell-a");console.log("later OSC7 rejected stale post-command SSH answer",JSON.stringify((await status()).post));

 return;
 }
 await pause(750);await press("#manual");await deadline(async()=> (await status()).files.includes("only-manual"));await pause(750);
 assert.equal((await status()).cwd,home+"/manual");console.log("manual folder retained",await status());
 await press("#busy");await deadline(async()=> (await status()).draft?.includes("original"));
 await press("#draft");await web.insertText("follow-draft");await deadline(async()=> (await status()).draft?.includes("follow-draft"));
 await press("#cd-b");await deadline(()=>remote()===home+"/shell-b");await press("#live");await deadline(async()=>(await status()).live===home+"/shell-b");await pause(550);
 assert.equal((await status()).cwd,home+"/manual");assert.ok((await status()).draft.includes("follow-draft"));await press("#save");await deadline(async()=> (await status()).files.includes("only-b"));
 const receipt=execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,"cat",home+"/manual/draft.txt"],{encoding:"utf8"});assert.ok(receipt.includes("follow-draft"));
 console.log("trusted directory applied after real editor saved",await status());
 await press("#upload");
 await deadline(async()=> (await status()).transfers.some(t=>t==="transferring"));
 await press("#cd-a");await deadline(()=>remote()===home+"/shell-a");await press("#live");
 await deadline(async()=> (await status()).files.includes("only-a"));
 console.log("follow after upload started",await status());
 await deadline(async()=> (await status()).transfers.includes("completed"));
 const size=execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,"stat","-c","%s",home+"/shell-b/upload.bin"],{encoding:"utf8"});assert.equal(Number(size),128<<20);console.log("uploaded bytes",size.trim());
};
