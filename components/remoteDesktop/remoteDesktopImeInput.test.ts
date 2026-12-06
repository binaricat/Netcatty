import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import {
  focusRemoteDesktopInput,
  shouldIgnoreCompositionEnd,
  shouldSkipImeKeyDown,
  syncRemoteDesktopImeFocus,
} from './remoteDesktopImeInput';

function createFakeElements() {
  let active: unknown = null;
  const focusLog: string[] = [];
  const blurLog: string[] = [];

  const canvas = {
    focus: () => {
      active = canvas;
      focusLog.push('canvas');
    },
    blur: () => {
      if (active === canvas) active = null;
      blurLog.push('canvas');
    },
  };

  const imeInput = {
    value: 'ni',
    focus: () => {
      active = imeInput;
      focusLog.push('ime');
    },
    blur: () => {
      if (active === imeInput) active = null;
      blurLog.push('ime');
    },
  };

  const container = {
    contains: (node: unknown) => node === canvas || node === imeInput,
  };

  return {
    canvas,
    imeInput,
    container,
    focusLog,
    blurLog,
    getActive: () => active,
    setActive: (el: unknown) => {
      active = el;
    },
  };
}

test('focusRemoteDesktopInput focuses canvas when grab is active and IME textarea when inactive', () => {
  const els = createFakeElements();

  assert.equal(
    focusRemoteDesktopInput({ keyboardGrabActive: false, canvas: els.canvas, imeInput: els.imeInput }),
    'ime',
  );
  assert.equal(els.getActive(), els.imeInput);

  assert.equal(
    focusRemoteDesktopInput({ keyboardGrabActive: true, canvas: els.canvas, imeInput: els.imeInput }),
    'canvas',
  );
  assert.equal(els.getActive(), els.canvas);
});

test('syncRemoteDesktopImeFocus moves focus off IME textarea to canvas on grab on and restores on grab off', () => {
  const els = createFakeElements();
  els.setActive(els.imeInput);

  // Turning grab ON blurs/clears hidden textarea and focuses canvas
  const onResult = syncRemoteDesktopImeFocus({
    keyboardGrabActive: true,
    isVisible: true,
    canvas: els.canvas,
    imeInput: els.imeInput,
    container: els.container,
    activeElement: els.getActive(),
  });
  assert.equal(onResult, 'canvas');
  assert.equal(els.getActive(), els.canvas);
  assert.equal(els.imeInput.value, '');
  assert.deepEqual(els.blurLog, ['ime']);

  // Turning grab OFF while canvas is focused restores focus to the IME textarea
  const offResult = syncRemoteDesktopImeFocus({
    keyboardGrabActive: false,
    isVisible: true,
    canvas: els.canvas,
    imeInput: els.imeInput,
    container: els.container,
    activeElement: els.getActive(),
  });
  assert.equal(offResult, 'ime');
  assert.equal(els.getActive(), els.imeInput);

  // Turning grab OFF when focus is outside (e.g. toolbar button) does not steal focus
  const toolbarButton = {};
  els.setActive(toolbarButton);
  const outsideOffResult = syncRemoteDesktopImeFocus({
    keyboardGrabActive: false,
    isVisible: true,
    canvas: els.canvas,
    imeInput: els.imeInput,
    container: els.container,
    activeElement: els.getActive(),
  });
  assert.equal(outsideOffResult, null);
  assert.equal(els.getActive(), toolbarButton);
});

test('shouldSkipImeKeyDown and shouldIgnoreCompositionEnd bypass local IME only while grab is active', () => {
  // Keys: Local (grab inactive) -- preserve local IME composition model
  assert.equal(shouldSkipImeKeyDown({ keyboardGrabActive: false, isComposing: true, key: 'a' }), true);
  assert.equal(shouldSkipImeKeyDown({ keyboardGrabActive: false, isComposing: false, key: 'Process' }), true);
  assert.equal(shouldSkipImeKeyDown({ keyboardGrabActive: false, isComposing: false, key: 'a' }), false);
  assert.equal(shouldIgnoreCompositionEnd({ viewOnly: false, keyboardGrabActive: false }), false);
  assert.equal(shouldIgnoreCompositionEnd({ viewOnly: true, keyboardGrabActive: false }), true);

  // Keys: Remote (grab active) -- forward raw physical keys, suppress compositionEnd Unicode commit
  assert.equal(shouldSkipImeKeyDown({ keyboardGrabActive: true, isComposing: true, key: 'a' }), false);
  assert.equal(shouldSkipImeKeyDown({ keyboardGrabActive: true, isComposing: false, key: 'Process' }), false);
  assert.equal(shouldIgnoreCompositionEnd({ viewOnly: false, keyboardGrabActive: true }), true);
});

test('VncCanvasView and RdpCanvasView wire focusable canvas, grab-toggle focus switch, and IME bypass', () => {
  const vncSource = readFileSync(new URL('./VncCanvasView.tsx', import.meta.url), 'utf8');
  const rdpSource = readFileSync(new URL('./RdpCanvasView.tsx', import.meta.url), 'utf8');

  for (const [name, src] of [
    ['VncCanvasView', vncSource],
    ['RdpCanvasView', rdpSource],
  ] as const) {
    assert.match(src, /focusRemoteDesktopInput\(/, `${name} must route focus via focusRemoteDesktopInput`);
    assert.match(src, /syncRemoteDesktopImeFocus\(/, `${name} must switch focus when keyboardGrabActive flips`);
    assert.match(src, /shouldSkipImeKeyDown\(/, `${name} must guard isComposing/Process via shouldSkipImeKeyDown`);
    assert.match(src, /shouldIgnoreCompositionEnd\(/, `${name} must ignore compositionEnd while grab is active`);
    assert.match(src, /readOnly=\{keyboardGrabActive\}/, `${name} must mark hidden textarea readOnly while grab is active`);
    assert.match(
      src,
      /<canvas[\s\S]*?tabIndex=\{0\}[\s\S]*?onKeyDown=\{handleKeyDown\}[\s\S]*?onKeyUp=\{handleKeyUp\}/,
      `${name} canvas must be focusable and handle keydown/keyup`,
    );
    assert.doesNotMatch(
      src,
      /onMouseDown=\{\(\) => imeInputRef\.current\?\.focus/,
      `${name} container mousedown must not blindly focus imeInputRef`,
    );
  }

  // VNC additionally falls back to physical DOM code keysym when grab is active and key is Process
  assert.match(
    vncSource,
    /propsRef\.current\.keyboardGrabActive \? domCodeToVncKeysym\(e\.code, e\.shiftKey\) : null/,
  );
});
