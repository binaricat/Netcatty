// Parity assertions for SDK output. The host still validates every batch independently.
export const basicKinds = new Set([
  'text',
  'Box',
  'Stack',
  'Grid',
  'ScrollArea',
  'Divider',
  'Text',
  'Badge',
  'Card',
  'Image',
  'Button',
  'Input',
  'Textarea',
  'Select',
  'Checkbox',
  'Switch',
  'Popover',
]);

export function validAnchor(id) {
  return typeof id === 'string' && /^[a-zA-Z0-9_-]{1,80}$/.test(id);
}

export function requireBasicUpdate(message) {
  if (message.kind !== 'host-ui.v2.update') throw new TypeError('Unexpected view update');
  for (const op of message.ops) {
    if (op.op !== 'insert') continue;
    const pending = [op.node];
    while (pending.length) {
      const node = pending.pop();
      if (!basicKinds.has(node.kind)) throw new TypeError('Unsupported host element: ' + node.kind);
      if (node.children) for (const child of node.children) pending.push(child);
    }
  }
}

export function basicViews(views) {
  return {
    onDidReceiveMessage: (id, callback) => views.onDidReceiveMessage(id, callback),
    postMessage(id, message) {
      requireBasicUpdate(message);
      return views.postMessage(id, message);
    },
  };
}
