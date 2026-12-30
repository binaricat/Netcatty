// Run only from windows-upgrade-mixed.py against its disposable portable client.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { connect } from './electron-cdp.mjs';

const [port, mode] = process.argv.slice(2);
const c = await connect(Number(port));
try {
  const rows = JSON.parse(fs.readFileSync(0, 'utf8'));
  await c.sleep(3000);
  assert.equal(await c.evaljs('location.origin'), 'app://netcatty');
  assert.ok(fs.existsSync('data/Local Storage/leveldb/LOCK'));
  assert.equal(fs.readFileSync('data/DevToolsActivePort', 'utf8').split(/\r?\n/)[0], port);
  if (['mixed', 'repaired', 'locked'].includes(mode)) {
    for (const id of ['plain', 'via', 'broken']) {
      const secret = `synthetic-${id}-only`;
      const sealed = await c.evaljs(`window.netcatty.credentialsEncrypt(${JSON.stringify(secret)})`);
      assert.ok(sealed.startsWith('enc:v1:'));
      assert.equal(await c.evaljs(`window.netcatty.credentialsDecrypt(${JSON.stringify(sealed)})`), secret);
      rows.hosts.find(h => h.id === id).password = sealed;
    }
  }
  if (mode === 'locked') {
    const result = await c.evaljs(`window.netcatty.requestAppLockPasswordChange({nextPassword:'fixtureonly'})`);
    assert.equal(result.enabled, true);
  }
  // Chromium writes LevelDB itself. Invalid types simulate damaged/synced rows,
  // not values that the form permits. Do not reload auto-start rules in Electron.
  await c.evaljs(`Object.entries(${JSON.stringify(rows)}).forEach(([key, value]) =>
    localStorage.setItem('netcatty_' + key + '_v1', JSON.stringify(value)))`);
  await c.sleep(2500);
  for (const [key, value] of Object.entries(rows)) {
    const saved = JSON.parse(await c.evaljs(`localStorage.getItem('netcatty_${key}_v1')`));
    assert.equal(saved.length, value.length);
    for (const [i, row] of value.entries()) {
      if (typeof row === 'string') assert.equal(saved[i], row);
      else for (const field of Object.keys(row)) {
        if (field === 'password') {
          // A renderer save may re-encrypt the same value with a fresh nonce.
          const encrypted = saved[i][field];
          assert.ok(encrypted.startsWith('enc:v1:'));
          assert.equal(await c.evaljs(`window.netcatty.credentialsDecrypt(${JSON.stringify(encrypted)})`), `synthetic-${row.id}-only`);
        } else assert.deepEqual(saved[i][field], row[field], `${key}.${i}.${field}`);
      }
    }
    rows[key] = saved; // Electron supplies order and auth policy defaults.
  }
  fs.writeFileSync('expected.json', JSON.stringify(rows, null, 2));
  await c.evaljs('void window.netcatty.quitApp()');
} finally {
  c.close();
}
