// Real GPUI workbench and a disposable PostgreSQL cluster. Never use a
// supplied database connection or a user's saved plugin settings.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { existsSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const binary = process.env.NETCATTY_TEST_BINARY;
const packages = process.env.NETCATTY_SOURCE_PACKAGES;
const bin = process.env.NETCATTY_PG_BIN;
const externalTunnelRevoke = process.env.NETCATTY_PG_EXTERNAL_REVOKE === '1';
if (externalTunnelRevoke) assert.equal(process.env.NETCATTY_PG_TUNNEL, '1');
const sharedMonitor = process.env.NETCATTY_PG_MONITOR === '1';
if (sharedMonitor) assert.equal(process.env.NETCATTY_PG_TUNNEL, '1');
assert(binary && packages && bin && existsSync(join(packages, 'database.ncpkg')));
const { Client } = createRequire(resolve(packages, 'package.json'))('pg');
const host = '127.0.0.1';
const reservation = createServer();
reservation.listen(0, host);
await once(reservation, 'listening');
const port = reservation.address().port;
const root = mkdtempSync('/tmp/netcatty-search-');
const data = join(root, 'data');
const log = join(root, 'server.log');
const user = 'probe';
const password = randomBytes(16).toString('hex');
const env = { PATH: process.env.PATH, HOME: root, CFFIXED_USER_HOME: root, TMPDIR: root, LC_ALL: 'C' };
const pg = (name, ...args) => execFileSync(join(bin, name), args, { env, encoding: 'utf8' });
const client = database => new Client({ host, port, database, user, password, ssl: false });
const events = name => writeFileSync(join(root, name), '');
const observer = client('probe');
const sleeper = client('probe');
const fixtureTag = randomBytes(8).toString('hex');
const role = 'gpui_tmp_' + fixtureTag;
let running = false;
let sleeperClosed = false;
let child;
let done;
let tunnel;

async function until(description, condition, ms = 30000) {
  const start = Date.now();
  do {
    if (await condition()) return;
    assert(child?.exitCode == null && child?.signalCode == null, 'Workbench exited during ' + description);
    await sleep(25);
  } while (Date.now() - start < ms);
  throw new Error('Timeout during ' + description);
}

try {
  writeFileSync(join(root, 'pw'), password + '\n', { mode: 0o600 });
  pg('initdb', '-D', data, '--no-locale', '-E', 'UTF8', '-U', user, '--auth=scram-sha-256',
    '--pwfile=' + join(root, 'pw'));
  reservation.close();
  await once(reservation, 'close');
  pg('pg_ctl', '-D', data, '-l', log, '-w', '-o', `-h ${host} -p ${port} -k ${root} -c client_connection_check_interval=100ms`, 'start');
  running = true;
  const admin = client('postgres');
  await admin.connect();
  try {
    await admin.query('CREATE DATABASE probe');
  } finally {
    await admin.end();
  }
  await observer.connect();
  console.log('PostgreSQL', observer.serverVersion ?? (await observer.query('SHOW server_version')).rows[0].server_version);
  // nextval is observable even when the calling transaction rolls back.
  await observer.query('CREATE SEQUENCE public.gpui_read_only_guard');
  await observer.query('CREATE SEQUENCE public.gpui_draft_guard');
  await observer.query("CREATE TABLE public.gpui_search_target (id integer, title text)");
  await observer.query("INSERT INTO public.gpui_search_target VALUES (1, 'cancel-marker')");
  await observer.query(`CREATE ROLE "${role}" NOLOGIN`);
  await sleeper.connect();
  const fixturePid = sleeper.processID;
  let stopped;
  const sleeping = sleeper.query(`SELECT pg_sleep(120) /* ${fixtureTag} */`).catch(error => {
    stopped = error;
  });
  if (process.env.NETCATTY_PG_TUNNEL === '1') {
    const { startTunnel } = await import('./postgres-tunnel.mjs');
    tunnel = await startTunnel(root, port, sharedMonitor);
  }
  const test = 'shell::plugin_settings_tests::source_live::original_workbench';
  child = spawn(binary, ['--ignored', '--exact', test, '--nocapture', '--test-threads=1'], {
    timeout: 150000, stdio: ['pipe', 'pipe', 'inherit'],
    env: { ...env, NETCATTY_SOURCE_PACKAGES: packages, NETCATTY_SEARCH_SIGNALS: root },
  });
  done = once(child, 'close');
  let report = '';
  child.stdout.setEncoding('utf8').on('data', text => { report += text; process.stdout.write(text); });
  child.stdin.end(JSON.stringify({
    engine: 'postgres', host, port, username: user, password, database: 'probe', searchCancelProbe: true, disconnectProbe: process.env.NETCATTY_PG_DISCONNECT === "1", revokeLive: !tunnel, tunnelProbe: !!tunnel, externalTunnelRevoke, sharedMonitor, fixtureTag, fixturePid,
  }));
  const activity = async () => (await observer.query(
    "SELECT pid, state, xact_start, wait_event_type, query FROM pg_stat_activity WHERE datname=current_database() AND pid<>pg_backend_pid() AND backend_type='client backend'"
  )).rows;
  await until('drawer', () => existsSync(join(root, 'ready')));
  await observer.query('BEGIN');
  await observer.query("SET LOCAL lock_timeout = '10s'");
  await observer.query('LOCK TABLE public.gpui_search_target IN ACCESS EXCLUSIVE MODE');
  events('locked');
  let session;
  await until('blocked cross-table SELECT', async () => {
    // A transaction otherwise reuses the first pg_stat_activity snapshot.
    await observer.query('SELECT pg_stat_clear_snapshot()');
    session = (await activity()).find(r => r.state === 'active' && r.wait_event_type === 'Lock'
      && r.query.includes('gpui_search_target') && r.query.includes('ILIKE'));
    return session;
  });
  const start = Date.now();
  events('waiting');
  await until('server cancellation', async () => {
    await observer.query('SELECT pg_stat_clear_snapshot()');
    return (await activity()).some(r => r.pid === session.pid && r.state === 'idle')
      && readFileSync(log, 'utf8').includes('canceling statement due to user request');
  }, 10000);
  console.log('Server acknowledged Stop on PID', session.pid, 'after', Date.now() - start, 'ms');
  await observer.query('ROLLBACK');
  if (sharedMonitor) writeFileSync(join(root, 'backend'), String(session.pid));
  events('cancelled');
  await until('same session resumed', async () => (await activity()).some(r =>
    r.pid === session.pid && r.query.includes('gpui_sample')));
  // Hold the UI between attempts so the observer sees the actual failed state.
  const verifyBatch = async (signal, expected) => {
    await until(signal, () => existsSync(join(root, signal)), 60000);
    await until('original session outside transaction', async () => (await activity()).some(r =>
      r.pid === session.pid && r.state === 'idle' && r.xact_start === null));
    const { rows } = await observer.query('SELECT id, title FROM public.gpui_sample ORDER BY id');
    assert.deepEqual(rows, expected);
  };
  await verifyBatch('batch-failed', []);
  assert(readFileSync(log, 'utf8').includes('duplicate key value violates unique constraint "gpui_sample_pkey"'));
  events('batch-rolled-back');
  const baseline = [{ id: 41, title: 'batch-first' }, { id: 42, title: '批次重试' }];
  await verifyBatch('batch-retried', baseline);
  events('batch-verified');
  console.log('Grid duplicate key rolled back, corrected retry persisted both rows on PID', session.pid);
  // Pause the workbench before and after the SQL toolbar action. The table
  // can display both staged rows while this independent connection sees neither.
  for (const name of ['duplicate', 'discard', 'persist']) {
    const signal = 'manual-' + name;
    await until(signal, () => existsSync(join(root, signal)));
    const state = name === 'duplicate' ? 'idle in transaction (aborted)' : 'idle in transaction';
    await until(signal + ' state', async () => (await activity()).some(r =>
      r.pid === session.pid && r.state === state));
    if (sharedMonitor) {
      // Count only samples sharing the still-open PostgreSQL transport, while
      // the grid is waiting for the observer and cannot end the transaction.
      const before = tunnel.shared;
      await until(signal + ' Monitor poll', () => tunnel.shared > before, 7000);
      assert((await activity()).some(r => r.pid === session.pid && r.state === state));
      console.log(signal, 'shared Monitor polls', before, '->', tunnel.shared);
    }
    if (name === 'duplicate') {
      const failed = (await activity()).find(r => r.pid === session.pid);
      assert.match(failed.query, /INSERT INTO .*gpui_sample.*manual-duplicate-1/is);
    }
    const visible = await observer.query('SELECT id, title FROM public.gpui_sample ORDER BY id');
    assert.deepEqual(visible.rows, baseline);
    events(signal + '-observed');
    const expected = name === 'persist'
      ? [...baseline, { id: 43, title: 'manual-persist-0' }, { id: 44, title: 'manual-persist-1' }]
      : baseline;
    await verifyBatch(signal + '-ended', expected);
    const ended = (await activity()).find(r => r.pid === session.pid);
    assert.equal(ended.query.trim(), name === 'persist' ? 'COMMIT' : 'ROLLBACK');
    events(signal + '-ended-observed');
    console.log(signal, state, 'visible rows', visible.rowCount, 'after SQL action', expected.length);
  }
  await until('read-only operations', () => existsSync(join(root, 'read-only-checked')), 60000);
  const assertNoWrites = async () => {
    const guard = await observer.query('SELECT is_called FROM public.gpui_read_only_guard');
    assert.equal(guard.rows[0].is_called, false, 'A blocked INSERT executed');
    const { rows } = await observer.query('SELECT id FROM public.gpui_sample ORDER BY id');
    assert.deepEqual(rows.map(r => r.id), [41, 42, 43, 44]);
  };
  await assertNoWrites();
  const locked = await activity();
  assert(locked.some(r => r.pid === fixturePid && r.state === 'active' && r.query.includes(fixtureTag)));
  assert(locked.some(r => r.pid === session.pid), 'Read-only toggle replaced the workbench backend');
  assert.equal(stopped, undefined);
  console.log('Read-only Run and Analyze left sequence unused, fixture query and workbench intact');
  events('read-only-verified');
  await until('Server Monitor cancelled the fixture query', () => !!stopped, 60000);
  await sleeping;
  assert.equal(stopped.code, '57014');
  assert.match(stopped.message, /canceling statement due to user request/);
  assert.equal((await sleeper.query('SELECT pg_backend_pid() AS pid')).rows[0].pid, fixturePid);
  console.log('Server Monitor cancelled the synthetic query; its session is usable');
  // Reuse only the tagged fixture connection. Its uncommitted write must
  // survive dismissing the prompt and roll back when the backend is terminated.
  const marker = 'terminate-' + fixtureTag;
  const disconnects = [];
  sleeper.on('error', error => disconnects.push(error));
  sleeper.once('end', () => { sleeperClosed = true; });
  await sleeper.query('BEGIN');
  await sleeper.query('INSERT INTO public.gpui_sample VALUES (45, $1)', [marker]);
  let terminated;
  const pending = sleeper.query(`SELECT pg_sleep(90) /* ${marker} */`).catch(error => {
    terminated = error;
  });
  const stillRunning = async () => (await observer.query(
    "SELECT 1 FROM pg_stat_activity WHERE pid=$1 AND state='active' AND backend_xid IS NOT NULL AND query=$2",
    [fixturePid, `SELECT pg_sleep(90) /* ${marker} */`]
  )).rowCount === 1;
  await until('tagged transaction', stillRunning);
  events('sleeper-cancelled');
  await until('dismissed termination', () => existsSync(join(root, 'kill-dismissed')));
  assert(await stillRunning(), 'Dismissal interrupted the active fixture');
  assert.equal(disconnects.length, 0);
  assert.equal(terminated, undefined);
  events('kill-retained');
  await until('confirmed termination', () => !!terminated && sleeperClosed);
  await pending;
  assert.equal(terminated.code, '57P01');
  await until('fixture backend gone', async () => !(await activity()).some(r => r.pid === fixturePid));
  assert((await activity()).some(r => r.pid === session.pid), 'Workbench backend changed');
  const remaining = await observer.query('SELECT id FROM public.gpui_sample ORDER BY id');
  assert.deepEqual(remaining.rows.map(r => r.id), [41, 42, 43, 44]);
  console.log('Termination dismissed then confirmed on fixture PID', fixturePid,
    'SQLSTATE', terminated.code, 'uncommitted row absent, workbench PID retained', session.pid);
  events('kill-verified');
  const present = async () => (await observer.query('SELECT 1 FROM pg_roles WHERE rolname=$1', [role])).rowCount === 1;
  await until('dismissed role preview', () => existsSync(join(root, 'dismissed')));
  assert(await present(), 'Cancel must leave the fixture role untouched');
  events('retained');
  await until('confirmed role removal', async () => !(await present()));
  console.log('NOLOGIN role retained after dismissal and removed after confirmation');
  events('dropped');
  await until('restored SQL editor', () => existsSync(join(root, 'draft-restored')));
  const restored = await activity();
  assert.equal(restored.length, 1);
  assert.notEqual(restored[0].pid, session.pid);
  const draftGuard = async () => (await observer.query(
    'SELECT is_called, last_value::int FROM public.gpui_draft_guard'
  )).rows[0];
  assert.equal((await draftGuard()).is_called, false, 'workbench executed the saved draft');
  events('draft-checked');
  if (externalTunnelRevoke) {
    const marker = join(root, 'active-tunnel');
    await until('mounted SSH session', () => existsSync(marker) && readFileSync(marker).length > 0);
    const path = realpathSync(readFileSync(marker, 'utf8'));
    assert(path.startsWith(realpathSync(root) + '/') && path.endsWith('/host-bindings.json'));
    const grants = JSON.parse(readFileSync(path, 'utf8'));
    const entries = Object.values(grants.entries);
    assert.equal(entries.length, 1);
    assert(entries[0].tunnel && entries[0].expires === 0);
    assert.equal(tunnel.active.size, 1);
    assert.equal((await activity())[0].pid, restored[0].pid);
    const start = Date.now();
    const replacement = join(root, 'filtered-bindings');
    writeFileSync(replacement, JSON.stringify({ ...grants, entries: {} }), { mode: 0o600 });
    renameSync(replacement, path);
    await until('revocation closed mounted tunnel', async () =>
      !tunnel.active.size && !(await activity()).length, 8000);
    console.log('External revocation closed PostgreSQL PID', restored[0].pid, 'in ms', Date.now() - start);
    events('external-closed');
  }
  if (!tunnel) {
    const pid = restored[0].pid;
    await until('in-flight query before revocation', async () => (await activity()).some(row =>
      row.pid === pid && row.state === 'active' && row.query.includes('gpui_revoke_probe')));
    events('revoke-active');
    await until('revocation closed active session', async () => !(await activity()).length, 8000);
    events('closed-active');
    await until('reapproved connection', () => existsSync(join(root, 'reconnected')));
    const [fresh, ...other] = await activity();
    assert(fresh && !other.length && fresh.pid !== pid && fresh.state === 'idle');
    events('revoke-idle');
    await until('revocation closed idle session', async () => !(await activity()).length, 8000);
    events('closed-idle');
    console.log('Live revocation closed active PID', pid, 'and reapproved idle PID', fresh.pid);
  }
  const [code] = await done;
  assert.equal(code, 0);
  assert.match(report, /test result: ok\. 1 passed;/);
  await until('all workbench connections released', async () => !(await activity()).length);
  assert.deepEqual(await draftGuard(), { is_called: true, last_value: 1 });
  await assertNoWrites();
  console.log('Draft restored on new PID', restored[0].pid, 'and executed exactly once after Run');
  if (tunnel) {
    await until('SSH streams released', () => tunnel.active.size === 0);
    // Two test dials, the active session, a cancel stream, a fresh session
    // for the saved draft and a binding test. Revocation prevents a seventh.
    // External revocation also prevents the saved binding test from dialing.
    assert.equal(tunnel.opened, externalTunnelRevoke ? 5 : 6);
    if (sharedMonitor) {
      assert.equal(tunnel.denied, 0);
      assert(tunnel.initial >= 3);
      assert(tunnel.shared + tunnel.viaTerminal >= 6);
      console.log('Monitor polls over the terminal connection with PostgreSQL active', tunnel.viaTerminal);
      assert.equal(tunnel.connections, 2);
      assert.equal(tunnel.shells, 1);
      assert.deepEqual(tunnel.echoes, ['before-removal', 'after-removal']);
      assert(tunnel.concurrent >= 3);
      assert(tunnel.independent >= 6);
      console.log('Monitor polls without a PostgreSQL stream', tunnel.independent);
      console.log('Simultaneous shell, tunnel and sampler', tunnel.concurrent);
      assert(existsSync(join(root, 'monitor-closed')));
      console.log('Monitor polls on the live PostgreSQL SSH connection', tunnel.shared);
    }
    assert(tunnel.sent > 0 && tunnel.received > 0);
    console.log('SSH direct-tcpip streams', tunnel.opened, 'sent', tunnel.sent, 'received', tunnel.received);
  }
  console.log('Same PostgreSQL session recovered, CRUD complete, no remaining workbench connections');
} finally {
  if (reservation.listening) reservation.close();
  if (child && child.exitCode === null && child.signalCode === null) {
    child.kill();
    await done;
  }
  tunnel?.close();
  if (!sleeperClosed) await sleeper.end();
  await observer.end();
  if (running) pg('pg_ctl', '-D', data, '-m', 'fast', '-w', 'stop');
  rmSync(root, { recursive: true, force: true });
}
