// A passive caption with known fixed-pitch metrics can be projected without
// a measure/paint round trip. The host receives ordinary paths and one
// baseline-anchored string. All coordinates here are local to the caption.
import { withHorizontalLayout } from '../../dist/drawingBudget.js';
import { transform } from './transforms.mjs';

function outline(w, h, radius, cx, cy, sin, cos) {
  const points = [];
  for (let corner = 0; corner < 4; corner++) {
    const dx = (corner === 0 || corner === 3 ? 1 : -1) * (w / 2 - radius);
    const dy = (corner < 2 ? 1 : -1) * (h / 2 - radius);
    for (let step = 0; step <= (radius ? 5 : 0); step++) {
      const angle = (corner + step / 5) * Math.PI / 2;
      const x = dx + radius * Math.cos(angle);
      const y = dy + radius * Math.sin(angle);
      points.push(cx + cos * x - sin * y, cy + sin * x + cos * y);
    }
  }
  return points;
}

export function rotatedLabel(style, text, layout, value, scale) {
  if (!style.transform || !layout.absolute || style['pointer-events'] !== 'none' ||
      layout.shiftX !== -0.5 || layout.shiftY !== -0.5 || layout.width != null || layout.height != null ||
      !text.noWrap || text.variant !== 'mono' || !text.fontSize || !text.lineHeight ||
      !value || value.length > 256 || /[\r\n\t]/.test(value) || layout.dashed ||
      (layout.border && layout.border !== 'all') || layout.shadow || layout.clip) return;
  const t = transform(style);
  if (!t?.rotateDeg || t.originXPercent !== 50 || t.originYPercent !== 50) return;
  const chars = Array.from(value);
  if (chars.length > 128) return;

  // JetBrains Mono uses 600 units per glyph, 1020 ascent and 300 descent.
  // The bundled CJK fallback advances by one em for a full-width character.
  const units = chars.reduce((total, c) => total +
    (/[\p{Script=Han}\p{Script=Katakana}\p{Script=Hiragana}\p{Script=Hangul}]/u.test(c) ? 1 : 0.6), 0);
  const { fontSize, lineHeight, letterSpacingPx = 0 } = text;
  const stroke = layout.border ? (layout.borderWidthPx ?? 1) : 0;
  const { pt = 0, pl = 0, pr = 0, pb = 0 } = layout;
  const w = units * fontSize + letterSpacingPx * chars.length + pl + pr + 2 * stroke;
  const h = lineHeight + pt + pb + 2 * stroke;
  if (!(w > stroke && h > stroke && w + h < 65530)) return;
  const angle = t.rotateDeg * Math.PI / 180;
  const sin = Math.sin(angle), cos = Math.cos(angle);
  const width = Math.ceil(Math.abs(w * cos) + Math.abs(h * sin)) + 2;
  const height = Math.ceil(Math.abs(w * sin) + Math.abs(h * cos)) + 2;
  const cx = width / 2, cy = height / 2;
  const radius = Math.max(0, Math.min(layout.radiusPx ?? 0, w / 2, h / 2) - stroke / 2);
  const drawing = [];
  const points = outline(w - stroke, h - stroke, radius, cx, cy, sin, cos);
  if (layout.backgroundRgba != null)
    drawing.push({ kind: 'fill', colorRgba: layout.backgroundRgba, points });
  if (stroke && layout.borderRgba != null)
    drawing.push({ kind: 'stroke', colorRgba: layout.borderRgba, size: Math.max(0.25, stroke),
      points: [...points, points[0], points[1]] });

  // Line metrics are rounded in the original 2x line box before zoom.
  const em = fontSize / scale;
  const a = Math.round(2 * em * 1.02) / 2, d = Math.round(2 * em * 0.30) / 2;
  const line = lineHeight / scale;
  const dy = (a + Math.floor(line - a - d) / 2 - line / 2) * scale + (pt - pb) / 2;
  const dx = (pl - pr) / 2;
  const outer = { ...layout, width, height };
  for (const k of ['pt', 'pl', 'pr', 'pb', 'border', 'borderRgba', 'borderWidthPx', 'radiusPx', 'backgroundRgba'])
    delete outer[k];
  if (drawing.length) outer.drawing = drawing;
  return {
    outer: withHorizontalLayout(outer, { ...layout, width: w, height: h }),
    label: {
      ...text, textRotationDeg: t.rotateDeg, textAlign: 'center',
      layout: withHorizontalLayout({ absolute: true, width: w, left: cx - w / 2 + cos * dx - sin * dy,
        top: cy - fontSize + sin * dx + cos * dy }, {}),
    },
  };
}
