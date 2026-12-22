// Only the properties for which the native renderer can interpolate the
// actual paint values. No frame timers or retained React trees in the SDK.
export const boxTiming = Symbol('box timing');
export const inkTiming = Symbol('inherited ink timing');
const properties = new Map([
  ['background', 'background'],
  ['background-color', 'background'],
  ['border-color', 'border'],
  ['color', 'color'],
  ['opacity', 'opacity'],
  ['width', 'width'],
  ['transform', 'offset'],
  ['box-shadow', 'shadow'],
]);

export function timing(value) {
  if (value === 'none') return {};
  if (typeof value !== 'string' || value.length > 512) return;
  const result = {};
  for (const item of value.split(',')) {
    const parts = /^([a-z-]+)\s+((?:\d*\.)?\d+)(ms|s)(?:\s+ease)?$/.exec(item.trim());
    if (!parts || !properties.has(parts[1])) return;
    const ms = Number(parts[2]) * (parts[3] === 's' ? 1000 : 1);
    if (!Number.isInteger(ms) || ms < 1 || ms > 1000) return;
    result[properties.get(parts[1])] = ms;
  }
  return result;
}

export function applyTiming(style, parent, inheritsInk) {
  const { color, ...box } = (style.transition && timing(style.transition)) || {};
  if (Object.keys(box).length) style[boxTiming] = box;
  const ink = color ?? (inheritsInk && parent?.[inkTiming]);
  if (ink) style[inkTiming] = ink;
}
