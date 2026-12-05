import test from "node:test";
import assert from "node:assert/strict";
import React from "react";
import { act, create, type ReactTestInstance, type ReactTestRenderer } from "react-test-renderer";

import { I18nProvider } from "../../application/i18n/I18nProvider.tsx";
import { setupMcpApprovalBridge } from "../../infrastructure/ai/shared/approvalGate.ts";
import { TooltipProvider } from "../ui/tooltip.tsx";
import { ExternalMcpApprovalsHost } from "./ExternalMcpApprovalsHost.tsx";

type WireRequest = {
  approvalId: string;
  chatSessionId: string;
  toolName: string;
  args: Record<string, unknown>;
  target?: { sessionId: string; hostId: string; label: string; hostname: string };
  allowSession?: boolean;
  requireFresh?: boolean;
};

const target = { sessionId: "ssh-1", hostId: "host-1", label: "web1", hostname: "web1.example" };

function buttonLabels(node: ReactTestInstance): string[] {
  const text = (child: unknown): string => (typeof child === "string" ? child
    : child && typeof child === "object" && "children" in child
      ? ((child as ReactTestInstance).children ?? []).map(text).join("")
      : "");
  return node.findAllByType("button").map((button) => button.children.map(text).join("").trim());
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

test("fresh-only approvals offer no always/host/session grants; ordinary ones still do", async () => {
  const previousWindow = globalThis.window;
  const previousDocument = globalThis.document;
  const actGlobal = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  const previousActEnvironment = actGlobal.IS_REACT_ACT_ENVIRONMENT;
  let receive!: (request: WireRequest) => void;
  let clear!: (event: { approvalIds: string[] }) => void;
  const noop = () => {};
  globalThis.window = {
    setTimeout, clearTimeout,
    addEventListener: noop, removeEventListener: noop, dispatchEvent: () => true,
    netcatty: {
      onMcpApprovalRequest: (cb: typeof receive) => { receive = cb; return noop; },
      onMcpApprovalCleared: (cb: typeof clear) => { clear = cb; return noop; },
      respondMcpApproval: async () => ({ ok: true, accepted: true }),
    },
  } as unknown as Window & typeof globalThis;
  globalThis.document = {
    hasFocus: () => true, visibilityState: "visible", addEventListener: noop, removeEventListener: noop,
  } as unknown as Document;
  actGlobal.IS_REACT_ACT_ENVIRONMENT = true;
  const unsubscribe = setupMcpApprovalBridge();
  let renderer: ReactTestRenderer | undefined;
  try {
    await act(async () => {
      renderer = create(
        <I18nProvider locale="en"><TooltipProvider><ExternalMcpApprovalsHost /></TooltipProvider></I18nProvider>,
      );
    });
    await act(async () => {
      receive({
        approvalId: "mcp_approval_fresh", chatSessionId: "__external_mcp__", toolName: "netcatty/sendKeys",
        args: { sessionId: "ssh-1", actions: [{ type: "key", key: "Enter" }] },
        target, allowSession: false, requireFresh: true,
      });
      receive({
        approvalId: "mcp_approval_plain", chatSessionId: "__external_mcp__", toolName: "netcatty/exec",
        args: { sessionId: "ssh-1", command: "uptime" }, target, allowSession: true,
      });
    });
    // ToolCall is lazy-loaded; let the import settle and re-render.
    await act(async () => { await import("../ai-elements/tool-call.tsx"); await settle(); });

    const toolCalls = renderer!.root.findAll((node) => typeof node.type === "function"
      && typeof node.props.approvalId === "string" && "onApproveOnce" in node.props);
    const byId = new Map(toolCalls.map((node) => [node.props.approvalId as string, node]));
    assert.equal(byId.size, 2);
    // "Always" (a remembered grant) is not offered for a fresh-only request.
    assert.equal(byId.get("mcp_approval_fresh")!.props.onAlwaysAllow, undefined);
    assert.equal(typeof byId.get("mcp_approval_plain")!.props.onAlwaysAllow, "function");

    // The host's own "allow all" row (this connection / this server).
    const cards = renderer!.root.findAll((node) => node.type === "div"
      && node.props.className === "space-y-1.5" && node.parent?.props.className === "space-y-2");
    assert.equal(cards.length, 2);
    const [fresh, plain] = cards.map(buttonLabels);
    for (const label of ["This connection", "This server"]) {
      assert.equal(fresh.includes(label), false, `fresh-only card must not offer "${label}": ${JSON.stringify(fresh)}`);
      assert.equal(plain.includes(label), true, `ordinary card still offers "${label}": ${JSON.stringify(plain)}`);
    }
  } finally {
    await act(async () => { renderer?.unmount(); });
    clear?.({ approvalIds: ["mcp_approval_fresh", "mcp_approval_plain"] });
    unsubscribe();
    await settle();
    globalThis.window = previousWindow;
    globalThis.document = previousDocument;
    actGlobal.IS_REACT_ACT_ENVIRONMENT = previousActEnvironment;
  }
});
