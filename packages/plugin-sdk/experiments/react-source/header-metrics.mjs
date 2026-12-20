// An intrinsic-size pass for columns whose headings use proportional fonts.
// Keep the rows mounted and retain only the last set of advances per table.
import { createElement as h, useLayoutEffect, useMemo, useState } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';

// Each view lends one table at a time up to 16 temporary measurement slots.
// Equal headings across sibling tables share that pass. Dropping the owner
// hands the work to the next mounted table, including on a partial reply.
const queue = Symbol('pending text widths');
function Sample({ frame, id, labels, onReady }) {
  const [active, activate] = useState(false);
  const widths = useMemo(() => new Map(), []);
  useLayoutEffect(() => {
    const pending = frame[queue] ??= new Map();
    pending.set(activate, { id, onReady });
    if (pending.size === 1) activate(true);
    return () => {
      const first = pending.keys().next().value;
      pending.delete(activate);
      if (first === activate) pending.keys().next().value?.(true);
    };
  }, [frame, id, onReady]);

  if (!active) return null;
  function record(index, width) {
    const pending = frame[queue];
    if (!pending.has(activate) || widths.has(index) || !(width > 0 && width <= 32768)) return;
    widths.set(index, width);
    if (widths.size < labels.length) return;
    const sample = { id, widths: labels.map((_, i) => widths.get(i)) };
    // A delivered update may synchronously unmount the subscriber.
    for (const [key, waiter] of [...pending]) {
      if (waiter.id === id && pending.has(key)) waiter.onReady(sample);
    }
  }
  return h(Stack, {
    direction: 'col', align: 'start',
    layout: { absolute: true, top: 0, left: 0, width: 1, height: 1, clip: true, opacity: 0 },
  }, labels.map(({ text, face }, index) => h(Text, {
    ...face, key: index, noWrap: true, layout: { absolute: true, left: 0, top: 0 },
    onMeasure: ({ width }) => record(index, width),
  }, text)));
}

export function headerMetrics(frame, sample, onReady) {
  const result = { read };
  function read(headers) {
    const labels = new Map();
    function index(text, face) {
      const key = JSON.stringify([text, face]);
      if (!labels.has(key)) labels.set(key, { index: labels.size, text, face });
      return labels.get(key).index;
    }
    const lookups = headers.map(({ content, nowrap, face }) => {
      const full = index(content, face);
      const words = nowrap ? [full] : content.split(' ').map(word => index(word, face));
      return { full, words };
    });
    if (labels.size > 16) return;
    const id = JSON.stringify([...labels.keys()]);
    if (id === sample?.id) {
      return lookups.map(({ full, words }) => ({
        width: sample.widths[full],
        min: Math.max(...words.map(i => sample.widths[i])),
      }));
    }
    result.sample = h(Sample, { key: id, frame, id, labels: [...labels.values()], onReady });
  }
  return result;
}
