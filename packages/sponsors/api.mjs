import { nowSeconds, windowAt, validateTerms } from './periods.mjs';
import { createRemoteJWKSet, jwtVerify } from 'jose';

const ADMIN = 'https://sponsors-admin.netcatty.app';
const PUBLIC = 'https://sponsors.netcatty.app';
const MAX = 384 * 1024;
const keys = new Map();
const locales = ['en', 'zh-CN', 'zh-TW', 'es', 'ru', 'ar'];
const reserved = new Set(
  'openai anthropic google gemini ollama openrouter opencode-go qwen deepseek kimi zhipu doubao mimo custom'.split(
    ' ',
  ),
);
const json = (data, status = 200) =>
  Response.json(data, {
    status,
    headers: { 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff' },
  });
const fail = (message, status) => json({ error: message }, status);
function check(v, msg) {
  if (!v) throw new Error(msg);
}
function text(s, max, min = 0) {
  check(
    typeof s === 'string' && s.length <= max && s.trim().length >= min && !/[\x00-\x1f\x7f]/.test(s),
    '请检查文字长度、空值和换行符',
  );
  return s.trim();
}
function https(raw, api) {
  const url = new URL(text(raw, 512, 1));
  check(
    !raw.includes('\\') &&
      !raw.includes('"') &&
      url.protocol === 'https:' &&
      !url.username &&
      !url.password &&
      !url.hash &&
      (!api || !url.search) &&
      /^[a-z0-9.-]+\.[a-z]{2,}$/.test(url.hostname) &&
      !/\.(localhost|internal|local)$/.test(url.hostname),
    '请输入有效的公网 HTTPS 地址',
  );
  return url.href;
}
function list(arr, limit) {
  check(Array.isArray(arr) && arr.length <= limit, '列表过长');
  return [...new Set(arr.map((x) => text(x, 128, 1)))];
}
export function validate(rows) {
  const ids = new Set();
  check(Array.isArray(rows) && rows.length <= 48, '最多支持 48 个提供商');
  return rows.map((row) => {
    const id = text(row.id, 40, 1);
    check(/^[a-z][a-z0-9-]*$/.test(id) && !reserved.has(id) && !ids.has(id), '标识重复、被占用或格式错误');
    ids.add(id);
    const { enabled, style, format, contextWindow } = row;
    check(
      typeof enabled === 'boolean' &&
        ['openai', 'anthropic', 'google'].includes(style) &&
        ['chat', 'responses'].includes(format),
      '协议或状态无效',
    );
    check(
      contextWindow === null ||
        (Number.isSafeInteger(contextWindow) && contextWindow >= 32000 && contextWindow <= 10000000),
      '上下文窗口请留空或填写 32000 至 10000000 的整数',
    );
    const models = list(row.models, 100);
    check(
      models.length && models.every((m) => /^[a-zA-Z0-9][a-zA-Z0-9_:.+\/-]*$/.test(m) && !m.includes('..')),
      '请填写有效的模型 ID',
    );
    const icon = text(row.icon, 32768);
    check(
      !icon || /^data:image\/png;base64,iVBORw0KGgo[A-Za-z0-9+/]+=*$/.test(icon),
      '请使用小于 24 KB 的 PNG 图标',
    );
    if (icon) {
      const bytes = atob(icon.split(',')[1]);
      const view = new DataView(Uint8Array.from(bytes, (x) => x.charCodeAt(0)).buffer);
      check(
        bytes.length >= 33 &&
          view.getUint32(8) === 13 &&
          bytes.slice(12, 16) === 'IHDR' &&
          [16, 20].every((i) => view.getUint32(i) > 0 && view.getUint32(i) <= 256),
        '请使用尺寸不超过 256 × 256 的 PNG',
      );
    }
    const copy = {};
    for (const lang of locales) {
      const c = row.copy?.[lang];
      if (!c) continue;
      copy[lang] = {
        name: text(c.name, 64, 1),
        badge: text(c.badge, 48),
        tagline: text(c.tagline, 160),
        description: text(c.description, 1200),
        cta: text(c.cta, 64, 1),
      };
    }
    check(copy.en, '请填写默认文案');
    return {
      id,
      enabled,
      baseURL: https(row.baseURL, true),
      url: https(row.url, false),
      style,
      format,
      contextWindow,
      models,
      aliases: list(row.aliases, 40),
      icon,
      copy,
    };
  });
}

// Only the original untimed listings can continue without a ledger.
// Never accept a rollback or an old client silently erasing a payment.
export function publication(input, previous) {
  const rows = validate(input);
  const old = new Map(previous.map((r) => [r.id, r]));
  const result = rows.map((r, i) => {
    const prior = old.get(r.id);
    old.delete(r.id);
    const terms = input[i].terms;
    if (terms == null && prior && prior.terms == null) return r;
    const checked = validateTerms(terms ?? []);
    const ids = new Set(checked.map((t) => t.id));
    check(!prior?.terms?.some((t) => !ids.has(t.id)), '不能丢弃已有赞助记录');
    return { ...r, terms: checked };
  });
  check(![...old.values()].some((r) => r.terms?.length), '已有赞助记录，请改用下架');
  return result;
}
export function publicDirectory(input, now) {
  let refreshAt = null;
  const providers = [];
  // Build the public response from an allowlist, never from private payment rows.
  validate(input).forEach((r, i) => {
    if (!r.enabled) return;
    const w = windowAt(input[i], now);
    if (w.active) providers.push(w.end ? { ...r, expiresAt: w.end } : r);
    const boundary = w.end ?? w.next;
    if (boundary) refreshAt = Math.min(refreshAt ?? boundary, boundary);
  });
  return { providers, refreshAt };
}
export async function owner(request, env) {
  const token = request.headers.get('Cf-Access-Jwt-Assertion');
  if (!token || !env.OWNER || !env.AUD || !env.ISSUER) return false;
  if (!keys.has(env.ISSUER))
    keys.set(env.ISSUER, createRemoteJWKSet(new URL('/cdn-cgi/access/certs', env.ISSUER)));
  try {
    const { payload } = await jwtVerify(token, keys.get(env.ISSUER), {
      issuer: env.ISSUER,
      audience: env.AUD,
      algorithms: ['RS256'],
      requiredClaims: ['email', 'exp', 'sub'],
    });
    return payload.email.toLowerCase() === env.OWNER.toLowerCase();
  } catch {
    return false;
  }
}
async function readBody(request) {
  const reader = request.body?.getReader();
  const decoder = new TextDecoder('utf-8', { fatal: true });
  let size = 0,
    data = '';
  while (reader) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > MAX) {
      await reader.cancel();
      throw new Error('目录超过 384 KB，请压缩图标或缩短文案');
    }
    data += decoder.decode(value, { stream: true });
  }
  return JSON.parse(data + decoder.decode());
}
export async function route(req, env, ctx, html, authorize = owner) {
  const { origin, pathname } = new URL(req.url);
  const db = env.DB;
  const latest = 'SELECT * FROM releases ORDER BY version DESC LIMIT 1';
  if (origin === PUBLIC && pathname === '/v1/providers' && req.method === 'GET') {
    const row = await db.prepare(latest).first();
    if (!row) return fail('Catalog unavailable', 503);
    ctx.waitUntil(
      db
        .prepare("INSERT INTO daily VALUES(date('now'),1) ON CONFLICT(day) DO UPDATE SET requests=requests+1")
        .run()
        .catch(() => console.warn('Counter unavailable')),
    );
    const { providers, refreshAt } = publicDirectory(JSON.parse(row.providers), nowSeconds());
    return json({ schema: 1, version: row.version, providers, refreshAt });
  }
  if (origin !== ADMIN) return fail('Not found', 404);
  if (!(await authorize(req, env))) return fail('Forbidden', 403);
  if (pathname === '/' && req.method === 'GET') {
    const nonce = crypto.randomUUID();
    return new Response(html.replace('nonce="NONCE"', 'nonce="' + nonce + '"'), {
      headers: {
        'Content-Type': 'text/html; charset=utf-8',
        'Cache-Control': 'private, no-store',
        'Content-Security-Policy':
          "default-src 'none'; script-src 'nonce-" +
          nonce +
          "'; style-src 'unsafe-inline'; img-src data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        'X-Content-Type-Options': 'nosniff',
        'Referrer-Policy': 'no-referrer',
      },
    });
  }
  if (pathname === '/api/catalog' && req.method === 'GET') {
    const [current, history, daily] = await db.batch([
      db.prepare(latest),
      db.prepare('SELECT version,published FROM releases ORDER BY version DESC LIMIT 25'),
      db.prepare("SELECT * FROM daily WHERE day>=date('now','-29 days') ORDER BY day"),
    ]);
    const row = current.results[0];
    return json({
      version: row?.version ?? 0,
      providers: row ? JSON.parse(row.providers) : [],
      history: history.results,
      daily: daily.results,
      now: nowSeconds(),
      today: new Date().toISOString().slice(0, 10),
    });
  }
  if (pathname === '/api/catalog' && req.method === 'PUT') {
    if (req.headers.get('Origin') !== ADMIN || req.headers.get('Content-Type') !== 'application/json')
      return fail('Forbidden', 403);
    let rows, version;
    try {
      const body = await readBody(req);
      version = body.version;
      check(Number.isSafeInteger(version) && version >= 0, '版本无效');
      const prior = await db.prepare(latest).first();
      if (version !== (prior?.version ?? 0)) return fail('已有更新，请重新载入后再发布', 409);
      rows = publication(body.providers, prior ? JSON.parse(prior.providers) : []);
      check(new TextEncoder().encode(JSON.stringify(rows)).length <= MAX - 128, '目录太大');
    } catch (e) {
      return fail(e.message, 400);
    }
    const write = await db
      .prepare(
        'INSERT INTO releases (version,providers) SELECT ?,? WHERE (SELECT COALESCE(MAX(version),0) FROM releases)=?',
      )
      .bind(version + 1, JSON.stringify(rows), version)
      .run();
    if (!write.meta.changes) return fail('已有更新，请重新载入后再发布', 409);
    return json({ version: version + 1 });
  }
  const match = pathname.match(/^\/api\/history\/(\d+)$/);
  if (match && req.method === 'GET') {
    const row = await db
      .prepare('SELECT providers FROM releases WHERE version=?')
      .bind(Number(match[1]))
      .first();
    if (row) return json({ providers: JSON.parse(row.providers) });
  }
  return fail('Not found', 404);
}
