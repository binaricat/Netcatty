// A measured, clipped local coordinate space. Axes, tooltips and all other
// behavior belong to the caller. The optional overlay avoids resending a
// large static path for each pointer movement.
import { createElement as h, isValidElement, useMemo, useState } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';
import { localPoint } from './drawing.mjs';

function layer(scene, key) {
  if (!scene) return null;
  if (isValidElement(scene)) return scene;
  const { commands, labels = [] } = scene;
  if (!commands?.length && !labels.length) return null;
  const layout = { absolute: true, top: 0, left: 0, right: 0, bottom: 0, clip: true };
  if (commands?.length) layout.drawing = commands;
  return h(
    Stack,
    { key, layout },
    labels.map(({ x, y, text, fontSize = 11, colorRgba, width, textAlign }, i) =>
      h(
        Text,
        {
          key: i,
          fontSize,
          colorRgba,
          noWrap: true,
          textAlign,
          layout: { absolute: true, top: y, left: x, width },
        },
        String(text),
      ),
    ),
  );
}

export function DrawingSurface({
  height,
  width = '100%',
  backgroundRgba,
  draw,
  overlay,
  onPointerMove,
  onPointerDown,
  onPointerUp,
  onPointerCancel,
  onDoubleClick,
  onContextMenu,
  onMouseLeave,
  onWheel,
}) {
  const [box, measure] = useState(null);
  const w = box?.width,
    hgt = box?.height;
  const scene = useMemo(
    () => (w > 0 && hgt > 0 ? layer(draw({ width: w, height: hgt }), 'base') : null),
    [draw, w, hgt],
  );
  function local(listener) {
    if (!listener || !box) return;
    return (_, event) => {
      const point = localPoint(event, box);
      if (point) listener({ ...event, ...point });
    };
  }
  return h(
    Stack,
    {
      layout: { width, height, backgroundRgba, clip: true },
      onMeasure({ left, top, width, height }) {
        measure((old) =>
          old && old.left === left && old.top === top && old.width === width && old.height === height
            ? old
            : { left, top, width, height },
        );
      },
      onPointermove: local(onPointerMove),
      onPointerdown: local(onPointerDown),
      onPointerup: local(onPointerUp),
      onPointercancel: local(onPointerCancel),
      onDblclick: local(onDoubleClick),
      onContextmenu: local(onContextMenu),
      onMouseleave: onMouseLeave && ((_, event) => onMouseLeave(event)),
      onWheel: local(onWheel),
    },
    scene,
    w > 0 && hgt > 0 && overlay ? layer(overlay({ width: w, height: hgt }), 'overlay') : null,
  );
}
