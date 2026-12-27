import css from './style.css';
// A trail with sharp elevation changes. A continuous area and its outline
// must join correctly beyond one graphics command, including at high zoom.
import { useCallback, useMemo, useState } from 'react';
import {
  DrawingSurface,
  drawing,
  linear,
  nearestX,
  registerHostReactView,
  ticks,
  zoomAt,
} from '@netcatty/plugin-sdk/host-react';

const distance = [0, 80];
const N = 3072;
const round = (x: number) => Math.round(x * 100) / 100;
function trail() {
  const points = [];
  for (let i = 0; i < N; i++) {
    const km = (i * 80) / (N - 1);
    points.push(km, 56 + 18 * Math.sin(km * 0.3) + 9 * Math.sin(km * 1.5) + 3 * Math.cos(km * 26));
  }
  return points;
}
function Trail() {
  const points = useMemo(trail, []);
  const [range, setRange] = useState(distance);
  const [hover, setHover] = useState(null);
  const zoom = Math.round(80 / (range[1] - range[0]));
  const draw = useCallback(
    ({ width, height }) => {
      if (width < 80 || height < 60) return;
      const x = linear(range, [26, width - 14]);
      const y = linear([0, 100], [height - 25, 8]);
      const path = [];
      const first = Math.floor((range[0] * (N - 1)) / 80),
        last = Math.ceil((range[1] * (N - 1)) / 80);
      for (let i = Math.max(0, first); i <= Math.min(N - 1, last); i++)
        path.push(round(x(points[i * 2])), round(y(points[i * 2 + 1])));
      const d = drawing();
      const labels = [];
      for (const v of ticks([0, 100], 4)) {
        d.stroke([26, y(v), width - 14, y(v)], 0x3c537aff);
        labels.push({ x: 1, y: y(v) - 7, text: v, width: 22, textAlign: 'right', colorRgba: 0xcbd5e1ff });
      }
      d.area(path, y(0), 0x1b5260ff).stroke(path, 0x34d399ff, 1.5);
      for (const v of ticks(range, width >= 400 ? 4 : 2)) {
        labels.push({
          x: Math.max(0, Math.min(width - 48, x(v) - 24)),
          y: y(0) + 4,
          width: 48,
          textAlign: 'center',
          text: Math.round(v) + ' km',
          colorRgba: 0xcbd5e1ff,
        });
      }
      return { commands: d.build(), labels };
    },
    [points, range],
  );
  function pointer({ x, width }) {
    const km = linear(range, [26, width - 14]).invert(x);
    setHover(nearestX(points, km));
  }
  function wheel({ x, width, deltaY }) {
    if (!deltaY || (zoom >= 8 && deltaY < 0)) return;
    const anchor = linear(range, [26, width - 14]).invert(x);
    setRange(zoomAt(range, anchor, deltaY < 0 ? 2 : 0.5, distance));
    setHover(null);
  }
  function overlay({ width, height }) {
    if (hover == null) return;
    const x = linear(range, [26, width - 14])(points[hover * 2]);
    const y = linear([0, 100], [height - 25, 8])(points[hover * 2 + 1]);
    return {
      commands: drawing()
        .stroke([x, 8, x, height - 25], 0xf43f5eff, 1.5)
        .dots([x, y], 0xf43f5eff, 4)
        .build(),
    };
  }
  const state =
    hover == null
      ? 'Ready ' + zoom + 'x'
      : 'Hover ' +
        zoom +
        'x · ' +
        points[hover * 2].toFixed(2) +
        ' km · ' +
        Math.round(points[hover * 2 + 1]) +
        ' m';
  return (
    <section>
      <span>Trail profile</span>
      <DrawingSurface
        height={172}
        backgroundRgba={0x102038ff}
        draw={draw}
        overlay={overlay}
        onPointerMove={pointer}
        onMouseLeave={() => setHover(null)}
        onWheel={wheel}
      />
      <span>{state}</span>
    </section>
  );
}
export default {
  activate(ctx) {
    ctx.subscriptions.add(registerHostReactView(ctx.views, 'com.netcatty.ridge-probe.vault', Trail, css));
  },
};
