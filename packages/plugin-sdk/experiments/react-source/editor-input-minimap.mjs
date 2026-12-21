// Compact right-side minimap composed exclusively from basic primitives
// (DrawingSurface -> Stack + bounded layout.drawing fill commands).
import { createElement as h, useCallback, useMemo, useRef } from 'react';
import { DrawingSurface } from './drawing-surface.mjs';
import { drawing } from './drawing.mjs';
import { rgba } from './layout.mjs';
import { createSourceElement as el } from './runtime.mjs';

export const MINIMAP_WIDTH = 60;
const MAX_SCAN = 131072;
const MAX_ROWS = 96;
const MAX_COLUMNS = 100;
const MAX_ROW_STEP = 3;
const PAD_X = 4;
const PAD_Y = 4;

export function sampleMinimapLines(text, maxRows = MAX_ROWS) {
  const limit = Math.min(text.length, MAX_SCAN);
  const lineStarts = [0];
  const lineEnds = [];
  for (let i = 0; i < limit; i++) {
    if (text.charCodeAt(i) === 10) {
      lineEnds.push(i > 0 && text.charCodeAt(i - 1) === 13 ? i - 1 : i);
      lineStarts.push(i + 1);
    }
  }
  lineEnds.push(limit > 0 && text.charCodeAt(limit - 1) === 13 ? limit - 1 : limit);
  const totalLines = lineStarts.length;
  const rows = Math.max(1, Math.min(totalLines, maxRows));
  const indents = new Uint8Array(rows);
  const lengths = new Uint8Array(rows);
  for (let i = 0; i < rows; i++) {
    const line = Math.floor((i * totalLines) / rows);
    const start = lineStarts[line];
    const end = lineEnds[line];
    let col = 0;
    let firstInk = -1;
    let lastInk = -1;
    for (let j = start; j < end && col < MAX_COLUMNS; j++) {
      const ch = text.charCodeAt(j);
      if (ch === 9) {
        col = Math.min(MAX_COLUMNS, col + 2);
      } else if (ch === 32) {
        col++;
      } else {
        if (firstInk === -1) firstInk = col;
        col++;
        lastInk = col;
      }
    }
    if (firstInk !== -1 && lastInk > firstInk) {
      indents[i] = firstInk;
      lengths[i] = lastInk - firstInk;
    }
  }
  return { totalLines, rows, indents, lengths };
}

export function lineStartOffset(text, targetLine) {
  const line = Math.max(1, Math.floor(targetLine));
  if (line === 1) return 0;
  let current = 1;
  for (let at = text.indexOf('\n'); at >= 0; at = text.indexOf('\n', at + 1)) {
    current++;
    if (current === line) return at + 1;
  }
  return text.length;
}

export function minimapTargetLine(y, height, totalLines, rows) {
  if (!(height > 0) || totalLines <= 1) return 1;
  const usable = Math.max(1, height - PAD_Y * 2);
  const step = Math.min(MAX_ROW_STEP, usable / Math.max(1, rows));
  const contentHeight = Math.max(1, step * Math.max(1, rows));
  const ratio = Math.max(0, Math.min(1, (y - PAD_Y) / contentHeight));
  return Math.max(1, Math.min(totalLines, Math.floor(ratio * totalLines) + 1));
}

function withAlpha(baseRgba, alphaByte) {
  return (((baseRgba >>> 8) << 8) | (alphaByte & 0xff)) >>> 0;
}

function rectFill(scene, x, y, w, hgt, color) {
  if (!(w > 0 && hgt > 0)) return;
  scene.fill([x, y, x + w, y, x + w, y + hgt, x, y + hgt], color);
}

export function EditorMinimap({
  value,
  totalLines,
  scrollTop,
  leading,
  activeLine,
  viewportHeight,
  dark,
  variables,
  onJump,
}) {
  const dragging = useRef(false);
  const sample = useMemo(() => sampleMinimapLines(value), [value]);
  const lines = Math.max(1, totalLines || sample.totalLines);
  const colors = useMemo(() => {
    const fg = rgba(variables?.['--foreground'] ? `hsl(${variables['--foreground']})` : undefined)
      ?? (dark ? 0xe5e7ebff : 0x111827ff);
    const primary = rgba(variables?.['--primary'] ? `hsl(${variables['--primary']})` : undefined)
      ?? (dark ? 0x38bdffff : 0x0088ffff);
    return {
      ink: withAlpha(fg, dark ? 0x5c : 0x4d),
      viewport: withAlpha(primary, dark ? 0x33 : 0x29),
      active: withAlpha(primary, 0x99),
    };
  }, [variables, dark]);

  const draw = useCallback(({ width, height }) => {
    const scene = drawing();
    const usableW = Math.max(1, width - PAD_X * 2);
    const usableH = Math.max(1, height - PAD_Y * 2);
    const step = Math.min(MAX_ROW_STEP, usableH / sample.rows);
    const barH = Math.max(1, Math.min(1.5, step * 0.6));
    for (let i = 0; i < sample.rows; i++) {
      const len = sample.lengths[i];
      if (!len) continue;
      const x = PAD_X + (sample.indents[i] / MAX_COLUMNS) * usableW;
      const w = Math.max(1.5, (len / MAX_COLUMNS) * usableW);
      const y = PAD_Y + i * step;
      rectFill(scene, x, y, Math.min(w, width - PAD_X - x), barH, colors.ink);
    }
    return { commands: scene.build() };
  }, [sample, colors.ink]);

  const overlay = useCallback(({ width, height }) => {
    const scene = drawing();
    const usableH = Math.max(1, height - PAD_Y * 2);
    const step = Math.min(MAX_ROW_STEP, usableH / sample.rows);
    const scale = (step * sample.rows) / lines;
    const viewH = Math.max(leading, viewportHeight || height);
    const visibleLines = Math.max(1, viewH / leading);
    const startLine = Math.max(0, Math.min(lines - 1, scrollTop / leading));
    const indicatorH = Math.min(usableH, Math.max(10, visibleLines * scale));
    const maxTop = Math.max(PAD_Y, PAD_Y + step * sample.rows - indicatorH);
    const indicatorTop = Math.max(PAD_Y, Math.min(maxTop, PAD_Y + startLine * scale));
    rectFill(scene, 0, indicatorTop, width, indicatorH, colors.viewport);
    if (activeLine >= 1 && activeLine <= lines) {
      const activeY = Math.max(PAD_Y, Math.min(height - 2, PAD_Y + (activeLine - 1) * scale));
      rectFill(scene, 0, activeY, width, 1.5, colors.active);
    }
    return { commands: scene.build() };
  }, [sample.rows, lines, scrollTop, leading, activeLine, viewportHeight, colors.viewport, colors.active]);

  const jumpAt = useCallback((point) => {
    if (!onJump || !point) return;
    const line = minimapTargetLine(point.y, point.height, lines, sample.rows);
    onJump(line, lineStartOffset(value, line));
  }, [onJump, lines, sample.rows, value]);

  return el('div', {
    'aria-hidden': 'true',
    style: {
      position: 'absolute',
      top: 0,
      right: 0,
      bottom: 0,
      width: MINIMAP_WIDTH,
      zIndex: 4,
      borderLeft: '1px solid hsl(var(--border))',
      background: 'hsl(var(--background))',
      cursor: 'pointer',
      overflow: 'hidden',
    },
  }, h(DrawingSurface, {
    width: MINIMAP_WIDTH,
    height: '100%',
    draw,
    overlay,
    onPointerDown(point) {
      dragging.current = true;
      jumpAt(point);
    },
    onPointerMove(point) {
      if (dragging.current) jumpAt(point);
    },
    onPointerUp() {
      dragging.current = false;
    },
    onPointerCancel() {
      dragging.current = false;
    },
    onMouseLeave() {
      dragging.current = false;
    },
  }));
}
