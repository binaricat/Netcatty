import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFileSync } from 'node:child_process';
import { setImmediate } from 'node:timers/promises';
import { bindCheckboxLabel, createEventNode as node, createPointerCapture, dispatchEvent as dispatch, eventProps } from './events.mjs';

test('backdrop click and child click have distinct targets in capture and bubble', () => {
  const log = [];
  let closes = 0;
  const record = (e) => log.push([e.eventPhase, e.currentTarget.id, e.target.id]);
  const dialog = node('div', {
    id: 'dialog',
    onClickCapture: record,
    onClick(e) {
      record(e);
      if (e.target === e.currentTarget) closes++;
    },
  });
  const card = node('div', { id: 'card', onClick: record, onClickCapture: record }, dialog);
  const item = node('button', { id: 'item', onClickCapture: record, onClick: record }, card);
  const event = eventProps(item, ['click']).onClick();
  assert.deepEqual(log, [
    [1, 'dialog', 'item'],
    [1, 'card', 'item'],
    [2, 'item', 'item'],
    [2, 'item', 'item'],
    [3, 'card', 'item'],
    [3, 'dialog', 'item'],
  ]);
  assert.equal(event.target, item.target);
  assert.equal(event.currentTarget, null);
  assert.equal(event.eventPhase, 0);
  assert.equal(closes, 0);
  eventProps(dialog).onClick();
  assert.equal(closes, 1);
});

test('capture can stop a descendant, including when only the ancestor subscribes', () => {
  const dialog = node('div', {
    onClickCapture(e) {
      e.stopPropagation();
    },
    onClick: assert.fail,
  });
  const item = node('span', {}, dialog);
  const event = eventProps(item).onClick();
  assert(event.isPropagationStopped());
  assert(!event.isDefaultPrevented());
  dispatch(node('button', { onClick: assert.fail }, dialog), { type: 'click' });
});

test('change snapshots keep empty strings, false and selection without mutating controlled props', () => {
  const input = node(
    'input',
    Object.freeze({
      value: 'old',
      onChange(e) {
        assert.equal(e.currentTarget, e.target);
      },
    }),
  );
  const callback = eventProps(input, ['change']).onChange;
  const a = callback('中文');
  const b = callback('', { type: 'input', value: '', selectionStart: 0, selectionEnd: 0 });
  assert.equal(a.target.value, '中文');
  assert.equal(b.target.value, '');
  assert.equal(b.target.selectionStart, 0);
  assert.equal(b.target.selectionEnd, 0);
  assert.equal(input.target.value, 'old');
  const checkbox = node('input', {
    type: 'checkbox',
    checked: true,
    onChange(e) {
      assert.equal(e.currentTarget.checked, false);
    },
  });
  assert.equal(eventProps(checkbox).onChange(false).target.checked, false);
  assert.equal(checkbox.target.checked, true);
  const select = node('select', { onChange() {} });
  assert.deepEqual(dispatch(select, { type: 'change', values: ['one', 'two'] }).target.selectedOptions, [
    { value: 'one' },
    { value: 'two' },
  ]);
});

test('composition boundaries and input precede a single change, with host fields preserved', () => {
  const log = [];
  const record = (e) => log.push([e.type, e.data, e.target.value]);
  const field = node('textarea', {
    onCompositionStart: record,
    onCompositionEnd: record,
    onInput: record,
    onChange: record,
  });
  const props = eventProps(field);
  props.onCompositionstart(undefined, { type: 'compositionstart', data: 'z' });
  props.onCompositionend(undefined, { type: 'compositionend', data: '中' });
  props.onChange('中', { type: 'input', value: '中' });
  assert.deepEqual(log, [
    ['compositionstart', 'z', ''],
    ['compositionend', '中', ''],
    ['input', undefined, '中'],
    ['change', undefined, '中'],
  ]);
});

test('keyboard modifiers and cancellation reach ancestor command handlers', () => {
  const root = node('section', { onKeyDown: assert.fail });
  const dialog = node(
    'div',
    {
      onKeyDown(e) {
        assert.equal(e.key, 'Enter');
        assert.equal(e.code, 'NumpadEnter');
        assert(e.ctrlKey && e.metaKey && e.shiftKey && !e.altKey);
        assert(e.getModifierState('Control') && e.getModifierState('Meta') && e.getModifierState('Shift'));
        assert(!e.getModifierState('Alt') && !e.getModifierState('constructor'));
        assert(e.repeat && e.isComposing);
        e.preventDefault();
        e.stopPropagation();
      },
    },
    root,
  );
  const field = node('input', {}, dialog);
  const raw = Object.freeze({
    type: 'keydown',
    key: 'Enter',
    code: 'NumpadEnter',
    repeat: true,
    ctrlKey: true,
    metaKey: true,
    shiftKey: true,
    isComposing: true,
  });
  const e = eventProps(field).onKeydown(undefined, raw);
  assert(e.isDefaultPrevented() && e.isPropagationStopped());
  assert.equal(e.nativeEvent, raw);
});

test('form submit runs once for submit buttons and implicit submit, never for cancelled clicks', () => {
  let submits = 0;
  const form = node('form', {
    onSubmit(e) {
      assert.equal(e.target, form.target);
      e.preventDefault();
      submits++;
    },
  });
  const body = node('section', {}, form);
  const field = node('input', {}, body);
  assert(eventProps(field, ['submit', 'change']).onSubmit('x').defaultPrevented);
  eventProps(node('button', { type: 'submit' }, body)).onClick();
  eventProps(node('button', { onClick: (e) => e.stopPropagation() }, body)).onClick();
  eventProps(node('button', { onClick: (e) => e.preventDefault() }, body)).onClick();
  assert.deepEqual(eventProps(node('button', { type: 'button' }, body)), {});
  eventProps(node('span', {}, node('button', {}, body))).onClick();
  assert.deepEqual(eventProps(node('input', { type: 'checkbox' }, body), ['submit', 'change']), {});
  assert.equal(submits, 4);
});

test('disabled and read-only controls reject edits even when called directly', () => {
  const field = node('input', { readOnly: true, onChange: assert.fail, onKeyDown() {} });
  assert(!eventProps(field).onChange);
  assert(dispatch(field, { type: 'keydown', key: 'Escape' }));
  assert.equal(dispatch(field, { type: 'input', value: 'x' }), undefined);
  const disabled = node('button', { disabled: true, onClick: assert.fail });
  assert.deepEqual(eventProps(disabled), {});
  assert.equal(dispatch(disabled, { type: 'click' }), undefined);
});

test('graph drag keeps capture local, bubbles movement, and forwards wheel and menu coordinates', () => {
  const log = [];
  const panel = node('section', {
    onPointerDown: assert.fail,
    onPointerMove(e) {
      log.push([e.clientX, e.clientY, e.pointerId, e.buttons]);
    },
    onWheel(e) {
      log.push([e.deltaY, e.deltaMode]);
      e.preventDefault();
    },
  });
  const ref = {
    setPointerCapture(id) {
      log.push(id);
    },
    getBoundingClientRect() {
      return { left: 10, bottom: 50 };
    },
  };
  const child = node(
    'button',
    {
      onPointerDown(e) {
        e.stopPropagation();
        e.currentTarget.setPointerCapture(e.pointerId);
      },
      onContextMenu(e) {
        log.push(e.currentTarget.getBoundingClientRect().bottom);
        e.preventDefault();
      },
      onDoubleClick(e) {
        log.push(e.type);
      },
    },
    panel,
    ref,
  );
  const props = eventProps(child);
  props.onPointerdown(undefined, { type: 'pointerdown', pointerId: 42 });
  props.onPointermove(undefined, { type: 'pointermove', x: 18, y: 20, pointerId: 42, buttons: 1 });
  assert(props.onWheel(undefined, { type: 'wheel', deltaY: -9, deltaMode: 1 }).defaultPrevented);
  assert(props.onContextmenu().defaultPrevented);
  props.onDblclick();
  assert.deepEqual(log, [42, [18, 20, 42, 1], [-9, 1], 50, 'dblclick']);
});

test('untrusted names cannot invoke arbitrary properties, and exceptions release currentTarget', () => {
  let retained;
  const item = node('div', {
    onClick(e) {
      retained = e;
      throw new Error('listener');
    },
    onWidget: assert.fail,
    onConstructor: assert.fail,
    onClose: assert.fail,
  });
  for (const type of ['__proto__', 'widget', 'constructor'])
    assert.equal(dispatch(item, { type }), undefined);
  assert.deepEqual(Object.keys(eventProps(item, ['click'])), ['onClick']);
  assert.equal(eventProps(item).onClick(undefined, { type: 'dismiss' }), undefined);
  assert.throws(() => dispatch(item, { type: 'click' }), /listener/);
  assert.equal(retained.currentTarget, null);
});

test('focus, enter, scroll and dismiss have separate propagation rules', () => {
  const log = [];
  const root = node('div', {
    onFocus(e) {
      log.push(e.type);
    },
    onMouseEnter: assert.fail,
    onScroll: assert.fail,
    onScrollCapture(e) {
      log.push(e.target.scrollTop);
    },
    onClose: assert.fail,
  });
  const field = node(
    'input',
    {
      onMouseEnter(e) {
        log.push(e.type);
      },
      onClose(e) {
        log.push(e.type);
      },
    },
    root,
  );
  const events = eventProps(field);
  events.onFocusin();
  events.onMouseenter();
  events.onScroll({ scrollTop: 72, scrollLeft: 0 });
  events.onClose();
  assert.deepEqual(log, ['focus', 'mouseenter', 72, 'dismiss']);
});

test('discarded event paths release listeners even if the event is retained', async () => {
  if (!global.gc) {
    // Node's isolated test runner filters --expose-gc from worker arguments.
    assert(!process.execArgv.includes('--expose-gc'), 'Node did not expose GC');
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^discarded event paths', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 10000, stdio: 'inherit' },
    );
    return;
  }
  function cycle(_, index) {
    const transfer = index % 2 === 1;
    const root = node('div', {
      onClick() {},
      onPointerDown(e) {
        if (transfer) e.currentTarget.setPointerCapture(e.pointerId);
      },
    });
    const parentCapture = createPointerCapture();
    parentCapture.bind(root);
    const child = node('button', {
      onPointerDown(e) { e.currentTarget.setPointerCapture(e.pointerId); },
    }, root);
    const capture = createPointerCapture();
    capture.bind(child);
    const events = eventProps(child, undefined, true);
    events.onPointerdown(null, { type: 'pointerdown', pointerId: 1, button: 0, buttons: 1 });
    const event = events.onClick();
    const moved = events.onPointermove(null, { type: 'pointermove', pointerId: 1 });
    assert.equal(event.target.hasPointerCapture(1), !transfer);
    assert.equal(moved.target, transfer ? root.target : child.target);
    assert(moved.target.hasPointerCapture(1));
    events.onPointercancel(null, { type: 'pointercancel', pointerId: 1 });
    return {
      event, moved, root: new WeakRef(root), child: new WeakRef(child),
      capture: new WeakRef(capture), parentCapture: new WeakRef(parentCapture),
    };
  }
  // Allocate off the test stack. Do not dereference between collections:
  // WeakRef.deref pins the object through the current turn. Allow background
  // compilation triggered by the tight allocation loop to finish first.
  const pending = await setImmediate().then(() => Array.from({ length: 1000 }, cycle));
  await new Promise(resolve => setTimeout(resolve, 50));
  await global.gc({ type: 'major', execution: 'async' });
  await global.gc({ type: 'major', execution: 'async' });
  // All events remain strongly reachable and all 2,000 nodes must disappear.
  for (const { root, child, event, moved, capture, parentCapture } of pending) {
    assert.equal(root.deref(), undefined);
    assert.equal(child.deref(), undefined);
    assert.equal(capture.deref(), undefined);
    assert.equal(parentCapture.deref(), undefined);
    assert.equal(event.target.hasPointerCapture(1), false);
    assert.equal(moved.target.hasPointerCapture(1), false);
    assert.equal(event.currentTarget, null);
  }
});

test('click exposes a view-relative snapshot only to the measured element', () => {
  const rects = [];
  const parent = node('div', {
    onClick(e) {
      assert.equal(e.currentTarget.getBoundingClientRect, undefined);
      rects.push(e.target.getBoundingClientRect());
    },
  });
  const target = node(
    'button',
    {
      onClick(e) {
        assert.equal(e.target, e.currentTarget);
        const r = e.currentTarget.getBoundingClientRect();
        assert.equal(r.left, 0);
        assert.equal(r.bottom, 36.5);
        r.left = 7;
      },
    },
    parent,
  );
  const raw = { type: 'click', targetLeft: 0, targetTop: 12.5, clientWidth: 26, clientHeight: 24 };
  dispatch(target, raw);
  assert.deepEqual(rects[0], {
    x: 0,
    y: 12.5,
    top: 12.5,
    left: 0,
    bottom: 36.5,
    right: 26,
    width: 26,
    height: 24,
  });
  assert.equal(target.target.getBoundingClientRect, undefined);
});

test('a wrapped checkbox responds to label text once, respecting cancelled and nested clicks', () => {
  for (const checked of [true, false]) {
    const log = [];
    const label = node('label');
    const attrs = {
      type: 'checkbox', checked,
      onClick: (e) => log.push([e.type, e.currentTarget.checked]),
      onChange: (e) => log.push([e.type, e.currentTarget.checked]),
    };
    bindCheckboxLabel(label, attrs);
    const text = node('strong', {}, label);
    eventProps(text, ['click']).onClick();
    assert.deepEqual(log, [['click', !checked], ['change', !checked]]);
    log.length = 0;
    for (const tag of ['button', 'a', 'input']) dispatch(node(tag, {}, label), { type: 'click' });
    dispatch(node('span', { onClick: (e) => e.preventDefault() }, label), { type: 'click' });
    assert.deepEqual(log, []);
    for (const extra of [{ disabled: true }, { inert: true }, { onClick: (e) => e.preventDefault() }]) {
      const other = node('label');
      bindCheckboxLabel(other, { ...attrs, ...extra });
      dispatch(other, { type: 'click' });
    }
    assert.deepEqual(log, []);
  }
});

test('one Escape goes to the local handler before an uncancelled page shortcut', async t => {
  const { jsx, registerHostReactView, usePluginShortcuts } = await import('./runtime.mjs');
  const log = [];
  let listener, button, cancel;
  const reg = registerHostReactView({
    onDidReceiveMessage(_, fn) {
      listener = fn;
      return { dispose() { listener = null; } };
    },
    postMessage(_, message) {
      button ??= message.ops.find(op => op.op === 'insert')?.node;
    },
  }, 'test', () => {
    usePluginShortcuts(key => log.push(key));
    return jsx('button', {
      onKeyDown(e) {
        log.push(e.key);
        if (cancel) e[cancel]();
      },
      children: 'Open',
    });
  });
  t.after(() => reg.dispose());
  const instanceId = 'test';
  listener({ kind: 'host-ui.open', instanceId });
  let eventId = 0;
  for (cancel of ['preventDefault', 'stopPropagation', null]) {
    listener({ kind: 'host-ui.event', instanceId,
      event: { type: 'keydown', nodeId: button.id, key: 'Escape', eventId: ++eventId } });
  }
  assert.deepEqual(log, ['Escape', 'Escape', 'Escape', 'escape']);
});

test('a native search clear reports the pre-clear value without swallowing Escape', () => {
  const calls = [];
  const field = node('input', {
    type: 'search',
    value: 'previous',
    onKeyDown: e => calls.push([e.key, e.target.value, e.defaultPrevented]),
    onChange: e => calls.push(['changed', e.target.value]),
  });
  const key = { type: 'keydown', key: 'Escape' };
  const cleared = dispatch(field, { ...key, value: 'new' });
  assert.equal(cleared.defaultPrevented, false);
  dispatch(field, { type: 'input', value: '' });
  assert.equal(dispatch(field, key).defaultPrevented, false);
  assert.deepEqual(calls, [['Escape', 'new', false], ['changed', ''], ['Escape', 'previous', false]]);
  for (const attrs of [{ type: 'text' }, { type: 'search', readOnly: true }]) {
    assert.equal(dispatch(node('input', attrs), { ...key, value: 'x' }).defaultPrevented, false);
  }
});

test('Escape in a search field reaches the page once before any late clear, even without a local key listener', async () => {
  const { useState } = await import('react');
  const { jsx, usePluginShortcuts } = await import('./runtime.mjs');
  const { probe } = await import('./virtual-probe.mjs');
  for (const cancel of [undefined, 'preventDefault', 'stopPropagation']) {
    const calls = [];
    const page = probe(() => {
      const [open, setOpen] = useState(true);
      usePluginShortcuts(key => {
        calls.push(key);
        setOpen(false);
      });
      return jsx('div', {
        children: open && jsx('input', {
          type: 'search', value: '猫',
          onKeyDown: cancel && (e => e[cancel]()),
          onChange: e => calls.push(e.target.value),
        }),
      });
    }, 'Stack');
    try {
      const field = page.area.children[0];
      assert.ok(field.events.includes('keydown'));
      page.send('keydown', { nodeId: field.id, key: 'Escape', value: '猫' });
      assert.equal(page.nodes.has(field.id), Boolean(cancel));
      page.send('input', { nodeId: field.id, value: '' });
      page.send('keyup', { nodeId: field.id, key: 'Escape' });
      assert.deepEqual(calls, cancel ? [''] : ['escape']);
    } finally { page.close(); }
  }
});

test('100 search dismissals in the same view release page shortcuts and ignore late field edits', async () => {
  const { useState } = await import('react');
  const { jsx, usePluginShortcuts } = await import('./runtime.mjs');
  const { probe } = await import('./virtual-probe.mjs');
  const watched = [];
  let escapes = 0;
  function Details({ close }) {
    const [model] = useState(() => {
      const value = { query: 'draft' };
      watched.push(new WeakRef(value));
      return value;
    });
    usePluginShortcuts(key => {
      assert.equal(key, 'escape');
      assert.equal(model.query, 'draft');
      escapes++;
      close();
    });
    return jsx('input', {
      type: 'search', value: model.query,
      onChange: e => { model.query = e.target.value; },
    });
  }
  const page = probe(() => {
    const [open, change] = useState(false);
    return jsx('div', { children: open ? jsx(Details, { close: () => change(false) })
      : jsx('button', { children: 'Open', onClick: () => change(true) }) });
  }, 'Stack');
  try {
    let previous;
    for (let n = 1; n <= 100; n++) {
      page.send('click', { nodeId: page.area.children[0].id });
      const field = page.area.children[0];
      if (previous) page.send('input', { nodeId: previous, value: '' });
      page.send('keydown', { nodeId: field.id, key: 'Escape', value: 'draft' });
      assert.equal(escapes, n);
      assert.equal(page.nodes.has(field.id), false);
      previous = field.id;
    }
    if (global.gc) {
      await setImmediate();
      for (let i = 0; i < 3; i++) await global.gc({ type: 'major', execution: 'async' });
      assert.equal(watched.filter(ref => ref.deref()).length, 0);
    }
  } finally { page.close(); }
});
