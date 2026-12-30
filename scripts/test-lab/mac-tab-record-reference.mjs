// Node 24, synthetic events only. No Electron runtime, DOM or system settings.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';
import { DEFAULT_KEY_BINDINGS, keyEventToString, matchesKeyBinding } from '../../netcatty-ref/domain/models/keyBindings.ts';

// The reference bundler elides this type-only import; Node's strip mode doesn't.
const source = readFileSync(new URL('../../netcatty-ref/domain/customKeyBindings.ts', import.meta.url), 'utf8');
const js = stripTypeScriptTypes(source.replace(/^import \{ CustomKeyBindings, KeyBinding, KeyBindingExtra \}/, 'import type { CustomKeyBindings, KeyBinding, KeyBindingExtra }'));
const { updateCustomKeyBinding, resetCustomKeyBinding, resolveKeyBindings,
  serializeCustomKeyBindingsStorageRecord, parseCustomKeyBindingsStorageRecord } =
  await import(`data:text/javascript,${encodeURIComponent(js)}`);

const previous = '⌘ + Shift + [';
const next = '⌘ + Shift + ]';
function roundTrip(bindings, version, expected) {
  const record = { version, origin: 'synthetic', bindings };
  const saved = serializeCustomKeyBindingsStorageRecord(record);
  const restored = parseCustomKeyBindingsStorageRecord(saved);
  assert.deepEqual(restored, record);
  const rows = resolveKeyBindings(DEFAULT_KEY_BINDINGS, restored.bindings);
  // SettingsShortcutsTab takes currentKey from the resolved scheme, not the stored override.
  const labels = ['next-tab', 'prev-tab'].map(id => rows.find(row => row.id === id).mac);
  assert.deepEqual(labels, expected);
  return restored.bindings;
}

for (const [key, shiftKey, label, prevLabel] of [
  ['[', true, previous, 'Disabled'],
  ['{', true, '⌘ + Shift + {', previous],
  ['{', false, '⌘ + {', previous],
]) {
  test(`BracketLeft key=${key} shift=${shiftKey}: record, resolve, disable and reset`, () => {
    const event = { code: 'BracketLeft', key, shiftKey, metaKey: true, ctrlKey: false, altKey: false };
    const chord = keyEventToString(event, true);
    assert.equal(chord, label);
    assert.equal(matchesKeyBinding(event, chord, true), true);
    let bindings = updateCustomKeyBinding({}, 'next-tab', 'mac', chord);
    assert.deepEqual(bindings, { 'next-tab': { mac: label } });
    bindings = roundTrip(bindings, 1, [label, prevLabel]);
    bindings = updateCustomKeyBinding(bindings, 'next-tab', 'mac', 'Disabled');
    assert.deepEqual(bindings, { 'next-tab': { mac: 'Disabled' } });
    bindings = roundTrip(bindings, 2, ['Disabled', previous]);
    bindings = resetCustomKeyBinding(bindings, 'next-tab', 'mac');
    assert.deepEqual(roundTrip(bindings, 3, [next, previous]), {});
  });
}
