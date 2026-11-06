"use strict";
const { randomBytes, randomUUID } = require("node:crypto");
const { setTimeout: delay } = require("node:timers/promises");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");
const TUNNEL_TEST_FEATURE = "database.tunnel-test.synthetic.v1";
const HOST_ID = "netcatty:synthetic-tunnel-fixture";
const SECRET_KEY = "database-tunnel:synthetic-loopback";
const TARGET = Object.freeze({ hostname: "127.0.0.1", port: 2222, username: "smoketest",
  destination: "127.0.0.1", destinationPort: 5432, fingerprint: "synthetic-pinned-key-not-a-real-ssh-key" });
const result = (code, secretRef, closed = true) => ({ status: code === "SYNTHETIC_OK" ? "synthetic-passed" : code === "CANCELLED" ? "cancelled" : "failed",
  code, synthetic: true, connected: false, closed, ...(secretRef ? { secretRef } : {}) });
class TunnelFixtureError extends Error {
  constructor(code) { super("Synthetic tunnel fixture failed"); this.code = code; }
}
/** Host-only interface: open({target, credential, signal}) -> {close(): void}.
 * No sockets, SSH library, production resolver or plugin-selected destination.
 * Outcomes are recorded fixtures, never evidence of live authentication.
 */
class SyntheticTunnelAdapter {
  constructor({ outcome = "SYNTHETIC_OK", delayMs = 25 } = {}) { this.outcome = outcome; this.delayMs = delayMs; this.active = 0; }
  async open({ target, credential, signal }) {
    if (target !== TARGET || typeof credential !== "string" || !credential) throw new TunnelFixtureError("UNAVAILABLE");
    await delay(this.delayMs, undefined, { signal });
    if (this.outcome !== "SYNTHETIC_OK") throw new TunnelFixtureError(this.outcome);
    this.active++; let closed = false;
    return { close: () => { if (!closed) { closed = true; this.active--; } } };
  }
}
class DatabaseTunnelTestService {
  constructor({ secretStore, adapter = new SyntheticTunnelAdapter(), timeoutMs = 5000 }) {
    this.secretStore = secretStore; this.adapter = adapter; this.timeoutMs = timeoutMs;
    this.revision = randomUUID(); this.pending = new Map(); this.completed = new Map(); this.closed = false;
  }
  metadata() {
    return { hostId: HOST_ID, label: "Synthetic tunnel adapter (no SSH connection)", hostname: TARGET.hostname,
      port: TARGET.port, username: TARGET.username, capability: "metadata-only", tunnelAvailable: false,
      tunnelTest: { kind: "synthetic", revision: this.revision } };
  }
  key(context, testId) { return JSON.stringify([context.pluginId, context.runtimeId, context.sourceOwner, context.sourceId, context.securityPrincipal, testId]); }
  prune() { for (const [key, entry] of this.completed) if (entry.expires <= Date.now()) this.completed.delete(key); }
  remember(key, code) {
    this.prune();
    if (!this.completed.has(key) && this.completed.size >= 256) throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Tunnel test replay budget reached");
    this.completed.set(key, { code, expires: Date.now() + 120_000 });
  }
  cancel({ testId }, context) {
    const key = this.key(context, testId);
    if (this.pending.has(key)) this.pending.get(key).controller.abort();
    // Also covers cancellation overtaking the original test request.
    this.remember(key, "CANCELLED"); return null;
  }
  async test(request, context, { authorize, assertActive }) {
    this.prune(); const key = this.key(context, request.testId);
    if (this.completed.get(key)?.code === "CANCELLED") return result("CANCELLED");
    if (this.closed) return result("UNAVAILABLE");
    if (this.pending.has(key) || this.completed.has(key)) throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Tunnel test ID already used");
    if (this.pending.size >= 8 || [...this.pending.values()].filter((p) => p.context.runtimeId === context.runtimeId).length >= 2 || this.completed.size >= 248) {
      throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Tunnel test budget reached");
    }
    const controller = new AbortController(); const scoped = { ...context, signal: controller.signal };
    let code = "CANCELLED"; let resource; let disposed = false; let cleanupFailed = false;
    const close = () => {
      if (resource && !disposed) {
        disposed = true;
        try { resource.close(); } catch { cleanupFailed = true; }
      }
    };
    const abort = () => controller.abort();
    context.signal?.addEventListener("abort", abort, { once: true });
    const timer = setTimeout(() => { code = "DEADLINE_EXCEEDED"; controller.abort(); }, this.timeoutMs);
    const current = () => {
      controller.signal.throwIfAborted();
      if (request.hostId !== HOST_ID) throw new TunnelFixtureError("UNKNOWN_HOST");
      if (request.revision !== this.revision) throw new TunnelFixtureError("STALE_HOST");
    };
    this.remember(key, "running");
    this.pending.set(key, { controller, context });
    if (context.signal?.aborted) abort();
    let onAbort;
    const aborted = new Promise((resolve) => {
      onAbort = () => { close(); resolve(cleanupFailed ? result("UNAVAILABLE", undefined, false) : result(code)); };
      controller.signal.addEventListener("abort", onAbort, { once: true });
      if (controller.signal.aborted) onAbort();
    });
    const run = async () => {
      let outcome;
      try {
        current(); await authorize(scoped); current(); await assertActive(scoped); current();
        // Dedicated fixture namespace only. Never resolve vault SSH credentials.
        let reference = this.secretStore.getReference(context.pluginId, SECRET_KEY);
        if (!reference) reference = this.secretStore.set(context.pluginId, SECRET_KEY, randomBytes(32).toString("base64url"));
        let credential;
        try {
          credential = this.secretStore.resolve(context.pluginId, reference);
          resource = await this.adapter.open({ target: TARGET, credential, signal: controller.signal });
        } finally { credential = undefined; }
        if (!resource || typeof resource.close !== "function") throw new TunnelFixtureError("UNAVAILABLE");
        current(); await assertActive(scoped); current();
        outcome = result("SYNTHETIC_OK", reference.id);
      } catch (error) {
        const safeCodes = ["AUTH_FAILED", "UNKNOWN_HOST_KEY", "HOST_KEY_MISMATCH", "UNKNOWN_HOST", "STALE_HOST"];
        outcome = result(controller.signal.aborted ? code : error instanceof TunnelFixtureError && safeCodes.includes(error.code) ? error.code : "UNAVAILABLE");
      } finally { close(); }
      return cleanupFailed ? result("UNAVAILABLE", undefined, false) : outcome;
    };
    try { return await Promise.race([run(), aborted]); }
    finally {
      clearTimeout(timer); context.signal?.removeEventListener("abort", abort);
      controller.signal.removeEventListener("abort", onAbort);
      this.pending.delete(key); this.remember(key, controller.signal.aborted ? code : "finished");
    }
  }
  abortWhere(predicate) { for (const p of this.pending.values()) if (predicate(p.context)) p.controller.abort(); }
  releaseRuntime(runtimeId) { this.abortWhere((c) => c.runtimeId === runtimeId); }
  revoke(pluginId) { this.abortWhere((c) => c.pluginId === pluginId); }
  closeAll() { this.abortWhere(() => true); }
  shutdown() { this.closed = true; this.closeAll(); }
}
module.exports = { DatabaseTunnelTestService, SyntheticTunnelAdapter, TunnelFixtureError, TUNNEL_TEST_FEATURE, HOST_ID };
