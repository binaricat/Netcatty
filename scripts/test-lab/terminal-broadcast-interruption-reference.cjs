// Physical input and changing membership during an acknowledged batch.
// The parent runner supplies seven live Bash PTYs and a complete production renderer.
const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, until, ids, received, identity, paste, click, tab, inPane, buttonText}) => {
  const initial = Object.fromEntries(ids.map(id => [id, identity(id)]));
  for (const record of Object.values(initial)) assert.match(record,/^\d+ \/dev\/pts\/\d+\n$/);
  async function clickTab(id, button) {
    const selector = tab(id);
    await main(`${selector}?.scrollIntoView({block:"nearest",inline:"nearest"})`);
    await click(selector,button);
  }
  async function begin(prefix) {
    await clickTab("origin");
    const lines = Array.from({length: 18}, (_,i) => prefix + String(i).padStart(2,"0"));
    await paste("origin", lines.join("\n"), "context", "Send line by line");
    await until("both PTYs consumed at least two lines", () =>
      ["origin","orphan"].every(id => received(id).includes(lines[1])));
    return lines;
  }
  function counts(id, lines) {
    return lines.map(line => received(id).split(line).length - 1);
  }
  function emptyBystanders(lines, ordinary = ["origin","orphan"]) {
    for(const id of ids.filter(x => !ordinary.includes(x)))
      assert.deepEqual(counts(id,lines), lines.map(() => 0),id);
  }
  async function typeKey(id, key, tabId=id) {
    await clickTab(tabId);
    await click(inPane(id,".xterm-screen"));
    await until("keyboard focus in live " + id, () => main(`document.activeElement.closest('[data-session-id]')?.dataset.sessionId === ${JSON.stringify(id)}`));
    for(const type of ["keyDown","keyUp"]) {
      await main.send("Input.dispatchKeyEvent",{
        type, key, code: "Key" + key.toUpperCase(), windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0),
        ...(type === "keyDown" ? {text:key, unmodifiedText:key} : {}),
      });
    }
  }
  const hasThird = await main(`Boolean(${tab("fourth")})`);
  const ordinary = hasThird ? ["origin","orphan","fourth"] : ["origin","orphan"];
  for(const [id, key] of [["origin","x"],["orphan","z"]]) {
    const lines = await begin(id === "origin" ? "SOURCE" : "PEER");
    const offsets=Object.fromEntries(ids.map(s=>[s,received(s).length]));
    await typeKey(id,key);
    await until("manual keystroke seen at both ordinary PTYs", () =>
      ordinary.every(s=>received(s).slice(offsets[s]).includes(key)));
    // Wait longer than the remaining 250 ms per line before asserting the last received line.
    await delay(lines.length * 250 + 300);
    for(const s of ordinary) {
      const got=counts(s,lines);
      const delivered=got.filter(n=>n===1).length;
      assert(delivered>=2 && delivered<lines.length,JSON.stringify({s,got}));
      assert.deepEqual(got,lines.map((_,i)=>Number(i<delivered)),s);
      const bytes=received(s).slice(offsets[s]);
      assert.equal(bytes.split(key).length-1,1,JSON.stringify({s,bytes}));
      assert.equal(bytes.slice(bytes.indexOf(key)+1), "", s + " received lines after the physical key");
      console.log("manual",id,"->",s,"last",lines[delivered-1],"of",lines.at(-1),"manual byte",key);
    }
    emptyBystanders(lines, ordinary);
  }

  async function convertOrphan() {
    const tabs = () => main("Array.from(document.querySelectorAll('[data-tab-id]'),e=>e.dataset.tabId)");
    const previous = await tabs();
    await clickTab("orphan","right");
    await click(buttonText('[role="menuitem"]',"Convert to Workspace"));
    return await until("new explicit single-pane workspace",async () => {
      const current=await tabs();
      return !current.includes("orphan") && current.find(t=>!previous.includes(t));
    });
  }
  async function detach(ws) {
    await clickTab(ws,"right");
    await click(buttonText('[role="menuitem"]',"Detach orphan"));
    await until("same orphan tab restored", () => main(`Boolean(${tab("orphan")})`));
  }
  // The release resets its global toggle as soon as fewer than two ordinary sessions remain.
  if (!hasThird) {
    const lines = await begin("LASTPAIR");
    const ws = await convertOrphan();
    await until("source advances outside previous scope", () => received("origin").includes(lines[5]));
    await detach(ws);
    await clickTab("origin");
    const enable = inPane("origin", 'button[aria-label="Enable Broadcast Mode"]');
    await until("global toggle reset upon losing last peer", () => main(`Boolean(${enable})`));
    assert(!received("origin").includes(lines.at(-1)), "return must precede tail writes");
    await until("source finishes independent of reset switch",()=>received("origin").includes(lines.at(-1)));
    assert.equal(counts("orphan",lines).at(-1),0);
    await click(enable);
    console.log("last eligible peer moved away and back", "switch reset", "receiver",counts("orphan",lines).join(""));
    await clickTab("groupB","right");
    await click(buttonText('[role="menuitem"]',"Detach fourth"));
    await until("third ordinary tab", () => main(`Boolean(${tab("fourth")})`));
  }
  for(const typed of [false,true]) {
    const lines=await begin(typed ? "TAKEOVER" : "REJOIN");
    const ws=await convertOrphan();
    const outside=counts("origin",lines).filter(n=>n===1).length;
    const offsets = Object.fromEntries(ids.map(id => [id, received(id).length]));
    if(typed) {
      await typeKey("orphan","q",ws);
      await until("isolated user input reached Bash",()=>received("orphan").slice(offsets.orphan).includes("q"));
    }
    assert(outside + 4 < lines.length, "conversion took too long to observe a scope change");
    await until("four more lines while peer is in workspace",()=>received("origin").includes(lines[outside+3]));
    await detach(ws);
    const atReturn = counts("origin",lines).filter(n=>n===1).length;
    assert(atReturn < lines.length-2, "return must precede tail writes");
    await until("source finishes paced operation",()=>received("origin").includes(lines.at(-1)));
    await delay(350);
    assert.deepEqual(counts("origin",lines),lines.map(()=>1));
    for (const id of ids) assert.equal(identity(id),initial[id],"same Bash PID and device for "+id);
    const peer=counts("orphan",lines);
    console.log("scope",typed,"entered after",outside,"returned after",atReturn,"orphan",peer.join(""),"fourth",counts("fourth",lines).join(""));
    assert.deepEqual(counts("fourth",lines),lines.map(()=>1),"third ordinary stays in scope");
    assert.deepEqual(peer.slice(0,2),[1,1]);
    assert(peer.slice(outside,outside+4).some(x=>x===0),"original receiver must miss lines outside scope");
    assert(peer.every(n=>n===0||n===1), "peer cannot receive duplicate lines");
    assert.equal(peer.at(-1),typed ? 0 : 1,"eligibility after re-entry");
    if(typed) {
      assert(peer.slice(peer.indexOf(0)).every(x=>x===0),"manually cancelled receiver cannot rejoin this batch");
      for(const id of ids) assert.equal(received(id).slice(offsets[id]).split("q").length-1, id==="orphan"?1:0,id);
    }
    console.log(typed ? "same PTY typed while away" : "same PTY away and back", "sender last",lines.at(-1),"receiver indices",peer.map((n,i)=>n?i:null).filter(i=>i!==null));
    emptyBystanders(lines, ["origin","orphan","fourth"]);
  }
};
