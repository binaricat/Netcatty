const assert = require("node:assert/strict");

module.exports = async function jumpPicker(view, until) {
  const chain = ["old-missing","chosen","invalid"];
  const rows = [
    ["target","Destination","ssh"], ["et","Zulu ET","et"], ["invalid","Legacy serial","serial"],
    ["local","Local shell","local"], ["chosen","Selected jump","ssh"], ["mosh","Alpha Mosh","mosh"],
    ["telnet","Telnet server","telnet"], ["ssh","Middle SSH","ssh"], ["legacy","Beta legacy",null]];
  const hosts = rows.map(([id,label,protocol])=>({id,label,...(protocol?{protocol}:{}),
    hostname:id==="legacy"?"localhost":id+".invalid",username:"",tags:[],os:"linux",
    ...(id==="target"?{hostChain:{hostIds:chain}}:{}), ...(id==="chosen"?{group:"Group"}:{})}));
  await until("clean Vault mounted",()=>view("!!document.querySelector('[data-tab-id=vault]')"));
  for(const [key, data] of [["netcatty_hosts_v1",hosts],["netcatty_groups_v1",["Group"]],
                            ["netcatty_group_configs_v1",[{path:"Group",hostChain:{hostIds:chain}}]]]) {
    await view("localStorage.setItem("+JSON.stringify(key)+","+JSON.stringify(JSON.stringify(data))+")");
  }
  await view("localStorage.setItem('netcatty_vault_hosts_view_mode_v1','grid');location.reload();true");
  const el = selector=>"document.querySelector("+JSON.stringify(selector)+")";
  const text = (selector,label)=>"[...document.querySelectorAll("+JSON.stringify(selector)+")].find(e=>e.textContent.trim()==="+JSON.stringify(label)+")";
  const card = text("p","Available Hosts")+"?.parentElement";
  const options = ()=>view("Array.from("+card+"?.querySelectorAll('button') || [], e=>e.querySelector('.font-medium').textContent)");
  const selected = ()=>view("Array.from(document.querySelectorAll('span.font-medium.truncate'),e=>e.textContent).filter(label=>"+JSON.stringify(rows.map(r=>r[1]))+".includes(label))");
  async function click(expr, button="left") {
    const pos = await until("visible " + expr, ()=>view("(()=>{const e="+expr+";if(!e)return;e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();const x=r.x+r.width/2,y=r.y+r.height/2;return r.width&&r.height&&e.contains(document.elementFromPoint(x,y))&&{x,y};})()"));
    await view.send("Input.dispatchMouseEvent",{type:"mouseMoved",...pos});
    for (const type of ["mousePressed","mouseReleased"]) await view.send("Input.dispatchMouseEvent",
      {type,button,buttons:type==="mousePressed"?(button==="right"?2:1):0,clickCount:1,...pos});
  }
  async function open(group) {
    await click(el(group?'[data-group-path=Group]':'[data-host-id=target]'),"right");
    await click(text('[role=menuitem]',group?"Group Settings":"Edit"));
    await click(text("p","Proxy via Hosts")+"?.parentElement?.parentElement?.querySelector('button:last-of-type')");
    await until("actual candidates list",async()=>(await options()).length>0);
  }
  async function closeParent(group) {
    const panel=el('[data-section='+ (group?'group-details-panel':'host-details-panel')+']');
    await until("parent editor closes using its X control", async()=>{
      if(!await view("!!"+panel))return true;
      await click(panel+"?.querySelector('button:has(> svg.lucide-x)')");
      return !await view("!!"+panel);
    });
  }
  const stored = group=>view("JSON.parse(localStorage.getItem("+JSON.stringify(group?"netcatty_group_configs_v1":"netcatty_hosts_v1")+")).find(x=>"+(group?"x.path==='Group'":"x.id==='target'")+").hostChain.hostIds");
  for(const group of [false,true]) {
    const name=group?"group":"host";
    try{
      await open(group);
      const available=(group?["Destination"]:[]).concat(["Zulu ET","Alpha Mosh","Middle SSH","Beta legacy"]);
      assert.deepEqual(await options(),available);
      assert.deepEqual(await selected(),["Selected jump","Legacy serial"]);
      const heights = await view("Array.from("+card+"?.querySelectorAll('button') || [], e=>e.getBoundingClientRect().height)");
      console.log(name,"visible candidate heights",heights);
      await click(card+"?.querySelector('input')");
      await view.send("Input.insertText",{text:"OSh"});
      await until("case-insensitive label search",async()=>(await options()).join()==="Alpha Mosh");
      await click(card+"?.querySelector('button')");
      await until("nonduplicate append",async()=>(await selected()).at(-1)==="Alpha Mosh");
      assert.deepEqual(await stored(group),chain);
      await click(text("button","Save"));
      await until("parent editor restored",()=>view("!!"+el('[data-section='+ (group?'group-details-panel':'host-details-panel')+']')));
      await closeParent(group);
      await until("closed editor",()=>view("!"+el('[data-section='+ (group?'group-details-panel':'host-details-panel')+']')));
      assert.deepEqual(await stored(group),chain);
      await open(group);
      assert.deepEqual(await selected(),["Selected jump","Legacy serial"]);
      assert.deepEqual(await options(),available);
      console.log(name,"offered in actual Vault order",available,"stored after cancel and reopen",await stored(group));
      await click(text("button","Save"));
      await closeParent(group);
    } catch(error) {console.error(name,(await view("document.body.innerText")).slice(-2800));throw error;}
  }
};
