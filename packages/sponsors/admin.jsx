import { useState, useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import { Button } from '@cloudflare/kumo/components/button';
import { Badge } from '@cloudflare/kumo/components/badge';
import { Input } from '@cloudflare/kumo/components/input';
import { Dialog } from '@cloudflare/kumo/components/dialog';
import { Table } from '@cloudflare/kumo/components/table';
import {
  Buildings,
  Receipt,
  ChartBar,
  ClockCounterClockwise,
  Plus,
  ArrowUpRight,
  ArrowLeft,
  ArrowUp,
  ArrowDown,
  PencilSimple,
  Eye,
  X,
  SignOut,
  MagnifyingGlass,
  CalendarBlank,
  Money,
  CheckCircle,
  ArrowClockwise,
  CloudArrowUp,
  CaretRight,
  WarningCircle,
} from '@phosphor-icons/react';
import '@cloudflare/kumo/styles/standalone';
import './admin.css';
import { listing, nowSeconds, validateTerms } from './periods.mjs';
import hualong from '../../app/assets/ai/providers/hualong-ai.png';
import marucode from '../../app/assets/ai/providers/marucode.png';
import zhenapi from '../../app/assets/ai/providers/zhenapi.svg';

const logos = { hualong, zhenapi, marucode };
const langs = {
  en: 'English · 默认',
  'zh-CN': '简体中文',
  'zh-TW': '繁體中文',
  ru: 'Русский',
  ar: 'العربية',
  es: 'Español',
};
const blank = () => ({
  id: '',
  enabled: true,
  baseURL: '',
  url: '',
  style: 'openai',
  format: 'responses',
  contextWindow: null,
  models: [],
  aliases: [],
  icon: '',
  terms: [],
  copy: { en: { name: '', badge: '', tagline: '', description: '', cta: 'Get API Key' } },
});
const label = (r) => (r.copy['zh-CN'] || r.copy.en).name;
const split = (s) =>
  s
    .split(/[\n,，]/)
    .map((x) => x.trim())
    .filter(Boolean);
const local = (t) => new Date((t + 28800) * 1000).toISOString().slice(0, 16);
const fromLocal = (s) => Date.parse(s + '+08:00') / 1000;
const stamp = (t) => local(t).replace('T', ' ');
const currencyNames = { CNY: '人民币', USD: '美元', HKD: '港币', EUR: '欧元', USDT: 'USDT' };
const money = (minor, currency) =>
  new Intl.NumberFormat('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(minor / 100) +
  ' ' +
  currency;
function totals(items) {
  const sums = new Map();
  for (const t of items) sums.set(t.currency, (sums.get(t.currency) || 0) + t.minor);
  return sums.size ? [...sums].map(([c, v]) => <div key={c}>{money(v, c)}</div>) : '—';
}
function addMonths(start, n) {
  const d = new Date((start + 28800) * 1000),
    day = d.getUTCDate();
  d.setUTCDate(1);
  d.setUTCMonth(d.getUTCMonth() + n + 1, 0);
  d.setUTCDate(Math.min(day, d.getUTCDate()));
  return d.getTime() / 1000 - 28800;
}
async function request(path, body) {
  const res = await fetch(
    '/api/' + path,
    body
      ? { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }
      : {},
  );
  if (!res.headers.get('content-type')?.includes('application/json'))
    throw Error('登录已过期，请刷新页面重新登录');
  const data = await res.json();
  if (!res.ok) throw Error(data.error);
  return data;
}
function Logo({ r }) {
  const src = r.icon || (Object.hasOwn(logos, r.id) ? logos[r.id] : null);
  return src ? (
    <img className="logo" src={src} alt="" />
  ) : (
    <span className="logo">{label(r).slice(0, 1) || '+'}</span>
  );
}
function State({ r, now }) {
  const s = listing(r, now).state;
  return (
    <Badge
      variant={
        { 展示中: 'success', 即将到期: 'warning', 待补录: 'info', 未开始: 'info', 已到期: 'error' }[s] ||
        'secondary'
      }
    >
      {s}
    </Badge>
  );
}
function Grid({ headers, children }) {
  return (
    <div className="scroll">
      <Table>
        <Table.Header>
          <Table.Row>
            {headers.map((h) => (
              <Table.Head key={h}>{h}</Table.Head>
            ))}
          </Table.Row>
        </Table.Header>
        <Table.Body>{children}</Table.Body>
      </Table>
    </div>
  );
}
function Modal({ title, open, close, children, footer }) {
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(v) => {
        if (!v) close();
      }}
    >
      <Dialog size="lg" className="popup">
        <div className="between modalHead">
          <Dialog.Title>{title}</Dialog.Title>
          <Button variant="ghost" aria-label="关闭" onClick={close}>
            <X size={18} />
          </Button>
        </div>
        <div className="modalBody">{children}</div>
        {footer && <div className="actions">{footer}</div>}
      </Dialog>
    </Dialog.Root>
  );
}
function Field({ title, children }) {
  return (
    <label className="field">
      <span>{title}</span>
      {children}
    </label>
  );
}
function TextField({ title, value, set, ...props }) {
  return (
    <Field title={title}>
      <Input aria-label={title} value={value ?? ''} onChange={(e) => set(e.target.value)} {...props} />
    </Field>
  );
}
function Choices({ title, options, value, set, disabled }) {
  return (
    <Field title={title}>
      <select disabled={disabled} value={value} onChange={(e) => set(e.target.value)}>
        {Object.entries(options).map(([v, l]) => (
          <option key={v} value={v}>
            {l}
          </option>
        ))}
      </select>
    </Field>
  );
}
const Errors = ({ error }) =>
  error && (
    <div role="alert" className="notice">
      <WarningCircle size={18} />
      {error}
    </div>
  );

function Payment({ r, term, save, close, now }) {
  const terms = r.terms || [],
    last = terms.reduce((a, t) => (!a || t.end > a.end ? t : a), null);
  const start = Math.max(Math.floor(now / 60) * 60, last?.end || 0);
  const [from, F] = useState(local(term?.start ?? start)),
    [until, U] = useState(local(term?.end ?? addMonths(start, 1)));
  const [amount, A] = useState(term ? (term.minor / 100).toFixed(2) : ''),
    [currency, C] = useState(term?.currency || last?.currency || 'CNY'),
    [note, N] = useState(term?.note || ''),
    [error, E] = useState('');
  function submit(e) {
    e.preventDefault();
    try {
      if (!/^\d{1,10}(\.\d{1,2})?$/.test(amount.trim())) throw Error('请输入非负金额，最多保留两位小数');
      const fresh = {
        id: term?.id || crypto.randomUUID(),
        start: fromLocal(from),
        end: fromLocal(until),
        minor: Math.round(Number(amount) * 100),
        currency,
        note,
      };
      const next = validateTerms([...terms.filter((t) => t.id !== fresh.id), fresh]);
      save({ ...r, terms: next });
    } catch (e) {
      E(e.message);
    }
  }
  const overlap = terms.some(
    (t) => t.id !== term?.id && t.start < fromLocal(until) && t.end > fromLocal(from),
  );
  return (
    <form onSubmit={submit} className="stack">
      <div className="row">
        <Logo r={r} />
        <div>
          <b>{label(r)}</b>
          <div className="muted">{last ? '上次到期时间为 ' + stamp(last.end) : '首次登记赞助'}</div>
        </div>
      </div>
      <div className="pair">
        <TextField title="实收金额" value={amount} set={A} inputMode="decimal" placeholder="0.00" required />
        <Choices title="币种" value={currency} set={C} options={currencyNames} />
      </div>
      <TextField title="开始时间 · 北京时间" type="datetime-local" value={from} set={F} required />
      <TextField title="到期时间 · 北京时间" type="datetime-local" value={until} set={U} required />
      <div className="row wrap">
        {[1, 3, 6, 12].map((n) => (
          <Button
            key={n}
            type="button"
            disabled={!Number.isFinite(fromLocal(from))}
            onClick={() => U(local(addMonths(fromLocal(from), n)))}
          >
            {n} 个月
          </Button>
        ))}
      </div>
      <div className="muted">
        从开始时间计算，到期时自动停止展示。{overlap ? '这段时间和其他记录重叠，展示期会合并。' : ''}
        {!r.enabled ? '该提供商已手动下架，需另外上架。' : ''}
      </div>
      <Field title="备注 · 仅管理员可见">
        <textarea
          rows={2}
          maxLength={300}
          placeholder="例如收款方式、订单号"
          value={note}
          onChange={(e) => N(e.target.value)}
        />
      </Field>
      <Errors error={error} />
      <div className="actions">
        <Button type="button" onClick={close}>
          取消
        </Button>
        <Button type="submit" variant="primary">
          保存到草稿
        </Button>
      </div>
    </form>
  );
}

function Editor({ original, rows, save, close }) {
  const [r, R] = useState(() => structuredClone(original || blank())),
    [tab, T] = useState(0),
    [lang, L] = useState(original ? 'zh-CN' : 'en'),
    [error, E] = useState('');
  const [models, M] = useState(r.models.join('\n')),
    [aliases, A] = useState(r.aliases.join(', '));
  const patch = (obj) => R((old) => ({ ...old, ...obj }));
  const copy = r.copy[lang] || r.copy.en;
  function update(k, v) {
    patch({ copy: { ...r.copy, [lang]: { ...copy, [k]: v } } });
  }
  function submit(e) {
    e.preventDefault();
    const id = r.id.trim();
    if (!/^[a-z][a-z0-9-]{0,39}$/.test(id) || rows.some((x) => x !== original && x.id === id))
      return E('标识请用小写字母开头，可含数字和短横线，不能重复');
    if (!r.copy.en.name.trim() || Object.values(r.copy).some((c) => !c.name.trim() || !c.cta.trim())) {
      T(1);
      L(Object.keys(r.copy).find((k) => !r.copy[k].name.trim() || !r.copy[k].cta.trim()) || 'en');
      return E('请补全名称和按钮文字');
    }
    if (
      !URL.canParse(r.baseURL) ||
      !URL.canParse(r.url) ||
      !r.baseURL.startsWith('https://') ||
      !r.url.startsWith('https://') ||
      !split(models).length
    ) {
      T(0);
      return E('请填写两个 HTTPS 地址和模型列表');
    }
    save({ ...r, id, models: split(models), aliases: split(aliases) });
  }
  return (
    <form onSubmit={submit} className="stack">
      <div className="tabs">
        {['接口配置', '展示文案', '图标与搜索'].map((s, i) => (
          <button type="button" key={s} className={tab === i ? 'sel' : ''} onClick={() => T(i)}>
            {s}
          </button>
        ))}
      </div>
      {tab === 0 && (
        <>
          <div className="pair">
            <TextField
              title="唯一标识"
              disabled={!!original}
              value={r.id}
              set={(v) => patch({ id: v })}
              placeholder="example"
            />
            <TextField
              title="上下文窗口"
              type="number"
              min={32000}
              max={10000000}
              placeholder="模型默认值"
              value={r.contextWindow}
              set={(v) => patch({ contextWindow: v === '' ? null : Number(v) })}
            />
          </div>
          <TextField
            title="API 基础地址"
            value={r.baseURL}
            set={(v) => patch({ baseURL: v })}
            placeholder="https://api.example.com/v1"
          />
          <div className="pair">
            <Choices
              title="默认协议"
              value={r.style}
              options={{ openai: 'OpenAI', anthropic: 'Anthropic', google: 'Google' }}
              set={(v) => patch({ style: v })}
            />
            <Choices
              title="OpenAI 请求格式"
              value={r.format}
              disabled={r.style !== 'openai'}
              options={{ responses: 'Responses', chat: 'Chat Completions' }}
              set={(v) => patch({ format: v })}
            />
          </div>
          <Field title="模型 ID · 每行一个，首行为默认模型">
            <textarea rows={4} value={models} onChange={(e) => M(e.target.value)} />
          </Field>
          <TextField
            title="注册或领券链接"
            value={r.url}
            set={(v) => patch({ url: v })}
            placeholder="https://example.com/register"
          />
          {!original && <div className="muted">创建后请登记赞助，生效前不会公开展示。</div>}
        </>
      )}
      {tab === 1 && (
        <>
          <Choices title="语言 · 缺少翻译时显示英文" options={langs} value={lang} set={L} />
          {Object.entries({
            name: '显示名称',
            badge: '角标',
            tagline: '副标题',
            description: '赞助说明',
            cta: '按钮文字',
          }).map(([k, title]) =>
            k === 'description' ? (
              <Field title={title} key={k}>
                <textarea rows={4} value={copy[k]} onChange={(e) => update(k, e.target.value)} />
              </Field>
            ) : (
              <TextField key={k} title={title} value={copy[k]} set={(v) => update(k, v)} />
            ),
          )}
          {lang !== 'en' && (
            <Button
              type="button"
              onClick={() => {
                const next = { ...r.copy };
                delete next[lang];
                patch({ copy: next });
              }}
            >
              改用英文文案
            </Button>
          )}
        </>
      )}
      {tab === 2 && (
        <>
          <TextField title="搜索关键词 · 逗号分隔" value={aliases} set={A} />
          <Field title="上传 PNG 图标 · 最大 256 × 256，24 KB">
            <input
              type="file"
              accept="image/png"
              onChange={(e) => {
                const f = e.target.files[0];
                if (!f) return;
                if (f.size > 24500 || f.type !== 'image/png') return E('请选择不超过 24 KB 的 PNG');
                const reader = new FileReader();
                reader.onload = () => patch({ icon: reader.result });
                reader.readAsDataURL(f);
              }}
            />
          </Field>
          <div className="row">
            <Logo r={r} />
            <Button type="button" onClick={() => patch({ icon: '' })}>
              恢复默认图标
            </Button>
          </div>
        </>
      )}
      <Errors error={error} />
      <div className="actions">
        <Button type="button" onClick={close}>
          取消
        </Button>
        <Button type="submit" variant="primary">
          保存到草稿
        </Button>
      </div>
    </form>
  );
}
function Ledger({ entries, open, edit }) {
  return entries.length ? (
    <Grid headers={['赞助商', '实收金额', '开始时间', '到期时间', '备注', '操作']}>
      {entries.map(({ r, t }) => (
        <Table.Row key={r.id + t.id}>
          <Table.Cell>
            <button className="link" onClick={() => open(r)}>
              {label(r)}
            </button>
          </Table.Cell>
          <Table.Cell>{money(t.minor, t.currency)}</Table.Cell>
          <Table.Cell>{stamp(t.start)}</Table.Cell>
          <Table.Cell>{stamp(t.end)}</Table.Cell>
          <Table.Cell>
            <div className="memo">{t.note || '—'}</div>
          </Table.Cell>
          <Table.Cell>
            <Button onClick={() => edit(r, t)} variant="ghost">
              <PencilSimple />
              编辑
            </Button>
          </Table.Cell>
        </Table.Row>
      ))}
    </Grid>
  ) : (
    <div className="empty">还没有赞助记录</div>
  );
}
function App() {
  const [data, D] = useState(null),
    [rows, R] = useState([]),
    [page, P] = useState(0),
    [selected, S] = useState(''),
    [modal, M] = useState(null),
    [q, Q] = useState(''),
    [filter, F] = useState(''),
    [dirty, B] = useState(false),
    [busy, U] = useState(false),
    [error, E] = useState(''),
    [clock, K] = useState(nowSeconds),
    [message, Z] = useState('');
  async function load() {
    const d = await request('catalog');
    D({ ...d, offset: d.now - nowSeconds() });
    R(d.providers);
    B(false);
  }
  useEffect(() => {
    load().catch((e) => E(e.message));
    const timer = setInterval(() => K(nowSeconds()), 1000);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    if (!dirty) return;
    const fn = (e) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', fn);
    return () => window.removeEventListener('beforeunload', fn);
  }, [dirty]);
  useEffect(() => {
    if (!message) return;
    const id = setTimeout(() => Z(''), 4500);
    return () => clearTimeout(id);
  }, [message]);
  if (!data) return <div className="empty">{error || '正在加载赞助商…'}</div>;
  const now = clock + data.offset;
  const selectedRow = rows.find((r) => r.id === selected);
  const visible = rows.filter((r) => listing(r, now).visible),
    due = rows.filter((r) => listing(r, now).state === '即将到期');
  const entries = rows
    .flatMap((r) => (r.terms || []).map((t) => ({ r, t })))
    .sort((a, b) => b.t.start - a.t.start);
  const filtered = rows.filter(
    (r) =>
      (!filter || listing(r, now).state === filter) &&
      [label(r), r.id, r.copy.en.name, r.baseURL].join(' ').toLowerCase().includes(q.trim().toLowerCase()),
  );
  const navigate = (page, id = '') => {
    P(page);
    S(id);
    window.scrollTo(0, 0);
  };
  const open = (r) => navigate(0, r.id);
  function change(next) {
    R(next);
    B(true);
    M(null);
    E('');
    Z('已保存到草稿，请发布更改');
  }
  function save(r) {
    change(modal.r ? rows.map((x) => (x === modal.r ? r : x)) : [...rows, r]);
    if (!modal.r) open(r);
  }
  function move(r, d) {
    const next = [...rows],
      i = rows.indexOf(r);
    next.splice(i, 1);
    next.splice(i + d, 0, r);
    change(next);
  }
  const payment = (r, t) =>
    M({ type: 'payment', title: t ? '编辑赞助记录' : r.terms?.length ? '续期' : '登记赞助', r, term: t });
  const editor = (r) => M({ type: 'edit', title: r ? '编辑赞助商' : '新增赞助商', r });
  const close = () => {
    if (!busy) M(null);
  };
  const publish = async () => {
    U(true);
    E('');
    try {
      await request('catalog', { version: data.version, providers: rows });
      B(false);
      M(null);
      await load();
      Z('已发布，下一次目录刷新时生效');
    } catch (e) {
      E(e.message);
      M(null);
    } finally {
      U(false);
    }
  };
  async function restore(v) {
    U(true);
    try {
      const old = (await request('history/' + v)).providers;
      const restored = old.map((r) => {
        const current = rows.find((x) => x.id === r.id);
        return { ...r, terms: current ? current.terms : (r.terms ?? []) };
      });
      for (const r of rows)
        if (r.terms?.length && !old.some((x) => x.id === r.id)) restored.push({ ...r, enabled: false });
      change(restored);
      navigate(0);
    } catch (e) {
      E(e.message);
      M(null);
    } finally {
      U(false);
    }
  }
  const nav = [
    ['赞助商', Buildings],
    ['赞助明细', Receipt],
    ['目录访问', ChartBar],
    ['发布记录', ClockCounterClockwise],
  ];
  const title = selectedRow ? label(selectedRow) : nav[page][0];
  const renew = (r) => (
    <Button onClick={() => payment(r)}>
      {r.terms?.length ? <ArrowClockwise /> : <Plus />}
      {r.terms?.length ? '续期' : '登记赞助'}
    </Button>
  );
  const counts = new Map(data.daily.map((d) => [d.day, d.requests])),
    peak = Math.max(1, ...counts.values());
  return (
    <>
      <header>
        <div className="wrapBox between">
          <div className="row">
            <span className="brandIcon">
              <svg width="24" height="24" viewBox="0 0 24 24">
                <path fill="white" d="M3 10 4 3 9 6Q12 5 15 6L20 3 21 10Q25 21 12 21T3 10" />
                <path
                  stroke="#0875ee"
                  fill="none"
                  strokeLinecap="round"
                  d="M6 12q2-2 3 0m6 0q1-2 3 0m-8 3q2 2 4 0"
                />
              </svg>
            </span>
            <h2>Netcatty</h2>
            <span className="sep">/</span>
            <span className="muted">赞助管理</span>
          </div>
          <div className="row">
            <span className="muted hide">管理员</span>
            <a href="/cdn-cgi/access/logout">
              <SignOut />
              退出登录
            </a>
          </div>
        </div>
      </header>
      <nav>
        <div className="wrapBox tabs">
          {nav.map(([name, Icon], i) => (
            <button key={name} className={page === i ? 'sel' : ''} onClick={() => navigate(i)}>
              <Icon />
              {name}
            </button>
          ))}
        </div>
      </nav>
      <main className="wrapBox">
        {selectedRow && (
          <button className="back" onClick={() => navigate(0)}>
            <ArrowLeft />
            返回赞助商
          </button>
        )}
        <div className="between title wrap">
          <div>
            <div className="row">
              {selectedRow && <Logo r={selectedRow} />}
              <h1>{title}</h1>
              {selectedRow && <State r={selectedRow} now={now} />}
            </div>
            <p className="muted">
              {selectedRow
                ? selectedRow.id
                : [
                    '管理展示顺序、赞助期限与提供商配置。',
                    '按开始时间排序，所有赞助时间均为北京时间。',
                    '按 UTC 日汇总目录请求，包含重复访问和测试请求。',
                    '可恢复最近 25 次发布的目录配置，保留当前赞助明细。',
                  ][page]}
            </p>
          </div>
          <div className="row wrap">
            {page === 0 &&
              (selectedRow ? (
                <>
                  <Button onClick={() => editor(selectedRow)}>
                    <PencilSimple />
                    编辑赞助商
                  </Button>
                  {renew(selectedRow)}
                </>
              ) : (
                <>
                  <Button onClick={() => M({ type: 'preview', title: '上架预览' })}>
                    <Eye />
                    预览
                  </Button>
                  <Button variant="primary" onClick={() => editor(null)}>
                    <Plus />
                    新增赞助商
                  </Button>
                </>
              ))}
          </div>
        </div>
        <Errors error={error} />
        {dirty && (
          <div className="draft between wrap">
            <span>有未发布的修改 · 当前版本 v{data.version}</span>
            <div className="row">
              <Button onClick={() => M({ type: 'discard', title: '放弃所有草稿修改？' })}>放弃修改</Button>
              <Button variant="primary" onClick={() => M({ type: 'publish', title: '确认发布更改？' })}>
                <CloudArrowUp />
                发布更改
              </Button>
            </div>
          </div>
        )}
        {page === 0 && !selectedRow && (
          <>
            <div className="stats panel">
              {[
                [CheckCircle, '当前展示', visible.length, 'green'],
                [CalendarBlank, '7 天内到期', due.length, 'orange'],
                [Receipt, '赞助笔数', entries.length, 'blue'],
                [Money, '累计实收', totals(entries.map((e) => e.t)), 'violet'],
              ].map(([Icon, name, value, color]) => (
                <div key={name}>
                  <span className={'statIcon ' + color}>
                    <Icon size={21} />
                  </span>
                  <div>
                    <div className="muted">{name}</div>
                    <h2>{value}</h2>
                  </div>
                </div>
              ))}
            </div>
            <section className="panel overview">
              <div className="between toolbar wrap">
                <div className="row wrap">
                  <div className="search">
                    <MagnifyingGlass />
                    <Input
                      aria-label="搜索赞助商"
                      placeholder="搜索赞助商、标识或域名"
                      value={q}
                      onChange={(e) => Q(e.target.value)}
                    />
                  </div>
                  <select aria-label="筛选展示状态" value={filter} onChange={(e) => F(e.target.value)}>
                    <option value="">全部状态</option>
                    {['展示中', '即将到期', '未开始', '已到期', '已下架', '待登记', '待补录'].map((v) => (
                      <option key={v}>{v}</option>
                    ))}
                  </select>
                </div>
                <span className="muted">共 {filtered.length} 家</span>
              </div>
              <Grid headers={['赞助商', '展示状态', '到期时间 · 北京时间', '累计实收', '操作']}>
                {filtered.map((r) => {
                  const w = listing(r, now);
                  const t =
                    w.end || w.next || (r.terms?.length ? Math.max(...r.terms.map((t) => t.end)) : null);
                  return (
                    <Table.Row key={r.id}>
                      <Table.Cell>
                        <button className="row company" onClick={() => open(r)}>
                          <Logo r={r} />
                          <span>
                            <b>{label(r)}</b>
                            <span className="muted domain">{new URL(r.baseURL).host}</span>
                          </span>
                        </button>
                      </Table.Cell>
                      <Table.Cell>
                        <State r={r} now={now} />
                      </Table.Cell>
                      <Table.Cell>
                        {t ? (
                          <>
                            {w.next && !w.active ? '开始于 ' : ''}
                            {stamp(t)}
                          </>
                        ) : (
                          '—'
                        )}
                      </Table.Cell>
                      <Table.Cell>{totals(r.terms || [])}</Table.Cell>
                      <Table.Cell>
                        <div className="row tight">
                          {renew(r)}
                          <Button variant="ghost" onClick={() => editor(r)}>
                            编辑
                          </Button>
                          <Button variant="ghost" onClick={() => open(r)}>
                            详情
                            <CaretRight />
                          </Button>
                        </div>
                      </Table.Cell>
                    </Table.Row>
                  );
                })}
              </Grid>
              {!filtered.length && <div className="empty">没有匹配的赞助商</div>}
              <div className="foot between wrap">
                <span>
                  {rows.some((r) => r.terms == null)
                    ? '待补录的旧赞助商继续展示，登记首笔后按期限自动上下架。'
                    : '已到期的赞助商保留在后台，续期后按新时间展示。'}
                </span>
                <span>版本 v{data.version}</span>
              </div>
            </section>
          </>
        )}
        {selectedRow && (
          <>
            <div className="panel pad stack">
              <div className="between wrap">
                <h2>提供商配置</h2>
                <div className="row wrap">
                  <Button disabled={rows.indexOf(selectedRow) === 0} onClick={() => move(selectedRow, -1)}>
                    <ArrowUp />
                    上移
                  </Button>
                  <Button
                    disabled={rows.indexOf(selectedRow) === rows.length - 1}
                    onClick={() => move(selectedRow, 1)}
                  >
                    <ArrowDown />
                    下移
                  </Button>
                  <Button
                    onClick={() =>
                      change(rows.map((r) => (r === selectedRow ? { ...r, enabled: !r.enabled } : r)))
                    }
                  >
                    {selectedRow.enabled ? '下架' : '上架'}
                  </Button>
                  {!selectedRow.terms?.length && (
                    <Button
                      variant="secondary-destructive"
                      onClick={() => M({ type: 'remove', title: '移除这家赞助商？' })}
                    >
                      移除
                    </Button>
                  )}
                </div>
              </div>
              <div className="facts">
                {Object.entries({
                  累计实收: totals(selectedRow.terms || []),
                  展示顺序: rows.indexOf(selectedRow) + 1,
                  协议:
                    selectedRow.style + (selectedRow.style === 'openai' ? ' · ' + selectedRow.format : ''),
                  上下文窗口: selectedRow.contextWindow || '自动',
                  'API 基础地址': selectedRow.baseURL,
                  注册链接: selectedRow.url,
                  默认模型: selectedRow.models[0],
                  可选模型: selectedRow.models.join('、'),
                }).map(([k, v]) => (
                  <div key={k}>
                    <p className="muted">{k}</p>
                    {v}
                  </div>
                ))}
              </div>
            </div>
            <section className="panel">
              <h2 className="pad">赞助明细 · 北京时间</h2>
              <Ledger entries={entries.filter(({ r }) => r === selectedRow)} open={open} edit={payment} />
            </section>
          </>
        )}
        {page === 1 && (
          <section className="panel">
            <div className="between pad">
              <h2>共 {entries.length} 笔</h2>
              <div className="row">累计实收 {totals(entries.map((e) => e.t))}</div>
            </div>
            <Ledger entries={entries} open={open} edit={payment} />
          </section>
        )}
        {page === 2 && (
          <section className="panel pad">
            <div className="between">
              <h2>近 30 天 · {data.daily.reduce((a, v) => a + v.requests, 0)} 次请求</h2>
              <span>今日 {counts.get(data.today) || 0} 次</span>
            </div>
            <div className="chart">
              {Array.from({ length: 30 }, (_, i) => {
                const day = new Date(Date.parse(data.today) - (29 - i) * 86400000).toISOString().slice(0, 10);
                const n = counts.get(day) || 0;
                return (
                  <div
                    key={day}
                    title={day + ' · ' + n}
                    style={{ height: Math.max(1, (100 * n) / peak) + '%' }}
                  />
                );
              })}
            </div>
            <div className="between muted">
              <span>29 天前</span>
              <span>今天</span>
            </div>
          </section>
        )}
        {page === 3 && (
          <div className="panel">
            <Grid headers={['版本', '发布时间 · 北京时间', '操作']}>
              {data.history.map((h) => (
                <Table.Row key={h.version}>
                  <Table.Cell>v{h.version}</Table.Cell>
                  <Table.Cell>{stamp(Date.parse(h.published) / 1000)}</Table.Cell>
                  <Table.Cell>
                    <Button
                      onClick={() =>
                        M({ type: 'restore', v: h.version, title: '载入 v' + h.version + ' 的配置？' })
                      }
                    >
                      载入草稿
                    </Button>
                  </Table.Cell>
                </Table.Row>
              ))}
            </Grid>
          </div>
        )}
      </main>
      <Modal open={!!modal} close={close} title={modal?.title}>
        {modal?.type === 'edit' && <Editor original={modal.r} rows={rows} save={save} close={close} />}
        {modal?.type === 'payment' && <Payment {...modal} save={save} close={close} now={now} />}
        {modal?.type === 'preview' && (
          <div className="stack">
            {visible.map((r) => {
              const c = r.copy['zh-CN'] || r.copy.en;
              return (
                <div key={r.id} className="stack preview">
                  <div className="row">
                    <Logo r={r} />
                    <h2>{c.name}</h2>
                    <Badge>{c.badge}</Badge>
                  </div>
                  <b>{c.tagline}</b>
                  <p className="muted">{c.description}</p>
                  <a href={r.url} rel="noopener noreferrer" target="_blank">
                    {c.cta}
                    <ArrowUpRight />
                  </a>
                </div>
              );
            })}
            {!visible.length && '当前没有上架的提供商'}
          </div>
        )}
        {['publish', 'remove', 'restore', 'discard'].includes(modal?.type) && (
          <div className="stack">
            <p>
              {
                {
                  publish: '将公开展示 ' + visible.length + ' 家赞助商。金额和备注始终仅后台可见。',
                  remove: '发布后将从目录中移除。',
                  restore: '此操作会替换草稿中的提供商配置，赞助明细保持不变。',
                  discard: '未发布的配置和赞助记录将一起放弃。',
                }[modal.type]
              }
            </p>
            <div className="actions">
              <Button disabled={busy} onClick={close}>
                取消
              </Button>
              <Button
                disabled={busy}
                variant="primary"
                onClick={() => {
                  if (modal.type === 'publish') return publish();
                  if (modal.type === 'restore') return restore(modal.v);
                  if (modal.type === 'discard') {
                    R(data.providers);
                    B(false);
                    M(null);
                    E('');
                    Z('已放弃修改');
                  } else change(rows.filter((r) => r !== selectedRow));
                  navigate(0);
                }}
              >
                确认
              </Button>
            </div>
          </div>
        )}
      </Modal>
      {message && !modal && (
        <div className="toast" role="status">
          {message}
        </div>
      )}
    </>
  );
}
createRoot(document.getElementById('root')).render(<App />);
