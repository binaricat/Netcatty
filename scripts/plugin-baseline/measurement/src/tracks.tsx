import { useEffect, useRef } from 'react';

// Electron at 2x, 12px JetBrains Mono. The first two columns share residual
// width in a 1.3:1.2 ratio. At 196px both collapse before the input shrinks.
const close = (a: number, b: number) => Math.abs(a - b) <= 1;

export function Tracks({ step, next }: { step: number, next: (step: number) => void }) {
  const wide = step % 2 === 0;
  const multi = step >= 2;
  const first = useRef<HTMLDivElement>(null);
  const second = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const below = useRef<HTMLDivElement>(null);
  const fixed = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const a = first.current!.getBoundingClientRect();
    const b = second.current!.getBoundingClientRect();
    const c = input.current!.getBoundingClientRect();
    // The measured input excludes both 1px borders.
    let matches = close(a.width, wide ? 108.68 : 0) && close(b.width, wide ? 100.31 : 0) &&
      close(b.left - a.right, 6) && close(c.left - b.right, 7) &&
      close(c.width + 2, wide ? 171 : 116);
    if (multi) {
      const d = below.current!.getBoundingClientRect();
      const f = fixed.current!.getBoundingClientRect();
      matches &&= close(d.left, a.left) && close(d.width, a.width) && close(d.top - a.top, 36) &&
        close(f.left, c.left - 1) && close(f.width, 80);
    }
    next(matches ? step + 1 : -1);
  }, [step, multi, wide, next]);
  return <aside className="tracks" style={{ width: wide ? 460 : 196 }}>
    <div ref={first}>Low</div><div ref={second}>High</div>
    <input type="text" ref={input} placeholder="Item" />
    <button>+</button>
    {multi && <div />}
    {multi && <div ref={below}>Test</div>}
    {multi && <div>OK</div>}
    {multi && <div ref={fixed} className="fixed">Label</div>}
    {multi && <button>+</button>}
  </aside>;
}
