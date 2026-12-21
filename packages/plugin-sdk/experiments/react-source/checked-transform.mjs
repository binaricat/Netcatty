import { transform } from './transforms.mjs';

// Only interpolate finite numbers into slots whose units and surrounding
// functions were verified at build time. Never coerce or retain author objects.
export function checkedTransform(strings, ...values) {
  let raw = strings[0];
  for (let i = 0; i < values.length; i++) {
    if (!Number.isFinite(values[i])) throw new RangeError('Invalid dynamic transform');
    raw += values[i] + strings[i + 1];
  }
  if (!transform({ transform: raw })) throw new RangeError('Invalid dynamic transform');
  return raw;
}
