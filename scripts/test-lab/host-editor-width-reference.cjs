const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function checkWidths({main, first, second, click, query, until, tree, xdo, leftXid, mainXid}) {
  const panel = '[data-section="local-shell-host-details-panel"]';
  const item = (label) => "[...document.querySelectorAll('[role=menuitem]')].find(e=>e.textContent.trim()===" + JSON.stringify(label) + ")";
  const editor = async (v,id) => {
    await click(v,query(tree+" [data-host-id="+id+"]"),"right");
    await click(v,item("Edit host"));
    await until("real local host editor open",()=>v(query(panel)+"?.getBoundingClientRect().width>100"));
  };
  const sections = {red:"local-shell-host-details-panel",serial:"serial-host-details-panel",ssh:"host-details-panel",group:"group-details-panel"};
  async function checkWidth(view, id, expected, vault) {
    const section = '[data-section="'+sections[id]+'"]';
    const target = id==="group"?'[data-group-path="A-only"]':(vault?'[data-section="vault-view"] ':tree+" ")+'[data-host-id="'+id+'"]';
    await click(view,query(target),"right");
    const action = id==="group"?"Group Settings":vault?"Edit":"Edit host";
    await click(view,item(action));
    await until(section+" editor width "+expected,()=>view("Math.abs("+query(section)+"?.getBoundingClientRect().width-"+expected+")<0.5"));
    console.log(vault?"Vault":"work surface",id,await view(query(section)+".getBoundingClientRect().width"));
  }
  for(const [id,width] of [["serial",380],["ssh",420],["red",380]])await checkWidth(first,id,width,false);
  for(const [id,width] of [["group",420],["ssh",420],["serial",380],["red",380]])await checkWidth(main,id,width,true);
  await editor(second,"blue");
  const w = async () => [await first(query(panel)+".getBoundingClientRect().width"),await second(query(panel)+".getBoundingClientRect().width")];
  const storedWidth = () => second("localStorage.getItem('netcatty_vault_host_panel_width_v1')");
  await delay(450);
  const previous = await w(), saved = await storedWidth();
  const handle = await second("(()=>{const r="+query(panel+' [role=separator]')+".getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()");
  await second.send("Input.dispatchMouseEvent",{type:"mousePressed",...handle,button:"left",buttons:1,clickCount:1});
  await second.send("Input.dispatchMouseEvent",{type:"mouseMoved",x:handle.x-60,y:handle.y,buttons:1});
  await until("preview in the right editor",async()=>Math.abs((await w())[1]-previous[1]-60)<1);
  assert.equal((await w())[0],previous[0]);assert.equal(await storedWidth(),saved);
  await second.send("Input.dispatchMouseEvent",{type:"mouseReleased",x:handle.x-60,y:handle.y,button:"left",buttons:0,clickCount:1});
  await until("storage width persisted",async()=>Math.abs(Number(await storedWidth())-previous[1]-60)<1);
  await delay(350);
  console.log("Mounted editor widths before and after right release",previous,await w(),"stored",await storedWidth());
  assert.equal((await w())[0],previous[0]);
  const closeButton = "[..."+query(panel)+".querySelectorAll('button')].find(e=>e.textContent.trim()==='Cancel')";
  await first.send("Page.bringToFront", {});
  xdo("windowraise",leftXid,"windowfocus","--sync",leftXid);
  await until("left editor unmounted", async () => {
    if (await first(query(panel)+"===null")) return true;
    const point = await first("(()=>{const b="+closeButton+";if(!b)return null;const r=b.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2].map(Math.round)})()");
    if (point) xdo("mousemove", "--window", leftXid, ...point, "click", 1);
    await delay(220);
    return first(query(panel)+"===null");
  });
  await editor(first,"red");
  await until("remounted editor sees persisted width",async()=>Math.abs((await w())[0]-previous[1]-60)<1);
  console.log("After left editor remount",await w());

  const inlinePanel = '[data-section="host-details-panel"]';
  await checkWidth(main, "ssh", 440, true);
  const size = await main("({width:innerWidth,height:innerHeight})");
  const inlineWidth = () => main(query(inlinePanel) + ".getBoundingClientRect().width");
  const mountedWidth = () => main("Number(localStorage.getItem('netcatty_vault_host_panel_width_v1'))");
  async function dragInline(delta, backToOrigin) {
    const handle = await main("(()=>{const r="+query(inlinePanel+' [role=separator]')+".getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()");
    await main.send("Input.dispatchMouseEvent", {type:"mousePressed", ...handle, button:"left", buttons:1, clickCount:1});
    await main.send("Input.dispatchMouseEvent", {type:"mouseMoved", x:handle.x-delta, y:handle.y, buttons:1});
    await main.send("Input.dispatchMouseEvent", {type:"mouseReleased", x:backToOrigin ? handle.x : handle.x-delta, y:handle.y, button:"left", clickCount:1});
  }
  await dragInline(160, false);
  await until("wide Vault preference stored", async () => await mountedWidth() === 600);
  xdo("windowsize", "--sync", mainXid, 960, 740);
  await until("narrow Vault surface", () => main("innerWidth === 960"));
  const surfaceWidth = await main(query('[data-section="vault-surface"]')+".clientWidth");
  const capped = surfaceWidth - 252;
  await until("narrow Vault preserves one padded host card", async () => Math.abs(await inlineWidth() - capped) < 1);
  assert.equal(await mountedWidth(), 600);
  await dragInline(42, true);
  assert.equal(await mountedWidth(), 600);
  xdo("windowsize", "--sync", mainXid, size.width, size.height);
  await until("wide window restores chosen editor width", async () => await inlineWidth() === 600);
  console.log("Narrow Vault cap", capped, "and restored preference", await inlineWidth());
};
