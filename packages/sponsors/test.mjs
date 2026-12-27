import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import { route, validate } from './api.mjs';

const admin = 'https://sponsors-admin.netcatty.app';
const catalog = admin + '/api/catalog';
const publicURL = 'https://sponsors.netcatty.app/v1/providers';
const initial = JSON.parse(readFileSync(new URL('./initial.json', import.meta.url)));
export function fixture() {
  const db = new DatabaseSync(':memory:');
  db.exec(readFileSync(new URL('./schema.sql', import.meta.url), 'utf8'));
  db.prepare('INSERT INTO releases(version,providers) VALUES(1,?)').run(JSON.stringify(validate(initial)));
  const DB = {
    prepare(sql) {
      const s = db.prepare(sql);
      let args = [];
      return {
        bind(...v) {
          args = v;
          return this;
        },
        async run() {
          return { meta: s.run(...args) };
        },
        first() {
          return s.get(...args);
        },
        all() {
          return { results: s.all(...args) };
        },
      };
    },
    batch(stmts) {
      return stmts.map((s) => s.all());
    },
  };
  const env = { DB, OWNER: 'owner@example.org', AUD: 'sponsors', ISSUER: 'https://example.org' };
  const html = readFileSync(new URL('./admin.html', import.meta.url), 'utf8');
  return (url, opts = {}, authorized = false) =>
    route(new Request(url, opts), env, { waitUntil() {} }, html, authorized ? async () => true : undefined);
}
test('admin and public hosts are isolated', async () => {
  const run = fixture();
  for (const path of ['/', '/api/catalog', '/api/history/1']) {
    assert.equal(
      (
        await run(admin + path, {
          headers: {
            'Cf-Access-Authenticated-User-Email': 'owner@example.org',
            'Cf-Access-Jwt-Assertion': 'bad',
          },
        })
      ).status,
      403,
    );
    assert.equal((await run(publicURL.replace('/v1/providers', path), {}, true)).status, 404);
  }
  assert.equal((await run(catalog, { method: 'PUT' }, true)).status, 403);
  assert.equal(
    (await run(catalog, { method: 'PUT', headers: { Origin: admin, 'Content-Type': 'application/json' } }))
      .status,
    403,
  );
});
test('publish, stale update, public visibility, aggregate counts and history', async () => {
  const run = fixture();
  const rows = structuredClone(initial);
  rows[1].enabled = false;
  rows[0].apiKey = 'never publish';
  const put = {
    method: 'PUT',
    headers: { Origin: admin, 'Content-Type': 'application/json' },
    body: JSON.stringify({ version: 1, providers: rows }),
  };
  assert.equal((await run(catalog, put, true)).status, 200);
  assert.equal((await run(catalog, put, true)).status, 409);
  const pub = await (await run(publicURL)).json();
  assert.equal(pub.version, 2);
  assert.equal(pub.providers.length, 2);
  assert.ok(!('apiKey' in pub.providers[0]));
  const data = await (await run(catalog, {}, true)).json();
  assert.equal(data.daily[0].requests, 1);
  assert.equal(data.history.length, 2);
  assert.equal((await (await run(admin + '/api/history/1', {}, true)).json()).providers[1].enabled, true);
});
test('reject unsafe or duplicate entries', () => {
  assert.throws(() => validate([...initial, initial[0]]));
  for (const bad of [
    { baseURL: 'http://localhost' },
    { url: 'javascript:void(0)' },
    { id: 'openai' },
    { models: ['../x'] },
    { contextWindow: 0 },
    { copy: {} },
  ])
    assert.throws(() => validate([{ ...initial[0], ...bad }]));
});

test('only a verified Access token for this app and owner is accepted', async (t) => {
  const { generateKeyPair, exportJWK, SignJWT } = await import('jose');
  const { privateKey, publicKey } = await generateKeyPair('RS256');
  const key = { ...(await exportJWK(publicKey)), kid: 'test' };
  t.mock.method(globalThis, 'fetch', async (url) => {
    assert.equal(String(url), 'https://example.org/cdn-cgi/access/certs');
    return Response.json({ keys: [key] });
  });
  const run = fixture();
  async function check(email, aud = 'sponsors', exp = '5m') {
    const token = await new SignJWT({ email })
      .setProtectedHeader({ alg: 'RS256', kid: 'test' })
      .setIssuer('https://example.org')
      .setSubject('user')
      .setExpirationTime(exp)
      .setAudience(aud)
      .sign(privateKey);
    return (await run(catalog, { headers: { 'Cf-Access-Jwt-Assertion': token } })).status;
  }
  assert.equal(await check('owner@example.org'), 200);
  assert.equal(await check('other@example.org'), 403);
  assert.equal(await check('owner@example.org', 'other-app'), 403);
  assert.equal(await check('owner@example.org', 'sponsors', 1), 403);
});

test('payments stay private and adjacent, future and expired terms follow the clock', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1000 * 1000 });
  const run = fixture();
  const rows = structuredClone(initial);
  const term = (id, start, end) => ({
    id,
    minor: 12345,
    currency: 'CNY',
    note: 'private test payment',
    start,
    end,
  });
  rows[0].terms = [term('b', 1100, 1200), term('a', 1000, 1100), term('c', 1300, 1400)];
  rows[1].terms = [term('d', 900, 1000)];
  rows[2].enabled = false;
  const put = (version, providers) =>
    run(
      catalog,
      {
        method: 'PUT',
        headers: { Origin: admin, 'Content-Type': 'application/json' },
        body: JSON.stringify({ version, providers }),
      },
      true,
    );
  assert.equal((await put(1, rows)).status, 200);
  const at = async (now) => {
    t.mock.timers.setTime(now * 1000);
    return (await run(publicURL)).json();
  };
  const pub = await at(1000);
  assert.deepEqual(
    pub.providers.map((p) => p.id),
    [rows[0].id],
  );
  assert.equal(pub.providers[0].expiresAt, 1200);
  for (const key of ['terms', 'minor', 'note', 'private test payment', 'currency'])
    assert.ok(!JSON.stringify(pub).includes('"' + key + '"'));
  assert.equal((await at(1100)).providers.length, 1);
  const gap = await at(1200);
  assert.equal(gap.providers.length, 0);
  assert.equal(gap.refreshAt, 1300);
  assert.equal((await at(1300)).providers.length, 1);
  assert.equal((await at(1400)).providers.length, 0);
  assert.equal((await put(2, initial)).status, 400);
  rows[0].terms[2].end = 1500;
  assert.equal((await put(2, rows)).status, 200);
  assert.equal((await at(1400)).providers[0].expiresAt, 1500);
  const saved = (await (await run(catalog, {}, true)).json()).providers[0].terms;
  assert.deepEqual(
    saved.map((t) => t.id),
    ['a', 'b', 'c'],
  );
  assert.equal(saved[0].minor, 12345);
});
test('bad dates, duplicate records and invalid payments cannot be published', async () => {
  const { publication, publicDirectory } = await import('./api.mjs');
  const term = { id: 't1', start: 100, end: 101, minor: 100, currency: 'USD', note: '' };
  for (const bad of [{ end: 100 }, { minor: -1 }, { minor: 1.2 }, { currency: 'xxx' }, { id: '' }])
    assert.throws(() => publication([{ ...initial[0], terms: [{ ...term, ...bad }] }], initial));
  assert.throws(() => publication([{ ...initial[0], terms: [term, term] }], initial));
  const newRow = publication([{ ...initial[0], id: 'new' }], initial);
  assert.deepEqual(publicDirectory(newRow, 100).providers, []);
  assert.equal(publicDirectory(publication(initial, initial), 100).providers.length, 3);
});
