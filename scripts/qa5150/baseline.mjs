import assert from 'node:assert/strict';
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import { randomUUID, createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { setTimeout as wait } from 'node:timers/promises';

const { RUNNER_ENVIRONMENT, QA5150_EXE, APPDATA, USERNAME } = process.env;
assert.equal(RUNNER_ENVIRONMENT, 'github-hosted');
assert.equal(USERNAME.toLowerCase(), 'runneradmin');
assert(QA5150_EXE && !fs.existsSync(path.join(path.dirname(QA5150_EXE), 'data')));
const root = path.join(APPDATA, 'netcatty');
const portFile = path.join(root, 'DevToolsActivePort');
const fresh = process.env.SCENARIO === 'fresh';
assert(!fs.existsSync(root));
const secret = randomUUID();
const labels = ['QA Edit', 'QA Delete', 'QA Keep'];
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const original = path.join(process.env.RUNNER_TEMP, 'Netcatty-1.2.4-win-x64.exe');
const installer = path.resolve('candidate', fs.readdirSync('candidate').find(name => name.endsWith('.exe')));
assert.equal(hash(installer), fs.readFileSync('candidate/SHA256SUMS','utf8').trim().split(/\s+/)[0]);
const program = fs.readFileSync('candidate/program.sha256','utf8').trim().toLowerCase();
console.log('Candidate', process.env.SOURCE, program, QA5150_EXE);
function install(native) {
  execFileSync(native ? installer : original, ['/S','/currentuser'], {timeout:150000});
  assert(!fs.existsSync(path.join(path.dirname(QA5150_EXE),'data')));
  assert(!fs.existsSync(path.join(process.env.LOCALAPPDATA,'Programs','Netcatty GPUI Preview')));
  assert.equal(fs.existsSync(path.join(path.dirname(QA5150_EXE),'resources','app.asar')), !native);
  assert.equal(fs.existsSync(path.join(path.dirname(QA5150_EXE),'resources','netcatty-package')), native);
  assert.equal(hash(QA5150_EXE) === program, native);
  console.log('Installed', native ? 'GPUI' : 'Electron', hash(QA5150_EXE));
}
function nativeWindow(phase) {
  execFileSync(process.env.QA_PYTHON,['scripts/qa5150/native.py',phase], {stdio:'inherit',timeout:100000});
  const db = path.join(root,'Local Storage','leveldb');
  console.log('Original LevelDB', db, fs.existsSync(db) ? fs.readdirSync(db) : 'not created');
  for(const name of ['netcatty-gpui','native-v2']) assert(!fs.existsSync(path.join(APPDATA,name)),name);
  for(const file of fs.readdirSync(root,{recursive:true})) assert(!/(^|[\\/])(native-v2|netcatty-gpui|desktop-selected|desktop-overrides\.json|vault\.json|desktop-state\.json)([\\/]|$)/i.test(file),file);
}

async function run(seed, stage = 'original') {
  fs.rmSync(portFile, { force: true });
  const child = spawn(QA5150_EXE, ['--remote-debugging-address=127.0.0.1', '--remote-debugging-port=0', '--disable-background-networking'], {
    cwd: path.dirname(QA5150_EXE), stdio: 'ignore',
  });
  const exit = new Promise((resolve, reject) => { child.once('exit', resolve); child.once('error', reject); });
  const timer = setTimeout(() => child.kill(), 90000);
  let ws;
  try {
    let tab;
    for (let n = 0; n < 100 && !tab; n++) {
      await wait(400);
      assert.equal(child.exitCode, null, 'Unexpected client exit');
      if (!fs.existsSync(portFile)) continue;
      const port = Number(fs.readFileSync(portFile, 'utf8').split('\n')[0]);
      if (!port) continue;
      const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      tab = tabs.find(t => t.type === 'page' && t.url.startsWith('app://netcatty/') && !t.url.includes('#/'));
      if (!tab) tab = tabs.find(t => t.type === 'page' && t.url.startsWith('app://netcatty/'));
    }
    assert(tab && fs.existsSync(path.join(root, 'Local Storage', 'leveldb', 'CURRENT')), 'No installed renderer or LevelDB');
    ws = new WebSocket(tab.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
    let id = 0;
    const evaluate = expression => new Promise((resolve, reject) => {
      ws.onclose = () => reject(Error('Renderer disconnected'));
      ws.onmessage = event => {
        const m = JSON.parse(event.data);
        if (m.id !== id) return;
        if (m.error || m.result.exceptionDetails) return reject(Error('Renderer evaluation failed'));
        resolve(m.result.result.value);
      };
      ws.send(JSON.stringify({ id: ++id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
    });
    await wait(4000);
    if (seed) {
      assert(await evaluate(`(async () => {
        const sample = ${JSON.stringify(secret)};
        const encrypted = await window.netcatty.credentialsEncrypt(sample);
        if (!encrypted || encrypted === sample || await window.netcatty.credentialsDecrypt(encrypted) !== sample) return false;
        const rows = ${JSON.stringify(labels)}.map((label, i) => ({id:'qa-'+i,label,hostname:'qa'+i+'.invalid',username:'fixture',protocol:'ssh',port:22}));
        rows[2].password = encrypted;
        localStorage.setItem('netcatty_hosts_v1', JSON.stringify(rows));
        localStorage.setItem('netcatty_close_to_tray_v1', 'false');
        localStorage.setItem('netcatty_show_tray_icon_v1', 'false');
        localStorage.setItem('netcatty_auto_import_system_known_hosts_v1', 'false');
        return true;
      })()`), 'Credential encryption unavailable');
      await wait(2500);
    } else {
      const result = await evaluate(`(async () => {
        const rows = JSON.parse(localStorage.getItem('netcatty_hosts_v1') || '[]');
        const keep = rows.find(h => h.id === 'qa-2');
        const added = rows.find(h => h.label === 'QA Added');
        return { labels: rows.map(r => r.label), rendered: rows.filter(r => document.body.innerText.includes(r.label)).length,
          originalID: rows.find(r => r.id === 'qa-0')?.label,
          originalDeleted: !rows.some(r => r.id === 'qa-1'),
          addedHost: added?.hostname,
          firstWrite: !!added?.password && added.password !== 'lab5150only' && await window.netcatty.credentialsDecrypt(added.password) === 'lab5150only',
          decrypted: !!keep && await window.netcatty.credentialsDecrypt(keep.password) === ${JSON.stringify(secret)} };
      })()`);
      console.log('Installed restart:', stage, result);
      const expected = fresh ? ['QA Added'] : stage === 'original' ? labels : stage === 'native' ? ['QA Edited','QA Keep','QA Added'] : ['QA Reverse','QA Keep','QA Return'];
      assert.deepEqual(result.labels.sort(), [...expected].sort());
      assert.equal(result.rendered, expected.length);
      if (!fresh) {
        assert(result.decrypted);
        assert.equal(result.originalID, expected[0]);
        assert.equal(result.originalDeleted, stage !== 'original');
      }
      if (stage === 'native') {
        assert.equal(result.addedHost, 'added.invalid');
        assert(result.firstWrite, 'Native password was not stored as a decryptable credential');
        if (!fresh) {
          assert(await evaluate(`(() => {
            const rows = JSON.parse(localStorage.getItem('netcatty_hosts_v1')).filter(r => r.label !== 'QA Added');
            rows.find(r => r.id === 'qa-0').label = 'QA Reverse';
            rows.push({id:'qa-return',label:'QA Return',hostname:'return.invalid',port:22,protocol:'ssh',username:'fixture'});
            localStorage.setItem('netcatty_hosts_v1',JSON.stringify(rows));return true;
          })()`));
          await wait(2000);
        }
      }
      await evaluate(`(() => {
        const input = document.createElement('input'); input.id = 'qa5150';
        input.style.cssText = 'position:fixed;inset:0;width:100vw;height:100vh;background:#15a26b;color:black;text-align:left;z-index:2147483647';
        document.body.append(input); input.focus(); return true;
      })()`);
      await wait(600);
      const probe = spawnSync('powershell.exe', ['-NoProfile', '-File', 'scripts/qa5150/input.ps1', String(child.pid)], { stdio: 'inherit', timeout: 20000 });
      await wait(400);
      const echo = await evaluate(`document.getElementById('qa5150').value === '5150124'`);
      if (probe.status === 0 && echo) console.log('OS desktop: foreground, screen marker and system keyboard echo verified');
      else console.log('::warning::Supplemental only: no verified OS desktop input and capture');
    }
    await evaluate('setTimeout(() => window.netcatty.quitApp(), 150); true');
    ws.close();
    assert.equal(await exit, 0);
    for (const p of ['netcatty-gpui', 'native-v2', 'netcatty/native-v2', 'netcatty/desktop-overrides.json', 'netcatty/vault.json']) {
      assert(!fs.existsSync(path.join(APPDATA, p)), `Unexpected ${p}`);
    }
  } finally {
    clearTimeout(timer);
    ws?.close();
    if (child.exitCode === null) child.kill();
  }
}
if (!fresh) {
  fs.mkdirSync(root);
  fs.writeFileSync(path.join(root,'auto-update-pref.json'), '{"enabled":false}');
  await run(true);
  await run(false);
}
install(true);
nativeWindow(fresh ? 'fresh' : 'existing');
install(false);
await run(false, 'native');
if (!fresh) {
  await run(false, 'reverse');
  install(true);
  nativeWindow('reverse');
  install(false);
  await run(false, 'reverse');
}
