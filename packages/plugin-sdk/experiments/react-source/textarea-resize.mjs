// Keep sizing local to this mounted control. The grip is a sibling, so
// ordinary text selection and composition never participate in a drag.
import { cloneElement, createElement as h, useMemo, useRef, useState } from 'react';
import { Stack } from '../../dist/hostReconciler.js';

export function verticalEdges(layout) {
  const edges = layout.border === 'all' ? 2 : ['top', 'bottom'].includes(layout.border) ? 1 : 0;
  return (layout.pt ?? 0) + (layout.pb ?? 0) + edges * (layout.borderWidthPx ?? 1);
}

function hatch(start, edge, colorRgba) {
  const points = [start, edge, edge, start, edge + 0.5, start + 0.625, start + 0.625, edge + 0.5];
  return h(Stack, {
    direction: 'col',
    layout: {
      absolute: true,
      top: 0,
      left: 0,
      width: 12,
      height: 12,
      polygon: { points, colorRgba },
    },
  });
}

// Bevelled diagonal marks, offset by a CSS pixel. Reuse their geometry
// across drags without retaining any field, handler, or mounted instance.
function marks(dark, compact) {
  const shadow = 0x00000099,
    highlight = 0xffffff99;
  const edge = compact ? 10.25 : 9.75;
  return (compact ? [5.625, 8.125] : [2.625, 6.125]).flatMap((start) =>
    dark
      ? [hatch(start, edge, shadow), hatch(start + 1, edge, highlight)]
      : [hatch(start + 1, edge, highlight), hatch(start, edge, shadow)],
  );
}
const grips = [marks(false, false), marks(true, false)];
const corners = [marks(false, true), marks(true, true)];

// A vertical scrollbar leaves only the narrow corner for the hatch. Hard
// breaks give a lower bound without guessing native soft wrapping.
function lines(text) {
  let count = 1;
  for (let i = 0; i < text.length; i++) {
    if (text[i] === '\n' || (text[i] === '\r' && text[i + 1] !== '\n')) count++;
  }
  return count;
}

export function VerticalTextarea({ field, dark }) {
  const drag = useRef(null);
  const [height, setHeight] = useState();
  const { value, lineHeight, fontSize } = field.props;
  const count = useMemo(() => lines(value ?? ''), [value]);
  const inner = { ...field.props.layout };
  const outer = {};
  for (const key of [
    'absolute',
    'top',
    'right',
    'bottom',
    'left',
    'shiftX',
    'shiftY',
    'centerX',
    'mt',
    'mr',
    'mb',
    'ml',
    'alignSelf',
    'flex',
    'flexGrow',
    'flexShrink',
    'width',
    'minWidth',
    'maxWidth',
    'height',
    'minHeight',
    'maxHeight',
  ]) {
    if (key in inner) {
      outer[key] = inner[key];
      delete inner[key];
    }
  }
  const min = Math.max(verticalEdges(inner), Number.isFinite(outer.minHeight) ? outer.minHeight : 0);
  const max = Number.isFinite(outer.maxHeight) ? outer.maxHeight : 65536;
  const clamp = (n) => Math.max(min, Math.min(max, n));
  if (height != null) outer.height = clamp(height);
  const line = lineHeight ?? Math.round((fontSize ?? 12) * 1.2);
  const overflow = Number.isFinite(outer.height) && count * line + verticalEdges(inner) > outer.height;
  inner.width = '100%';
  inner.height = outer.height == null ? undefined : '100%';
  inner.clip = true;

  function down(_, e) {
    if (field.props.disabled || e.button !== 0 || !Number.isFinite(e.y) || !Number.isFinite(e.parentHeight))
      return;
    drag.current = { id: e.pointerId, start: e.parentHeight, y: e.y };
  }
  function move(_, e) {
    const d = drag.current;
    if (!field.props.disabled && d && d.id === e.pointerId && Number.isFinite(e.y))
      setHeight(clamp(d.start + e.y - d.y));
  }
  function finish(_, e) {
    if (drag.current?.id === e.pointerId) drag.current = null;
  }
  return h(
    Stack,
    { direction: 'col', layout: outer },
    cloneElement(field, { layout: inner }),
    !field.props.disabled &&
      h(
        Stack,
        {
          direction: 'col',
          layout: { absolute: true, width: 12, height: 12, bottom: 1, right: 1, cursor: 'row-resize' },
          onPointerdown: down,
          onPointermove: move,
          onPointerup: finish,
          onPointercancel: finish,
        },
        ...(overflow ? corners : grips)[dark ? 1 : 0],
      ),
  );
}
