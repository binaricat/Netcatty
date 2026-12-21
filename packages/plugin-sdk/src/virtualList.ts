import { createElement, useState, type ReactNode } from "react";
import { Box, ScrollArea } from "./primitives.js";

export interface VirtualListProps {
  count: number;
  height: number;
  rowHeight: number;
  /** Additional mounted rows on each side. Defaults to 3. */
  overscan?: number;
  rowKey?: (index: number) => string | number;
  renderRow: (index: number) => ReactNode;
}

// V2 limits each dimension to 65536 px. Keep spacers within that limit
// and the total scroll extent within single precision pixel accuracy.
const chunk = 65536;
function space(side: string, pixels: number) {
  const boxes = [];
  for (let i = 0; i < pixels; i += chunk) {
    boxes.push(createElement(Box, {
      key: side + i,
      layout: { height: Math.min(chunk, pixels - i), flexShrink: 0 },
    }));
  }
  return boxes;
}

/** Fixed-height windowing entirely in the plugin. Keep durable state above the rows. */
export function VirtualList({ count, height, rowHeight, overscan = 3, rowKey, renderRow }: VirtualListProps) {
  const [first, setFirst] = useState(0);
  if (![count, height, rowHeight, overscan].every(Number.isSafeInteger) ||
      count < 0 || overscan < 0 || rowHeight < 1 || rowHeight > chunk ||
      height < 1 || height > chunk || count * rowHeight > 2 ** 24) {
    throw new RangeError("Invalid VirtualList dimensions");
  }
  const visible = Math.ceil(height / rowHeight);
  if (Math.min(count, visible + 1 + 2 * overscan) > 256) {
    throw new RangeError("VirtualList window exceeds 256 rows");
  }
  // Clamp after filtering, even before the host reports its new scroll offset.
  const top = Math.min(first, Math.max(0, count - visible));
  const start = Math.max(0, top - overscan);
  const end = Math.min(count, top + visible + 1 + overscan);
  const rows = space("before", start * rowHeight);
  for (let i = start; i < end; i++) {
    rows.push(createElement(Box, {
      key: "row:" + (rowKey?.(i) ?? i),
      layout: { height: rowHeight, flexShrink: 0 },
      overflow: "hidden",
    }, renderRow(i)));
  }
  rows.push(...space("after", (count - end) * rowHeight));
  return createElement(ScrollArea, {
    axis: "y",
    layout: { height, flexShrink: 0 },
    onScroll: ({ scrollTop }) => {
      if (Number.isFinite(scrollTop)) setFirst(Math.max(0, Math.floor(scrollTop / rowHeight)));
    },
  }, rows);
}
