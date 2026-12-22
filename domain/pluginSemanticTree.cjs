"use strict";
/* global TextEncoder */

// The main process keeps only IDs, kinds, depths and byte counts. The renderer
// owns display values. Both apply the same ordered operations to a draft map.
function createSemanticTree(validateReplacement) {
  let nodes = new Map([["~", { kind: "root", depth: 0, ids: [], bytes: 0 }]]);
  let bytes = 0;
  const encoder = new TextEncoder();
  const guard = (condition) => {
    if (!condition) throw new TypeError("Invalid semantic view update");
  };
  const safe = (value, depth = 0) => {
    guard(depth <= 12);
    if (value && typeof value === "object") {
      for (const [key, child] of Object.entries(value)) {
        guard(!["__proto__", "constructor", "prototype"].includes(key));
        safe(child, depth + 1);
      }
    }
  };
  return (ops) => {
    if (!ops.length && validateReplacement) return;
    const next = new Map(nodes);
    let total = bytes;
    const update = (node, depth, ids) => {
      const { id, kind, props, text, events = [] } = node;
      if (kind !== "text") safe(props);
      const size = encoder.encode(kind === "text" ? text : JSON.stringify([props, events])).length;
      total += size - (next.get(id)?.bytes ?? 0);
      guard(total <= 1048576);
      const entry = { id, kind, depth, ids, bytes: size };
      if (kind === "Table") {
        const keys = new Set(props.columns.map(column => column.key));
        guard(keys.size > 0 && keys.size === props.columns.length);
        entry.cells = keys.size * props.rows.length;
      }
      if (!validateReplacement) Object.assign(entry, { props, events, text });
      next.set(id, entry);
    };
    const attach = (node, depth) => {
      guard(!next.has(node.id) && next.size <= 4096 && depth <= 32);
      const children = node.children ?? [];
      update(node, depth, children.map(child => child.id));
      for (const child of children) attach(child, depth + 1);
    };
    const discard = id => {
      const node = next.get(id);
      total -= node.bytes;
      next.delete(id);
      for (const child of node.ids) discard(child);
    };
    for (const op of ops) {
      if (op.op === "insert" || op.op === "remove") {
        const parent = next.get(op.parentId);
        guard(parent && parent.kind !== "text" && op.index >= 0 && op.index <= parent.ids.length);
        const ids = parent.ids.slice();
        if (op.op === "remove") {
          guard(op.index < ids.length);
          discard(ids.splice(op.index, 1)[0]);
        } else {
          attach(op.node, parent.depth + 1);
          ids.splice(op.index, 0, op.node.id);
        }
        next.set(op.parentId, { ...parent, ids });
      } else {
        const prev = next.get(op.nodeId);
        guard(prev && prev.kind !== "root");
        const node = { id: op.nodeId, kind: prev.kind };
        if (op.op === "setText") {
          guard(prev.kind === "text");
          node.text = op.text;
        } else {
          guard(op.op === "replaceProps" && prev.kind !== "text");
          node.props = op.props;
          node.events = op.events ?? [];
          if (validateReplacement) guard(validateReplacement(node));
        }
        update(node, prev.depth, prev.ids);
      }
    }
    // Limit native cell expansion even when a table only contains sparse rows.
    let cells = 0;
    for (const entry of next.values()) cells += entry.cells ?? 0;
    guard(cells <= 4096);
    nodes = next;
    bytes = total;
    if (!validateReplacement) {
      const materialize = id => {
        const node = nodes.get(id);
        if (node.kind === "text") return { id, kind: "text", text: node.text };
        return { id, kind: node.kind, props: node.props, events: node.events, children: node.ids.map(materialize) };
      };
      return next.get("~").ids.map(materialize);
    }
  };
}

module.exports = { createSemanticTree };
