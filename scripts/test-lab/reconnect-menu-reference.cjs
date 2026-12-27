// Used by remote-copy-reference.cjs --reconnect-state with the normal SSH bridge.
const assert = require("node:assert/strict");
const delay = ms => new Promise(resolve => setTimeout(resolve,ms));
module.exports = async function({listen,makeWindow,click,until,requests,channels}) {
  const attempts = [];
  const port = await listen("ssh",attempts);
  const win = await makeWindow(new URLSearchParams({protocol:"ssh",ports:JSON.stringify([port,port])}));
  const read = expression => win.webContents.executeJavaScript(expression);
  const id = await read("window.setup.open()");
  const tab = 'document.querySelector(\'[data-tab-id="'+id+'"]\')';
  const row = name => `[...document.querySelectorAll('[role="menuitem"]')].find(e=>e.textContent.trim()===${JSON.stringify(name)})`;
  const menu = "document.querySelector('[role=menu]')";
  const status = 'window.model.sessions.find(s=>s.id==='+JSON.stringify(id)+').status';
  const active = 'window.setup.reconnectActive('+JSON.stringify(id)+')';
  async function states(reconnect,move) {
    await until("Reconnect="+reconnect+", Move="+move,()=>read(`(()=>{
      const r=${row("Reconnect")}, m=${row("Move Tab to New Window")};
      return !!r && !!m && !r.hasAttribute('data-disabled')===${reconnect}
        && !m.hasAttribute('data-disabled')===${move};
    })()`));
  }
  async function keepOpen() {
    await click(win,tab,"right");
    await until("open menu",()=>read(menu+"!==null"));
    await read("window.firstReconnectMenu="+menu+";void 0");
  }
  async function stillOpen() {assert(await read("window.firstReconnectMenu==="+menu));}
  async function waitAttempt(n) {await until("held SSH password handshake "+n,()=>attempts.length===n);}
  async function current(name) {await until("session "+name,()=>read(status+"==="+JSON.stringify(name)));}
  async function key(keyCode) {
    win.webContents.sendInputEvent({type:"keyDown",keyCode});
    win.webContents.sendInputEvent({type:"keyUp",keyCode});
  }
  async function gridMenu(expectReconnect) {
    await click(win,`document.querySelector(".xterm-screen")`,"right");
    await until("terminal grid menu",()=>read(
      `[...document.querySelectorAll('[role="menuitem"]')].some(e=>e.textContent.trim().startsWith("Paste"))`));
    assert.equal(await read("Boolean("+row("Reconnect")+")"),expectReconnect);
    await key("Escape");
  }
  try {
    await waitAttempt(1);
    await keepOpen(); await states(false,false);
    await click(win,row("Reconnect"),"left");
    await stillOpen(); assert.equal(attempts.length,1);
    attempts[0].accept();
    await current("connected"); await states(true,true); await stillOpen();
    await click(win,row("Reconnect"),"left"); await waitAttempt(2);
    await keepOpen(); await states(false,false);
    assert.equal(await read(active),true);
    assert.equal(await read('window.setup.reconnect('+JSON.stringify(id)+')'),false);
    await click(win,row("Reconnect"),"left"); await stillOpen();
    attempts[1].drop();
    await current("disconnected"); await states(true,false); await stillOpen();
    console.log("SSH opened menu updated from connecting to connected and from manual reconnect to failed; disabled click and duplicate request kept one handshake");
    await key("Escape");
    const retryButton = 'document.querySelector(\'button[aria-label="Reconnect"]\')';
    assert(await read(retryButton+" && !"+retryButton+".disabled"));
    await click(win,retryButton,"left");
    await waitAttempt(3);
    assert(await read(retryButton+".disabled"));
    await click(win,retryButton,"left");
    await delay(120); assert.equal(attempts.length,3);
    await keepOpen(); await states(false,false);
    attempts[2].accept();
    await current("connected"); await states(true,true); await stillOpen();
    const activeChannels = channels.length;
    attempts[2].client._sock.destroy(); // cause actual unexpected loss of the established socket
    await current("connecting"); await states(false,false); await stillOpen();
    await waitAttempt(4);
    assert.equal(await read(active),false); // automatic attempt uses session.status, not the manual flag
    await states(false,false);
    attempts[3].accept(); await current("connected"); await states(true,true); await stillOpen();
    assert.equal(channels.length,activeChannels+1);
    console.log("After socket loss the open menu disabled during the five-second retry interval and real automatic handshake, then reenabled after the new SSH shell opened.");
    await key("Escape");
    await gridMenu(false);
    await click(win,`document.querySelector('button[aria-label="Disconnect"]')`,"left");
    await current("disconnected");
    await gridMenu(true);
    await click(win,`document.querySelector(".xterm-screen")`,"left");
    await key("Return"); await waitAttempt(5);
    await key("Return"); await delay(120); assert.equal(attempts.length,5);
    attempts[4].accept(); await current("connected");
    console.log("Physical status-bar reconnect, disabled repeat click, manual disconnect and plain Enter retry each produced the expected SSH connection count.");
  } finally {win.destroy();}
};
