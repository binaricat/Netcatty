import { Tracks } from './tracks';
import { useEffect, useRef, useState } from 'react';
import { registerHostReactView } from '@netcatty/plugin-sdk/host-react';
import css from './style.css';

function Wheel() {
  const stage = useRef<HTMLDivElement>(null);
  const [value, setValue] = useState('Waiting');
  useEffect(() => {
    const el = stage.current!;
    const initial = el.getBoundingClientRect();
    setValue(initial.width > 80 && initial.height === 160 ? 'Ready' : 'No initial size');
    function zoom(e: WheelEvent) {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      setValue([r.width, r.height, e.clientX - r.left, e.clientY - r.top, e.deltaY].map(Math.round).join(','));
    }
    el.addEventListener('wheel', zoom, { passive: false });
    return () => el.removeEventListener('wheel', zoom);
  }, []);
  return <section><div ref={stage}><span>{value}</span></div></section>;
}

function Probe() {
  const [step, next] = useState(0);
  if (step < 0) return <span>Grid mismatch</span>;
  if (step < 4) return <Tracks key={step} step={step} next={next} />;
  return <Wheel />;
}

export default {
  activate(context) {
    context.subscriptions.add(registerHostReactView(context.views, 'com.netcatty.measure-probe.vault', Probe, css));
  },
};
