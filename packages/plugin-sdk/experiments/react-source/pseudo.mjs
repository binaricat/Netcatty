// Generated content is not an authored sibling. It cannot become a focus stop,
// take event handlers, or count towards :first-child and sibling combinators.
import { createElement as h } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';
import { box, outerShadow, solidOutline, typography } from './layout.mjs';
import { project, scaleText } from './projection.mjs';
import { displayText, paintColor } from './styles-values.mjs';
import { generatedText } from './styles-content.mjs';

function decoration({ computed, layout, text, scale }) {
  if (text)
    return h(Text, { ...scaleText(typography('span', computed), scale), layout }, displayText(computed, text));
  return h(Stack, { direction: 'row', layout });
}

// An empty, transparent overlay extending the hit area equally on both sides
// belongs to the original control. Keep one pointer target and capture owner.
function expandHitArea(parent, style, layout) {
  if (!layout.absolute || style.position !== 'absolute' || style['pointer-events'] === 'none') return false;
  if (style.width || style.height || layout.border || style.background || style['background-color'])
    return false;
  const { top, right, bottom, left } = layout;
  if (left !== right || top !== bottom || !(left <= 0 && top <= 0) || !(left < 0 || top < 0)) return false;
  if (left < 0) parent.hitSlopX = Math.max(parent.hitSlopX ?? 0, Math.min(16, Math.ceil(-left)));
  if (top < 0) parent.hitSlopY = Math.max(parent.hitSlopY ?? 0, Math.min(16, Math.ceil(-top)));
  return true;
}

function render(match, style, layout, target, projection) {
  const computed = match.generated(style, target);
  if (!computed || computed.display === 'none' || computed.visibility === 'hidden') return;
  const text = generatedText(computed.content);
  if (text === undefined) return;
  const child = box(computed);
  if (!text && expandHitArea(layout, computed, child)) return;
  const scale = text ? project(child, computed, projection).scale : 1;
  return h(decoration, { key: '::' + target, computed, layout: child, text, scale });
}

export function generatedContent(match, style, layout, projection) {
  const before = render(match, style, layout, 'before', projection);
  const after = render(match, style, layout, 'after', projection);
  return before || after ? { before, after } : null;
}

// GPUI paints shadows behind the entire element. For a transparent
// control with a hard, opaque shadow this would fill its center. Sweep
// concentric strokes from the button's edge out to the translated edge.
// At each step the inner boundary encloses the button and the advance
// at the farthest edge is at most the stroke width. Bound the extra
// layers and leave soft or widely displaced shadows on the native path.
function hardShadow(shadow, stroke) {
  const { x, y, spread, colorRgba } = shadow;
  const travel = Math.hypot(x, y);
  const thickness = spread - travel;
  const alpha = colorRgba & 255;
  if (!alpha || shadow.blur || thickness <= 0 || (travel && alpha !== 255)) return false;
  const steps = Math.ceil(2 * travel / thickness);
  if (steps > 4) return false;
  for (let i = 0; i <= steps; i++) {
    const t = steps ? i / steps : 0;
    stroke('shadow-' + i, thickness + travel * t, thickness, colorRgba, x * t, y * t);
  }
  return true;
}

// Only the contents clip to the padding edge. The focus ring is an
// independent decoration of the button and must remain visible outside.
export function buttonContentLayout(layout, strokes) {
  const content = { flexGrow: 1 };
  if (!strokes || !layout.clip) return content;
  for (const key of ['clip', 'focusScroll', 'pl', 'pr', 'pt', 'pb']) {
    if (layout[key] == null) continue;
    content[key] = layout[key];
    delete layout[key];
  }
  if (layout.radiusPx) {
    const border = layout.border === 'all' ? layout.borderWidthPx ?? 1 : 0;
    content.radiusPx = Math.max(0, layout.radiusPx - border);
  }
  return content;
}

// Keep outline and border paint separate from the control's content.
// Decorations never change its size or become additional pointer targets.
export function outsetStrokes(style, layout) {
  const offset = style['outline-offset'] ?? '0';
  const ring = layout.shadow;
  // The native outer shadow expands a circle's bounds without growing its
  // radius. Preserve the concentric edge of a crisp circular highlight.
  if (style['box-shadow'] && !style.outline && !layout.clip && ring?.spread > 0 &&
      !ring.x && !ring.y && !ring.blur && layout.absolute && layout.width === layout.height &&
      Number.isFinite(layout.width) && layout.width > 0 && layout.radiusPx >= layout.width / 2) {
    const inset = -(ring.spread + (layout.border === 'all' ? layout.borderWidthPx ?? 1 : 0));
    delete layout.shadow;
    return h(Stack, {
      key: 'ring',
      layout: {
        absolute: true, left: inset, right: inset, top: inset, bottom: inset,
        border: 'all', borderWidthPx: ring.spread, borderRgba: ring.colorRgba,
        radiusPx: layout.width / 2 + ring.spread,
      },
    });
  }
  if (!ring) return;
  const layers = [];
  const stroke = (key, outer, width, color, x = 0, y = 0) => {
    if (!(width > 0 && width <= 32 && (color & 255))) return;
    const edge = (side) => -outer -
      (layout.border === 'all' || layout.border === side ? layout.borderWidthPx ?? 1 : 0);
    const radius = layout.radiusPx ? Math.max(0, Math.min(1024, layout.radiusPx + outer)) : 0;
    layers.push(h(Stack, {
      key,
      layout: {
        absolute: true, left: edge('left') + x, right: edge('right') - x,
        top: edge('top') + y, bottom: edge('bottom') - y,
        border: 'all', borderWidthPx: width, borderRgba: color, radiusPx: radius,
      },
    }));
  };
  const transparent = !(layout.backgroundRgba & 255);
  if ((!style.outline || style.outline === 'none') && style['box-shadow'] && !layout.absolute &&
      transparent && hardShadow(ring, stroke)) {
    delete layout.shadow;
    return layers.length === 1 ? layers[0] : layers;
  }
  if (!style.outline || !/^(?:0|-?\d+px)$/.test(offset)) return;
  const outline = solidOutline(style.outline, style.color);
  if (!outline || ring.colorRgba !== paintColor(style, outline.colorRgba)) return;
  // The box may already have absorbed one pixel into its border.
  const gap = Number.parseInt(offset, 10) + (outline.spread - ring.spread);
  if (Math.abs(gap) > 32 || !Number.isInteger(ring.spread) || ring.spread < 1 || ring.spread > 32) return;
  const distance = gap + ring.spread;
  delete layout.shadow;
  // A shadow and an outline paint independently. The host shadow slot
  // was temporarily occupied by the outline while resolving the box.
  const shadow = outerShadow(style['box-shadow']);
  if (shadow) {
    shadow.colorRgba = paintColor(style, shadow.colorRgba);
    if (!transparent || !hardShadow(shadow, stroke)) layout.shadow = shadow;
  }
  // GPUI paints the button border over its children. When an inset
  // outline overlaps that border, keep the border's layout footprint
  // but move its visible paint behind the outline.
  if (gap < 0 && layout.border === 'all' && !layout.dashed && (layout.borderRgba & 255) &&
      -distance < (layout.borderWidthPx ?? 1)) {
    stroke('border', 0, layout.borderWidthPx ?? 1, layout.borderRgba);
    layout.borderRgba = 0;
  }
  stroke('outline', distance, ring.spread, ring.colorRgba);
  return layers.length === 1 ? layers[0] : layers;
}
