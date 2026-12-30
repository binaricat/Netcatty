// Mount the production Catty panel, store and maintenance host in a real Electron window.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createRequire } = require('node:module');
const { execFileSync } = require('node:child_process');

async function build() {
  const source = path.resolve(process.argv[2] || '../netcatty');
  const load = createRequire(path.join(source, 'package.json'));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'netcatty-chat-anchor-'));
  try {
    const fixture = fs.readFileSync(path.join(__dirname, 'fixtures/workspace-chat-anchor-reference.jsx'), 'utf8');
    await load('esbuild').build({
      absWorkingDir: source, stdin: {contents: fixture, resolveDir: source, loader: 'jsx'},
      jsx: 'automatic', bundle: true, format: 'esm', logLevel: 'error',
      plugins: [{name:'unused-terminal-view', setup(build) {
        build.onResolve({filter:/^\.\.\/Terminal$/}, args => args.importer.endsWith('/TerminalLayerSupport.tsx')
          ? {path:'terminal', namespace:'unused-view'} : undefined);
        build.onLoad({filter:/.*/, namespace:'unused-view'}, () => ({contents:'export default function Terminal(){return null}'}));
      }}],
      define: {'process.env.NODE_ENV': '"production"'},
      loader: {'.svg':'dataurl', '.png':'dataurl', '.wasm':'dataurl', '.woff2':'dataurl', '.ttf':'dataurl'},
      outfile: path.join(dir, 'bundle.js'),
    });
    fs.writeFileSync(path.join(dir, 'index.html'), '<!doctype html><meta charset="utf-8"><div id="root"></div><script type="module" src="bundle.js"></script>');
    execFileSync(load('electron'), [__filename, dir], {stdio:'inherit', timeout:50000});
  } finally { fs.rmSync(dir, {recursive:true, force:true}); }
}

async function testWindow() {
  const {app, BrowserWindow} = require('electron');
  const dir = process.argv[2];
  app.setPath('userData', path.join(dir, 'profile'));
  await app.whenReady();
  const win = new BrowserWindow({width:1200,height:900});
  const web = win.webContents;
  web.on('console-message', (_event, level, message) => { if (level >= 2) console.log(message); });
  const read = expr => web.executeJavaScript(expr);
  const until = async expr => {
    for (let i=0;i<150;i++) {
      const state=await read(expr);
      if (state) return state;
      await new Promise(r=>setTimeout(r,70));
    }
    throw Error('Timed out: '+expr+'; panel: '+await read('document.body.innerText.slice(-900)'));
  };
  const click = async expr => {
    const [x,y]=await until('(() => {const n='+expr+'; if(n){n.scrollIntoView({block:"center"});const r=n.getBoundingClientRect();return [Math.floor(r.x+r.width/2),Math.floor(r.y+r.height/2)]}})()');
    web.sendInputEvent({type:'mouseDown',button:'left',clickCount:1,x,y});
    web.sendInputEvent({type:'mouseUp',button:'left',clickCount:1,x,y});
  };
  const headerButton = icon => `document.querySelector('button[aria-label="Undo last turn"]').parentElement.querySelector('svg.lucide-${icon}').closest('button')`;
  await win.loadFile(path.join(dir,'index.html'));
  await until('document.body.innerText.includes("Anchored message")');
  assert.equal(await read('window.workspace.anchorChatId'), 'older');
  await click(headerButton('history'));
  await click("[...document.querySelectorAll('[role=button]')].find(b=>b.textContent.trim().startsWith('Newer'))");
  await until('document.body.innerText.includes("Inherited message") && window.workspace.anchorChatId==="newer"');
  await click('document.getElementById("close-member")');
  await until('window.inspectChat().scope.type==="workspace" && document.body.innerText.includes("Inherited message")');
  await click(headerButton('plus'));
  await until('window.inspectActive()==null && !document.body.innerText.includes("Inherited message")');
  assert.equal(await read('window.workspace.anchorChatId'), 'newer');
  console.log('Electron panel selected its older anchor, pinned clicked member history, preserved it across last-member close and kept the anchor on New Chat.');
  win.destroy();
  app.quit();
}

if (process.versions.electron) testWindow().catch(err => { console.error(err); require('electron').app.exit(1); });
else build().catch(err=>{console.error(err);process.exitCode=1;});
