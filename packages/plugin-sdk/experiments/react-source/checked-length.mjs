import { boxSize } from './layout.mjs';

// Tagged only on inline styles with one fixed unit. Use the same bounds as
// native layout and never retain or interpolate rejected author data.
export function checkedLength(strings, value) {
  const unit = strings[1];
  if (Number.isFinite(value) && value >= 0 && (unit === 'px' || unit === '%')) {
    const raw = unit === 'px' && value < 1e-6 ? '0px' : value + unit;
    if (boxSize('width', raw) !== undefined) return raw;
  }
  throw new RangeError('Invalid dynamic style length');
}
