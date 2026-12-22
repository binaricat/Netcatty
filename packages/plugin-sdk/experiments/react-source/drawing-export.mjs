// Draw only the supplied geometry and labels. No DOM, screenshot, image
// sources, download side effects, or implicit file access.
const prefix = 'data:image/png;base64,';
export function canExportPng() {
  return typeof OffscreenCanvas === 'function' && typeof btoa === 'function';
}

function requireRange(ok, reason) {
  if (!ok) throw new RangeError(reason);
}

function color(rgba) {
  requireRange(Number.isInteger(rgba) && rgba >= 0 && rgba <= 0xffffffff, 'Invalid RGBA color');
  return '#' + rgba.toString(16).padStart(8, '0');
}

// Check once per path for both exports. Limit the expanded dash count as
// well as the original vertices, just like a retained drawing on screen.
export function* exportPaths(commands, maxCoordinate = 65536) {
  let numbers = 0,
    pieces = 0;
  for (const { kind, points, colorRgba, size = 1, dash, endColorRgba } of commands) {
    requireRange(['dots', 'stroke', 'fill'].includes(kind), 'Invalid shape');
    requireRange(Array.isArray(points), 'Invalid path');
    const n = points.length;
    requireRange(
      n % 2 === 0 && n >= (kind === 'dots' ? 2 : kind === 'stroke' ? 4 : 6) && n <= 4096,
      'Invalid path',
    );
    numbers += n;
    requireRange(numbers <= 65536, 'Too many drawing operations');
    requireRange(Number.isFinite(size) && size >= 0.25 && size <= 64, 'Invalid brush size');
    for (const v of points)
      requireRange(Number.isFinite(v) && Math.abs(v) <= maxCoordinate, 'Invalid coordinate');
    if (dash !== undefined) {
      requireRange(
        kind === 'stroke' &&
          n === 4 &&
          Array.isArray(dash) &&
          dash.length === 2 &&
          [dash[0], dash[1]].every((v) => Number.isFinite(v) && v >= 1 && v <= 1024),
        'Invalid dash pattern',
      );
      const length = Math.hypot(points[2] - points[0], points[3] - points[1]);
      const count = Math.ceil(length / (dash[0] + dash[1]));
      pieces += count;
      requireRange(count <= 2048 && pieces <= 16384, 'Dash budget exceeded');
    }
    requireRange(endColorRgba === undefined || kind === 'fill', 'Invalid gradient');
    const endInk = endColorRgba === undefined ? undefined : color(endColorRgba);
    yield { kind, points, size, ink: color(colorRgba), endInk, dash };
  }
}

function plot(context, commands, labels) {
  let ops = 1,
    chars = 0;
  for (const { kind, points, size, ink, endInk, dash } of exportPaths(commands, 16384)) {
    const n = points.length;
    ops += kind === 'dots' ? n / 2 : 1;
    requireRange(ops + labels.length <= 4096, 'Too many drawing operations');
    if (kind === 'dots') {
      context.fillStyle = ink;
      for (let i = 0; i < n; i += 2) {
        context.beginPath();
        context.arc(points[i], points[i + 1], size, 0, Math.PI * 2);
        context.fill();
      }
      continue;
    }
    context.beginPath();
    context.moveTo(points[0], points[1]);
    for (let i = 2; i < n; i += 2) context.lineTo(points[i], points[i + 1]);
    if (kind === 'fill') {
      let fill = ink;
      if (endInk !== undefined) {
        let top = points[1],
          bottom = top;
        for (let i = 3; i < n; i += 2) {
          top = Math.min(top, points[i]);
          bottom = Math.max(bottom, points[i]);
        }
        if (top < bottom) {
          fill = context.createLinearGradient(0, top, 0, bottom);
          fill.addColorStop(0, ink);
          fill.addColorStop(1, endInk);
        }
      }
      const previous = context.fillStyle;
      context.fillStyle = fill;
      try {
        context.fill();
      } finally {
        context.fillStyle = previous;
      }
    } else {
      context.strokeStyle = ink;
      context.lineWidth = size;
      if (dash) context.setLineDash(dash);
      try {
        context.stroke();
      } finally {
        if (dash) context.setLineDash([]);
      }
    }
  }
  for (const {
    x,
    y,
    width = 0,
    text,
    fontSize,
    textAlign = 'left',
    colorRgba,
    textRotationDeg = 0,
  } of labels) {
    requireRange(
      typeof text === 'string' && text.length <= 1024 && (chars += text.length) <= 4096,
      'Invalid label',
    );
    requireRange(
      [x, y, width, fontSize].every(Number.isFinite) && fontSize > 0 && fontSize <= 128,
      'Invalid text geometry',
    );
    requireRange(['left', 'center', 'right'].includes(textAlign), 'Invalid alignment');
    context.font = fontSize + 'px sans-serif';
    context.textAlign = textAlign;
    context.fillStyle = color(colorRgba);
    const anchor = x + width * (textAlign === 'right' ? 1 : textAlign === 'center' ? 0.5 : 0);
    const baseline = y + fontSize;
    requireRange(
      Number.isFinite(textRotationDeg) && Math.abs(textRotationDeg) <= 180,
      'Invalid text rotation',
    );
    if (!textRotationDeg) context.fillText(text, anchor, baseline);
    else if (typeof context.fillRotatedText === 'function') {
      context.fillRotatedText(text, anchor, baseline, textRotationDeg);
    } else {
      context.save();
      context.translate(anchor, baseline);
      context.rotate((textRotationDeg * Math.PI) / 180);
      context.fillText(text, 0, 0);
      context.restore();
    }
  }
}

// maxBytes includes the data URL prefix and base64 padding.
export async function drawingPng(
  { width, height, commands, labels = [] },
  { scale = 2, backgroundRgba = 0xffffffff, maxBytes = 160 * 1024 } = {},
) {
  if (!canExportPng()) throw new Error('PNG export unavailable');
  requireRange(Number.isFinite(scale) && scale >= 0.25 && scale <= 4, 'Invalid drawing scale');
  const w = Math.round(width * scale),
    h = Math.round(height * scale);
  requireRange(
    [width, height].every(Number.isFinite) && w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= 4194304,
    'Invalid image size',
  );
  requireRange(Number.isSafeInteger(maxBytes) && maxBytes > prefix.length, 'Invalid export limit');
  requireRange(
    Array.isArray(commands) && commands.length <= 4096 && Array.isArray(labels) && labels.length <= 4096,
    'Invalid drawing',
  );
  const canvas = new OffscreenCanvas(w, h);
  try {
    const context = canvas.getContext('2d');
    if (!context) throw new Error('2D canvas unavailable');
    context.fillStyle = color(backgroundRgba);
    context.fillRect(0, 0, w, h);
    context.scale(scale, scale);
    plot(context, commands, labels);
    const blob = await canvas.convertToBlob({ type: 'image/png' });
    requireRange(
      blob.type === 'image/png' &&
        blob.size > 0 &&
        blob.size <= 1024 * 1024 &&
        prefix.length + 4 * Math.ceil(blob.size / 3) <= maxBytes,
      'PNG exceeds export limit',
    );
    const bytes = new Uint8Array(await blob.arrayBuffer());
    // Base64 each chunk on a 3-byte boundary. Avoid large argument lists
    // and multi-megabyte binary strings on a constrained worker stack.
    let url = prefix;
    for (let i = 0; i < bytes.length; i += 768)
      url += btoa(String.fromCharCode(...bytes.subarray(i, i + 768)));
    return url;
  } finally {
    canvas.width = 0;
    canvas.height = 0;
  }
}
