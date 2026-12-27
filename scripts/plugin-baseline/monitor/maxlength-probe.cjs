// Runs inside the disposable Electron process created by maxlength.mjs.
// A synthetic paste dispatches only renderer-local data. Untrusted events
// have no browser default action, so submit the payload via Chromium's edit
// path. This does not exercise the OS paste service or read/write a clipboard.
const { readFileSync, writeFileSync } = require('node:fs');
const assert = require('node:assert/strict');
const { join } = require('node:path');
const { createHash } = require('node:crypto');
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex');

async function testField(wc, field, selector, max) {
  const execute = (fn, ...args) => wc.executeJavaScript('(' + fn + ')(...' + JSON.stringify(args) + ')');
  const insert = (text) => wc.debugger.sendCommand('Input.insertText', { text });
  const key = (text) => wc.debugger.sendCommand('Input.dispatchKeyEvent', { type: 'char', text });
  const state = await execute((selector) => {
    const node = window.fixtureContent.querySelector(selector);
    window.field = node;
    window.edits = [];
    window.reportField = (event) => {
      if (event.type === 'input' || event.type.startsWith('composition')) window.edits.push(event);
    };
    node.focus();
    return {
      attribute: node.getAttribute('maxlength'),
      property: node.maxLength,
      focused: window.fixtureContent.activeElement === node,
    };
  }, selector);
  assert.deepEqual(state, { attribute: String(max), property: max, focused: true });

  const results = [];
  const select = (start, end) =>
    execute(
      (start, end) => {
        if (start == null) window.field.select();
        else window.field.setSelectionRange(start, end);
        window.edits.length = 0;
      },
      start,
      end,
    );
  const seed = async (text) => {
    await select();
    await insert(text);
    assert.equal(await execute(() => window.field.value), text);
    await select(text.length, text.length);
  };
  const paste = async (text) => {
    const payload = await execute((text) => {
      const data = new DataTransfer();
      data.setData('text/plain', text);
      const event = new ClipboardEvent('paste', {
        clipboardData: data,
        bubbles: true,
        cancelable: true,
        composed: true,
      });
      return window.field.dispatchEvent(event) ? event.clipboardData.getData('text/plain') : null;
    }, text);
    assert.equal(payload, text, 'Paste rejected or text altered');
    await insert(payload);
  };
  const check = async (kind, expected, source, eventType = 'input') => {
    const { value, events, caret } = await execute(() => ({
      value: window.field.value,
      events: window.edits,
      caret: window.field.selectionStart,
    }));
    assert.equal(value, expected, field + ' ' + kind);
    assert(value.isWellFormed());
    if (eventType) {
      assert.equal(events.at(-1)?.type, eventType, kind);
      assert.equal(events.at(-1)?.value, expected, 'Forwarded value for ' + kind);
    } else assert.deepEqual(events, [], kind + ' must not emit an edit');
    results.push({
      kind,
      inputUnits: source.length,
      units: value.length,
      codePoints: [...value].length,
      caret,
      tail: [...value].slice(-6).join(''),
      valueSha256: sha(value),
      events: events.map((e) => ({ type: e.type, units: e.value?.length, selectionStart: e.selectionStart })),
    });
  };

  for (const [kind, input, expected] of [
    ['paste-ascii', 'a'.repeat(max * 3), 'a'.repeat(max)],
    ['paste-chinese', '中'.repeat(max + 20), '中'.repeat(max)],
    ['paste-emoji', '😀'.repeat(max), '😀'.repeat(max / 2)],
    ['paste-partial-emoji', 'a'.repeat(max - 1) + '😀z', 'a'.repeat(max - 1)],
    ['paste-combining', 'a'.repeat(max - 1) + 'e\u0301z', 'a'.repeat(max - 1) + 'e'],
    ['paste-newlines', 'a\r\nb\rc\nd', field === 'name' ? 'a b c d' : 'a\nb\nc\nd'],
  ]) {
    await select();
    await paste(input);
    await check(kind, expected, input);
  }

  const prefix = 'x'.repeat(max - 1);
  await seed(prefix);
  await key('Z');
  await check('last-key', prefix + 'Z', 'Z');
  await select(max, max);
  await key('Q');
  await check('key-full', prefix + 'Z', 'Q', null);

  const full = 'x'.repeat(max - 2) + 'ab';
  await seed(full);
  await select(11, 14);
  await paste('PASTED-X');
  await check('paste-replace-three', full.slice(0, 11) + 'PAS' + full.slice(14), 'PASTED-X');

  const history = async (action, expected) => {
    await execute((action) => {
      window.edits.length = 0;
      if (!document.execCommand(action)) throw new Error('Cannot ' + action);
    }, action);
    await check(action, expected, '');
  };
  const replaced = full.slice(0, 11) + 'PAS' + full.slice(14);
  await select(14, 14);
  await key('Q');
  await check('reject-after-replace', replaced, 'Q', null);
  await history('undo', full);
  await history('redo', replaced);

  // Composition may temporarily exceed the bound. Check both the field
  // and the final forwarded event, without truncating a pending composition.
  await seed(prefix);
  await wc.debugger.sendCommand('Input.imeSetComposition', {
    text: '中文',
    selectionStart: 2,
    selectionEnd: 2,
  });
  await check('composition-pending', prefix + '中文', '中文');
  await insert('中文');
  await check('composition-committed', prefix + '中', '中文', 'compositionend');
  return { field, state, results };
}

module.exports = async ({ wc, css, images, fixtures, output, language }) => {
  const records = [];
  const original = JSON.parse(readFileSync(join(fixtures, '../electron-monitor/electron.json')));
  assert.equal(sha(css), original.css);
  wc.debugger.attach('1.3');
  try {
    for (const theme of ['light', 'dark']) {
      const raw = readFileSync(join(fixtures, theme, '02-new-panel.json'));
      const tree = JSON.parse(raw);
      const fingerprint = sha(raw);
      const prior = original.records.find((r) => r.name === theme + '-1100-02-new-panel.png');
      assert.equal(prior.fixture, fingerprint);
      assert.equal(prior.locale, language);
      const data = {
        tree,
        css,
        assets: images(tree),
        theme,
        locale: language,
        expectedText: language === 'en' ? 'Panel Name' : '面板名称',
      };
      await wc.executeJavaScript('window.renderFixture(' + JSON.stringify(data) + ')');
      for (const [field, selector, max] of [
        ['name', '.nm-field-label input', 120],
        ['description', '.nm-field-label textarea', 1000],
      ]) {
        const record = await testField(wc, field, selector, max);
        records.push({ language, theme, fingerprint, ...record });
        console.log(language, theme, field, max, record.results.length, 'passed');
      }
    }
    writeFileSync(
      join(output, 'maxlength.json'),
      JSON.stringify(
        {
          electron: process.versions.electron,
          chrome: process.versions.chrome,
          rendererSha256: sha(
            readFileSync(join(process.env.NETCATTY_HOST_ROOT, 'components/plugins/PluginRemoteSurface.tsx')),
          ),
          css: original.css,
          paste: 'Synthetic DataTransfer and ClipboardEvent, Chromium Input.insertText, no system clipboard',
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
