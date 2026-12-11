import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import React, { act } from "react";
import { createRoot } from "react-dom/client";
import { JSDOM } from "jsdom";

import { buildAllTerminalAiInfos, useTerminalAiContexts } from "./useTerminalAiContexts.ts";
import type { Host, TerminalSession, Workspace } from "../../types";

const makeSession = (overrides: Partial<TerminalSession> & { id: string }): TerminalSession => ({
  hostId: "",
  hostLabel: "",
  username: "",
  hostname: "host.example",
  status: "connected",
  ...overrides,
} as TerminalSession);

const makeHost = (overrides: Partial<Host> & { id: string }): Host => ({
  label: overrides.id,
  hostname: `${overrides.id}.example`,
  ...overrides,
} as Host);

test("buildAllTerminalAiInfos lists every live terminal, including those without a mounted AI context", () => {
  // t-1 belongs to a tab with a mounted AI panel context; t-2's tab never
  // mounted one. Both must appear so the global session manager offers t-2
  // as a rebind target (rebinding creates the association on demand).
  const sessionHostsMap = new Map([
    ["t-1", makeHost({ id: "h-1" })],
  ]);
  const infos = buildAllTerminalAiInfos(
    [makeSession({ id: "t-1", hostId: "h-1" }), makeSession({ id: "t-2", hostId: "h-2", customName: "core" })],
    sessionHostsMap,
    [makeHost({ id: "h-1" })],
    [],
    "linux",
  );

  assert.deepEqual(infos.map((info) => info.sessionId), ["t-1", "t-2"]);
  const contextless = infos.find((info) => info.sessionId === "t-2")!;
  assert.equal(contextless.hostId, "h-2", "context-less terminal keeps its host linkage for the rebind");
  assert.equal(contextless.label, "core");
  assert.equal(contextless.connected, true);
});

test("buildAllTerminalAiInfos skips id-less entries and dedupes session ids", () => {
  const infos = buildAllTerminalAiInfos(
    [
      makeSession({ id: "t-1" }),
      makeSession({ id: "t-1", hostId: "h-9" }),
      makeSession({ id: "", hostId: "h-3" }),
    ],
    new Map(),
    [],
    [],
    "linux",
  );
  assert.deepEqual(infos.map((info) => info.sessionId), ["t-1"]);
});

test("layout-only split has no shared AI context and follows its focused terminal when opened", async (t) => {
  const dom = new JSDOM('<div id="root"></div>');
  const globals = { window: dom.window, document: dom.window.document, navigator: dom.window.navigator, IS_REACT_ACT_ENVIRONMENT: true };
  const old = new Map(Object.keys(globals).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  for (const [key, value] of Object.entries(globals)) Object.defineProperty(globalThis, key, { configurable: true, value });
  const root = createRoot(dom.window.document.querySelector('#root')!);
  t.after(async () => {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, descriptor] of old) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  });
  const sessions = [
    makeSession({ id: "left", hostId: "host-left", workspaceId: "split" }),
    makeSession({ id: "right", hostId: "host-right", workspaceId: "split" }),
  ];
  let workspace: Workspace = {
    id: "split", title: "Visual split", layoutOnly: true, focusedSessionId: "left",
    root: { id: "root", type: "split", direction: "vertical", children: [
      { id: "left-pane", type: "pane", sessionId: "left" },
      { id: "right-pane", type: "pane", sessionId: "right" },
    ] },
  };
  let mountedAiTabIds: string[] = [];
  let result!: ReturnType<typeof useTerminalAiContexts>;
  function Probe() {
    result = useTerminalAiContexts({
      hosts: [], hostsRef: { current: [] }, portForwardingRules: [], portForwardingRulesRef: { current: [] },
      mountedAiTabIds, sessionHostsMap: new Map(), sessions, sessionsRef: { current: sessions },
      terminalContextReadersRef: { current: new Map() }, workspaces: [workspace], workspacesRef: { current: [workspace] },
    });
    return null;
  }
  const render = () => act(async () => root.render(React.createElement(Probe)));
  await render();
  assert.equal(result.aiContextsByTabId.size, 0);
  assert.deepEqual(result.resolveAIExecutorContext({ type: "workspace", targetId: "split" }).sessions, []);
  assert.deepEqual(result.appTerminalInfos.map(info => info.workspaceId), [undefined, undefined]);

  mountedAiTabIds = ["split"];
  await render();
  assert.equal(result.aiContextsByTabId.get("split")?.scopeTargetId, "left");
  workspace = { ...workspace, focusedSessionId: "right" };
  await render();
  const context = result.aiContextsByTabId.get("split");
  assert.equal(context?.scopeType, "terminal");
  assert.equal(context?.scopeTargetId, "right");
  assert.deepEqual(context?.scopeHostIds, ["host-right"]);
  assert.deepEqual(context?.terminalSessions.map(info => [info.sessionId, info.workspaceId]), [["right", undefined]]);
  assert.deepEqual(result.resolveAIExecutorContext({ type: "terminal", targetId: "right" }).sessions.map(info => info.sessionId), ["right"]);

  workspace = { ...workspace, layoutOnly: undefined };
  await render();
  assert.equal(result.aiContextsByTabId.get("split")?.scopeType, "workspace");
  assert.deepEqual(result.aiContextsByTabId.get("split")?.terminalSessions.map(info => info.sessionId), ["left", "right"]);
});

test("AIChatPanelsHost receives store-derived terminal infos instead of deriving them from mounted AI contexts", () => {
  const supportSource = readFileSync(
    new URL("../../components/terminalLayer/TerminalLayerSupport.tsx", import.meta.url),
    "utf8",
  );
  assert.match(supportSource, /appTerminalSessions=\{appTerminalSessions\}/);
  assert.doesNotMatch(
    supportSource,
    /for \(const context of contextsByTabId\.values\(\)\)/,
    "rebind targets must not be limited to tabs with a mounted AI context",
  );

  const bridgeSource = readFileSync(
    new URL("../../components/terminalLayer/TerminalLayerTabBridge.tsx", import.meta.url),
    "utf8",
  );
  assert.match(bridgeSource, /appTerminalInfos/);

  const contextsHookSource = readFileSync(
    new URL("./useTerminalAiContexts.ts", import.meta.url),
    "utf8",
  );
  assert.match(
    contextsHookSource,
    /retainStableAiTerminalSessionInfos/,
    "appTerminalInfos must retain array identity across structurally identical terminal updates",
  );
});
