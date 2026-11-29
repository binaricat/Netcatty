import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';

test('React 19 changes are staged as safe data before any host rendering', async () => {
  const dom = new JSDOM('<!doctype html><div id="remote"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  const { default: React, act, useState } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { RemoteMutationObserver } = await import('@remote-dom/core/elements');
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const staged = createPluginRemoteTree();
  const snapshots: ReturnType<typeof staged.snapshot>[] = [];
  const observer = new RemoteMutationObserver({
    mutate(records) { snapshots.push(staged.apply(JSON.parse(JSON.stringify(records)))); },
    call() { throw new Error('Host method calls are unavailable'); },
  });
  const container = document.getElementById('remote')!;
  observer.observe(container);
  const root = createRoot(container);
  function Example() {
    const [count, setCount] = useState(0);
    return <section className="card" style={{ display: 'grid', gap: '12px' }}><h1>Hello</h1><button type="button" onClick={() => setCount((value) => value + 1)}>Count {count}</button></section>;
  }
  try {
    await act(async () => { root.render(<Example />); await new Promise((resolve) => setTimeout(resolve, 10)); });
    const first = snapshots.at(-1)!;
    const section = first.children[0]; assert.equal(section.type, 1);
    if (section.type !== 1) throw new Error('Expected section');
    assert.equal(section.attributes.class, 'card');
    assert.match(section.attributes.style, /display:\s*grid/);
    await act(async () => { container.querySelector('button')!.click(); await new Promise((resolve) => setTimeout(resolve, 10)); });
    const updated = JSON.stringify(snapshots.at(-1));
    assert.match(updated, /Count /); assert.match(updated, /"data":"1"/);
    assert.equal(staged.isFailed(), false);
    assert.throws(() => staged.apply([[3, section.id, 'onclick', 'attack()']]));
    assert.deepEqual(staged.snapshot(), { children: [] });
    assert.equal(staged.isFailed(), true);
    assert.throws(() => staged.apply([]));
  } finally {
    observer.disconnect(); await act(async () => { root.unmount(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT'); dom.window.close();
  }
});

test('removed attributes do not keep checkboxes, menus or old inline styles active', async () => {
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([[0, '~', { id: 'control', type: 1, element: 'input', attributes: { type: 'checkbox', checked: '', style: 'color:red' }, children: [] }, 0]]);
  const updated = tree.apply([[3, 'control', 'checked', null], [3, 'control', 'style', null]]);
  assert.deepEqual(updated.children[0], { id: 'control', type: 1, element: 'input', attributes: { type: 'checkbox' }, children: [] });
});

test('inserting a child into an existing void element fails the view', async () => {
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([[0, '~', { id: 'input', type: 1, element: 'input', attributes: {}, children: [] }, 0]]);
  assert.throws(() => tree.apply([[0, 'input', { id: 'child', type: 3, data: 'invalid' }, 0]]), /Void view elements/);
  assert.equal(tree.isFailed(), true);
  assert.deepEqual(tree.snapshot(), { children: [] });
});

test('duplicate insert of an existing id applies as a move or replace and keeps follow-up updates in sync', async () => {
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([[0, '~', { id: 'a', type: 1, element: 'div', attributes: { class: 'first' }, children: [] }, 0]]);

  // Inserting an existing id at a later sibling index replaces the existing node in place.
  const replaced = tree.apply([
    [3, 'a', 'class', 'stale'],
    [0, '~', { id: 'a', type: 1, element: 'span', attributes: { class: 'replaced' }, children: [] }, 1],
  ]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(replaced, {
    children: [{ id: 'a', type: 1, element: 'span', attributes: { class: 'replaced' }, children: [] }],
  });

  // Follow-up mutations must apply against the replaced live node (desync gate).
  const afterFollowUp = tree.apply([
    [3, 'a', 'class', 'after-sort'],
    [0, '~', { id: 'b', type: 1, element: 'div', attributes: {}, children: [{ id: 'b-text', type: 3, data: 'second' }] }, 1],
  ]);
  assert.deepEqual(afterFollowUp, {
    children: [
      { id: 'a', type: 1, element: 'span', attributes: { class: 'after-sort' }, children: [] },
      { id: 'b', type: 1, element: 'div', attributes: {}, children: [{ id: 'b-text', type: 3, data: 'second' }] },
    ],
  });

  // Moving an existing sibling forward adjusts the insert index after detaching the old slot.
  const movedForward = tree.apply([
    [0, '~', { id: 'a', type: 1, element: 'span', attributes: { class: 'moved-end' }, children: [] }, 2],
  ]);
  assert.deepEqual(movedForward.children.map((node) => node.id), ['b', 'a']);
  assert.deepEqual(movedForward.children[1], { id: 'a', type: 1, element: 'span', attributes: { class: 'moved-end' }, children: [] });

  // Moving an existing sibling backward preserves index 0 and keeps subsequent updates working.
  const movedBack = tree.apply([
    [0, '~', { id: 'a', type: 1, element: 'span', attributes: { class: 'moved-start' }, children: [] }, 0],
  ]);
  assert.deepEqual(movedBack.children.map((node) => node.id), ['a', 'b']);
  const postMoveAttr = tree.apply([[2, 'b-text', 'updated-second'], [3, 'a', 'class', 'synced']]);
  assert.deepEqual(postMoveAttr, {
    children: [
      { id: 'a', type: 1, element: 'span', attributes: { class: 'synced' }, children: [] },
      { id: 'b', type: 1, element: 'div', attributes: {}, children: [{ id: 'b-text', type: 3, data: 'updated-second' }] },
    ],
  });
});

test('inserting a parent whose subtree re-includes an already-present child detaches the child and preserves later updates', async () => {
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([
    [0, '~', {
      id: 'old-parent',
      type: 1,
      element: 'div',
      attributes: {},
      children: [{
        id: 'cell-1',
        type: 1,
        element: 'span',
        attributes: { class: 'unsorted' },
        children: [{ id: 'cell-text', type: 3, data: 'alpha' }],
      }],
    }, 0],
  ]);

  // Parent insertion repeats already-attached descendant IDs without a preceding remove.
  const reparented = tree.apply([
    [0, '~', {
      id: 'new-parent',
      type: 1,
      element: 'section',
      attributes: {},
      children: [{
        id: 'cell-1',
        type: 1,
        element: 'span',
        attributes: { class: 'sorted-asc' },
        children: [{ id: 'cell-text', type: 3, data: 'alpha' }],
      }],
    }, 1],
  ]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(reparented, {
    children: [
      { id: 'old-parent', type: 1, element: 'div', attributes: {}, children: [] },
      {
        id: 'new-parent',
        type: 1,
        element: 'section',
        attributes: {},
        children: [{
          id: 'cell-1',
          type: 1,
          element: 'span',
          attributes: { class: 'sorted-asc' },
          children: [{ id: 'cell-text', type: 3, data: 'alpha' }],
        }],
      },
    ],
  });

  // A subsequent sort-like incremental update on the moved child applies cleanly.
  const secondSort = tree.apply([
    [3, 'cell-1', 'class', 'sorted-desc'],
    [2, 'cell-text', 'omega'],
  ]);
  assert.deepEqual(secondSort.children[1], {
    id: 'new-parent',
    type: 1,
    element: 'section',
    attributes: {},
    children: [{
      id: 'cell-1',
      type: 1,
      element: 'span',
      attributes: { class: 'sorted-desc' },
      children: [{ id: 'cell-text', type: 3, data: 'omega' }],
    }],
  });

  // Same-batch case: descendant inserted first, then a new parent serializing that descendant.
  const sameBatch = tree.apply([
    [0, 'old-parent', { id: 'child-2', type: 1, element: 'span', attributes: {}, children: [{ id: 'child-2-text', type: 3, data: 'one' }] }, 0],
    [0, '~', {
      id: 'wrapper',
      type: 1,
      element: 'div',
      attributes: {},
      children: [{ id: 'child-2', type: 1, element: 'span', attributes: {}, children: [{ id: 'child-2-text', type: 3, data: 'one' }] }],
    }, 2],
  ]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(sameBatch.children[0], { id: 'old-parent', type: 1, element: 'div', attributes: {}, children: [] });
  assert.deepEqual(sameBatch.children[2], {
    id: 'wrapper',
    type: 1,
    element: 'div',
    attributes: {},
    children: [{ id: 'child-2', type: 1, element: 'span', attributes: {}, children: [{ id: 'child-2-text', type: 3, data: 'one' }] }],
  });
  const afterSameBatch = tree.apply([[2, 'child-2-text', 'two']]);
  assert.deepEqual(afterSameBatch.children[2], {
    id: 'wrapper',
    type: 1,
    element: 'div',
    attributes: {},
    children: [{ id: 'child-2', type: 1, element: 'span', attributes: {}, children: [{ id: 'child-2-text', type: 3, data: 'two' }] }],
  });
});

test('unrecoverable self-nesting duplicate throws without failing the tree or corrupting later updates', async () => {
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([[0, '~', { id: 'a', type: 1, element: 'div', attributes: { class: 'first' }, children: [] }, 0]]);
  assert.throws(
    () => tree.apply([
      [3, 'a', 'class', 'rejected'],
      [0, 'a', { id: 'a', type: 1, element: 'span', attributes: {}, children: [] }, 0],
    ]),
    /Duplicate view node/,
  );
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(tree.snapshot(), {
    children: [{ id: 'a', type: 1, element: 'div', attributes: { class: 'first' }, children: [] }],
  });
  const updated = tree.apply([[0, '~', { id: 'b', type: 3, data: 'second' }, 1]]);
  assert.deepEqual(updated, {
    children: [
      { id: 'a', type: 1, element: 'div', attributes: { class: 'first' }, children: [] },
      { id: 'b', type: 3, data: 'second' },
    ],
  });
});

test('a duplicate id combined with a forbidden mutation still hard-fails the view', async () => {
  const { createPluginRemoteTree, isDuplicatePluginViewNodeError, assertDuplicateOnlyPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([[0, '~', { id: 'input', type: 1, element: 'input', attributes: { type: 'text' }, children: [] }, 0]]);
  // Mutation order matters for RemoteReceiver: the void-element child is applied first so the
  // projected tree actually contains both the policy violation and a later duplicate id.
  assert.throws(
    () => tree.apply([
      [0, 'input', { id: 'child', type: 3, data: 'invalid' }, 0],
      [0, '~', { id: 'input', type: 1, element: 'div', attributes: {}, children: [] }, 1],
    ]),
    /Void view elements/,
  );
  assert.equal(tree.isFailed(), true);
  assert.deepEqual(tree.snapshot(), { children: [] });

  // Even when the duplicate node appears earlier in root order than the void-element violation,
  // unique-id revalidation must still hard-fail instead of rewriting the batch.
  const duplicateFirstTree = createPluginRemoteTree();
  duplicateFirstTree.apply([[0, '~', { id: 'input', type: 1, element: 'input', attributes: { type: 'text' }, children: [] }, 0]]);
  assert.throws(
    () => duplicateFirstTree.apply([
      [0, 'input', { id: 'child', type: 3, data: 'invalid' }, 0],
      [0, '~', { id: 'input', type: 1, element: 'div', attributes: {}, children: [] }, 0],
    ]),
    /Void view elements/,
  );
  assert.equal(duplicateFirstTree.isFailed(), true);
  assert.deepEqual(duplicateFirstTree.snapshot(), { children: [] });

  // Defense in depth: if a projected tree already has both issues, unique-id revalidation
  // must still surface the void-element violation instead of treating it as recoverable.
  const mixed = {
    children: [
      { id: 'input', type: 1 as const, element: 'input', attributes: { type: 'text' }, children: [{ id: 'child', type: 3 as const, data: 'invalid' }] },
      { id: 'input', type: 1 as const, element: 'div', attributes: {}, children: [] },
    ],
  };
  assert.equal(isDuplicatePluginViewNodeError(new TypeError('Duplicate view node')), true);
  assert.throws(() => assertDuplicateOnlyPluginRemoteTree(mixed), /Void view elements/);
});

test('RemoteMutationObserver wrapping a sibling preserves kept siblings and follow-up text updates', async () => {
  const dom = new JSDOM('<!doctype html><div id="remote"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  const { RemoteMutationObserver } = await import('@remote-dom/core/elements');
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const staged = createPluginRemoteTree();
  const batches: unknown[][][] = [];
  const observer = new RemoteMutationObserver({
    mutate(records) {
      const cloned = JSON.parse(JSON.stringify(records)) as unknown[][];
      batches.push(cloned);
      staged.apply(cloned);
    },
    call() { throw new Error('Host method calls are unavailable'); },
  });
  const container = document.getElementById('remote')!;
  observer.observe(container);
  const flush = () => new Promise((resolve) => setTimeout(resolve, 10));

  try {
    const a = document.createElement('div');
    a.id = 'a';
    const aText = document.createTextNode('Alpha');
    a.appendChild(aText);

    const b = document.createElement('div');
    b.id = 'b';
    b.appendChild(document.createTextNode('Beta'));

    container.appendChild(a);
    container.appendChild(b);
    await flush();

    assert.equal(staged.isFailed(), false);
    assert.equal(staged.snapshot().children.length, 2);

    // Same-tick wrap: append wrapper and move b into it.
    const wrapper = document.createElement('section');
    wrapper.id = 'wrapper';
    container.appendChild(wrapper);
    wrapper.appendChild(b);
    await flush();

    assert.equal(staged.isFailed(), false);
    const afterWrap = staged.snapshot();
    assert.deepEqual(
      afterWrap.children.map((node) => (node.type === 1 ? node.attributes.id : null)),
      ['a', 'wrapper'],
    );
    const [aNode, wrapperNode] = afterWrap.children;
    assert.ok(aNode && aNode.type === 1, 'Expected sibling a first in host tree');
    assert.ok(wrapperNode && wrapperNode.type === 1, 'Expected wrapper second in host tree');
    assert.equal(aNode.children[0]?.type === 3 ? aNode.children[0].data : null, 'Alpha');
    assert.deepEqual(
      wrapperNode.children.map((node) => (node.type === 1 ? node.attributes.id : null)),
      ['b'],
    );
    const bNode = wrapperNode.children[0];
    assert.ok(bNode && bNode.type === 1, 'Expected b inside wrapper');
    assert.equal(bNode.children[0]?.type === 3 ? bNode.children[0].data : null, 'Beta');

    // Desync gate: a subsequent text update to a must apply cleanly.
    aText.data = 'Alpha updated';
    await flush();

    assert.equal(staged.isFailed(), false);
    const afterText = staged.snapshot();
    assert.deepEqual(
      afterText.children.map((node) => (node.type === 1 ? node.attributes.id : null)),
      ['a', 'wrapper'],
    );
    const updatedANode = afterText.children[0];
    assert.ok(updatedANode && updatedANode.type === 1);
    assert.equal(updatedANode.children[0]?.type === 3 ? updatedANode.children[0].data : null, 'Alpha updated');

    // Later turn: removing wrapper at index 1 must keep a and leave a updatable.
    wrapper.remove();
    await flush();

    assert.equal(staged.isFailed(), false);
    const afterRemove = staged.snapshot();
    assert.deepEqual(
      afterRemove.children.map((node) => (node.type === 1 ? node.attributes.id : null)),
      ['a'],
    );
    aText.data = 'Alpha after remove';
    await flush();

    assert.equal(staged.isFailed(), false);
    const afterRemoveText = staged.snapshot();
    const survivingANode = afterRemoveText.children[0];
    assert.ok(survivingANode && survivingANode.type === 1);
    assert.equal(survivingANode.children[0]?.type === 3 ? survivingANode.children[0].data : null, 'Alpha after remove');
    assert.ok(batches.length >= 5);
  } finally {
    observer.disconnect();
    for (const [key, value] of saved) {
      if (value) Object.defineProperty(globalThis, key, value);
      else Reflect.deleteProperty(globalThis, key);
    }
    dom.window.close();
  }
});

test('rewriteDuplicateInsertBatch skips matched detaches and remaps subsequent producer removals', async () => {
  const { createPluginRemoteTree } = await import('./pluginRemoteTree');
  const tree = createPluginRemoteTree();
  tree.apply([
    [0, '~', { id: '0', type: 1, element: 'div', attributes: { id: 'a' }, children: [{ id: '1', type: 3, data: 'Alpha' }] }, 0],
    [0, '~', { id: '2', type: 1, element: 'div', attributes: { id: 'b' }, children: [{ id: '3', type: 3, data: 'Beta' }] }, 1],
  ]);

  // Exact mutation batch from RemoteMutationObserver when appending wrapper and moving b into it.
  const wrapped = tree.apply([
    [0, '~', {
      id: '4',
      type: 1,
      element: 'section',
      attributes: { id: 'wrapper' },
      children: [{ id: '2', type: 1, element: 'div', attributes: { id: 'b' }, children: [{ id: '3', type: 3, data: 'Beta' }] }],
    }, 0],
    [1, '~', 1],
  ]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(wrapped.children.map((node) => node.id), ['0', '4']);
  const wrapperNode = wrapped.children[1];
  assert.equal(wrapperNode.type, 1);
  if (wrapperNode.type === 1) {
    assert.deepEqual(wrapperNode.children.map((node) => node.id), ['2']);
  }

  // Subsequent text update to a must still apply.
  const updated = tree.apply([[2, '1', 'Alpha updated']]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(updated.children[0], {
    id: '0',
    type: 1,
    element: 'div',
    attributes: { id: 'a' },
    children: [{ id: '1', type: 3, data: 'Alpha updated' }],
  });

  // Later producer remove of wrapper at index 1 must remove wrapper and keep a alive.
  const afterRemove = tree.apply([[1, '~', 1]]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(afterRemove.children.map((node) => node.id), ['0']);
  const afterRemoveUpdate = tree.apply([[2, '1', 'Alpha after remove']]);
  assert.equal(tree.isFailed(), false);
  assert.deepEqual(afterRemoveUpdate, {
    children: [{
      id: '0',
      type: 1,
      element: 'div',
      attributes: { id: 'a' },
      children: [{ id: '1', type: 3, data: 'Alpha after remove' }],
    }],
  });

  // Producer remove at a larger index after a rewrite detach at a smaller index remaps to the right sibling.
  const remapTree = createPluginRemoteTree();
  remapTree.apply([
    [0, '~', { id: 'a', type: 1, element: 'div', attributes: {}, children: [] }, 0],
    [0, '~', { id: 'b', type: 1, element: 'div', attributes: {}, children: [{ id: 'b-text', type: 3, data: 'keep' }] }, 1],
    [0, '~', { id: 'c', type: 1, element: 'div', attributes: {}, children: [] }, 2],
  ]);
  const remapped = remapTree.apply([
    [0, '~', { id: 'wrap', type: 1, element: 'section', attributes: {}, children: [{ id: 'a', type: 1, element: 'div', attributes: {}, children: [] }] }, 3],
    // Producer removes c (original index 2) while a (index 0) was already detached by the rewrite.
    [1, '~', 2],
    // Producer then removes a at original index 0 (already detached -> skipped).
    [1, '~', 0],
  ]);
  assert.equal(remapTree.isFailed(), false);
  assert.deepEqual(remapped.children.map((node) => node.id), ['b', 'wrap']);
  const followUp = remapTree.apply([[2, 'b-text', 'still-alive']]);
  assert.deepEqual(followUp.children[0], {
    id: 'b',
    type: 1,
    element: 'div',
    attributes: {},
    children: [{ id: 'b-text', type: 3, data: 'still-alive' }],
  });
});
