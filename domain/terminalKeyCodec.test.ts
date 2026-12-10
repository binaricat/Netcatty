import test from 'node:test';
import assert from 'node:assert/strict';

import {
  encodeTerminalKey,
  parseTerminalActions,
  TERMINAL_ACTIONS_MAX_TEXT_CHARS,
  type TerminalKeyEncodeOptions,
  type TerminalKeyStep,
} from './terminalKeyCodec';

type Action = Record<string, unknown>;

function parse(actions: unknown, options: TerminalKeyEncodeOptions = {}) {
  const result = parseTerminalActions(actions, options);
  assert.equal(result.ok, true, result.ok ? '' : (result as { error: string }).error);
  return result as { steps: TerminalKeyStep[]; echo: string; keyDelayMs: number };
}

function bytes(actions: Action[], options: TerminalKeyEncodeOptions = {}): string[] {
  return parse(actions, options).steps.map((step) => {
    if (step.kind === 'data') return step.data;
    return step.kind === 'interrupt' ? '<interrupt>' : `<wait ${step.ms}>`;
  });
}

/** Bytes for one key; `app`: the program has application cursor keys on. */
function key(name: string, { app = false } = {}): string {
  const result = encodeTerminalKey(name);
  assert.equal(result.ok, true, result.ok ? '' : (result as { error: string }).error);
  const step = (result as { step: TerminalKeyStep }).step;
  if (step.kind !== 'data') return '<interrupt>';
  return app && step.applicationData ? step.applicationData : step.data;
}

function errorOf(actions: unknown): string {
  const result = parseTerminalActions(actions);
  assert.equal(result.ok, false, `expected ${JSON.stringify(actions)} to be rejected`);
  return (result as { error: string }).error;
}

test('answers a Y/n prompt', () => {
  assert.deepEqual(bytes([{ type: 'type', text: 'y' }, { type: 'key', key: 'Enter' }]), ['y', '\r']);
});

test('typed text is exact: case kept, key names are just words', () => {
  assert.deepEqual(bytes([{ type: 'type', text: 'Enter' }, { type: 'type', text: 'YES' }]), ['Enter', 'YES']);
  assert.deepEqual(bytes([{ type: 'type', text: 'a\nb\r\n' }]), ['a\rb\r']);
});

test('key names use the remote_desktop_act parser: any case, common aliases', () => {
  for (const name of ['Enter', 'enter', 'RETURN']) assert.equal(key(name), '\r');
  for (const name of ['Esc', 'escape']) assert.equal(key(name), '\x1b');
  for (const name of ['Down', 'ArrowDown', 'down']) assert.equal(key(name), '\x1b[B');
  for (const name of ['PageDown', 'PgDn']) assert.equal(key(name), '\x1b[6~');
});

test('arrow keys carry the application cursor form, used only when unmodified', () => {
  const app = { app: true };
  assert.deepEqual(['Up', 'Down', 'Right', 'Left', 'Home', 'End'].map((name) => key(name)), ['\x1b[A', '\x1b[B', '\x1b[C', '\x1b[D', '\x1b[H', '\x1b[F']);
  assert.deepEqual(['Up', 'Down', 'Right', 'Left', 'Home', 'End'].map((name) => key(name, app)), ['\x1bOA', '\x1bOB', '\x1bOC', '\x1bOD', '\x1bOH', '\x1bOF']);
  assert.equal(key('Ctrl+Up', app), '\x1b[1;5A');
  assert.equal(key('Shift+Right'), '\x1b[1;2C');
  assert.equal(key('Alt+Left'), '\x1b[1;3D');
});

test('editing, paging and function keys, with modifiers', () => {
  assert.deepEqual(['Insert', 'Delete', 'PageUp', 'PageDown', 'Tab', 'Shift+Tab', 'Space'].map((name) => key(name)), [
    '\x1b[2~', '\x1b[3~', '\x1b[5~', '\x1b[6~', '\t', '\x1b[Z', ' ',
  ]);
  assert.deepEqual(['F1', 'F4', 'F5', 'F10', 'F12'].map((name) => key(name)), ['\x1bOP', '\x1bOS', '\x1b[15~', '\x1b[21~', '\x1b[24~']);
  assert.equal(key('Ctrl+Delete'), '\x1b[3;5~');
  assert.equal(key('Shift+F1'), '\x1b[1;2P');
  assert.equal(key('Ctrl+Backspace'), '\x08');
  assert.equal(key('Ctrl+Space'), '\x00');
});

test('Ctrl+C is an interrupt in either case; other Ctrl keys are control bytes', () => {
  assert.equal(key('Ctrl+C'), '<interrupt>');
  assert.equal(key('ctrl+c'), '<interrupt>');
  assert.deepEqual(['Ctrl+A', 'Ctrl+d', 'Ctrl+Z', 'Ctrl+\\', 'Ctrl+]'].map((name) => key(name)), ['\x01', '\x04', '\x1a', '\x1c', '\x1d']);
});

test('Alt prefixes ESC; Shift uppercases letters; a bare character keeps its case', () => {
  assert.equal(key('Alt+x'), '\x1bx');
  assert.equal(key('Alt+Enter'), '\x1b\r');
  assert.equal(key('Shift+a'), 'A');
  assert.equal(key('q'), 'q');
  assert.equal(key('Q'), 'Q');
  assert.equal(key('2'), '2');
});

test('Backspace sends DEL like the keyboard (the host mapping applies on write)', () => {
  const result = encodeTerminalKey('Backspace');
  assert.equal(result.ok && result.step.kind === 'data' ? result.step.data : null, '\x7f');
});

test('key steps describe the key as a DOM KeyboardEvent would, for negotiated keyboard protocols', () => {
  const event = (name: string) => {
    const result = encodeTerminalKey(name);
    assert.equal(result.ok, true);
    return (result as { step: { keyEvent?: unknown } }).step.keyEvent;
  };
  const none = { ctrlKey: false, altKey: false, shiftKey: false, metaKey: false };
  assert.deepEqual(event('Ctrl+C'), { ...none, key: 'c', ctrlKey: true });
  assert.deepEqual(event('ctrl+c'), { ...none, key: 'c', ctrlKey: true });
  assert.deepEqual(event('Shift+a'), { ...none, key: 'A', shiftKey: true });
  assert.deepEqual(event('Q'), { ...none, key: 'Q', shiftKey: true });
  assert.deepEqual(event('q'), { ...none, key: 'q' });
  assert.deepEqual(event('Esc'), { ...none, key: 'Escape' });
  assert.deepEqual(event('Space'), { ...none, key: ' ' });
  assert.deepEqual(event('Alt+Down'), { ...none, key: 'ArrowDown', altKey: true });
  assert.deepEqual(event('Meta+x'), { ...none, key: 'x', metaKey: true });
  const typed = parse([{ type: 'type', text: 'hi' }]).steps[0];
  assert.deepEqual(typed, { kind: 'data', data: 'hi', text: true });
});

test('keys with no terminal meaning are rejected', () => {
  assert.match(errorOf([{ type: 'key', key: 'PrintScreen' }]), /Action #1: key "PrintScreen" has no terminal encoding/);
  assert.match(errorOf([{ type: 'key', key: 'CapsLock' }]), /no terminal encoding/);
  assert.match(errorOf([{ type: 'key', key: 'Ctrl' }]), /only a modifier/);
  assert.match(errorOf([{ type: 'key', key: 'Ctrl+Shift+A' }]), /no terminal encoding/);
  assert.match(errorOf([{ type: 'key', key: 'NotAKey' }]), /unrecognized key "NotAKey"/);
});

test('repeat expands into steps and shows ×N in the echo', () => {
  const parsed = parse([{ type: 'key', key: 'Down', repeat: 3 }, { type: 'key', key: 'Enter' }]);
  assert.equal(parsed.steps.length, 4);
  assert.equal(parsed.echo, 'Down×3 Enter');
  assert.match(errorOf([{ type: 'key', key: 'Down', repeat: 0 }]), /repeat must be an integer from 1 to 50/);
  assert.match(errorOf([{ type: 'key', key: 'Down', repeat: 51 }]), /repeat/);
  assert.match(errorOf([{ type: 'key', key: 'Down', repeat: 1.5 }]), /repeat/);
});

test('wait actions are capped per action and per call', () => {
  const parsed = parse([{ type: 'wait', ms: 99_999 }, { type: 'key', key: 'Enter' }]);
  assert.deepEqual(parsed.steps[0], { kind: 'wait', ms: 3000 });
  assert.equal(parsed.echo, 'wait3000ms Enter');
  const tooMuch = Array.from({ length: 4 }, () => ({ type: 'wait', ms: 3000 }));
  assert.match(errorOf(tooMuch), /Action #4: waits total more than 10000 ms/);
  assert.match(errorOf([{ type: 'wait', ms: -1 }]), /non-negative/);
});

test('key delay is clamped and counts against the 15 s pacing cap', () => {
  const many = Array.from({ length: 32 }, () => ({ type: 'key', key: 'Down' }));
  assert.equal(parse(many, { keyDelayMs: 100 }).keyDelayMs, 100);
  assert.equal(parse([{ type: 'key', key: 'q' }], { keyDelayMs: 9999 }).keyDelayMs, 500);
  assert.equal(parse([{ type: 'key', key: 'q' }], { keyDelayMs: -5 }).keyDelayMs, 0);
  const result = parseTerminalActions([{ type: 'key', key: 'Down', repeat: 50 }], { keyDelayMs: 500 });
  assert.equal(result.ok, false);
  assert.match((result as { error: string }).error, /maximum is 15000 ms per call/);
});

test('echo: quoted text, bare keys, long text shortened', () => {
  assert.equal(parse([{ type: 'type', text: 'yes' }, { type: 'key', key: 'Enter' }, { type: 'key', key: 'Ctrl+C' }]).echo, '"yes" Enter Ctrl+C');
  assert.ok(parse([{ type: 'type', text: 'x'.repeat(100) }]).echo.length < 40);
});

test('one bad action rejects the whole call, naming it', () => {
  assert.match(errorOf([{ type: 'type', text: 'y' }, { type: 'press', key: 'Enter' }]), /Action #2: unsupported type "press"\. Allowed: type, key, wait\./);
});

test('accepts a JSON string and validates shape and limits', () => {
  assert.deepEqual(bytes('[{"type":"key","key":"q"}]' as unknown as Action[]), ['q']);
  assert.match(errorOf('not json'), /valid JSON/);
  assert.match(errorOf([]), /array of 1-32/);
  assert.match(errorOf({ type: 'key' }), /array of 1-32/);
  assert.match(errorOf(Array.from({ length: 33 }, () => ({ type: 'key', key: 'q' }))), /Too many actions \(33\)/);
  assert.match(errorOf(['Enter']), /Action #1: must be an object/);
  assert.match(errorOf([{ type: 'type', text: '' }]), /non-empty/);
  assert.match(errorOf([{ type: 'key' }]), /non-empty/);
  assert.equal(parseTerminalActions([{ type: 'type', text: 'x'.repeat(TERMINAL_ACTIONS_MAX_TEXT_CHARS) }]).ok, true);
  assert.match(errorOf([{ type: 'type', text: 'x'.repeat(TERMINAL_ACTIONS_MAX_TEXT_CHARS + 1) }]), /exceeds 4096/);
});
