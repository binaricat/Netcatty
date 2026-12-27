const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {clipboard} = require("electron");

module.exports = async ({web, read, until, dir, sessions}) => {
  const clipboardPermissions = new Set(["clipboard-read", "clipboard-sanitized-write"]);
  web.session.setPermissionRequestHandler((contents, permission, answer) =>
    answer(contents===web && clipboardPermissions.has(permission)));
  web.session.setPermissionCheckHandler((contents, permission) =>
    contents===web && clipboardPermissions.has(permission));
  await until("connected Bash", () => [...sessions.values()].some(session => session.pty));
  await until("painted xterm", () => read('window.activeXTerm?.cols > 20 && document.querySelector(".xterm-screen")'));
  const custom = {
    "select-all":{pc:"F5"}, copy:{pc:"F6",extra:[{pc:"Ctrl + C"}]}, paste:{pc:"F7"},
    "paste-selection":{pc:"Ctrl + Alt + Shift + PageDown"},
    "clear-buffer":{pc:"Disabled",extra:[{pc:"F8"}]},
    "search-terminal":{pc:"Ctrl + Shift + E"}, "split-horizontal":{pc:"F9"},
    "close-session":{pc:"F10"},
  };
  async function key(name, code, mods = 0) {
    for(const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent", {
      type, key:name, code:name, windowsVirtualKeyCode:code, modifiers:mods,
    });
  }
  const x = "window.activeXTerm";
  const buffer = () => read(`(()=>{const b=${x}.buffer.active;return Array.from({length:b.length},(_,i)=>b.getLine(i).translateToString(true)).join("\\n")})()`);
  async function command(text) {
    await read(x+".focus()");
    await web.debugger.sendCommand("Input.insertText",{text});
    await key("Enter",13);
  }
  async function menu() {
    const point = await read('(()=>{const b=document.querySelector(".xterm-screen").getBoundingClientRect();return {x:b.x+45,y:b.y+50}})()');
    for(const type of ["mousePressed","mouseReleased"]) await web.debugger.sendCommand("Input.dispatchMouseEvent", {...point,type,button:"right",clickCount:1});
    const hints = await until("shortcut rows", () => read(`(() => {
      const menu=document.querySelector('[role="menu"][data-state="open"]');
      if (!menu) return;
      return [...menu.querySelectorAll('[role="menuitem"]')].map(row => {
        const hint = row.querySelector('[data-slot="context-menu-shortcut"],span.ml-auto');
        return [row.textContent.slice(0, hint ? -hint.textContent.length : undefined),hint?.textContent ?? null];
      });
    })()`));
    await key("Escape",27);
    await until("menu gone", () => read('!document.querySelector(\'[role="menu"][data-state="open"]\')'));
    return hints;
  }
  await read("window.menuVariant("+JSON.stringify({scheme:"pc",pane:false,custom})+")");
  await until("custom props committed",()=>read('document.querySelector("section").dataset.menuScheme==="pc:false"'));
  const hints=await menu(); console.log("Resolved custom PC chords",hints);
  assert(hints.some(([label,h])=>label.startsWith("Copy") && h==="F6"));
  assert(hints.some(([label,h])=>label.toLowerCase().includes("clear") && h==="F8"));
  assert(hints.some(([label,h])=>label.toLowerCase().includes("split") && h===null));
  await command("printf 'KEY%s\\n' 'CANVASMARK'");
  await until("real Bash evidence",async()=>(await buffer()).includes("KEYCANVASMARK"));
  await clipboard.writeText("before-copy");
  await key("F5",116); await key("F6",117);
  await until("real clipboard",async()=>(await clipboard.readText()).includes("KEYCANVASMARK"));
  await read(x+".clearSelection()");
  const pasted = path.join(dir,"custom-paste");
  await clipboard.writeText("printf arrived > '"+pasted+"'");
  await key("F7",118);
  await until("Bash received async clipboard text",async()=>(await buffer()).includes("custom-paste"));
  await key("Enter",13);
  await until("F7 sent clipboard into PTY",()=>fs.existsSync(pasted) && fs.readFileSync(pasted,"utf8")==="arrived");
  const childfile=path.join(dir,"interrupt-child");
  await command("sh -c 'echo $$ > "+childfile+"; exec sleep 20'");
  const childPid=await until("foreground child PID",()=>fs.existsSync(childfile) && fs.readFileSync(childfile,"utf8").trim());
  await key("F6",117);
  assert(fs.existsSync("/proc/"+childPid));
  for (const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent", {
    type, key:"c", code:"KeyC", windowsVirtualKeyCode:67, modifiers:2,
  });
  await until("configured unselected Ctrl+C still interrupts only the foreground program",()=>!fs.existsSync("/proc/"+childPid));
  await key("F8",119);
  await until("F8 actually clears output",async()=>!(await buffer()).includes("KEYCANVASMARK"));
  await key("E",69,2|8);
  await until("Search owns focus after claiming the split-down default", ()=>read('document.activeElement?.placeholder==="Search..."'));
  await key("Escape", 27);
  await read("window.menuVariant("+JSON.stringify({scheme:"disabled",pane:false,custom})+")");
  await until("disabled scheme committed",()=>read('document.querySelector("section").dataset.menuScheme==="disabled:false"'));
  const disabled = await menu();
  assert(disabled.every(([,hint]) => hint===null), disabled);
  const raw = path.join(dir,"raw-probe.py"), ready=path.join(dir,"raw.ready"), result=path.join(dir,"raw.bytes");
  fs.writeFileSync(raw,[
    "import os,select,sys,termios,tty",
    "from pathlib import Path",
    "saved=termios.tcgetattr(0)",
    "try:",
    " tty.setraw(0); Path(sys.argv[1]).touch()",
    " data=b''",
    " while not data.endswith(b'z') and select.select([0],[],[],5)[0]: data+=os.read(0,32)",
    " Path(sys.argv[2]).write_bytes(data)",
    "finally: termios.tcsetattr(0,termios.TCSANOW,saved)",
  ].join("\n"));
  await command("python3 '"+raw+"' '"+ready+"' '"+result+"'");
  await until("raw foreground process ready",()=>fs.existsSync(ready));
  await web.debugger.sendCommand("Input.insertText",{text:"g"});
  for (const mods of [2|8,2]) {
    for (const name of ["D","E","K","A","I","G"]) {
      for (const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent", {
        type, key:mods===2 ? name.toLowerCase() : name, code:"Key"+name,
        windowsVirtualKeyCode:name.charCodeAt(0), modifiers:mods,
      });
    }
    await web.debugger.sendCommand("Input.insertText",{text:mods===2 ? "z" : "h"});
  }
  await until("disabled chord sequence finished in real PTY",()=>fs.existsSync(result));
  const bytes = fs.readFileSync(result);
  console.log("Disabled terminal and workspace chords, raw bytes", bytes.toString("hex"));
  assert.equal(bytes.toString("hex"), "676804050b0109077a");
  console.log("Bash selection, actual clipboard, consumed search chord, and terminal clear verified");
};
