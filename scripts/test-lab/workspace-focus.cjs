// Read the original compiled stylesheet through Chromium's layout engine.
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {pathToFileURL} = require("node:url");
const assert = require("node:assert/strict");
const upstream = path.resolve(process.argv[2] || path.join(__dirname, "../../../netcatty"));
const styles = path.join(upstream, "dist/assets");
const names = fs.readdirSync(styles).filter(name => /^index-[\w-]+\.css$/.test(name));
assert.equal(names.length, 1);
const sheet = pathToFileURL(path.join(styles,names[0])).href;
const exe = process.env.NETCATTY_TEST_BROWSER || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-focus-reference-"));
try {
  const page = path.join(temp,"page.html");
  fs.writeFileSync(page, `<link rel="stylesheet" href="${sheet}"><body><pre id="out"></pre>
<script>window.onload=()=>{
  const root=document.documentElement;
  const cases=[
    ['dim'],['menu'],['border'],['active'],['right'],['magnified'],['single'],['fullscreen'],['linux']
  ];
  const result=cases.map(([name])=>{
    root.dataset.platform=name==='linux'?'linux':'darwin';
    root.toggleAttribute('data-window-fullscreen',false);
    if(name==='fullscreen') root.dataset.windowFullscreen='true';
    delete root.dataset.workspaceFocus;
    if(name!=='dim' && name!=='menu') root.dataset.workspaceFocus='border';
    const pane=document.createElement('div');
    pane.className='workspace-pane';
    pane.style.cssText='width:200px;height:100px;position:relative;--primary:210 60% 50%;--workspace-corner-bl-radius:var(--window-corner-radius);--workspace-corner-br-radius:var(--window-corner-radius)';
    if(name==='menu') pane.dataset.menuOpen='true';
    if(name!=='single') pane.dataset.multiPane='true';
    if(!['dim','menu','border'].includes(name)) pane.dataset.focused='true';
    if(name==='magnified') pane.dataset.magnified='true';
    if(name==='right') pane.dataset.workspaceCornerBr='true';
    else pane.dataset.workspaceCornerBl='true';
    const screen=document.createElement('div');screen.className='xterm-screen';
    pane.append(screen);document.body.append(pane);
    const edge=getComputedStyle(pane,'::after');
    const measured=[name,getComputedStyle(screen).opacity,edge.content,edge.borderTopWidth,edge.borderTopColor,edge.borderBottomLeftRadius,edge.borderBottomRightRadius];
    pane.remove();return measured;
  });
  out.textContent=JSON.stringify(result);
};</script>`);
  const dom=execFileSync(exe,["--headless","--disable-gpu","--disable-background-networking",
    "--no-first-run","--user-data-dir="+path.join(temp,"profile"),"--dump-dom",pathToFileURL(page).href],
    {encoding:"utf8",stdio:["ignore","pipe","ignore"]});
  const rows=new Map(JSON.parse(dom.match(/<pre id="out">([^<]+)<\/pre>/)[1]).map(([key,...v])=>[key,v]));
  assert.equal(rows.get("dim")[0],"0.82");
  assert.equal(rows.get("menu")[0],"1");
  assert.equal(rows.get("single")[1],"none");
  for(const row of ["border","active","right","magnified","fullscreen","linux"]) {
    assert.equal(rows.get(row)[0],"1");
    assert.equal(rows.get(row)[2],"1px");
  }
  assert.equal(rows.get("active")[3],"rgb(51, 128, 204)");
  assert.equal(rows.get("border")[3],"rgba(0, 0, 0, 0)");
  assert.equal(rows.get("magnified")[3],"rgba(0, 0, 0, 0)");
  assert.equal(rows.get("active")[4],"10px");assert.equal(rows.get("active")[5],"0px");
  assert.equal(rows.get("right")[4],"0px");assert.equal(rows.get("right")[5],"10px");
  assert.equal(rows.get("fullscreen")[4],"0px");assert.equal(rows.get("linux")[4],"0px");
  console.log("9 original workspace focus states verified with computed styles");
} finally { fs.rmSync(temp,{recursive:true,force:true}); }
