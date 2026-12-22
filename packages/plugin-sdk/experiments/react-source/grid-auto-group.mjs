// Adjacent automatic input columns grow together from zero until each
// reaches its intrinsic width. Plain flex-shrink instead allocates space
// in proportion to those widths. A capped group preserves that distinction
// through resizes without measuring the pane or retaining per-view state.
export function inputGroup(tracks, shared, gap) {
  const start = tracks.findIndex(track => track.flex == null && track.width == null);
  if (start < 0 || !tracks.some(track => track.flex)) return;
  let end = start;
  let width = 0;
  for (let i = start; i < tracks.length; ++i) {
    if (tracks[i].flex != null || tracks[i].width != null) continue;
    if (i !== end || !Number.isFinite(shared[i].width) || shared[i].minWidth !== 0) return;
    width += shared[i].width;
    end++;
  }
  const gutters = (end - start - 1) * (gap ?? 0);
  if (end - start < 2 || width + gutters > 65536) return;
  return { start, end, layout: { width: width + gutters, minWidth: gutters, flexShrink: 1 } };
}
