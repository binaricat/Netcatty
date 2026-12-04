"use strict";

const { randomUUID } = require("node:crypto");
const { MCP_APPROVAL_TIMEOUT_MS } = require("../../../shared/approvalConstants.cjs");

// Reuse the SDK elicitation transport, but keep typed form replies separate
// from the approval gate. A form reply grants no action permission.
function createAgentFormBroker() {
  const pending = new Map();
  return {
    get: (id) => pending.get(id),
    request(request, { sender, chatSessionId, signal, emitter, validateContent }) {
      if (!Number.isInteger(sender?.id) || !chatSessionId || sender.isDestroyed?.() || signal?.aborted) return;
      const elicitationId = `agent-form:${randomUUID()}`;
      return new Promise((resolve) => {
        const finish = (value) => {
          if (!pending.delete(elicitationId)) return;
          clearTimeout(timer);
          signal?.removeEventListener("abort", onAbort);
          try {
            emitter.emitEvent({ type: "elicitation-complete", notification: { elicitationId } });
          } catch { /* Renderer may have closed. */ }
          resolve(value);
        };
        const onAbort = () => finish(undefined);
        const timer = setTimeout(onAbort, MCP_APPROVAL_TIMEOUT_MS);
        pending.set(elicitationId, { sender, chatSessionId, finish, validateContent });
        signal?.addEventListener("abort", onAbort, { once: true });
        try {
          emitter.emitEvent({ type: "elicitation-create", elicitationId, request });
        } catch {
          onAbort();
        }
      });
    },
    respond(id, sender, action, content) {
      const entry = pending.get(id);
      if (!entry || entry.sender.id !== sender?.id) return false;
      if (!["accept", "decline", "cancel"].includes(action)) return false;
      entry.finish(action === "accept" ? content : undefined);
      return true;
    },
  };
}

module.exports = { createAgentFormBroker };
