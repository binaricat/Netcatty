// Resolve transforms inside the plugin. GPUI receives ordinary box geometry,
// relative offsets for intrinsically sized content, and bounded convex fills.
import { transform } from './transforms.mjs';
import { colorHex } from './styles-values.mjs';

const sides = ['left', 'top', 'right', 'bottom'];
const scalable = [
  'width',
  'height',
  'minWidth',
  'maxWidth',
  'minHeight',
  'maxHeight',
  'pt',
  'pr',
  'pb',
  'pl',
  'radiusPx',
];
const bounded = (v) => Math.max(-65536, Math.min(65536, v));
function scaleFields(obj, keys, scale) {
  for (const key of keys) if (Number.isFinite(obj[key])) obj[key] = bounded(obj[key] * scale);
}

function density() {
  const ratio = globalThis.devicePixelRatio;
  return Number.isFinite(ratio) && ratio >= 1 && ratio <= 8 ? ratio : 2;
}

// Each absolute inset and margin is snapped separately by native layout.
// Paths keep subpixel coordinates. Carry the lost fraction across positioned
// layers so adjoining paths meet at the same point even when zoomed.
function pathResidual(layout, parent, scale) {
  const dpr = density();
  const snap = (n) => Math.sign(n) * Math.ceil(Math.abs(n) * dpr - 0.5) / dpr;
  const axis = (side, margin, shift, extent, carry) => {
    const pos = layout[side] ?? 0;
    const m = layout[margin] ?? 0;
    if (!Number.isFinite(m) || !Number.isFinite(pos)) return 0;
    // A relative translation is based on the snapped extent. The resulting
    // frame offset is snapped again (half a device pixel rounds toward zero).
    const delta = layout[shift] && Number.isFinite(layout[extent])
      ? layout[shift] * layout[extent] - snap(layout[shift] * snap(layout[extent])) : 0;
    // CSS margins participate in layout before the transform is applied.
    return (carry ?? 0) + pos - snap(pos) + snap(m / scale) * scale - snap(m) + delta;
  };
  const x = axis('left', 'ml', 'shiftX', 'width', parent?.residualX);
  const y = axis('top', 'mt', 'shiftY', 'height', parent?.residualY);
  if (x || y) return { x, y };
}

export function borderTriangle(style) {
  const widths = [];
  const dpr = density();
  let solid = -1,
    colorRgba;
  for (const [i, side] of sides.entries()) {
    const key = 'border-' + side;
    const value = style[key] ?? style.border;
    if (!value || value === 'none' || value === '0') {
      widths.push(0);
      continue;
    }
    const match = /^((?:\d*\.)?\d+)px\s+solid\s+(.+)$/i.exec(value);
    if (!match || !(Number(match[1]) <= 65536)) return;
    // Borders are painted in whole device pixels before any transform.
    // A nonzero hairline occupies at least one such pixel.
    const width = Number(match[1]);
    widths.push(width ? Math.max(1, Math.floor(width * dpr)) / dpr : 0);
    // Explicit side shorthands already contain their cascaded color. For
    // the remaining edges, a side color can override the common stroke.
    const ink = style[key + '-color'] ?? (style[key] == null ? style['border-color'] : undefined) ?? match[2];
    const color = colorHex(/^currentcolor$/i.test(ink) ? style.color : ink);
    if (!color) return;
    if (width === 0 || (color.length === 9 && color.endsWith('00'))) continue;
    if (solid !== -1) return;
    solid = i;
    colorRgba = parseInt(color.slice(1) + (color.length === 7 ? 'ff' : ''), 16);
  }
  if (solid < 0) return;
  const [x, y, r, b] = widths;
  const w = x + r,
    h = y + b;
  if (!w || !h || w > 65536 || h > 65536) return;
  return {
    w,
    h,
    colorRgba,
    points: [
      [0, 0, x, y, 0, h],
      [0, 0, x, y, w, 0],
      [w, 0, x, y, w, h],
      [0, h, x, y, w, h],
    ][solid],
  };
}

function rotate(x, y, deg) {
  const a = (deg * Math.PI) / 180;
  return [Math.cos(a) * x - Math.sin(a) * y, Math.sin(a) * x + Math.cos(a) * y];
}

// Paths have at most eight vertices. Use two per rounded corner and
// preserve its ink area: the cut triangle replaces the missing part
// of the radius square outside a quarter circle.
function rectangle(w, h, radius) {
  if (!(radius > 0 && w > 0 && h > 0)) return [0, 0, w, 0, w, h, 0, h];
  const inset = Math.min(radius, w / 2, h / 2) * Math.sqrt(2 - Math.PI / 2);
  return [
    inset, 0, w - inset, 0, w, inset, w, h - inset,
    w - inset, h, inset, h, 0, h - inset, 0, inset,
  ];
}

function offset(style, layout, axis, extent, edge) {
  const key = sides[axis];
  if (Number.isFinite(extent)) {
    for (const side of [key, sides[axis + 2]]) {
      if (/^-?(?:\d*\.)?\d+%$/.test(style[side])) {
        const percentage = parseFloat(style[side]);
        if (Number.isFinite(percentage)) layout[side] = bounded((extent * percentage) / 100);
      }
    }
  }
  if (layout[key] != null) layout[key] = bounded(layout[key] + edge);
  else if (layout[sides[axis + 2]] != null) layout[sides[axis + 2]] = bounded(layout[sides[axis + 2]] - edge);
  else if (edge) layout[key] = bounded(edge);
}

// Only keep the parent dimensions and transform, never retain the whole style tree.
export function project(layout, style, parent) {
  const t = transform(style);
  const scale = parent?.scale ?? 1;
  const own = t?.scale ?? 1;
  const zoom = Math.max(0.01, Math.min(16, scale * own));
  const triangle = layout.width === 0 && layout.height === 0 && layout.border &&
    !layout.radiusPx && !(layout.backgroundRgba & 255) && borderTriangle(style);
  if (triangle) {
    layout.width = triangle.w;
    layout.height = triangle.h;
    delete layout.border;
    delete layout.borderRgba;
    delete layout.borderWidthPx;
  }
  const { width, height } = layout;
  if (layout.absolute) {
    offset(style, layout, 0, parent?.width, t?.x ?? 0);
    offset(style, layout, 1, parent?.height, t?.y ?? 0);
  } else if (t) {
    if (t.x) layout.left = t.x;
    if (t.y) layout.top = t.y;
  }
  if (t) {
    const dx = (t.xPercent + (1 - own) * t.originXPercent) / (100 * own);
    const dy = (t.yPercent + (1 - own) * t.originYPercent) / (100 * own);
    if (dx) layout.shiftX = Math.max(-10, Math.min(10, dx));
    if (dy) layout.shiftY = Math.max(-10, Math.min(10, dy));
  }
  if (zoom !== 1) {
    scaleFields(layout, scalable, zoom);
    if (layout.outlines) {
      for (const ring of layout.outlines) {
        ring.width = Math.max(0.25, Math.min(16, ring.width * zoom));
        ring.offset = Math.max(-16, Math.min(16, ring.offset * zoom));
        ring.radiusPx = Math.min(1024, ring.radiusPx * zoom);
      }
    }
    if (layout.shadow && style['box-shadow']) {
      const shadow = layout.shadow;
      shadow.x = Math.max(-128, Math.min(128, shadow.x * zoom));
      shadow.y = Math.max(-128, Math.min(128, shadow.y * zoom));
      shadow.spread = Math.max(-32, Math.min(32, shadow.spread * zoom));
      shadow.blur = Math.min(64, shadow.blur * zoom);
    }
    if (layout.border && layout.border !== 'none')
      layout.borderWidthPx = Math.min(32, (layout.borderWidthPx ?? 1) * zoom);
  }
  if (scale !== 1) scaleFields(layout, [...sides, 'ml', 'mr', 'mb', 'mt'], scale);

  // Rotating a child around a still unresolved percentage box would
  // produce non-finite offsets. Leave it unrotated until sizes are known.
  const fixed = Number.isFinite(layout.width) && Number.isFinite(layout.height);
  const angle = fixed ? (t?.rotateDeg ?? 0) : 0;
  const ox = ((fixed ? layout.width : 0) * (t?.originXPercent ?? 0)) / 100;
  const oy = ((fixed ? layout.height : 0) * (t?.originYPercent ?? 0)) / 100;
  // The transformed parent's origin also determines the position of its
  // absolutely positioned children. Resolve before applying its rotation.
  if (
    (parent?.angle || (triangle && parent?.angle === 0 &&
      (layout.left != null || layout.right != null) && (layout.top != null || layout.bottom != null))) &&
    layout.absolute &&
    fixed &&
    Number.isFinite(parent.width) &&
    Number.isFinite(parent.height)
  ) {
    let x = layout.left ?? parent.width * scale - (layout.right ?? 0) - layout.width;
    let y = layout.top ?? parent.height * scale - (layout.bottom ?? 0) - layout.height;
    // A border is painted on its element's pixel grid before the parent's
    // transform. Keep the child translation fractional after snapping the
    // original border origin, particularly for odd-height containers.
    if (triangle && !t?.x && !t?.y) {
      const dpr = density();
      x = Math.round(x / scale * dpr) * scale / dpr;
      y = Math.round(y / scale * dpr) * scale / dpr;
    }
    const dx = x + (layout.shiftX ?? 0) * layout.width,
      dy = y + (layout.shiftY ?? 0) * layout.height;
    const [rx, ry] = rotate(dx - parent.ox, dy - parent.oy, parent.angle);
    layout.left = bounded(x + rx + parent.ox - dx);
    layout.top = bounded(y + ry + parent.oy - dy);
    delete layout.right;
    delete layout.bottom;
  }
  const rotation = fixed ? (parent?.angle ?? 0) + angle : 0;
  // Centered controls use the transformed point as their layout anchor.
  // Correct the anchor itself so hit testing and paint use the same bounds.
  const centered = layout.absolute && fixed && layout.shiftX === -0.5 && layout.shiftY === -0.5 &&
    !rotation && !triangle && Number.isFinite(layout.left) && Number.isFinite(layout.top);
  if (centered) {
    layout.left = bounded(layout.left + (parent?.residualX ?? 0));
    layout.top = bounded(layout.top + (parent?.residualY ?? 0));
  }
  const residual = layout.absolute && (t || parent?.residualX || parent?.residualY || parent?.angle)
    ? pathResidual(layout, centered ? null : parent, scale) : undefined;
  // Preserve the subpixel path when a rotating solid crosses zero. Plain
  // translations and boxes with decoration keep native rendering.
  const level = fixed && t && layout.absolute && !layout.border && !layout.shadow && !layout.clip &&
    layout.width > 0 && layout.height > 0 && /rotate\(/i.test(style.transform);
  if ((angle || parent?.angle || triangle || level) && fixed) {
    const w = layout.width,
      h = layout.height;
    const colorRgba = triangle?.colorRgba ?? layout.backgroundRgba;
    if (colorRgba != null) {
      const vertices = triangle ? triangle.points.map((n) => n * zoom) : rectangle(w, h, layout.radiusPx);
      const points = [];
      for (let i = 0; i < vertices.length; i += 2) {
        const [x, y] = rotate(vertices[i] - ox, vertices[i + 1] - oy, angle);
        const [u, v] = rotate(x + ox, y + oy, parent?.angle ?? 0);
        points.push(bounded(u + (residual?.x ?? 0)), bounded(v + (residual?.y ?? 0)));
      }
      layout.polygon = { points, colorRgba };
      delete layout.backgroundRgba;
    }
  }
  // Percent offsets of absolutely positioned children use the padding box.
  const borders = layout.border === 'all' && !rotation ? 2 * (layout.borderWidthPx ?? 1) / zoom : 0;
  return { scale: zoom, width: Number.isFinite(width) ? Math.max(0, width - borders) : width,
    height: Number.isFinite(height) ? Math.max(0, height - borders) : height, angle: rotation, ox, oy,
    residualX: residual?.x ?? 0, residualY: residual?.y ?? 0 };
}

export function scaleText(text, scale) {
  if (scale !== 1) {
    if (text.fontSize) text.fontSize = Math.min(256, Math.max(1, text.fontSize * scale));
    if (text.lineHeight) text.lineHeight = Math.min(1024, Math.max(1, text.lineHeight * scale));
    if (text.letterSpacingPx) text.letterSpacingPx = Math.min(64, Math.max(-16, text.letterSpacingPx * scale));
  }
  return text;
}
