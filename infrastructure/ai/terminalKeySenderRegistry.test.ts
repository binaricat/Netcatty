import test from 'node:test';
import assert from 'node:assert/strict';

import { cancelTerminalKeySend, registerTerminalKeySender, sendTerminalKeys } from './terminalKeySenderRegistry';

test('cancelTerminalKeySend aborts the send in progress for that session only', async () => {
  let release!: () => void;
  const signals: AbortSignal[] = [];
  const dispose = registerTerminalKeySender('s-1', async (_request, signal) => {
    signals.push(signal);
    await new Promise<void>((resolve) => { release = resolve; });
    return { ok: true, sent: 1, echo: 'q' };
  });
  try {
    const pending = sendTerminalKeys({ sessionId: 's-1', actions: [] });
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(cancelTerminalKeySend('s-2'), false, 'no send in progress there');
    assert.equal(signals[0].aborted, false);
    assert.equal(cancelTerminalKeySend('s-1'), true);
    assert.equal(signals[0].aborted, true);
    release();
    await pending;
    assert.equal(cancelTerminalKeySend('s-1'), false, 'nothing in progress after the send');
  } finally {
    dispose();
  }
});

test('a session with no mounted terminal reports TERMINAL_UNAVAILABLE', async () => {
  const result = await sendTerminalKeys({ sessionId: 'nowhere', actions: [] });
  assert.equal(result.ok, false);
  assert.equal((result as { code?: string }).code, 'TERMINAL_UNAVAILABLE');
});
