// Exercise Chromium's real textarea grip in the V1 plugin surface. CDP mouse
// coordinates are CSS pixels in the isolated renderer; never send OS events.
// Transition between the two recorded V1 trees only after the real buttons
// emit clicks. Keep the same React root, remote surface and shadow throughout.
const { readFileSync, writeFileSync } = require('node:fs');
const assert = require('node:assert/strict');
const { join } = require('node:path');
const { createHash } = require('node:crypto');
const { nativeImage } = require('electron');
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex');

// Check actual painted borders and the native grip, not only DOM bounds. Use
// relative contrast so both themes exercise the same checks at 2x capture.
function inspectField(png, field) {
  const image = nativeImage.createFromBuffer(png);
  const pixels = image.toBitmap();
  const stride = image.getSize().width;
  const left = Math.round(field.x * 2);
  const right = left + field.width * 2;
  const top = Math.round(field.y * 2);
  const bottom = top + field.height * 2;
  const green = (x, y) => pixels[4 * (stride * y + x) + 1];
  const base = green(right - 36, bottom - 10);
  for (const y of [top, bottom - 1]) {
    assert(Math.abs(green(right - 36, y) - base) > 4, 'Missing textarea border at ' + y);
  }
  let gripInk = 0;
  for (let y = bottom - 22; y <= bottom - 3; y++) {
    for (let x = right - 22; x <= right - 3; x++) {
      if (Math.abs(green(x, y) - base) > 35) gripInk++;
    }
  }
  assert(gripInk >= 20, 'Missing native resize grip');
  const hash = createHash('sha256');
  for (let y = top; y < bottom; y++) {
    hash.update(pixels.subarray(4 * (stride * y + left), 4 * (stride * y + right)));
  }
  return { gripInk, fieldSha256: hash.digest('hex') };
}

function state() {
  const root = window.fixtureContent;
  const node = root.querySelector('.nm-modal-card textarea');
  if (!node) return null;
  const focus = root.activeElement;
  const rect = (element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return { x, y, width, height };
  };
  const computed = getComputedStyle(node);
  return {
    field: rect(node),
    card: rect(node.closest('.nm-modal-card')),
    resize: computed.resize,
    inlineHeight: node.style.height,
    value: node.value,
    focus:
      focus === node
        ? 'description'
        : focus?.matches('.nm-field-label input')
          ? 'name'
          : focus?.matches('.nm-sidebar-header button')
            ? 'add'
            : (focus?.tagName ?? null),
  };
}

async function replay(wc, original, theme, width, { css, images, fixtures, language, output }) {
  const execute = (fn, ...args) => wc.executeJavaScript('(' + fn + ')(...' + JSON.stringify(args) + ')');
  const measure = () => execute(state);
  const mouse = (type, x, y, buttons = 0) =>
    wc.debugger.sendCommand('Input.dispatchMouseEvent', {
      type,
      x,
      y,
      button: buttons || type === 'mouseReleased' ? 'left' : 'none',
      buttons,
      clickCount: type === 'mouseMoved' ? 0 : 1,
    });
  const files = ['01-welcome', '02-new-panel'];
  const hashes = {};
  const [welcome, modal] = files.map((file) => {
    const raw = readFileSync(join(fixtures, theme, file + '.json'));
    const frame = original.records.find((r) => r.name === theme + '-' + width + '-' + file + '.png');
    hashes[file] = sha(raw);
    assert.equal(frame.fixture, hashes[file]);
    assert.equal(frame.locale, language);
    return JSON.parse(raw);
  });
  const rendered = await execute((data) => window.renderFixture(data), {
    tree: welcome,
    css,
    assets: images(welcome),
    theme,
    locale: language,
    expectedText: language === 'en' ? 'Select Vault Hosts' : '选择 Vault 主机',
  });
  assert.equal(rendered.width, width);
  assert.equal(rendered.height, 760);
  assert.equal(rendered.scale, 2);
  await execute(() => {
    window.probeEvents = [];
    window.reportField = (e) => window.probeEvents.push({ type: e.type, nodeId: e.nodeId });
    window.probeHost = window.fixtureContent.host;
  });
  const click = async (selector, patch) => {
    const { x, y, nodeId } = await execute((selector) => {
      const el = window.fixtureContent.querySelector(selector);
      const r = el.getBoundingClientRect();
      window.probeEvents.length = 0;
      return { x: r.x + r.width / 2, y: r.y + r.height / 2, nodeId: el.dataset.netcattyRemoteNode };
    }, selector);
    await mouse('mouseMoved', x, y);
    await mouse('mousePressed', x, y, 1);
    await mouse('mouseReleased', x, y);
    if (patch) {
      const events = await execute(() => window.probeEvents);
      assert(
        events.some((e) => e.type === 'click' && e.nodeId === nodeId),
        selector + ' not clicked: ' + JSON.stringify(events),
      );
      assert(
        await execute((next) => {
          window.patchTree(next);
          return window.probeHost.isConnected && window.probeHost === window.fixtureContent.host;
        }, patch),
      );
    }
  };
  const stages = [];
  const record = async (stage, drag) => {
    await new Promise((resolve) => setTimeout(resolve, 60));
    const current = await measure();
    const shot = await wc.capturePage();
    const png = shot.toPNG({ scaleFactor: 2 });
    assert.equal(png.readUInt32BE(16), width * 2);
    assert.equal(png.readUInt32BE(20), 1520);
    const name = [theme, width, stage].join('-') + '.png';
    writeFileSync(join(output, name), png);
    stages.push({ stage, name, ...current, drag, ...inspectField(png, current.field), sha256: sha(png) });
    return current;
  };
  const drag = async (stage, dx, dy, steps, height, focus, value = '') => {
    const before = await measure();
    assert.equal(before.focus, focus);
    assert.equal(before.value, value);
    const { field: f } = before;
    const x = Math.floor(f.x + f.width - 5);
    const y = Math.floor(f.y + f.height - 5);
    const nodeId = await execute(() => {
      window.probeEvents.length = 0;
      return window.fixtureContent.querySelector('.nm-modal-card textarea').dataset.netcattyRemoteNode;
    });
    await mouse('mouseMoved', x, y);
    await mouse('mousePressed', x, y, 1);
    const path = [];
    for (let i = 1; i <= steps; i++) {
      await mouse('mouseMoved', x + (dx * i) / steps, y + (dy * i) / steps, 1);
      path.push((await measure()).field.height);
    }
    await mouse('mouseReleased', x + dx, y + dy);
    const events = await execute(() => window.probeEvents);
    for (const type of ['pointerdown', 'pointermove', 'pointerup']) {
      assert(
        events.some((e) => e.type === type && e.nodeId === nodeId),
        stage + ' missing ' + type,
      );
    }
    assert(
      !events.some((e) => e.type === 'input' || e.type === 'change'),
      stage + ' unexpectedly edited text',
    );
    const current = await record(stage, { x, y, dx, dy, steps, path, events });
    const delta = height - initial.field.height;
    // The modal remains centered as it grows. Chromium writes 6px inline
    // at the lower limit but the padding and borders still occupy 16px.
    assert.deepEqual(
      current,
      {
        ...initial,
        focus,
        value,
        inlineHeight: height === 16 ? '6px' : height + 'px',
        field: { ...initial.field, y: initial.field.y - delta / 2, height },
        card: { ...initial.card, y: initial.card.y - delta / 2, height: initial.card.height + delta },
      },
      stage,
    );
  };
  const add = '.nm-sidebar-header button';
  await click(add, modal);
  const initial = await record('01-default');
  assert.equal(initial.resize, 'vertical');
  assert.equal(initial.inlineHeight, '');
  assert.equal(initial.field.height, 58);
  assert.equal(initial.field.width, 426);
  assert.equal(initial.field.x, (width - 426) / 2);
  assert.equal(initial.card.y + initial.card.height / 2, 380);
  await drag('02-taller', 0, 80, 4, 138, 'add');
  await drag('03-horizontal', 45, 0, 3, 138, 'add');
  await click('.nm-modal-card input');
  await drag('04-diagonal', -60, -36, 3, 102, 'name');
  await click('.nm-modal-card textarea');
  await wc.debugger.sendCommand('Input.insertText', { text: 'Sample' });
  await drag('05-minimum', 0, -180, 3, 16, 'description', 'Sample');
  await drag('06-clamped', 0, -48, 2, 16, 'description', 'Sample');
  await drag('07-restored', 0, 40, 4, 56, 'description', 'Sample');
  await click('.nm-modal-actions button', welcome);
  assert.equal(await measure(), null);
  await click(add, modal);
  const reopened = await record('08-reopened');
  assert.deepEqual(reopened, initial);
  assert.equal(stages[0].fieldSha256, stages.at(-1).fieldSha256, 'Reopened pixels changed');
  console.log(language, theme, width, stages.map((s) => s.field.height).join(' -> '));
  return { language, theme, width, hashes, stages };
}

module.exports = async ({ window, wc, css, images, fixtures, output, language }) => {
  const original = JSON.parse(readFileSync(join(fixtures, '../electron-monitor/electron.json')));
  assert.equal(sha(css), original.css);
  const records = [];
  wc.debugger.attach('1.3');
  try {
    for (const theme of ['light', 'dark']) {
      for (const width of [1100, 760]) {
        window.setContentSize(width, 760);
        records.push(await replay(wc, original, theme, width, { css, images, fixtures, language, output }));
      }
    }
    writeFileSync(
      join(output, 'resize.json'),
      JSON.stringify(
        {
          electron: process.versions.electron,
          chrome: process.versions.chrome,
          rendererSha256: sha(
            readFileSync(join(process.env.NETCATTY_HOST_ROOT, 'components/plugins/PluginRemoteSurface.tsx')),
          ),
          scale: 2,
          css: original.css,
          records,
        },
        null,
        2,
      ) + '\n',
    );
  } finally {
    wc.debugger.detach();
  }
};
