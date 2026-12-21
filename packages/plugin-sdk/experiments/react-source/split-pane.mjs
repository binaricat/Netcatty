// Composed exclusively from regular source elements. No native split handle.
import { Children, useEffect, useRef, useState } from 'react';
import { createSourceElement as el } from './runtime.mjs';

const panel = { display: 'flex', flexDirection: 'column', minWidth: 0, minHeight: 0, overflow: 'hidden' };

export function PluginSplitPane({
  children,
  direction = 'horizontal',
  initialSize = 260,
  minSize = 120,
  maxSize = 900,
  collapsible = false,
  collapsed: controlled,
  onResizeEnd,
  className,
  style,
}) {
  const [first, second] = Children.toArray(children);
  const row = direction !== 'vertical';
  const axis = row ? 'width' : 'height';
  const clamp = (n, limit = maxSize) => Math.max(minSize, Math.min(maxSize, limit, Math.round(n)));
  const [size, setSize] = useState(() => clamp(initialSize));
  const [collapsed, setCollapsed] = useState(Boolean(controlled));
  const [hover, setHover] = useState(false);
  const [dragging, setDragging] = useState(false);
  const drag = useRef(null);
  useEffect(() => {
    if (controlled !== undefined) setCollapsed(controlled);
  }, [controlled]);

  const at = (e) => (row ? e.clientX : e.clientY);
  function down(e) {
    e.stopPropagation();
    if (e.button !== 0 || drag.current) return;
    e.preventDefault();
    drag.current = {
      id: e.pointerId,
      origin: at(e),
      start: collapsed ? minSize : size,
      size,
      collapsed,
    };
    setDragging(true);
  }
  function move(e) {
    e.stopPropagation();
    const d = drag.current;
    if (!d || e.pointerId !== d.id) return;
    const available = row ? e.nativeEvent.parentWidth : e.nativeEvent.parentHeight;
    const raw = d.start + at(e) - d.origin;
    d.collapsed = collapsible && raw < minSize / 2;
    if (!d.collapsed) {
      d.size = clamp(raw, Number.isFinite(available) ? available - 64 : maxSize);
      setSize(d.size);
    }
    setCollapsed(d.collapsed);
  }
  function finish(e) {
    e.stopPropagation();
    const d = drag.current;
    if (!d || e.pointerId !== d.id) return;
    drag.current = null;
    setDragging(false);
    onResizeEnd?.({ size: d.collapsed ? 0 : d.size, collapsed: d.collapsed });
  }
  function toggle(e) {
    e.stopPropagation();
    if (!collapsible) return;
    setCollapsed(!collapsed);
    onResizeEnd?.({ size: collapsed ? size : 0, collapsed: !collapsed });
  }
  const active = dragging || hover;
  return el(
    'div',
    {
      className,
      'data-plugin-widget': 'split-pane',
      'data-direction': direction,
      style: { ...style, ...panel, flexDirection: row ? 'row' : 'column', width: '100%', height: '100%' },
    },
    el(
      'div',
      {
        'data-split-pane': 'first',
        inert: collapsed,
        style: { ...panel, flexShrink: 0, [axis]: collapsed ? 0 : size },
      },
      first,
    ),
    el(
      'div',
      {
        'data-split-handle': '',
        role: 'separator',
        onPointerDown: down,
        onPointerMove: move,
        onPointerUp: finish,
        onPointerCancel: finish,
        // A grip click belongs to the divider, never the enclosing card.
        // Capture so the grip stays out of the focus and keyboard order.
        onClickCapture: (e) => {
          e.stopPropagation();
          e.preventDefault();
        },
        onDoubleClick: toggle,
        onMouseEnter: () => setHover(true),
        onMouseLeave: () => setHover(false),
        style: {
          position: 'relative',
          cursor: row ? 'col-resize' : 'row-resize',
          touchAction: 'none',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          flexShrink: 0,
          [axis]: 5,
        },
      },
      el('div', {
        style: {
          pointerEvents: 'none',
          width: row ? (active ? 2 : 1) : '100%',
          height: row ? '100%' : active ? 2 : 1,
          background: active ? 'hsl(var(--primary))' : 'hsl(var(--border))',
        },
      }),
    ),
    el('div', { 'data-split-pane': 'second', style: { ...panel, flex: '1 1 0%' } }, second),
  );
}
