// Keep the simulated system service outside the GPUI processes. It
// never receives the database token. Each token is supplied only to the drawer that saves it.
import assert from 'node:assert/strict';
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';

export async function coldInflux(workbench, token, connections, rotate) {
  const fixture = await mkdtemp('/tmp/nc-influx-');
  const dir = fixture + '/profile/plugins/data/com.binaricat.netcatty-database/';
  const field = 'netcatty.database.connections.v1';
  let phase, reads = 0, refused = 0, id, value;
  const system = createServer(socket => {
    let text = '';
    socket.setEncoding('utf8');
    socket.on('error', () => socket.destroy());
    socket.on('data', chunk => {
      text += chunk;
      if (!text.endsWith('\n')) return;
      const [op, key, data] = JSON.parse(text);
      assert.match(key, /^[0-9a-f-]{36}$/i);
      if (phase === 'blocked-migrate') {
        // Simulate a system store that cannot create or retrieve the key.
        assert(op === 'set' || op === 'get');
        refused++;
        socket.end();
        return;
      }
      if (op === 'set') {
        assert(['save', 'legacy-save', 'migrate'].includes(phase) && !id && data && data !== token);
        id = key;
        value = data;
        socket.end('null\n');
      } else {
        assert(op === 'get' && key === id && value);
        reads++;
        if (phase.startsWith('conflict-') && reads === 1) {
          // Commit another edit after the form is loaded but before its list write.
          const path = dir + 'storage.json';
          const store = JSON.parse(readFileSync(path, 'utf8'));
          const [row] = JSON.parse(store[field]);
          assert(row.tokenRevision && row.hasApiKey);
          row.group = phase;
          store[field] = JSON.stringify([row]);
          writeFileSync(path + '.new', JSON.stringify(store), { mode: 0o600, flag: 'wx' });
          renameSync(path + '.new', path);
        }
        if (phase === 'upgrade' && reads === 2) {
          // Change the disposable list after it was loaded, before the host
          // can commit the upgrade. Keep the old inline value until retry.
          const path = dir + 'storage.json';
          const store = JSON.parse(readFileSync(path, 'utf8'));
          const rows = JSON.parse(store[field]);
          assert(rows[0].apiKey === token);
          rows[0].group = 'external-update';
          store[field] = JSON.stringify(rows);
          writeFileSync(path + '.new', JSON.stringify(store), { mode: 0o600, flag: 'wx' });
          renameSync(path + '.new', path);
        }
        socket.end(JSON.stringify(phase.startsWith('deny') || (phase === 'upgrade' && reads === 1) ? null : value) + '\n');
      }
    });
  });
  try {
    system.listen(fixture + '/system.sock');
    await once(system, 'listening');
    const pids = new Set();
    if (rotate) {
      const redactions = [token];
      await checkPackageChange(async (step, replacement) => {
        phase = step;
        reads = 0;
        const config = { phase, fixture, database: 'probe', password: '', influxRepaired: false };
        if (phase === 'legacy-save') config.influxToken = token;
        if (phase === 'legacy-rotate') {
          assert(replacement && replacement !== token);
          config.influxToken = replacement;
          redactions.push(replacement);
        }
        const before = connections();
        const log = await workbench(config, redactions, 'cold_drafts::influx_token::cold_influx');
        const pid = log.match(/cold influx [a-z-]+ completed in pid ([0-9]+)/)?.[1];
        assert(pid && !pids.has(pid));
        pids.add(pid);
        const opened = connections() - before;
        if (['legacy-save', 'migrate', 'restore', 'legacy-check'].includes(phase)) assert(opened > 0);
        else assert.equal(opened, 0);
        // First migration may create the profile key and retain it until exit.
        if (phase === 'blocked-migrate') assert(refused > 0);
        if (phase === 'migrate') assert(id && value);
        if (['restore', 'deny'].includes(phase)) assert(reads > 0);
        console.log('Package phase', phase, 'database sockets', opened, 'key reads', reads);
      }, dir, field, token, rotate);
      return;
    }
    for (phase of ['save', 'deny', 'deny-clear', 'conflict-clear', 'conflict-delete', 'restore', 'clear', 'upgrade', 'delete']) {
      reads = 0;
      const config = { phase, fixture, database: 'probe', password: '', influxRepaired: true };
      if (phase === 'save') config.influxToken = token;
      if (phase === 'upgrade') {
        // Recreate the old inline field in this disposable profile, after the
        // preceding process has removed its final secret. Never touch user data.
        const path = dir + 'storage.json';
        const store = JSON.parse(await readFile(path, 'utf8'));
        const rows = JSON.parse(store[field]);
        assert.equal(rows.length, 1);
        assert.equal(rows[0].hasApiKey, false);
        delete rows[0].hasApiKey;
        rows[0].apiKey = token;
        store[field] = JSON.stringify(rows);
        await writeFile(path, JSON.stringify(store), { mode: 0o600 });
      }
      const before = connections();
      const log = await workbench(config, [token], 'cold_drafts::influx_token::cold_influx');
      const pid = log.match(new RegExp('cold influx ' + phase + ' completed in pid (\\d+)'))?.[1];
      assert(pid && !pids.has(pid));
      pids.add(pid);
      const storage = await readFile(dir + 'storage.json');
      assert(!storage.includes(token));
      if (phase.startsWith('conflict-')) {
        const [row] = JSON.parse(JSON.parse(storage)[field]);
        assert.equal(row.group, phase);
        assert(row.hasApiKey && row.tokenRevision);
      }
      if (phase === 'delete') assert.deepEqual(JSON.parse(JSON.parse(storage)[field]), []);
      if (phase !== 'clear' && phase !== 'delete') {
        const sealed = await readFile(dir + 'secrets.json');
        assert(sealed.length && !sealed.includes(token));
      } else {
        await assert.rejects(readFile(dir + 'secrets.json'), { code: 'ENOENT' });
      }
      const opened = connections() - before;
      if (['save', 'restore', 'upgrade'].includes(phase)) assert(opened > 0);
      else assert.equal(opened, 0);
      console.log('Cold phase', phase, 'new database sockets', opened);
      assert(phase === 'save' ? Boolean(value) : reads > 0);
      if (phase === 'upgrade') {
        assert(reads >= 2);
        const [row] = JSON.parse(JSON.parse(storage)[field]);
        assert.equal(row.group, 'external-update');
        assert.equal(row.hasApiKey, true);
      }
    }
  } finally {
    system.close();
    await rm(fixture, { recursive: true, force: true });
  }
}

// Only the original drawer receives credentials, once per token generation.
async function checkPackageChange(run, dir, field, token, rotate) {
  const storage = () => readFile(dir + 'storage.json');
  const secrets = () => readFile(dir + 'secrets.json');
  const connection = raw => {
    const rows = JSON.parse(JSON.parse(raw)[field]);
    assert.equal(rows.length, 1);
    return rows[0];
  };
  await run('legacy-save');
  const original = await storage();
  const saved = connection(original);
  assert(saved.id && saved.apiKey === token);
  await run('forward');
  assert(original.equals(await storage()));

  await run('blocked-migrate');
  assert(original.equals(await storage()));
  await assert.rejects(secrets(), { code: 'ENOENT' });
  await run('migrate');
  const protectedState = async () => {
    const raw = await storage();
    const row = connection(raw);
    assert(row.id === saved.id && row.hasApiKey && !('apiKey' in row));
    const sealed = await secrets();
    assert(!raw.includes(token) && sealed.length && !sealed.includes(token));
    return { raw, sealed };
  };
  const scopeKey = 'netcatty.database.migrated-token-scopes.v1';
  const migrated = await protectedState();
  assert.equal(JSON.parse(JSON.parse(migrated.raw)[scopeKey]).length, 1);
  for (const phase of ['deny', 'rollback', 'legacy-check', 'forward']) {
    await run(phase);
    const current = await protectedState();
    assert(current.raw.equals(migrated.raw) && current.sealed.equals(migrated.sealed));
  }
  await run('restore');
  const beforeEdit = await protectedState();
  await run('rollback');
  await run('legacy-edit');
  const edited = await storage();
  assert(connection(edited).apiKey === 'invalid-legacy-fixture');
  assert(beforeEdit.sealed.equals(await secrets()));
  await run('forward');
  await run('review-conflict');
  assert(edited.equals(await storage()) && beforeEdit.sealed.equals(await secrets()));
  await run('recover-conflict');
  const recovered = await protectedState();
  assert(!recovered.raw.includes('invalid-legacy-fixture'));
  assert(recovered.sealed.equals(beforeEdit.sealed));
  await run('restore');
  const beforeRotation = await protectedState();
  await run('rollback');
  const replacement = await rotate();
  await run('legacy-rotate', replacement);
  const rotated = await storage();
  assert(connection(rotated).apiKey === replacement && !rotated.includes(token));
  assert(beforeRotation.sealed.equals(await secrets()));
  await run('forward');
  await run('review-conflict');
  assert(rotated.equals(await storage()) && beforeRotation.sealed.equals(await secrets()));
  await run('replace-conflict');
  const applied = await protectedState();
  assert(connection(applied.raw).tokenRevision);
  assert(!applied.raw.includes(replacement) && !applied.sealed.includes(replacement));
  assert(!applied.sealed.equals(beforeRotation.sealed));
  assert.deepEqual(JSON.parse(JSON.parse(applied.raw)[scopeKey]), []);
  await run('restore');
  assert(!(await storage()).includes(replacement));
  await run('clear');
  const final = await storage();
  assert(!final.includes(token) && !final.includes(replacement));
  assert.deepEqual(JSON.parse(JSON.parse(final)[scopeKey]), []);
  const row = connection(final);
  assert(row.id === saved.id && !row.hasApiKey && !('apiKey' in row));
  await assert.rejects(secrets(), { code: 'ENOENT' });
}
