// Resolve to translate * rotate * uniform scale, around a percentage origin.
// Percent translations stay relative to the element's untransformed size.
const lengthLimit = 65536;
const percentLimit = 1000;
const scalar = /^([+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:e[+-]?\d+)?)([a-z]+|%)?$/;

function number(value) {
  const match = scalar.exec(value);
  if (!match) return;
  const n = Number(match[1]);
  if (Number.isFinite(n)) return [n || 0, match[2] ?? ''];
}

function distance(value) {
  const [n, unit] = number(value) ?? [];
  if (unit === '%' && Math.abs(n) <= percentLimit) return [0, n];
  if ((unit === 'px' && Math.abs(n) <= lengthLimit) || (!unit && n === 0)) return [n, 0];
}

function factor(value) {
  const [n, unit] = number(value) ?? [];
  if (unit !== '' && unit !== '%') return;
  const scale = unit === '%' ? n / 100 : n;
  if (scale >= 0.01 && scale <= 16) return scale;
}

function angle(value) {
  const [n, unit] = number(value) ?? [];
  if (!unit && n === 0) return 0;
  const units = { deg: 1, turn: 360, grad: 0.9, rad: 180 / Math.PI };
  if (!Object.hasOwn(units, unit)) return;
  const degrees = n * units[unit];
  if (Math.abs(degrees) <= 1e9) return degrees;
}

function normalized(degrees) {
  const n = degrees % 360;
  return n > 180 ? n - 360 : n < -180 ? n + 360 : n || 0;
}

function anchor(value, start, end) {
  if (value === start) return 0;
  if (value === 'center') return 50;
  if (value === end) return 100;
  const [px, percent] = distance(value) ?? [];
  if (px === 0) return percent;
}

function origin(value) {
  if (value === undefined) return [50, 50];
  if (typeof value !== 'string' || value.length > 128) return;
  const parts = value.trim().toLowerCase().split(/\s+/);
  if (parts.length > 2) return;
  let [x, y = 'center'] = parts;
  // Only pairs of keywords may be reordered.
  if (/^(top|bottom)$/.test(x) || /^(left|right)$/.test(y)) {
    if (!/^(top|center|bottom)$/.test(x) || !/^(left|center|right)$/.test(y)) return;
    [x, y] = [y, x];
  }
  const horizontal = anchor(x, 'left', 'right');
  const vertical = anchor(y, 'top', 'bottom');
  if (horizontal !== undefined && vertical !== undefined) return [horizontal, vertical];
}

function translate(result, dx, dy) {
  if (!dx || !dy) return false;
  // A preceding rotation acts on every following translation. Cross-axis
  // percentage terms need the other dimension and cannot be sent as x%, y%.
  const { scale, rotateDeg } = result;
  const radians = rotateDeg * (Math.PI / 180);
  const cos = rotateDeg % 180 ? (Math.abs(rotateDeg) === 90 ? 0 : Math.cos(radians)) : rotateDeg ? -1 : 1;
  const sin = rotateDeg % 180 ? Math.sin(radians) : 0;
  if (sin && (dx[1] || dy[1])) return false;
  result.x += scale * (cos * dx[0] - sin * dy[0]);
  result.y += scale * (sin * dx[0] + cos * dy[0]);
  result.xPercent += scale * cos * dx[1];
  result.yPercent += scale * cos * dy[1];
  return (
    Math.abs(result.x) <= lengthLimit &&
    Math.abs(result.y) <= lengthLimit &&
    Math.abs(result.xPercent) <= percentLimit &&
    Math.abs(result.yPercent) <= percentLimit
  );
}

export function transform(style) {
  const value = style?.transform;
  if (typeof value !== 'string' || value.length > 1024) return;
  const raw = value.trim().toLowerCase();
  if (!raw || raw === 'none') return;
  const pivot = origin(style['transform-origin']);
  if (!pivot) return;
  const result = {
    x: 0,
    y: 0,
    xPercent: 0,
    yPercent: 0,
    scale: 1,
    rotateDeg: 0,
    originXPercent: pivot[0],
    originYPercent: pivot[1],
  };
  const calls = /\s*([a-z]+)\(([^()]*)\)/y;
  let count = 0;
  while (calls.lastIndex < raw.length) {
    const call = calls.exec(raw);
    if (!call || ++count > 16) return;
    const [, name, args] = call;
    const [a, b, extra] = args.trim().split(/\s*,\s*/, 3);
    if (extra !== undefined || (b !== undefined && name !== 'translate' && name !== 'scale')) return;
    if (name === 'rotate') {
      const deg = angle(a);
      if (deg === undefined) return;
      result.rotateDeg = normalized(result.rotateDeg + deg);
    } else if (name === 'scale') {
      const scale = factor(a);
      if (!scale || (b !== undefined && factor(b) !== scale)) return;
      result.scale *= scale;
      if (result.scale < 0.01 || result.scale > 16) return;
    } else if (name === 'translate' || name === 'translatex' || name === 'translatey') {
      const dx = name === 'translatey' ? [0, 0] : distance(a);
      const dy = name === 'translatey' ? distance(a) : b === undefined ? [0, 0] : distance(b);
      if (!translate(result, dx, dy)) return;
    } else return;
  }
  return result;
}

export function supportsTransform(key, value) {
  if (typeof value !== 'string' || value.length > 1024) return false;
  if (key === 'transform-origin') return !!origin(value);
  return key === 'transform' && (value.trim().toLowerCase() === 'none' || !!transform({ transform: value }));
}
