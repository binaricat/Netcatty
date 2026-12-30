/** Run with the Electron checkout as the first argument after its normal frontend build. */
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createRequire } = require("node:module");
const { execFileSync } = require("node:child_process");

async function measure() {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const el = selector => document.querySelector(selector);
  const result = [];
  for (const width of [760, 236]) {
    el("#root").style.width = width + "px";
    await wait(120);
    const bar = el('[data-section="terminal-compose-bar"]');
    const offset = bar.getBoundingClientRect();
    const rect = node => {
      const b = node.getBoundingClientRect();
      return [b.x - offset.x, b.y - offset.y, b.width, b.height];
    };
    const input = el("textarea");
    const directory = el('[aria-label="Context Chips"] button');
    const manager = el("[data-compose-top-bar]").lastElementChild;
    const close = input.nextElementSibling;
    const sample = {
      width, bar: rect(bar), input: rect(input), radio: rect(el("[data-compose-send-target]")),
      close: rect(close), closeIcon: rect(close.querySelector("svg")), managerButton: rect(manager),
      plus: rect(manager.querySelector("svg")), directory: rect(directory),
      lineHeight: getComputedStyle(input).lineHeight,
      radii: [close, manager, directory].map(n => getComputedStyle(n).borderRadius),
    };
    input.value = "first\nsecond\nthird";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(20);
    sample.multiline = rect(input);
    for (const [name, trigger] of [["managerMenu", manager], ["directoryMenu", directory]]) {
      trigger.click();
      await wait(240);
      const card = el('[data-radix-popper-content-wrapper] [role="dialog"]');
      if (!card) throw Error(name + " did not open");
      sample[name] = rect(card);
      trigger.click();
      await wait(240);
      if (el('[data-radix-popper-content-wrapper] [role="dialog"]')) throw Error(name + " did not close");
    }
    result.push(sample);
  }
  window.installGeometryRepository();
  const deadline=Date.now()+2000;
  while (!el("[data-compose-git-branch]") && Date.now()<deadline) await wait(20);
  const branch=el("[data-compose-git-branch]");
  if(!branch) throw Error("branch button is missing");
  branch.click();
  await wait(240);
  const picker=el('[data-radix-popper-content-wrapper] [role="dialog"]');
  if(!picker || !picker.textContent.includes("main")) throw Error("branch list did not open");
  result[1].branchWidth=picker.getBoundingClientRect().width;
  result[1].branchSearchHeight=picker.querySelector("input").parentElement.getBoundingClientRect().height;
  branch.click(); await wait(240);
  if(el('[data-radix-popper-content-wrapper] [role="dialog"]')) throw Error("branch list did not close");
  return result;
}

async function checkPickerFocus(web) {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const js = source => web.executeJavaScript(source);
  const send = (method, params) => web.debugger.sendCommand(method, params);
  const press = async (key, code, keyCode, modifiers = 0) => {
    for (const type of ["keyDown", "keyUp"]) {
      // Chromium uses the character on keyDown for a button's default activation.
      const text = type === "keyDown" ? (key === "Enter" ? "\r" : key === " " ? " " : "") : "";
      await send("Input.dispatchKeyEvent", { type, key, code, text, modifiers, windowsVirtualKeyCode: keyCode });
    }
    await wait(200);
  };
  const click = async selector => {
    const [x, y] = await js(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();
      return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    for (const type of ["mousePressed", "mouseReleased"]) {
      await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
    }
    await wait(200);
  };
  const active = () => js("document.activeElement.tagName");
  const dialog = '[data-radix-popper-content-wrapper] [role="dialog"]';
  const draft = Array.from({length:24}, (_, i) => "command-" + i).join("\n");
  web.debugger.attach("1.3");
  try {
    await send("Emulation.setFocusEmulationEnabled",{enabled:true});
    await js(`document.querySelector('textarea').focus()`);
    await send("Input.insertText",{text:draft});
    const baseline = await js(`(() => {const t=document.querySelector('textarea'); t.focus();
      t.setSelectionRange(43,76,'backward');t.scrollTop=80;return [t.selectionStart,t.selectionEnd,t.selectionDirection,t.scrollTop];})()`);
    await js(`(() => {const b=document.createElement('button'); b.id='outside'; b.textContent='Outside';
      b.style='position:absolute;top:5px;left:5px'; document.body.appendChild(b);})()`);
    const directory = '[aria-label="Context Chips"] button';
    const branch = '[data-compose-git-branch]';
    const focused = selector => js(`document.activeElement === document.querySelector(${JSON.stringify(selector)})`);
    await js(`document.querySelector(${JSON.stringify(directory)}).focus()`);
    await press('Tab', 'Tab', 9);
    if (!await focused(branch)) throw Error("Tab from directory must reach branch");
    await press('Tab', 'Tab', 9, 8);
    if (!await focused(directory)) throw Error("Shift+Tab from branch must reach directory");
    const observed = [];
    for (const selector of [directory, branch]) {
      for (const [key, code, keyCode] of [['Enter','Enter',13],[' ','Space',32]]) {
        await js(`document.querySelector(${JSON.stringify(selector)}).focus()`);
        await press(key, code, keyCode);
        if (await active() !== 'INPUT' || !await js(`!!document.querySelector(${JSON.stringify(dialog)})`))
          throw Error("picker keyboard open " + selector + " " + code + " " + await js("JSON.stringify([document.activeElement.outerHTML.slice(0,450),document.hasFocus(),Array.from(document.querySelectorAll('[role=dialog]')).map(i=>i.innerText)])"));
        await press('Escape','Escape',27);
        const after=await js(`(() => {const t=document.querySelector('textarea');return [t.selectionStart,t.selectionEnd,t.selectionDirection,t.scrollTop];})()`);
        if (await active() !== 'TEXTAREA' || JSON.stringify(after)!==JSON.stringify(baseline))
          throw Error("picker Escape affected draft: "+JSON.stringify({baseline,after,active:await active()}));
      }
      await click(selector); await click('#outside');
      if (!await js("document.activeElement.id === 'outside'")) throw Error("outside click lost focus");
      await click(selector); await click(selector);
      if (await js(`!!document.querySelector(${JSON.stringify(dialog)})`)) throw Error("trigger failed to close");
      if (!await focused(selector)) throw Error("second click must keep focus on the trigger");
      observed.push({selector,afterSecondClick:await active(),triggerIsFocused:true,baseline});
    }
    return observed;
  } finally {
    web.debugger.detach();
  }
}

const original = fs.realpathSync(process.argv[2] || "../netcatty");
const load = createRequire(path.join(original, "package.json"));
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-compose-geometry-"));
try {
  const assets = path.join(original, "dist/assets");
  const index = fs.readFileSync(path.join(original, "index.html"), "utf8");
  const appStyles = fs.readdirSync(assets).find(n => /^index-.*\.css$/.test(n));
  fs.symlinkSync(assets, path.join(dir, "assets"), "dir");
  fs.writeFileSync(path.join(dir, "app.css"), fs.readFileSync(path.join(assets, appStyles), "utf8").replaceAll("/assets/", "./assets/"));
  load("esbuild").buildSync({
    stdin: {
      resolveDir: original, loader: "tsx", contents: `
        import React from 'react';
        import { createRoot } from 'react-dom/client';
        import { I18nProvider } from './application/i18n/I18nProvider';
        import { TooltipProvider } from './components/ui/tooltip';
        import { TerminalComposeBar } from './components/terminal/TerminalComposeBar';
        import { createTerminalDirectoryController } from './application/state/terminalDirectoryController';
        import { registerTerminalDirectory } from './application/state/terminalDirectoryRegistry';
        import { terminalCwdStore } from './application/state/terminalCwdStore';
        window.installGeometryRepository = () => {
          const id="isolated-geometry", root="/sample";
          const head={kind:"branch",name:"main",worktreeRoot:root};
          window.netcatty={readLocalSessionGitHead:async()=>head,
            listLocalSessionGitBranches:async()=>({kind:"branches",head,branches:["main","topic"]}),
            readLocalSessionGitChanges:async()=>({kind:"summary",files:0,additions:0,deletions:0})};
          registerTerminalDirectory(id,createTerminalDirectoryController({
            sessionId:id,localPosixSessionId:"sample",isCurrent:()=>true,isReady:()=>true,
            io:{cwd:async()=>root,list:async()=>({entries:[],home:null}),realpath:async p=>p,
                write:()=>{throw Error("layout check must not write to a terminal");}},
            publish:cwd=>terminalCwdStore.setCwd(id,cwd,"backend-strict")
          }));
          terminalCwdStore.setCwd(id,root,"osc7");
        };
        createRoot(document.getElementById('root')).render(<I18nProvider locale="en"><TooltipProvider>
          <TerminalComposeBar sessionId="isolated-geometry" onSend={() => true} onClose={() => {}}
            onToggleComposeSendTarget={() => {}} />
        </TooltipProvider></I18nProvider>);
      `,
    }, jsx: "automatic", bundle: true, logLevel: "silent", outfile: path.join(dir, "bundle.js"),
  });
  const inline = index.match(/<style>[\s\S]*?<\/style>/)[0];
  fs.writeFileSync(path.join(dir, "index.html"), `<!DOCTYPE html>${inline}<link rel="stylesheet" href="app.css">
    <div id="root" style="position:absolute;left:16px;bottom:12px"></div><script src="bundle.js"></script>`);
  fs.writeFileSync(path.join(dir, "main.cjs"), `
    const {app, BrowserWindow} = require('electron');
    app.setPath('userData', __dirname + '/profile');
    app.commandLine.appendSwitch('disable-background-networking');
    app.whenReady().then(async () => {
      app.dock?.hide();
      const win = new BrowserWindow({width:800,height:600,show:false,webPreferences:{sandbox:true,backgroundThrottling:false}});
      await win.loadFile(__dirname + '/index.html');
      const samples=await win.webContents.executeJavaScript(${JSON.stringify("(" + measure.toString() + ")()")});
      samples[1].pickerFocus=await (${checkPickerFocus.toString()})(win.webContents);
      console.log(JSON.stringify(samples));
      app.exit(0);
    }).catch(error => { console.error(error); app.exit(1); });
  `);
  const output = execFileSync(load("electron"), [path.join(dir, "main.cjs")], { encoding: "utf8", timeout: 30000 });
  const samples = JSON.parse(output.trim());
  for (const s of samples) {
    assert.deepEqual(s.multiline, s.input);
    assert.deepEqual(s.input, [32, 43, s.width - 74, 69]);
    assert.deepEqual(s.radii, ["8.4px", "4px", "4px"]);
    assert.equal(s.lineHeight, "19.5px");
    assert.equal(s.managerMenu[2], 288);
    assert.equal(s.directoryMenu[2], 360);
  }
  console.log(JSON.stringify(samples, null, 2));
} finally {
  fs.rmSync(dir, {recursive:true, force:true});
}
