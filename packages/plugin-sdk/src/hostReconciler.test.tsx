import assert from "node:assert/strict";
import test from "node:test";
import React, { useEffect, useState } from "react";
import type { HostDrawnViewEvent, HostUiUpdateV2, JsonValue, SemanticNode } from "@netcatty/plugin-contract";
import type { PluginViews } from "./index.js";
import { registerHostReactView, VirtualList, Stack, Button, Input, Select, Text, Popover, usePluginShortcuts } from "./hostReconciler.js";

function setup(view: () => React.ReactNode) {
  const messages: HostUiUpdateV2[] = [];
  let listener: ((value: JsonValue) => void) | undefined;
  const registration = registerHostReactView({
    onDidReceiveMessage(_id, cb) { listener = cb; return { dispose() { listener = undefined; } }; },
    postMessage(_id, msg) { messages.push(structuredClone(msg as HostUiUpdateV2)); },
  } as PluginViews, "page", view);
  const open = (instanceId = "one") => listener?.({ kind: "host-ui.open", instanceId });
  const close = (instanceId = "one") => listener?.({ kind: "host-ui.close", instanceId });
  const send = (event: HostDrawnViewEvent, instanceId = "one") =>
    listener?.({ kind: "host-ui.event", instanceId, event });
  open();
  assert.equal(messages[0].kind, "host-ui.v2.update");
  assert.equal(messages[0].sequence, 1);
  assert.equal(messages[0].ops[0].op, "insert");
  const first = messages[0].ops[0].node;
  assert.notEqual(first.kind, "text");
  return { messages, first: first as Exclude<SemanticNode, {kind:"text"}>, send, open, close, registration };
}

test("controlled fields acknowledge changed, rejected and repeated edits without a document", () => {
  const { messages, first, send, registration } = setup(function Panel() {
    const [text, setText] = useState("");
    const [option, setOption] = useState("a");
    return <Stack>
      <Input value={text} onChange={value => { if (value.length < 3) setText(value); }} />
      <Select options={[{value:"a",label:"A"},{value:"b",label:"B"}]} value={option} onChange={setOption} />
      <Text>{text + option}</Text>
    </Stack>;
  });
  const [input, select] = first.children!;
  for (const [eventId, value] of [[1, "中"], [2, "中文"]] as const) {
    send({ type:"input", nodeId:input.id, eventId, value });
    const update = messages.at(-1)!;
    assert.equal(update.acknowledgedEvent, eventId);
    assert.ok(update.ops.some(op => op.op === "setText" && op.text === value + "a"));
    assert.ok(update.ops.some(op => op.op === "replaceProps" && op.nodeId === input.id && op.props.value === value));
  }
  send({ type:"input", nodeId:input.id, eventId:3, value:"中文!" });
  assert.deepEqual(messages.at(-1)!.ops, []);
  assert.equal(messages.at(-1)!.acknowledgedEvent, 3);
  send({ type:"change", nodeId:select.id, eventId:4, value:"b" });
  assert.ok(messages.at(-1)!.ops.some(op => op.op === "setText" && op.text === "中文b"));
  send({ type:"change", nodeId:select.id, eventId:4, value:"a" });
  assert.deepEqual(messages.map(m=>m.sequence),[1,2,3,4,5]);
  registration.dispose();
});

test("keyed moves preserve IDs, conditional popovers dismiss, per-view shortcuts and effects are released", () => {
  let mounted = 0;
  const shortcuts: string[] = [];
  const { messages, first, send, open, close, registration } = setup(function Panel() {
    const [shown, setShown] = useState(false);
    useEffect(() => { mounted++; return () => { mounted--; }; }, []);
    usePluginShortcuts(key => shortcuts.push(key));
    return <Stack>
      <Button onClick={() => setShown(true)}>Toggle</Button>
      {(shown ? ["b","a"] : ["a","b"]).map(key => <Text key={key}>{key}</Text>)}
      {shown && <Popover open onClose={() => setShown(false)}><Text>Popup</Text></Popover>}
    </Stack>;
  });
  const [button, item] = first.children!;
  assert.equal(mounted, 1);
  send({ type:"click", nodeId:button.id });
  const ops = messages.at(-1)!.ops;
  assert.ok(ops.some(op => op.op === "insert" && op.index === 2 && op.node.id === item.id));
  const pop = ops.find(op => op.op === "insert" && op.node.kind === "Popover");
  assert.ok(pop?.op === "insert");
  send({ type:"dismiss", nodeId:pop.node.id });
  assert.ok(messages.at(-1)!.ops.some(op => op.op === "remove" && op.index === 3));
  open("two");
  assert.equal(mounted, 2);
  send({type:"widget", nodeId:"root", widgetEvent:"workbenchShortcut", detail:{shortcut:"mod+k"}}, "two");
  assert.deepEqual(shortcuts, ["mod+k"]);
  close("two");
  assert.equal(mounted, 1);
  const count = messages.length;
  registration.dispose();
  assert.equal(mounted, 0);
  send({ type:"click", nodeId:button.id });
  open();
  assert.equal(messages.length, count);
});

test("a lazy inspector replaces its fallback and remains interactive", async () => {
  const Inspector = React.lazy(async () => ({default: () => <Button>Inspect</Button>}));
  const { messages, registration } = setup(() =>
    <React.Suspense fallback={<Text>Loading</Text>}><Inspector /></React.Suspense>);
  try {
    const ready = () => messages.some(m => m.ops.some(o => o.op === 'insert' && o.node.kind === 'Button'));
    for (let i = 0; i < 100 && !ready(); ++i) await new Promise(resolve => setTimeout(resolve, 20));
    assert.ok(ready());
    assert.equal(messages.flatMap(m => m.ops).filter(o => o.op === 'remove').length, 1);
  } finally { registration.dispose(); }
});

test("a plugin can window custom rows with only V2 boxes, scroll events and text", () => {
  const live = new Set<number>();
  function Row({ index }: { index: number }) {
    useEffect(() => {
      live.add(index);
      return () => { live.delete(index); };
    }, [index]);
    return <Text>{String(index)}</Text>;
  }
  const { first, send, messages, registration, close, open } = setup(() =>
    <VirtualList count={100_000} height={320} rowHeight={40}
      renderRow={index => <Row index={index} />} />);
  try {
    assert.equal(first.kind, "ScrollArea");
    assert.deepEqual(first.events, ["scroll"]);
    const boxes = first.children!;
    let height = 0;
    for (const node of boxes) {
      assert.equal(node.kind, "Box");
      const h = Number((node.props.layout as { height: number }).height);
      assert.ok(h > 0 && h <= 65536);
      height += h;
    }
    assert.equal(height, 4_000_000);
    assert.ok(live.has(0));
    for (let i = 0; i < 100; i++) {
      const top = i % 2 ? 0 : 3_999_680;
      send({ nodeId: first.id, type: "scroll", scrollTop: top, scrollLeft: 0 });
      assert.ok(live.has(top ? 99_999 : 0));
      assert.ok(!live.has(top ? 0 : 99_999));
      assert.ok(live.size <= 15);
      messages.length = 0;
    }
    for (let i = 0; i < 100; i++) {
      close();
      assert.equal(live.size, 0);
      open();
      assert.ok(live.has(0));
      messages.length = 0;
    }
  } finally {
    registration.dispose();
  }
  assert.equal(live.size, 0);
});

test("empty list mounts no rows and a partial viewport includes both edge rows", () => {
  const { first, registration } = setup(() =>
    <VirtualList count={0} height={60} rowHeight={40} renderRow={() => assert.fail()} />);
  assert.deepEqual(first.children, []);
  registration.dispose();
  const indexes: number[] = [];
  const list = setup(() =>
    <VirtualList count={100} height={60} rowHeight={40} overscan={0}
      renderRow={i => { indexes.push(i); return <Text>{String(i)}</Text>; }} />);
  indexes.length = 0;
  list.send({ nodeId: list.first.id, type: "scroll", scrollTop: 75, scrollLeft: 0 });
  assert.deepEqual(indexes, [1, 2, 3]);
  list.registration.dispose();
});

test("new layout objects with unchanged values do not resend unrelated nodes", () => {
  const { messages, first, send, registration } = setup(function Page() {
    const [count, setCount] = useState(0);
    const shadow = { x: 0, y: 1, blur: 2, spread: 0, colorRgba: 26 };
    return <Stack layout={{ flex: 1, shadow }}>
      <Button layout={{ height: 32 }} onClick={() => setCount(count + 1)}>Next</Button>
      <Text layout={{ shadow: { ...shadow, blur: count > 1 ? 8 : 0 } }}>{String(count)}</Text>
    </Stack>;
  });
  const [button, text] = first.children!;
  send({ type: "click", nodeId: button.id, eventId: 1 });
  assert.deepEqual(messages.at(-1)!.ops.map(op => op.op), ["setText"]);
  send({ type: "click", nodeId: button.id, eventId: 2 });
  const ops = messages.at(-1)!.ops;
  assert.ok(ops.some(op => op.op === "setText" && op.text === "2"));
  assert.deepEqual(ops.flatMap(op => op.op === "replaceProps" ? [op.nodeId] : []), [text.id]);
  registration.dispose();
});

test("polygon layout compares values and publishes changed vertices", () => {
  const { messages, first, send, registration } = setup(function Page() {
    const [count, setCount] = useState(0);
    const points = [0, 0, 8, count < 2 ? 3 : 4, 0, 6];
    return <Stack layout={{ polygon: { points, colorRgba: 255 } }}>
      <Button onClick={() => setCount(count + 1)}>{String(count)}</Button>
    </Stack>;
  });
  const nodeId = first.children![0].id;
  send({ type: "click", nodeId, eventId: 1 });
  assert.ok(!messages.at(-1)!.ops.some(op => op.op === "replaceProps"));
  send({ type: "click", nodeId, eventId: 2 });
  assert.deepEqual(messages.at(-1)!.ops.flatMap(op => op.op === "replaceProps" ? [op.nodeId] : []), [first.id]);
  registration.dispose();
});

test("drawing layout compares values and publishes changed vertices", () => {
  const { messages, first, send, registration } = setup(function Page() {
    const [count, setCount] = useState(0);
    const points = [0, 0, 8, count < 2 ? 3 : 4, 0, 6];
    return <Stack layout={{ drawing: [{ kind: "stroke", points, colorRgba: 255 }] }}>
      <Button onClick={() => setCount(count + 1)}>{String(count)}</Button>
    </Stack>;
  });
  const nodeId = first.children![0].id;
  send({ type: "click", nodeId, eventId: 1 });
  assert.ok(!messages.at(-1)!.ops.some(op => op.op === "replaceProps"));
  send({ type: "click", nodeId, eventId: 2 });
  assert.deepEqual(messages.at(-1)!.ops.flatMap(op => op.op === "replaceProps" ? [op.nodeId] : []), [first.id]);
  registration.dispose();
});

test("dashes and gradient stops compare by value and update independently", () => {
  const { messages, first, send, registration } = setup(function Page() {
    const [count, setCount] = useState(0);

    return <Stack layout={{ drawing: [
      { kind: "stroke", points: [0, 0, 10, 0], colorRgba: 255, dash: [2, count < 2 ? 2 : 3] },
      { kind: "fill", points: [0, 0, 10, 0, 10, 5], colorRgba: 255, endColorRgba: count < 3 ? 0 : 1 },
    ] }}>
      <Button onClick={() => setCount(count + 1)}>{String(count)}</Button>
    </Stack>;
  });
  const nodeId = first.children![0].id;
  send({ type: "click", nodeId, eventId: 1 });
  assert.ok(!messages.at(-1)!.ops.some(op => op.op === "replaceProps"));
  send({ type: "click", nodeId, eventId: 2 });
  assert.deepEqual(messages.at(-1)!.ops.flatMap(op => op.op === "replaceProps" ? [op.nodeId] : []), [first.id]);
  send({ type: "click", nodeId, eventId: 3 });
  assert.deepEqual(messages.at(-1)!.ops.flatMap(op => op.op === "replaceProps" ? [op.nodeId] : []), [first.id]);
  registration.dispose();
});

test("closing one view unmounts it once, silently, without touching its sibling", () => {
  let mounted = 0, cleaned = 0;
  const { open, close, messages, registration } = setup(function Panel() {
    useEffect(() => {
      mounted++;
      return () => { cleaned++; };
    }, []);
    return <Text>Mounted</Text>;
  });
  open("two");
  const before = messages.length;
  close();
  close();
  assert.deepEqual([mounted, cleaned, messages.length], [2, 1, before]);
  registration.dispose();
  assert.deepEqual([mounted, cleaned, messages.length], [2, 2, before]);
});
