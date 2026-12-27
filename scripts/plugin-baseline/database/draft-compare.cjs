#!/usr/bin/env node
// node draft-compare.cjs <draft-reference.*> <draft-native.*>
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { join, resolve } = require('node:path');
const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const read = file => JSON.parse(fs.readFileSync(file));
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const stages = ['03-initial','04-edited','04-edited-bottom','05-back','06-reselected','07-closed','08-reopened'];
const labels = ['uri','name','group','host','port','database','username','password'];

function frame(file, width, digest) {
  const bytes = fs.readFileSync(file);
  if (digest) assert.equal(hash(bytes), digest);
  const image = require('electron').nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 }, file);
  return { data: image.toBitmap(), stride: width * 8, image };
}

// Physical ink in the input's content box, counting contrast against the local
// background instead of the presence of the control's border or semantic text.
function ink(frame, rect) {
  const { data, stride } = frame;
  const left = Math.round(rect.x * 2), right = Math.round((rect.x + rect.width) * 2);
  const top = Math.round(rect.y * 2), bottom = Math.round((rect.y + rect.height) * 2);
  const brightness = offset => (data[offset] + data[offset + 1] + data[offset + 2]) / 3;
  const background = brightness((top + 1) * stride + (left + 2) * 4);
  let count = 0, x1 = right, x2 = left, y1 = bottom, y2 = top;
  for (let row = top; row < bottom; row++) {
    for (let col = left; col < right; col++) {
      if (Math.abs(brightness(row * stride + col * 4) - background) < 70) continue;
      count++;
      x1 = Math.min(x1,col); x2 = Math.max(x2,col);
      y1 = Math.min(y1,row); y2 = Math.max(y2,row);
    }
  }
  return {count, right: count ? (x2 + 1) / 2 : 0, width: count ? (x2 - x1 + 1) / 2 : 0, height: count ? (y2 - y1 + 1) / 2 : 0};
}

// Measure the selected swatch's outline separately, outside its painted disk.
function ringPixels(frame, ring) {
  const [r,g,b] = ring.color.match(/\d+/g).map(Number);
  const x = 2 * ring.x + ring.width, y = 2 * ring.y + ring.height;
  let count = 0;
  for (let col = Math.round(x) - 32; col <= Math.round(x) + 32; col++) {
    for (let row = Math.round(y) - 32; row <= Math.round(y) + 32; row++) {
      const radius = Math.hypot(col - x, row - y);
      if (radius < ring.width + 1 || radius > ring.width + 11) continue;
      const i = row * frame.stride + col * 4;
      if (Math.abs(frame.data[i] - b) + Math.abs(frame.data[i+1] - g) + Math.abs(frame.data[i+2] - r) <= 90) count++;
    }
  }
  return count;
}

function visualField(a,b,ref,actual,body) {
  const failures = [];
  const expected = ref.inner;
  const dx = actual.x - expected.x;
  const dy = actual.y + actual.height / 2 - expected.y - expected.height / 2;
  const dw = actual.width - expected.width;
  if (actual.value !== ref.value || actual.hint !== ref.hint) failures.push('content');
  const visible = ref.y >= body.y && ref.y + ref.height <= body.y + body.height;
  if (!visible) return { visible, failures };
  if (Math.abs(dx) > 2 || Math.abs(dy) > 2 || Math.abs(dw) > 2) failures.push('geometry');
  if (actual.y < body.y || actual.y + actual.height > body.y + body.height ||
      actual.x < body.x || actual.x + actual.width > body.x + body.width) failures.push('clipped');
  const result = { dx, dy, dw, visible, failures };
  if (ref.value) {
    const reference = ink(a, expected), painted = ink(b, actual);
    if (reference.count < 40 || painted.count < reference.count * .55 || painted.count > reference.count * 1.8 ||
        Math.abs(painted.width - reference.width) > 5) failures.push('ink');
    Object.assign(result, { reference, painted });
  }
  return result;
}

// Sample the middle of a flat button's empty horizontal padding. Unlike the
// text, its left and right edges do not depend on font antialiasing.
function buttonEdges(frame, rect) {
  const y = Math.round((rect.y + rect.height / 2) * 2);
  const word = col => frame.data.readUInt32LE(y * frame.stride + col * 4);
  let right = Math.round((rect.x + rect.width - 4) * 2);
  const fill = word(right);
  while (right < frame.stride / 4 && word(right) === fill) right++;
  const top = Math.round((rect.y + 2) * 2);
  const line = col => frame.data.readUInt32LE(top * frame.stride + col * 4);
  let left = right - 5;
  while (left > 0 && line(left - 1) === fill) left--;
  return [left / 2, right / 2];
}

// The final digit visible in Chromium is tall. Replacing it with an
// ellipsis can preserve both total label width and whole-label ink.
function compareSelection(a,b,rect) {
  const area = { x:rect.x+6, y:rect.y+4, width:rect.width-26, height:rect.height-8 };
  const original = ink(a,area), actual = ink(b,area);
  const tail = {...area, x:original.right-5, width:5};
  const expected = ink(a,tail), observed = ink(b,tail);
  const delta = actual.right-original.right;
  return { expected, observed, delta,
    ok: expected.height >= 6 && observed.height >= expected.height * .65 && Math.abs(delta) <= 1 };
}

function compare(reference, native) {
  const frames = [];
  for (const locale of ['en','zh-CN']) {
    const dir = join(reference, locale, 'electron-database');
    const { records } = read(join(dir, 'electron.json'));
    assert.equal(records.length, 36);
    for (const width of [1100,760]) for (const theme of ['light','dark']) {
      const suffix = '-' + width + '-' + theme + (locale === 'en' ? '' : '-' + locale);
      const measured = read(join(native, locale, 'draft' + suffix + '.json'));
      const coverage = new Set();
      assert.deepEqual(measured.map(m => m.stage), ['initial','edited','edited-bottom','reselected','reopened']);
      for (const stage of stages) {
        const name = theme + '-' + width + '-' + stage + '.png';
        const info = records.find(r => r.name === name);
        const short = stage.slice(3);
        assert.equal(info.locale, locale);
        const a = frame(join(dir,name),width,info.image);
        const b = frame(join(native,locale,'database-draft-' + short + suffix + '.png'),width);
        const details = {locale,width,theme,stage:short,failures:[]};
        const errors = details.failures;
        const form = info.form;
        if (form) {
          const {fields} = measured.find(m => m.stage === short);
          assert.equal(fields.length, labels.length);
          assert.equal(form.fields.length, labels.length);
          details.fields = form.fields.map((field,i) => {
            const m = visualField(a,b,field,fields[i],form.body);
            if (m.visible) coverage.add(labels[i]);
            for (const code of m.failures) errors.push(labels[i] + ':' + code);
            return { name:labels[i], ...m };
          });
          details.protocol = compareSelection(a,b,form.protocol);
          if (!details.protocol.ok) errors.push('protocol:clip');
          const actual = ringPixels(b,form.ring), original = ringPixels(a,form.ring);
          if (original < 100 || actual < original * .65 || actual > original * 1.4) errors.push('selection');
          details.ring = {original, actual};
          const buttons = form.offset ? form.buttons : [...form.buttons, {...form.parse,title:'parse'}];
          details.buttons = buttons.map(rect => {
            const ref = buttonEdges(a, rect), painted = buttonEdges(b, rect);
            const delta = painted.map((x,i) => x - ref[i]);
            if (delta.some(d => Math.abs(d) > 2)) errors.push(rect.title + ':button');
            return {title:rect.title, ref, painted, delta};
          });
        } else {
          assert(['05-back','07-closed'].includes(stage));
          let sum = 0;
          for (let i = 0; i < a.data.length; i++) sum += Math.abs(a.data[i] - b.data[i]);
          details.mean = sum / a.data.length;
          if (details.mean > 5) errors.push('navigation');
        }
        if (errors.length) {
          const folder = join(native, 'differences', locale);
          fs.mkdirSync(folder,{ recursive:true });
          for (const [key, src] of [['electron',a],['gpui',b]]) {
            const crop = {x:width * 2 - 760, y:80, width:760, height:1388};
            fs.writeFileSync(join(folder,key + '-' + name),src.image.crop(crop).toPNG());
          }
        }
        frames.push(details);
      }
      assert.deepEqual(coverage,new Set(labels));
    }
  }
  const errors = frames.flatMap(f => f.failures);
  fs.writeFileSync(join(native,'draft-comparison.json'), JSON.stringify(frames,null,2));
  console.log(frames.length,'frames,',frames.filter(f=>f.failures.length).length,'with mismatches.');
  for (const kind of new Set(errors)) console.log(kind,errors.filter(k=>k === kind).length);
  if (errors.length) throw Error('Inspect draft-comparison.json');
}
if (require.main === module || process.versions.electron) {
  const [reference, native] = process.argv.slice(2);
  assert(reference && native, 'Pass reference and native folders');
  if (process.versions.electron) {
    const { app } = require('electron');
    app.setPath('userData', process.env.NETCATTY_DRAFT_PROFILE);
    app.dock?.hide();
    app.whenReady().then(() => compare(reference, native)).then(() => app.exit(0))
      .catch(e => { console.error(e); app.exit(1); });
  } else {
    const host = process.env.NETCATTY_HOST_ROOT || resolve(__dirname, '../../../../netcatty');
    const profile = fs.mkdtempSync(resolve(native, '.compare-'));
    try {
      const { ELECTRON_RUN_AS_NODE, ...env } = process.env;
      const electron = require(require.resolve('electron', { paths: [host] }));
      const result = spawnSync(electron, [__filename, resolve(reference), resolve(native), '--user-data-dir=' + profile],
        { stdio: 'inherit', timeout: 90000, env: { ...env, NETCATTY_DRAFT_PROFILE: profile } });
      if (result.error) throw result.error;
      process.exitCode = result.status ?? 1;
    } finally { fs.rmSync(profile, { recursive: true, force: true }); }
  }
}
module.exports = { visualField, buttonEdges, ringPixels, compareSelection };
