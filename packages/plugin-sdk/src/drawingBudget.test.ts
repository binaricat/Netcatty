import assert from "node:assert/strict";
import test from "node:test";
import type { HostUiUpdateV2, LayoutProps } from "@netcatty/plugin-contract";
import { Item, Surface, insert, remove, setHidden } from "./semanticTree.js";

function setup() {
  const frames: HostUiUpdateV2[] = [];
  const root = new Surface("view", frame => frames.push(frame));
  const commit = () => {
    root.flush();
    return frames.pop()?.ops ?? [];
  };
  return { root, commit };
}

function chart(length = 4096) {
  return {
    layout: {
      drawing: [
        { kind: "stroke", points: [0, 0, length, 0], dash: [1, 1], colorRgba: 0xff },
        { kind: "fill", points: [0, 0, 1, 1, 0, 1], colorRgba: 0xff, endColorRgba: 0x10 },
      ],
    },
  };
}

function label(root: Surface, text: string) {
  const item = new Item(root, "Text", { textRotationDeg: -40, noWrap: true });
  insert(item, new Item(root, "text", {}, text));
  insert(root, item);
  return item;
}

function edit(label: Item, text: string) {
  const child = label.children[0];
  child.text = text;
  label.root.ops.push({ op: "setText", nodeId: child.id, text });
}

test("dash budget is per view, restores unchanged drawings on shrink, visibility and deletion", () => {
  const { root, commit } = setup();
  const shared = chart();
  const charts = Array.from({ length: 9 }, () => new Item(root, "Stack", shared));
  for (const child of charts) insert(root, child);
  const first = commit();
  const hasDash = (props: Item["props"]) => !!(props.layout as LayoutProps).drawing?.[0].dash;
  assert.equal(first.length, 9);
  for (const [i, op] of first.entries()) {
    assert(op.op === "insert" && op.node.kind === "Stack");
    assert.equal(hasDash(op.node.props), i < 8);
    assert.deepEqual((op.node.props.layout as LayoutProps).drawing![1], shared.layout.drawing[1]);
  }
  assert(hasDash(charts[8].props));
  assert.deepEqual(shared.layout.drawing[0].dash, [1, 1]);
  const other = setup();
  insert(other.root, new Item(other.root, "Stack", shared));
  const single = other.commit()[0];
  assert(single.op === "insert" && single.node.kind === "Stack" && hasDash(single.node.props));

  const check = (index: number, dashed: boolean) => {
    const op = commit().find(op => op.op === "replaceProps" && op.nodeId === charts[index].id);
    assert(op?.op === "replaceProps");
    assert.equal(hasDash(op.props), dashed);
  };
  charts[0].update(chart(2048));
  charts[1].update(chart(2048));
  check(8, true);
  charts[0].update(shared);
  charts[1].update(shared);
  check(8, false);
  setHidden(charts[2], true);
  check(8, true);
  setHidden(charts[2], false);
  const show = commit()[0];
  assert(show.op === "insert" && show.node.kind === "Stack" && !hasDash(show.node.props));
  remove(root, charts[3]);
  check(2, true);
  charts[2].update(shared);
  assert.deepEqual(commit(), []);
  root.release();
  other.root.release();
});

test("text-only commits count Unicode scalars and keep all text when rotation cannot fit", () => {
  const { root, commit } = setup();
  const full = "🌿".repeat(128);
  const labels = Array.from({ length: 33 }, () => label(root, full));
  const first = commit();
  for (const [i, op] of first.entries()) {
    assert(op.op === "insert" && op.node.kind === "Text");
    assert.equal(op.node.props.textRotationDeg, i < 32 ? -40 : undefined);
    assert.equal(op.node.children?.length, 1);
    const text = op.node.children?.[0];
    assert(text?.kind === "text" && text.text === full);
  }
  const changed = () => commit().flatMap(op => op.op === "replaceProps" ? [[op.nodeId, op.props.textRotationDeg]] : []);
  edit(labels[0], full + "x");
  assert.deepEqual(changed(), [[labels[0].id, undefined], [labels[32].id, -40]]);
  edit(labels[0], full);
  assert.deepEqual(changed(), [[labels[0].id, -40], [labels[32].id, undefined]]);
  edit(labels[0], "a\nb");
  assert.deepEqual(changed(), [[labels[0].id, undefined], [labels[32].id, -40]]);
  edit(labels[0], "a");
  edit(labels[32], "b");
  assert.deepEqual(changed(), [[labels[0].id, -40]]);
  const extra = new Item(root, "text", {}, full);
  insert(labels[0], extra);
  assert.deepEqual(changed(), [[labels[0].id, undefined]]);
  remove(labels[0], extra);
  assert.deepEqual(changed(), [[labels[0].id, -40]]);
  root.release();
});

test("plain pages never allocate a budget; failed sends and repeated closes release drawings", () => {
  const plain = setup();
  insert(plain.root, new Item(plain.root, "Stack", { layout: { height: 50 } }));
  plain.commit();
  assert.equal(plain.root.budget, undefined);
  for (let i = 0; i < 100; i++) {
    const root = new Surface("view", () => { throw Error("offline"); });
    insert(root, new Item(root, "Stack", chart()));
    label(root, "label");
    assert.throws(() => root.flush(), /offline/);
    root.release();
    assert.equal(root.budget, undefined);
    assert.equal(root.nodes.size, 0);
    assert.equal(root.ops.length, 0);
  }
});
