const { app, nativeImage } = require('electron');
const { readFileSync, writeFileSync, mkdirSync, mkdtempSync, rmSync } = require('node:fs');
const { join, resolve } = require('node:path');
const { createHash } = require('node:crypto');
const assert = require('node:assert/strict');
const [packages, out] = process.argv.slice(2, 4).map(dir => resolve(dir));
const ref = join(packages, 'graph-reference');
const profile = mkdtempSync(join(out, '.compare-'));
app.setPath('userData', profile);
app.dock?.hide();

// All measurements below are in device pixels at 2x. Match an independent
// Electron layout, not just the GPUI tree's reported zoom percentage.
const width = 1280, height = 736, count = width * height;
const keys = require('./graph-keyboard.cjs');
const keyboard = process.env.NETCATTY_GRAPH_KEYBOARD === '1';
const strict = process.argv.includes('--strict');
const sha = buffer => createHash('sha256').update(buffer).digest('hex');
const round = value => Math.round(value * 1000) / 1000;
const limits = {
  centerError: 4, radiusError: 3, minimumLineCoverage: 0.96,
  labelCenterError: 4, labelAngleError: 6, minimumLabelDice: 0.55,
  maximumLineGap: 5, minimumArrowWidth: 7, maximumMeanDelta: 4, maximumChangedFractionOver24: 0.01,
};

function load(file) {
  const bytes = readFileSync(file);
  const image = nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width, height }, file);
  return { image: sha(bytes), pixels: image.toBitmap() };
}

// The three red circles are much larger than the legend dot. Count connected
// components as well as their centers so a collapsed cluster cannot pass.
function circles(pixels) {
  const mask = new Uint8Array(count);
  for (let i = 0; i < count; i++) {
    const p = i * 4;
    mask[i] = pixels[p + 2] - Math.max(pixels[p], pixels[p + 1]) > 65;
  }
  const found = [], stack = [];
  for (let i = 0; i < count; i++) {
    if (!mask[i]) continue;
    stack.push(i);
    mask[i] = 0;
    let x = 0, y = 0, size = 0;
    while (stack.length) {
      const k = stack.pop();
      x += k % width + 0.5;
      y += Math.floor(k / width) + 0.5;
      size++;
      for (const next of [k - width, k + width, k - 1, k + 1]) {
        if (!mask[next] || Math.abs(next % width - k % width) > 1) continue;
        mask[next] = 0;
        stack.push(next);
      }
    }
    if (size > 600) found.push({ x: x / size, y: y / size, radius: Math.sqrt(size / Math.PI) });
  }
  return found;
}

// Probe every pixel along the two expected centerlines (excluding the node
// discs). Require continuous contrasting strokes, allowing raster rounding.
function line(pixels, a, b) {
  const length = Math.hypot(b.x - a.x, b.y - a.y);
  const dx = (b.x - a.x) / length, dy = (b.y - a.y) / length;
  // Compare against the median background. The broken, stacked version
  // also painted a solid horizontal edge over the upper-left pixel.
  const samples = [];
  for (let i = 0; i < count; i += 997) samples.push(pixels[4 * i + 1]);
  const background = samples.sort((x, y) => x - y)[Math.floor(samples.length / 2)];
  let covered = 0, total = 0, gap = 0, maxGap = 0, arrowWidth = 0;
  for (let d = a.radius + 5; d < length - b.radius - 5; d++) {
    total++;
    let hit = false;
    // The triangular tip is wider than the shaft close to the target.
    const span = length - d - b.radius < b.radius * 0.7 ? 8 : 2;
    let ink = 0;
    for (let side = -span; side <= span; side++) {
      const x = Math.floor(a.x + d * dx - side * dy);
      const y = Math.floor(a.y + d * dy + side * dx);
      const offset = 4 * (y * width + x);
      if (Math.abs(pixels[offset + 1] - background) > 32) {
        ink++;
        if (Math.abs(side) <= 2) hit = true;
      }
    }
    if (hit) covered++;
    if (span > 2) arrowWidth = Math.max(arrowWidth, ink);
    gap = hit ? 0 : gap + 1;
    maxGap = Math.max(maxGap, gap);
  }
  return { coverage: round(covered / total), maxGap, arrowWidth };
}

function geometry(pixels, nodes, errors) {
  const found = circles(pixels);
  if (found.length !== 3) errors.push('expected 3 separate nodes, saw ' + found.length + ' (overlap or missing)');
  const expected = nodes.map(({ text, rect }) => ({
    name: text,
    x: 2 * rect.x + rect.width,
    y: 2 * rect.y + rect.height,
    radius: rect.width,
  }));
  const positions = {};
  for (const n of expected) {
    const distance = p => Math.hypot(n.x - p.x, n.y - p.y);
    const p = found.sort((a, b) => distance(a) - distance(b)).shift();
    if (!p) break;
    positions[n.name] = { x: round(p.x), y: round(p.y), radius: round(p.radius), error: round(distance(p)) };
    if (distance(p) > limits.centerError || Math.abs(p.radius - n.radius) > limits.radiusError)
      errors.push(n.name + ' position or radius mismatch');
  }
  const lines = {};
  for (const to of expected.slice(1)) {
    const stroke = line(pixels, expected[0], to);
    lines['A' + to.name] = stroke;
    if (stroke.coverage < limits.minimumLineCoverage || stroke.maxGap > limits.maximumLineGap)
      errors.push('A-' + to.name + ' line broken or missing');
    if (stroke.arrowWidth < limits.minimumArrowWidth)
      errors.push('A-' + to.name + ' arrow missing or reversed');
  }
  return { positions, lines };
}

// Selected edges run behind opaque labels. Inspect the text itself, not
// the blue pill outline or the line under it. At 2x, a 32 px radius around
// each reference midpoint covers the entire four-letter run in any orientation.
function labelInk(pixels, { rect, color }) {
  const cx = 2 * rect.x + rect.width, cy = 2 * rect.y + rect.height;
  const [r, g, b] = color.match(/\d+/g).map(Number);
  const dots = [];
  for (let y = Math.floor(cy - 32); y <= cy + 32; y++) {
    for (let x = Math.floor(cx - 32); x <= cx + 32; x++) {
      if ((x + 0.5 - cx) ** 2 + (y + 0.5 - cy) ** 2 > 32 ** 2) continue;
      const i = 4 * (y * width + x);
      if (Math.max(Math.abs(pixels[i] - b), Math.abs(pixels[i + 1] - g),
        Math.abs(pixels[i + 2] - r)) <= 90) dots.push({ x, y });
    }
  }
  if (!dots.length) return { dots, count: 0 };
  // The principal axis of the ink cloud estimates the actual text angle,
  // independently of the transform read from the reference document.
  const mx = dots.reduce((s, p) => s + p.x, 0) / dots.length;
  const my = dots.reduce((s, p) => s + p.y, 0) / dots.length;
  let xx = 0, xy = 0, yy = 0;
  for (const p of dots) {
    xx += (p.x - mx) ** 2;
    xy += (p.x - mx) * (p.y - my);
    yy += (p.y - my) ** 2;
  }
  return { dots, count: dots.length, x: round(mx + 0.5), y: round(my + 0.5),
    angle: round(Math.atan2(2 * xy, xx - yy) * 90 / Math.PI) };
}

function labels(reference, pixels, frame, errors) {
  assert.equal(frame.selection, 'A');
  assert.deepEqual(frame.labels.map(label => label.text), ['LINK', 'LINK']);
  return frame.labels.map((label, index) => {
    const { dots, ...expected } = labelInk(reference, label);
    const { dots: found, ...actual } = labelInk(pixels, label);
    const edge = 'A-' + frame.nodes[index + 1].text;
    assert(expected.count >= 80 && Math.abs(expected.angle - label.angle) < 8,
      'Invalid reference label ' + edge);
    const result = { edge, cssAngle: round(label.angle), expected, actual };
    if (!found.length) {
      errors.push(edge + ' LINK text missing');
      return result;
    }
    const distance = Math.hypot(actual.x - expected.x, actual.y - expected.y);
    const angle = Math.abs(actual.angle - expected.angle);
    const angleError = Math.min(angle, 180 - angle);
    // Allow integer positioning jitter only. Never rotate the two masks to
    // match, as that would allow horizontal or upside-down text to pass.
    const mask = new Set(found.map(p => p.y * width + p.x));
    let overlap = 0;
    for (let dy = -3; dy <= 3; dy++) for (let dx = -3; dx <= 3; dx++) {
      let hits = 0;
      for (const p of dots) if (mask.has((p.y + dy) * width + p.x + dx)) hits++;
      overlap = Math.max(overlap, hits);
    }
    const dice = 2 * overlap / (expected.count + actual.count);
    if (distance > limits.labelCenterError) errors.push(edge + ' LINK displaced');
    if (angleError > limits.labelAngleError) errors.push(edge + ' LINK angle mismatch');
    if (dice < limits.minimumLabelDice) errors.push(edge + ' LINK glyph mismatch');
    return { ...result, distance: round(distance), angleError: round(angleError), dice: round(dice) };
  });
}

function difference(a, b, path) {
  const pixels = Buffer.alloc(a.length);
  let changes = 0, significant = 0, total = 0, max = 0;
  for (let i = 0; i < a.length; i += 4) {
    let delta = 0;
    for (let j = i; j < i + 4; j++) delta = Math.max(delta, Math.abs(a[j] - b[j]));
    if (delta > 0) changes++;
    if (delta > 24) significant++;
    total += delta;
    max = Math.max(max, delta);
    pixels[i + 2] = Math.min(255, delta * 4);
    pixels[i + 3] = 255;
  }
  writeFileSync(path, nativeImage.createFromBitmap(pixels, { width, height }).toPNG());
  return { count, changes, significant, meanDelta: total / count, max };
}

function compare() {
  const records = [];
  const frames = JSON.parse(readFileSync(join(ref, 'electron.json'))).records;
  const pkg = sha(readFileSync(join(packages, 'graph.ncpkg')));
  assert.equal(pkg, JSON.parse(readFileSync(join(packages, 'graph.ncpkg.source.json'))).package);
  const diffs = join(out, 'diff');
  mkdirSync(diffs, { recursive: true });
  for (const locale of ['en', 'zh-CN']) for (const theme of ['light', 'dark']) {
    for (const stage of ['home', 'fit', 'dialog', 'selected', ...(keyboard ? keys.stages : [])]) {
      const keyStep = keys.stages.includes(stage);
      const zoomIn = stage === 'dialog';
      const selected = stage === 'selected';
      const file = `graph-${keyStep ? stage + '-' : zoomIn ? 'zoom-' : selected ? 'selected-' : ''}640-${theme}-${locale}.png`;
      const frame = frames.find(row => row.file === file);
      assert.equal(frame.locale, locale);
      assert.equal(frame.zoom, zoomIn ? '104%' : '87%');
      assert.deepEqual(frame.nodes.map(n => n.text), ['A', 'B', 'C']);
      const original = load(join(ref, file));
      assert.equal(original.image, frame.image);
      const referenceErrors = [];
      if (!keyStep && !selected) geometry(original.pixels, frame.nodes, referenceErrors);
      assert.deepEqual(referenceErrors, [], 'Bad reference ' + file);
      const name = `graph-${stage}-640-${theme}${locale === 'en' ? '' : '-zh-CN'}.png`;
      const actual = load(join(out, name));
      const errors = [];
      const shape = keyStep
        ? keys.selectedDisc(frame, original.pixels, actual.pixels, limits, errors)
        : selected
        ? { labels: labels(original.pixels, actual.pixels, frame, errors) }
        : geometry(actual.pixels, frame.nodes, errors);
      const diff = difference(original.pixels, actual.pixels, join(diffs, name));
      if (diff.meanDelta > limits.maximumMeanDelta ||
          diff.significant / count > limits.maximumChangedFractionOver24 || (strict && diff.changes))
        errors.push('image difference exceeds ' + (strict ? 'pixel equality' : 'visual tolerance'));
      records.push({ name, reference: original.image, image: actual.image, ...shape, diff, errors });
      console.log(name, errors.join(', ') || 'OK', `${diff.changes} changed, ${diff.significant} over 24`);
    }
  }
  const failed = records.filter(r => r.errors.length).length;
  const unique = new Set(records.filter(r => r.diff && r.name.startsWith('graph-fit')).map(r => r.image));
  writeFileSync(join(out, 'comparison.json'), JSON.stringify({
    package: pkg, limits, strict, failed, distinctFitImages: unique.size, records,
  }, null, 2));
  if (unique.size !== 4) console.error('Locale or theme did not change the picture');
  return failed || unique.size !== 4 ? 1 : 0;
}

app.whenReady().then(compare).catch(error => {
  console.error(error);
  return 2;
}).then(code => {
  rmSync(profile, { recursive: true, force: true });
  app.exit(code);
});
