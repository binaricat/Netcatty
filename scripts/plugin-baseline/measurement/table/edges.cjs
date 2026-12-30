// Scan the visible text against Electron's measured cell bounds, independently
// of the position of the progress bars. Dark text is distinct from the gray
// header and red bars on the fixed high-contrast probe palette.
function scanCells(image, samples) {
  const { width } = image.getSize();
  const data = image.toBitmap();
  const red = (x, y) => data[(y * width + x) * 4 + 2];
  const round = value => Math.round(value * 2);
  function lines({left, right, top, bottom}) {
    const result = [];
    for (let y = round(top); y < round(bottom); y++) {
      let min = Infinity, max = -Infinity;
      for (let x = round(left); x < round(right); x++) {
        if (red(x, y) < 132) {
          min = Math.min(min, x / 2);
          max = Math.max(max, (x + 1) / 2);
        }
      }
      if (!Number.isFinite(min)) continue;
      const prev = result.at(-1);
      if (prev && y / 2 - prev.bottom <= 2) {
        prev.left = Math.min(min, prev.left);
        prev.right = Math.max(max, prev.right);
        prev.bottom = (y + 1) / 2;
      } else result.push({left: min, right: max, top: y / 2, bottom: (y + 1) / 2});
    }
    return result;
  }
  return samples.map(({rows}) => {
    // The last cell extends beyond the 390px container when the table's
    // intrinsic minimum width exceeds it. A clipped header is a regression.
    const y = round(rows[0][0].top + 3);
    let edge = width;
    while (edge > 0 && red(edge - 1, y) >= 230) edge--;
    const cells = [];
    rows.forEach((row, r) => row.forEach((rect, c) => {
      // The distribution cell mixes text, a chip and a bar; scan it separately.
      if (r === 0 || c !== 2) cells.push({row: r, column: c, lines: lines(rect)});
    }));
    return {edge: edge / 2, cells};
  });
}

function compareCells(ref, shot) {
  const delta = {edge: Math.abs(ref.edge - shot.edge), wraps: 0, inkWidth: 0, textY: 0};
  ref.cells.forEach(({lines}, i) => {
    const observed = shot.cells[i].lines;
    if (!lines.length || observed.length !== lines.length) {
      delta.wraps++;
      return;
    }
    lines.forEach((line, j) => {
      const actual = observed[j];
      const span = box => box.right - box.left;
      const center = box => (box.top + box.bottom) / 2;
      delta.inkWidth = Math.max(delta.inkWidth, Math.abs(span(actual) - span(line)));
      delta.textY = Math.max(delta.textY, Math.abs(center(actual) - center(line)));
    });
  });
  return delta;
}

module.exports = {scanCells, compareCells};
