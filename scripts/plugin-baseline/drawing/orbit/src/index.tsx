import css from './style.css';
// A two-dimensional star atlas. The pointer identifies the closest star
// in screen space; zoom keeps the same sky coordinate under the cursor.
import { useCallback, useState, useMemo } from 'react';
import {
  DrawingSurface,
  drawing,
  linear,
  registerHostReactView,
  zoomAt,
} from '@netcatty/plugin-sdk/host-react';

const extent = [0, 1];
function stars() {
  let seed = 17;
  function random() {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  }
  return Array.from({ length: 4608 }, () => [random(), random()]);
}
const round = (v: number) => Math.round(v * 100) / 100;
function Sky() {
  const atlas = useMemo(stars, []);
  const [[rx, ry], setRanges] = useState([extent, extent]);
  const [hover, setHover] = useState(null);
  const zoom = Math.round(1 / (rx[1] - rx[0]));
  const draw = useCallback(
    ({ width, height }) => {
      const sx = linear(rx, [0, width]),
        sy = linear(ry, [0, height]);
      const points = [];
      for (const [u, v] of atlas) {
        if (u >= rx[0] && u <= rx[1] && v >= ry[0] && v <= ry[1]) points.push(round(sx(u)), round(sy(v)));
      }
      const d = drawing();
      // The twilight strip and the celestial equator share the same two
      // paint primitives as other plugins. Keep the sky inside the frame.
      if (width > 8 && height > 8) {
        d.fill([4, 4, width - 4, 4, width - 4, height - 4, 4, height - 4], 0x152145ff, 0x5279aaff);
        const equator = sy(0.5);
        if (equator >= 4 && equator <= height - 4)
          d.stroke([4, equator, width - 4, equator], 0xc4d9fcff, 2, [6, 4]);
      }
      if (points.length) d.dots(points, 0xfbbf24ff, 1.15);
      return {
        commands: d.build(),
        labels: [
          { x: 8, y: 7, text: 'N', colorRgba: 0xe2e8f0ff },
          { x: width - 18, y: height / 2 - 7, text: 'E', colorRgba: 0xe2e8f0ff },
        ],
      };
    },
    [atlas, rx, ry],
  );
  function pointer({ x, y, width, height }) {
    const sx = linear(rx, [0, width]),
      sy = linear(ry, [0, height]);
    let best = null,
      dist = Infinity;
    for (let i = 0; i < atlas.length; i++) {
      const [u, v] = atlas[i];
      if (u < rx[0] || u > rx[1] || v < ry[0] || v > ry[1]) continue;
      const d = (sx(u) - x) ** 2 + (sy(v) - y) ** 2;
      if (d < dist) {
        dist = d;
        best = i;
      }
    }
    setHover(best);
  }
  function wheel({ x, y, width, height, deltaY }) {
    if (!deltaY || (zoom >= 8 && deltaY < 0)) return;
    const factor = deltaY < 0 ? 2 : 0.5;
    setRanges([
      zoomAt(rx, linear(rx, [0, width]).invert(x), factor, extent),
      zoomAt(ry, linear(ry, [0, height]).invert(y), factor, extent),
    ]);
    setHover(null);
  }
  function overlay({ width, height }) {
    if (hover == null) return;
    const [u, v] = atlas[hover];
    const x = linear(rx, [0, width])(u),
      y = linear(ry, [0, height])(v);
    return {
      commands: drawing()
        .stroke([x - 13, y, x + 13, y], 0xf43f5eff, 2)
        .stroke([x, y - 13, x, y + 13], 0xf43f5eff, 2)
        .dots([x, y], 0xf43f5eff, 4)
        .build(),
    };
  }
  const state = hover == null ? 'Ready ' + zoom + 'x' : 'Hover ' + zoom + 'x · Star ' + (hover + 1);
  return (
    <section>
      <span>Star map</span>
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
      <div className="bearings">
        <span className="bearing nw">NW</span>
        <span className="bearing ne">NE</span>
      </div>
    </section>
  );
}
export default {
  activate(ctx) {
    ctx.subscriptions.add(registerHostReactView(ctx.views, 'com.netcatty.orbit-probe.vault', Sky, css));
  },
};
