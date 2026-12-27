import { useEffect, useRef, useState } from 'react';
import { registerHostReactView } from '@netcatty/plugin-sdk/host-react';
import css from './style.css';

const COUNT = 3000;
const HEIGHT = 20;
const VISIBLE = 10;
const EXTRA = 2;

function Fieldbook() {
  const [revision, setRevision] = useState(0);
  const [top, setTop] = useState(0);
  const [caption, setCaption] = useState('Field notes');
  const [draft, setDraft] = useState<string | null>(null);
  const heading = useRef<HTMLTableCellElement>(null);
  const cell = useRef<HTMLTableCellElement>(null);
  const span = useRef<HTMLTableCellElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const first = useRef<HTMLDivElement>(null);
  const second = useRef<HTMLDivElement>(null);
  const third = useRef<HTMLDivElement>(null);
  const low = useRef<HTMLDivElement>(null);
  const high = useRef<HTMLDivElement>(null);
  const unknown = useRef<HTMLDivElement>(null);
  const [geometry, setGeometry] = useState('');
  useEffect(() => {
    const header = heading.current!.getBoundingClientRect();
    const value = cell.current!.getBoundingClientRect();
    const full = span.current!.getBoundingClientRect();
    const shape = bar.current!.getBoundingClientRect();
    const a = first.current!.getBoundingClientRect();
    const b = second.current!.getBoundingClientRect();
    const c = third.current!.getBoundingClientRect();
    const from = low.current!.getBoundingClientRect();
    const to = high.current!.getBoundingClientRect();
    const missing = unknown.current!.getBoundingClientRect();
    const close = (a: number, b: number) => Math.abs(a - b) <= 1;
    const aligned = header.width > 10 && close(header.left, value.left) &&
      close(header.width, value.width) && close(header.bottom, value.top) &&
      close(value.bottom, full.top) && close(value.left, full.left + full.width / 3) &&
      close(value.width, full.width / 3) && shape.width === 18 && shape.height === 10 &&
      close(b.left - a.right, 12) && close(c.top - a.bottom, 8) &&
      close(to.left - from.right, 10) && close(missing.top - from.bottom, 6);
    setGeometry(aligned ? 'Aligned' : 'Mismatch ' +
      [header, value, full, shape, a, b, c, from, to, missing].map(r => [r.left, r.top, r.width, r.height].join(',')).join(';'));
  }, []);
  if (draft !== null) {
    return <section onKeyDown={e => { if (e.key === 'Escape') setDraft(null); }}>
      <textarea data-plugin-edit-request={revision || undefined} rows={4} maxLength={16} value={draft} onChange={event => setDraft(event.currentTarget.value)} />
      <button onClick={() => { setCaption(draft); setDraft(null); }}>Save caption</button>
      <button onClick={() => {
        setRevision(n => n + 1);
        setDraft(draft.replace(/\s+/g, " ").trim());
      }}>Trim spaces</button>
      <button onClick={() => setDraft(null)}>Discard</button>
    </section>;
  }
  const start = Math.max(0, top - EXTRA);
  const end = Math.min(COUNT, top + VISIBLE + EXTRA);
  return <section>
    <pre>{caption}</pre>
    <button onClick={() => { setDraft(caption); setTop(0); }}>Edit caption</button>
    <table>
      <thead><tr><th>First</th><th ref={heading}>Last</th><th>Total</th></tr></thead>
      <tbody><tr><td>{top + 1}</td><td ref={cell}>{Math.min(COUNT, top + VISIBLE)}</td><td>{COUNT}</td></tr>
        <tr><td ref={span} colSpan={3}>Survey range</td></tr></tbody>
    </table>
    <div className="legend">
      <div ref={first}>Low</div><div ref={second}>High</div>
      <div ref={third}>Pending</div><div>Verified</div>
    </div>
    <div className="ranges">
      <div ref={low}>0–49</div><div ref={high}>50–100</div><div ref={unknown}>Unknown</div>
    </div>
    <small>{geometry}</small>
    <div className="window" style={{ height: VISIBLE * HEIGHT }} onScroll={event => {
      setTop(Math.max(0, Math.min(COUNT - VISIBLE, Math.floor(event.currentTarget.scrollTop / HEIGHT))));
    }}>
      <div className="space" style={{ height: start * HEIGHT }} />
      {Array.from({ length: end - start }, (_, i) => {
        const number = start + i + 1;
        return <div key={number} className="row" style={{ height: HEIGHT }}>
          <span>Site {number}</span>
          <div ref={number === 1 ? bar : null} className="bar" style={{ width: 1 + (number * 17) % 120 }} />
        </div>;
      })}
      <div className="space" style={{ height: (COUNT - end) * HEIGHT }} />
    </div>
  </section>;
}

export default {
  activate(context) {
    context.subscriptions.add(registerHostReactView(context.views, 'com.netcatty.fieldbook.vault', Fieldbook, css));
  },
};
