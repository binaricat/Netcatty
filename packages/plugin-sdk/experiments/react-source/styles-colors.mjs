// Resolve just the sRGB color syntax used by the V1 stylesheets. No DOM or
// system-color lookup is available inside the plugin process.
const clamp = (v, max = 1) => Math.max(0, Math.min(max, v));
const channel = (s, max = 1) => clamp(s.endsWith('%') ? Number(s.slice(0, -1)) / 100 : Number(s) / max);
const basicColors = {
  aqua: '#00ffff',
  black: '#000000',
  blue: '#0000ff',
  fuchsia: '#ff00ff',
  gray: '#808080',
  green: '#008000',
  lime: '#00ff00',
  maroon: '#800000',
  navy: '#000080',
  olive: '#808000',
  purple: '#800080',
  red: '#ff0000',
  silver: '#c0c0c0',
  teal: '#008080',
  white: '#ffffff',
  yellow: '#ffff00',
};
function parse(value) {
  if (Object.hasOwn(basicColors, value)) value = basicColors[value];
  if (value === 'transparent') return [0, 0, 0, 0];
  if (/^#(?:[a-f\d]{3,4}|[a-f\d]{6}|[a-f\d]{8})$/i.test(value)) {
    const short = value.length <= 5;
    const parts = value.slice(1).match(short ? /./g : /../g);
    const result = parts.map((part) => parseInt(short ? part + part : part, 16) / 255);
    if (result.length === 3) result.push(1);
    return result;
  }
  const m = /^(rgb|hsl)a?\(([^()]+)\)$/.exec(value);
  if (!m) return;
  const parts = m[2].trim().split(/[\s,\/]+/);
  if (
    parts.length < 3 ||
    parts.length > 4 ||
    parts.some((v) => !/^[-+]?(?:\d+\.?\d*|\.\d+)(?:%|deg)?$/.test(v))
  )
    return;
  const [x, y, z, a = '1'] = parts;
  if (m[1] === 'rgb') return [channel(x, 255), channel(y, 255), channel(z, 255), channel(a)];
  if (!y.endsWith('%') || !z.endsWith('%')) return;
  const h = ((Number(x.replace(/deg$/, '')) % 360) + 360) % 360;
  const s = channel(y),
    l = channel(z);
  const f = (n) => {
    const k = (n + h / 30) % 12;
    return l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k - 3, 9 - k, 1));
  };
  return [f(0), f(8), f(4), channel(a)];
}
function hex(values) {
  if (!values?.every(Number.isFinite)) return;
  const bytes = values.map((v) => Math.round(clamp(v) * 255));
  if (bytes[3] === 255) bytes.pop();
  return '#' + bytes.map((n) => n.toString(16).padStart(2, '0')).join('');
}
function stop(str) {
  const weight = /\s+(\d*\.?\d+)%$/.exec(str);
  const rgba = parse(weight ? str.slice(0, weight.index) : str);
  if (!rgba || (weight && Number(weight[1]) > 100)) return;
  return { rgba, amount: weight ? Number(weight[1]) / 100 : null };
}
function mix(args) {
  const [space, x, y, extra] = args;
  if (space !== 'in srgb' || !x || !y || extra != null) return;
  const left = stop(x),
    right = stop(y);
  if (!left || !right) return;
  const p = left.amount ?? 1 - (right.amount ?? 0.5),
    q = right.amount ?? 1 - p;
  const a = p * left.rgba[3],
    b = q * right.rgba[3];
  if (p + q === 0) return;
  if (a + b === 0) return '#00000000';
  const channels = [0, 1, 2].map((i) => (left.rgba[i] * a + right.rgba[i] * b) / (a + b));
  return hex([...channels, (a + b) / Math.max(1, p + q)]);
}

function calc(args) {
  if (args.length !== 1) return;
  const parts = args[0].split(/\s+([+-])\s+/);
  let unit;
  let total = 0;
  for (let i = 0; i < parts.length; i += 2) {
    const m = /^([+-]?(?:\d+\.?\d*|\.\d+))(px|%|rem|em)?$/.exec(parts[i]);
    if (!m) return;
    // The source reference uses the browser's 16px root for rem lengths.
    const normalized = m[2] === 'rem' ? 'px' : m[2];
    if (i && normalized !== unit) return;
    unit = normalized;
    total += Number(m[1]) * (m[2] === 'rem' ? 16 : 1) * (parts[i - 1] === '-' ? -1 : 1);
  }
  if (Number.isFinite(total)) return String(total) + (unit ?? '');
}

// A bounded scanner keeps nested fallback lists, commas and quoted strings intact.
function expression(input, start) {
  const args = [];
  let depth = 0,
    quote = '',
    part = start;
  for (let i = start; i < input.length; i++) {
    const c = input[i];
    if (c === '\\') {
      i++;
      continue;
    }
    if (quote) {
      if (c === quote) quote = '';
      continue;
    }
    if (c === '"' || c === "'") quote = c;
    else if (c === '(') depth++;
    else if (c === ')' && depth-- === 0) {
      args.push(input.slice(part, i).trim());
      return { args, end: i + 1 };
    } else if (c === ',' && depth === 0) {
      args.push(input.slice(part, i).trim());
      part = i + 1;
    }
  }
}

export function evaluate(input, lookup, level = 0) {
  if (level > 24 || input.length > 16384) return;
  if (!input.includes('(')) return input;
  let output = '';
  const calls = /\b(var|color-mix|calc)\(|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'/g;
  let start = 0;
  for (let m; (m = calls.exec(input)); ) {
    const fn = m[1];
    if (!fn || input[m.index - 1] === '-') continue;
    const parsed = expression(input, calls.lastIndex);
    if (!parsed) return;
    const at = calls.lastIndex - fn.length - 1;
    output += input.slice(start, at);
    const { args, end } = parsed;
    let value;
    if (fn === 'var') {
      value = lookup(args[0]);
      if (value === undefined && args.length > 1)
        value = evaluate(args.slice(1).join(','), lookup, level + 1);
      if (value === undefined) return;
    } else {
      const parts = args.map((arg) => evaluate(arg, lookup, level + 1));
      if (parts.some((v) => v === undefined)) return;
      value = (fn === 'calc' ? calc(parts) : mix(parts)) ?? fn + '(' + parts.join(',') + ')';
    }
    if (output.length + value.length > 16384) return;
    output += value;
    start = calls.lastIndex = end;
  }
  if (output.length + input.length - start > 16384) return;
  return output + input.slice(start);
}

export function colorHex(input) {
  if (typeof input !== 'string') return;
  const value = evaluate(input.trim().toLowerCase(), () => undefined);
  return value ? hex(parse(value)) : undefined;
}
