import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { createDomRenderer, installDomEnvironment } from '../test-support/renderReactDom';
import { SemanticSurfaceRenderer } from './SemanticSurfaceRenderer';

test('plain plugin buttons keep click handling without inheriting the default button colors', async () => {
  const env = installDomEnvironment();
  const root = await createDomRenderer(env.document);
  const events: unknown[] = [];
  try {
    await root.render(<SemanticSurfaceRenderer settled loadImage={async () => ''} onEvent={event => events.push(event)}
      nodes={[
        { id: 'plain', kind: 'Button', props: { variant: 'plain' }, events: ['click'] },
        { id: 'fallback', kind: 'Button', props: {} },
        { id: 'primary', kind: 'Button', props: { variant: 'primary' } },
      ]} />);
    const [plain, fallback, primary] = root.container.querySelectorAll('button');
    assert.doesNotMatch(plain.className, /\b(?:bg-|border\b|text-primary)/);
    assert.ok(fallback.classList.contains('bg-secondary'));
    assert.ok(primary.classList.contains('bg-primary'));
    plain.click();
    assert.deepEqual(events, [{ nodeId: 'plain', type: 'click' }]);
  } finally {
    await root.unmount();
    env.cleanup();
  }
});
