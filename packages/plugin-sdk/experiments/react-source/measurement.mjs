// A view-local, read-only layout snapshot. No DOM, native handles or global registry.
import { useImperativeHandle, useLayoutEffect, useMemo } from 'react';
import { emptyDataset } from './data-attributes.mjs';
import { createSelection } from './measurement-selection.mjs';

export function rect({ left, top, width, height }) {
  return { x: left, y: top, left, top, width, height, right: left + width, bottom: top + height };
}

const empty = { left: 0, top: 0, width: 0, height: 0 };

function createHandle() {
  let box = empty, dataset = emptyDataset;
  let refresh, frame;
  const wheel = new Set();
  const element = {
    getBoundingClientRect: () => rect(box),
    addEventListener(type, listener) {
      if (type !== 'wheel') throw new TypeError('Unsupported element event: ' + type);
      if (!frame || typeof listener !== 'function' || wheel.has(listener)) return;
      wheel.add(listener);
      if (wheel.size === 1) refresh?.();
    },
    removeEventListener(type, listener) {
      if (type === 'wheel' && wheel.delete(listener) && !wheel.size) refresh?.();
    },
  };
  // Non-enumerable so bind() keeps the event target's own render snapshot.
  Object.defineProperty(element, 'dataset', { get: () => dataset });
  return {
    element,
    setDataset(value) { dataset = value; },
    mount(invalidate, current) {
      frame = current;
      frame.attach(element);
      refresh = invalidate;
      return () => {
        frame.detach(element);
        frame = undefined;
        refresh = undefined;
        wheel.clear();
        box = empty;
        dataset = emptyDataset;
      };
    },
    measure({ left, top, width, height }) {
      if (!frame) return;
      // Never retain a dispatch payload (including its node id or extra fields).
      box = { left, top, width, height };
      frame.measured(element);
    },
    bind(node) {
      Object.assign(node.target, element);
      if (!wheel.size) return;
      const pair = node.listeners.get('wheel') ?? {};
      const author = pair.handler;
      pair.handler = (event) => {
        for (const listener of [...wheel]) if (wheel.has(listener)) listener.call(element, event);
        author?.(event);
      };
      node.listeners.set('wheel', pair);
    },
  };
}

export function useMeasuredRef(ref, invalidate, frame, textarea = false, dataset = emptyDataset) {
  const enabled = ref != null;
  // Reuse the existing hook slots for every non-textarea. Only a mounted
  // textarea needs the caret adapter, even without a public ref.
  const handle = useMemo(() => {
    const measured = enabled ? createHandle() : null;
    if (!textarea) return measured;
    return { ...measured, bind(node) { measured?.bind(node); }, selection: createSelection(enabled) };
  }, [enabled, textarea]);
  useLayoutEffect(() => {
    if (!handle) return;
    const unmount = handle.mount?.(invalidate, frame);
    const release = handle.selection?.mount(invalidate);
    const detach = handle.element && handle.selection?.attach(handle.element);
    return () => {
      detach?.();
      release?.();
      unmount?.();
    };
  }, [handle, invalidate, frame]);
  useLayoutEffect(() => {
    handle?.setDataset?.(dataset);
  }, [handle, dataset, invalidate, frame]);
  useImperativeHandle(ref, () => handle.element, [handle]);
  return handle;
}
