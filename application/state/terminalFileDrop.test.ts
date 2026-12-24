import assert from 'node:assert/strict';
import test from 'node:test';
import { getTerminalFileDropTarget, registerTerminalFileDropTarget } from './terminalFileDrop';

const target = () => ({ drop() {} });

test('an old terminal does not remove the target that replaced it', () => {
  const next = target();
  const removeOld = registerTerminalFileDropTarget('a', target());
  const removeNew = registerTerminalFileDropTarget('a', next);
  removeOld();
  assert.equal(getTerminalFileDropTarget('a'), next);
  assert.equal(getTerminalFileDropTarget('b'), undefined);
  removeNew();
  assert.equal(getTerminalFileDropTarget('a'), undefined);
});
