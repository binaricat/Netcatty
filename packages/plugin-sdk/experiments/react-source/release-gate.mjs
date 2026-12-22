// Build-time release gate for the React source target. Separates non-blocking
// platform-default hints from blocking unsupported constructs and formats
// actionable diagnostics with file:line locations and generic alternatives.

export function isHintDiagnostic(entry) {
  return entry?.fallback === 'platform-default';
}

function compareDiagnostic(a, b) {
  return (
    a.file.localeCompare(b.file) ||
    a.line - b.line ||
    a.column - b.column ||
    String(a.feature).localeCompare(String(b.feature))
  );
}

export function partitionDiagnostics(entries) {
  const diagnostics = [];
  const hints = [];
  for (const entry of entries) {
    if (isHintDiagnostic(entry)) hints.push(entry);
    else diagnostics.push(entry);
  }
  diagnostics.sort(compareDiagnostic);
  hints.sort(compareDiagnostic);
  return { diagnostics, hints };
}

export function suggestAlternative(entry) {
  const feature = String(entry?.feature ?? '');
  if (entry?.layer === 'selector') {
    return 'Use standard class, attribute, combinator, or supported pseudo-class selectors.';
  }
  if (entry?.layer === 'condition') {
    return 'Use single (min|max)-(width|height): Npx @media or inline-size @container queries.';
  }
  if (entry?.layer === 'rule') {
    return 'Replace unsupported at-rules (such as @keyframes or @supports) with supported CSS rules or transitions.';
  }
  if (feature === 'spread props') {
    return 'Pass explicit JSX attributes instead of spreading props onto intrinsic elements.';
  }
  if (feature.startsWith('<') && feature.endsWith('>')) {
    return 'Use supported HTML elements (div, span, button, input, textarea, select, table, img) or DrawingSurface.';
  }
  if (['window', 'document', 'navigator'].includes(feature)) {
    return 'Use @netcatty/plugin-sdk/host-react hooks, view-scoped timers/events, or explicit plugin context APIs.';
  }
  if (feature === 'getBoundingClientRect' || feature === 'setPointerCapture') {
    return 'Use a scoped element ref inside a supported measurement/pointer handler pattern.';
  }
  if (feature === 'filter' || feature.endsWith('.style.filter')) {
    return 'Use opacity, explicit color values, brightness() on non-images, or black/white alpha masks on img.';
  }
  if (feature === 'transform' || feature.endsWith('.style.transform')) {
    return 'Use translate/scale transforms (with px/% lengths), rotate(180deg) on img, or DrawingSurface for arbitrary geometry.';
  }
  if (feature === 'z-index' || feature.endsWith('.style.z-index')) {
    return 'Use signed integer z-index only on position: absolute elements or reorder siblings in JSX.';
  }
  if (feature === 'display' || feature.endsWith('.style.display')) {
    return 'Use display: flex, inline-flex, block, grid, or none (or sized overflow: hidden inline-block).';
  }
  if (feature === 'grid-template-columns' || feature.endsWith('.style.grid-template-columns')) {
    return 'Use repeat(N, 1fr), repeat(auto-fit|auto-fill, minmax(Npx, 1fr)), or finite px/fr/auto tracks.';
  }
  if (feature === 'pointer-events' || feature.endsWith('.style.pointer-events')) {
    return 'Use pointer-events: auto or none on non-form-control containers.';
  }
  if (feature === 'outline-offset' || feature.endsWith('.style.outline-offset')) {
    return 'Pair a bounded integer pixel outline-offset (-32px..32px) with a solid outline, or use 0px.';
  }
  if (feature === 'background' || feature === 'background-color' || feature.endsWith('.style.background')) {
    return 'Use solid sRGB colors (hex, rgb/rgba, hsl/hsla, color-mix(in srgb, ...)) or DrawingSurface gradients.';
  }
  if (feature.endsWith('.aria-hidden')) {
    return 'Keep aria-hidden on non-interactive decorative markup without native controls or unknown components.';
  }
  if (feature.includes('.on')) {
    return 'Use supported React events (onClick, onChange, onSubmit, onKeyDown/Up, onFocus/Blur, onPointerDown/Move/Up/Cancel, onMouseEnter/Leave, onWheel).';
  }
  if (entry?.layer === 'render' || entry?.layer === 'declaration') {
    return 'Replace with supported CSS properties/values from the React source subset or compose with SDK primitives.';
  }
  return 'Replace with a supported React source element, attribute, or @netcatty/plugin-sdk/host-react primitive.';
}

export function formatReleaseFailure(blocking, reportPath) {
  const lines = [
    `Release build blocked by ${blocking.length} unsupported construct${blocking.length === 1 ? '' : 's'}:`,
  ];
  for (const item of blocking) {
    const loc = `${item.file}:${item.line}:${item.column}`;
    lines.push(`  - ${loc} ${item.feature} — ${suggestAlternative(item)}`);
  }
  if (reportPath) lines.push(`See ${reportPath}`);
  return lines.join('\n');
}
