const {execFileSync}=require('node:child_process');
const assert=require('node:assert/strict');
const delay=ms=>new Promise(r=>setTimeout(r,ms));
module.exports=async(main,until,pid)=>{
 const spec=JSON.parse(process.env.NETCATTY_SFTP_LAST_SPEC), host={id:'ssh-last',label:'Only SFTP',hostname:'127.0.0.1',port:spec.port,protocol:'ssh',username:'nctclone',password:spec.password,authMethod:'password',tags:[],autoOpenSftpPanel:true};
 const exec=(...a)=>execFileSync(...a,{encoding:'utf8'}).trim();
 const server=()=>exec('docker',['exec',spec.container,'sh','-c','ps -C sftp-server -o pid= || true']).split(/\s+/).filter(Boolean);
 await until("main Vault",()=>main("!!document.querySelector('[data-tab-id=vault]')"));
 for(const [k,v] of [['netcatty_hosts_v1',[host]],['netcatty_close_to_tray_v1',spec.tray],['netcatty_locale_v1','en']])
   await main('localStorage.setItem('+JSON.stringify(k)+','+JSON.stringify(JSON.stringify(v))+')');
 await main('location.reload(); true');
 const card="document.querySelector('[data-host-id=ssh-last]')";
 await until("saved host in Vault",()=>main('!!('+card+')'));
 const xid=exec('xdotool',['search','--all','--onlyvisible','--pid',String(pid),'--name','Vaults']).split(/\s+/)[0];
 const xdo=(...a)=>exec('xdotool',['windowraise',xid,'windowfocus','--sync',xid,...a.map(String)]);
 const text=(selector,label)=>"[...document.querySelectorAll("+JSON.stringify(selector)+")].find(n=>n.innerText.trim()==="+JSON.stringify(label)+" && n.getBoundingClientRect().width)";
 async function press(element,button=1){
   const xy=await until('actionable '+element,()=>main('(()=>{const n=('+element+');if(!n)return;const r=n.getBoundingClientRect();return r.width && r.height && [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()'));
   xdo('mousemove','--window',xid,...xy,'click',button);
 }
 const remote="document.querySelector('[data-tab-type=sftp][aria-label=\"Only SFTP\"]')";
 const local="document.querySelector('[data-tab-type=sftp][aria-label=\"Local\"]')";
 const pane=()=>main("document.body.innerText");
 const state=()=>main("Array.from(document.querySelectorAll('[data-tab-type=sftp]'),n=>[n.dataset.tabId,n.getAttribute('aria-label')])");
 async function open(){
   await press("document.querySelector('[data-tab-id=vault]')");
   await press(card,3);await press(text('[role=menuitem]','Open SFTP'));
   await until('files or key challenge',async()=> (await pane()).match(/last-proof\.txt|Confirm.*host key|Add and continue/i));
   if((await pane()).includes("Add and continue")) await press(text("button","Add and continue"));
   await until("server file visible",async()=>(await pane()).includes('last-proof.txt'));
   console.log('connected',await state(),server());
 }
 try{
  if (spec.hold) {
   await press(card,3);
   await press(text('[role=menuitem]','Open SFTP'));
   await until('remote SFTP negotiation or host key',async()=>server().length || (await pane()).match(/Only SFTP|Add and continue/));
   const probe=()=>exec('docker',['exec',spec.container,'sh','-c','test ! -e /tmp/entered-handshake || cat /tmp/entered-handshake']);
   let gatePid;
   await until('SFTP handshake reached the gate',async()=>{
     if((await pane()).includes("Add and continue")) await press(text("button","Add and continue"));
     gatePid=probe(); return /^\d+$/.test(gatePid);
   });
   await press(remote+'.querySelector("button[aria-label=Close]")');
   await until("right tab closed before handshake returned",()=>main('!('+remote+')'));
   exec("docker",["exec",spec.container,"rm","/tmp/hold-handshake"]);
   await until('old SFTP process released',()=>exec("docker",["exec",spec.container,"sh","-c",'test -d "/proc/$1" || echo released',"sh",gatePid])==="released");
   assert.equal(server().length,0);
   await open();
   await until('new OpenSSH process',()=>server().length===1);
   console.log('Closed pending real SFTP handshake, original worker exited, reopened remote file.');
   return;
  }
  if (spec.direct) {
   await press("document.querySelector('[data-tab-id=sftp]')");
   await until('direct entry local before any host request',()=>main('!!('+local+')'));
   const home=require('node:os').homedir();
   const entry=require('node:fs').readdirSync(home).find(n=>!n.startsWith('.'));
   await until('actual local home directory and its file listing',async()=>(await pane()).includes(home) && (!entry || (await pane()).split('\n').includes(entry)));
   console.log('direct initial',await state(),home,entry);
  }
  for(const button of [1,2]){
   await open();
   await until('one real live OpenSSH SFTP process',()=>server().length===1);
   if(button===1) await press(remote+'.querySelector("button[aria-label=Close]")');
   else await press(remote,2);
   await until('last right tab removed',()=>main('!('+remote+')'));
   await until('last SFTP session closed on server',()=>!server().length);
   assert.ok(await main('!!('+local+')'),await state());
   assert.ok(await main("!!document.querySelector('[data-tab-id=sftp]')"));
   console.log('closed last right via button',button,await state(),server(),(await pane()).split('\n').filter(n=>/select.*host|choose.*filesystem/i.test(n)));
  }
  const beforeLeft=(await state())[0][0];
  await press(local+'.querySelector("button[aria-label=Close]")');
  await until("original left gone",async()=>(await state()).every(([id])=>id!==beforeLeft));
  await delay(300); console.log("left after first close",await state());
  if((await state()).length) {
    await press(local,2); await until("second Local leaves both panes empty",async()=>!(await state()).length);
  }
  console.log('both panes empty; pinned SFTP still mounted',await state(),(await pane()).split('\n').filter(n=>/select.*host|choose.*filesystem/i.test(n)));
  await press("document.querySelector('[data-tab-id=sftp]')",2);
  assert.ok(await main("!!document.querySelector('[data-tab-id=sftp]')"));
  console.log('root middle-click preserved pinned SFTP and OS window, closeToTray',spec.tray);
  const emptyButtons="[...document.querySelectorAll('button')].filter(n=>n.innerText.trim()==='Select host' && n.getBoundingClientRect().width)";
  const selectRight=emptyButtons+".at(-1)";
  const selectLeft=emptyButtons+".at(0)";
  const search="document.querySelector('[role=dialog] input')";
  const query=()=>main('('+search+')?.value');
  const openSearch=async(button)=>{
    await press(button);
    await until('host picker focused its input',()=>main('document.activeElement===('+search+')'));
  };
  const typeQuery=async(value)=>{
    xdo('key','ctrl+a');
    xdo('type','--delay','8',value);
    await until('picker received the query',async()=>await query()===value);
  };
  const closeSearch=async()=>{
    xdo('key','Escape');
    await until('Escape closed the picker',()=>main('!('+search+')'));
  };
  await openSearch(selectRight);
  await typeQuery('right picker search');
  await closeSearch();
  await openSearch(selectLeft);
  assert.equal(await query(),'');
  await typeQuery('left picker search');
  await closeSearch();
  await openSearch(selectRight);
  assert.equal(await query(),'right picker search');
  await typeQuery('Only SFTP');
  await until("specific saved host appeared",()=>main("document.querySelector('[role=dialog]')?.innerText.includes('Only SFTP')"));
  await press(text("[role=dialog] span","Only SFTP"));
  await until("right action reconnected to the real file",async()=>await main('!!('+remote+')') && (await pane()).includes("last-proof.txt") && server().length===1);
  const addRight="document.querySelector('[data-sftp-pane-side=right] button:has(> svg.lucide-plus)')";
  await openSearch(addRight);
  assert.equal(await query(),'');
  await typeQuery('add picker search');
  await closeSearch();
  await openSearch(addRight);
  assert.equal(await query(),'add picker search');
  await closeSearch();
  console.log('Reopened pickers focused independent queries and reconnected to the real SSH file.');
  assert.ok(!await main('!!('+local+')'));
  await press(remote+'.querySelector("button[aria-label=Close]")');
  await until("right close released its fresh connection",()=>!server().length);
  if(spec.side){
   const section="document.querySelector('[data-section=terminal-side-panel]')";
   const browse="document.querySelector('[data-section=terminal-sftp-panel]')";
   await press("document.querySelector('[data-tab-id=vault]')");
   const xy=await main('(()=>{let b=('+card+').getBoundingClientRect();return [b.x+b.width/2,b.y+b.height/2]})()');
   xdo("mousemove","--window",xid,...xy.map(Math.floor),"click","--repeat","2","--delay","75","1");
   await until('actual SSH terminal',()=>main("!!document.querySelector('.xterm-helper-textarea')"));
   await until('session auto-opened SFTP or hostkey',async()=>await main('!!('+browse+')')||(await pane()).includes("Add and continue"));
   if((await pane()).includes("Add and continue")) await press(text("button","Add and continue"));
   await until("real sidebar listing",async()=>await main('('+browse+')?.innerText.includes("last-proof.txt")'));
   console.log("sidebar mounted",server());
   await press(section+'.querySelector("button:has(.lucide-x)")');
   await until("sidebar closed",()=>main('!('+section+')'));
   await until("standalone sidebar worker parked",()=>!server().length);
   const term="document.querySelector('.xterm-screen')";
   await press(term);xdo("type","--delay","10","echo side-alive > /tmp/last-sftp-check");xdo("key","Return");
   await until("existing SSH shell accepted input",()=>exec('docker',['exec',spec.container,'sh','-c','test ! -e /tmp/last-sftp-check || cat /tmp/last-sftp-check'])==="side-alive");
   xdo("key","ctrl+backslash");
   await until('reopened sidebar',async()=>await main('('+browse+')?.innerText.includes("last-proof.txt")') && server().length===1);
   console.log("sidebar close preserved its SSH shell; reopen created a new SFTP channel",server());
  }
 }catch(e){console.log('DIAGNOSTIC',await state(),(await pane()).slice(-1200),server());throw e}
};
