// Original PostgreSQL drawer -> package replacement -> password rotation.
// The guest generates the temporary database passwords. Neither appears
// in a command argument or in the configuration for a restore process.
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';
import { seriesGuest } from './series-guest.mjs';

const digest = 'sha256:84962f84a57fd2e6333de040999ad81cb6497e10bbf428579955fec06c5db325';
assert(process.env.NETCATTY_UPGRADE_PACKAGES);
await seriesGuest({
  image: 'docker.io/library/postgres@' + digest, digest, remotePort: 5432,
  entrypoint: '/bin/sh',
  args: ['-ec', `
    umask 077
    for f in /tmp/first /tmp/second; do
      head -c 24 /dev/urandom | base64 > "$f"
      chown postgres "$f"
    done
    export POSTGRES_DB=probe POSTGRES_PASSWORD_FILE=/tmp/first
    exec docker-entrypoint.sh postgres
  `],
  async ready(exec) {
    for (let i = 0; i < 60; i++) {
      try {
        exec('pg_isready', '-h', '127.0.0.1', '-U', 'postgres', '-d', 'probe');
        return;
      } catch { await sleep(250); }
    }
    throw Error('PostgreSQL fixture did not start');
  },
}, async ({ workbench, connections, exec }) => {
  const sql = query => exec('psql', '-XAtq', '-U', 'postgres', '-d', 'probe',
    '-v', 'ON_ERROR_STOP=1', '-c', query).trim();
  const version = sql('SHOW server_version');
  assert.match(version, /^17\./);
  // Confirm that the guest requires a password for every remote host.
  const auth = sql("SELECT DISTINCT auth_method FROM pg_hba_file_rules WHERE type='host' AND address='all'");
  assert.equal(auth, 'scram-sha-256');
  console.log('PostgreSQL', version, 'remote authentication', auth);
  sql('CREATE TABLE credential_probe(marker integer); INSERT INTO credential_probe VALUES (8300)');
  const passwords = ['/tmp/first', '/tmp/second'].map(path => exec('cat', path).trim());
  assert(passwords.every(p => p.length === 32) && passwords[0] !== passwords[1]);
  const fixture = await mkdtemp('/tmp/nc-pg-secret-');
  const dir = fixture + '/profile/plugins/data/com.binaricat.netcatty-database/';
  const file = name => readFile(dir + name);
  let phase, keyId, keyValue, accesses, connectionId;
  const system = createServer(socket => {
    let text = '';
    socket.setEncoding('utf8');
    socket.on('error', () => socket.destroy());
    socket.on('data', chunk => {
      text += chunk;
      if (!text.endsWith('\n')) return;
      const [op, key, data] = JSON.parse(text);
      accesses++;
      if (op === 'set') {
        assert(phase === 'save' && !keyId && data && !passwords.includes(data));
        keyId = key;
        keyValue = data;
        socket.end('null\n');
      } else {
        assert(op === 'get' && key === keyId && keyValue);
        socket.end(JSON.stringify(phase.startsWith('deny') ? null : keyValue) + '\n');
      }
    });
  });
  try {
    system.listen(fixture + '/system.sock');
    await once(system, 'listening');
    let count = 8300, previous, sealed, firstRevision, renamed = false;
    const pids = new Set();
    for (phase of ['save', 'forward', 'inspect', 'deny', 'deny-connect', 'test', 'restore',
      'rollback', 'legacy', 'forward', 'rotate', 'rollback', 'legacy-test', 'forward', 'restore',
      'rollback', 'legacy-save', 'forward', 'restore', 'deny-clear', 'test', 'restore', 'clear']) {
      accesses = 0;
      const config = { fixture, phase, renamed, passwordTransition: true, database: 'probe', username: 'postgres' };
      if (phase === 'save') config.password = passwords[0];
      if (phase === 'rotate') {
        // Change only the isolated role. Never put its value in argv.
        sql("DO $$ BEGIN EXECUTE format('ALTER ROLE postgres PASSWORD %L', trim(both E'\\n' from pg_read_file('/tmp/second'))); END $$");
        config.password = passwords[1];
      }
      const connects = ['save', 'restore', 'legacy', 'rotate'].includes(phase);
      if (connects) {
        config.expected = String(++count);
        sql('UPDATE credential_probe SET marker=' + config.expected);
      }
      const before = connections();
      const log = await workbench(config, passwords, 'cold_drafts::postgres_password::cold_postgres');
      const pid = log.match(/cold postgres [a-z-]+ completed in pid ([0-9]+)/)?.[1];
      assert(pid && !pids.has(pid));
      pids.add(pid);
      const opened = connections() - before;
      if (connects || phase === 'test' || phase === 'legacy-test') assert(opened > 0);
      else assert.equal(opened, 0);
      if (phase === 'inspect') assert.equal(accesses, 0);
      if (phase.startsWith('deny') || phase === 'restore' || phase === 'legacy' || phase === 'legacy-test' || phase === 'test') assert(accesses > 0);
      const raw = await file('storage.json');
      assert(!passwords.some(p => raw.includes(p)));
      const rows = JSON.parse(JSON.parse(raw)['netcatty.database.connections.v1']);
      assert.equal(rows.length, 1);
      const row = rows[0];
      connectionId ??= row.id;
      assert(connectionId && row.id === connectionId && !('password' in row));
      assert.equal(row.hasPassword, phase !== 'clear');
      if (phase === 'legacy-save') {
        assert(!row.passwordRevision, 'legacy client retained a field it does not support');
        renamed = true;
      }
      if (renamed) assert.equal(row.name, 'Renamed PostgreSQL');
      if (phase === 'clear') {
        assert(!row.passwordRevision);
        await assert.rejects(file('secrets.json'), { code: 'ENOENT' });
      } else {
        const current = await file('secrets.json');
        assert(current.length && !passwords.some(p => current.includes(p)));
        if (phase === 'rotate') {
          assert(row.passwordRevision && !current.equals(sealed));
          firstRevision = row.passwordRevision;
        } else if (sealed) {
          assert(current.equals(sealed));
          if (firstRevision && !(renamed && ['legacy-save', 'forward'].includes(phase))) {
            assert(row.passwordRevision === firstRevision);
          }
        }
        if (!connects && phase !== 'legacy-save') assert(raw.equals(previous));
        sealed = current;
      }
      previous = raw;
      assert.equal(sql('SELECT marker FROM credential_probe'), String(count));
      console.log('Postgres phase', phase, 'sockets', opened, 'key requests', accesses, 'marker', count);
    }
  } finally {
    system.close();
    await rm(fixture, { recursive: true, force: true });
  }
});
