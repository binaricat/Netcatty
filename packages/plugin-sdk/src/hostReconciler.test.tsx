import assert from "node:assert/strict";
import test from "node:test";
import React, { useEffect, useState } from "react";
import type { HostDrawnViewEvent, HostUiUpdateV2, JsonValue, SemanticNode } from "@netcatty/plugin-contract";
import type { PluginViews } from "./index.js";
import { registerHostReactView, Stack, Button, Input, Select, Text, Popover, usePluginShortcuts } from "./hostReconciler.js";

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
