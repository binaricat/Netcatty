import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { setTimeout as wait } from 'node:timers/promises';

const { RUNNER_ENVIRONMENT, QA5150_EXE, APPDATA, USERNAME } = process.env;
assert.equal(RUNNER_ENVIRONMENT, 'github-hosted');
assert.equal(USERNAME.toLowerCase(), 'runneradmin');
assert(QA5150_EXE && !fs.existsSync(path.join(path.dirname(QA5150_EXE), 'data')));
const root = path.join(APPDATA, 'netcatty');
const portFile = path.join(root, 'DevToolsActivePort');
fs.mkdirSync(root);
fs.writeFileSync(path.join(root, 'auto-update-pref.json'), '{"enabled":false}');
const secret = randomUUID();
const labels = ['QA Edit', 'QA Delete', 'QA Keep'];

async function run(seed) {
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
        return true;
      })()`), 'Credential encryption unavailable');
      await wait(2500);
    } else {
      const result = await evaluate(`(async () => {
        const rows = JSON.parse(localStorage.getItem('netcatty_hosts_v1') || '[]');
        return { labels: rows.map(r => r.label), rendered: rows.filter(r => document.body.innerText.includes(r.label)).length,
          decrypted: rows.length === 3 && await window.netcatty.credentialsDecrypt(rows[2].password) === ${JSON.stringify(secret)} };
      })()`);
      console.log('Installed restart:', result);
      assert.deepEqual(result.labels, labels);
      assert.equal(result.rendered, 3);
      assert(result.decrypted);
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
await run(true);
await run(false);
console.log('1.2.4 synthetic storage baseline passed; no GPUI claim');
