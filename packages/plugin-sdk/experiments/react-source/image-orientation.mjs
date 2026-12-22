import { transform } from './transforms.mjs';

// A centered half turn changes only the image's pixels. Its size may come
// from HTML attributes, the default size or an unresolved CSS percentage,
// none of which gives the box projector fixed dimensions to work with.
export function imageHalfTurn(style, projection, parent) {
  let angle = projection.angle;
  if (!Number.isFinite(projection.width) || !Number.isFinite(projection.height)) {
    const own = transform(style);
    if (own?.rotateDeg && (own.originXPercent !== 50 || own.originYPercent !== 50)) return;
    angle = (parent?.angle ?? 0) + (own?.rotateDeg ?? 0);
  }
  return Math.abs(angle % 360) === 180 || undefined;
}
