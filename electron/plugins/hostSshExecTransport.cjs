"use strict";

const { randomUUID } = require("node:crypto");
const { executeBoundedSshCommand } = require("../bridges/boundedSshExec.cjs");
const { createSshPingLatencyProbe } = require("../bridges/sshBridge/sshPingLatency.cjs");
const hostKeyVerifier = require("../bridges/hostKeyVerifier.cjs");
const { remoteSoftwareRequiresSingleChannel } = require("../../domain/singleChannelSshBanner.shared.cjs");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");

const fail = (code, message) => new PluginRpcError(RPC_ERRORS[code], message);

const DEFAULT_IDLE_TTL_MS = 120_000;
const DEFAULT_MAX_CONCURRENT_PER_RUNTIME = 16;
const DEFAULT_MAX_CONCURRENT_TOTAL = 64;
// Tighter than interactive SSH defaults (20s TCP / 120s auth) so background
// plugin dials fail with a clear timeout before the ~30s plugin RPC deadline
// (interactive prompts such as host-key/passphrase/2FA still share that RPC budget).
const DEFAULT_PLUGIN_SSH_TCP_CONNECT_TIMEOUT_MS = 8_000;
const DEFAULT_PLUGIN_SSH_AUTH_READY_TIMEOUT_MS = 8_000;
const DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS = 18_000;
// resolveSshConnectionTimeouts() ignores values below 1000ms and falls back to 20s/120s.
const MIN_SSH_CONNECT_STAGE_TIMEOUT_MS = 1_000;

function positiveMs(value, fallback) {
  return Number.isFinite(value) && value > 0 ? Math.round(value) : fallback;
}

let vendorDetectorPromise = null;
function loadVendorDetector() {
  vendorDetectorPromise ??= import("../../domain/sshServerVendor.mjs")
    .then((mod) => mod.detectVendorFromSshVersion)
    .catch(() => () => null);
  return vendorDetectorPromise;
}

/**
 * Host-owned pooled SSH exec transport for sandboxed plugins.
 *
 * - Reuses Netcatty's main-process SSH dialer (`portForwardingBridge.startPortForward`
 *   with `reuseTransport: false` and `bindChannels`), inheriting jump hosts, proxies,
 *   passphrase prompts, FIDO2, and host-key verification while keeping plugin
 *   connections isolated in this transport's own `(runtimeId, hostId)` pool.
 * - Caches live authenticated `ssh2` transports per `(runtimeId, hostId)` with idle
 *   eviction so periodic monitoring polls execute in ~5-30ms without new SSH handshakes
 *   or renderer IPC roundtrips.
 * - Enforces single-channel/appliance banner checks, hard concurrency limits, and
 *   immediate teardown on App Lock, plugin disable, runtime stop, or binding revocation.
 */
class PluginHostSshExecTransport {
  constructor(options = {}) {
    this.portForwardingBridge = options.portForwardingBridge ?? null;
    this.execCommand = options.execCommand ?? executeBoundedSshCommand;
    this.measurePing = options.measurePing ?? createSshPingLatencyProbe();
    this.idleTtlMs = options.idleTtlMs ?? DEFAULT_IDLE_TTL_MS;
    this.maxConcurrentPerRuntime = options.maxConcurrentPerRuntime ?? DEFAULT_MAX_CONCURRENT_PER_RUNTIME;
    this.maxConcurrentTotal = options.maxConcurrentTotal ?? DEFAULT_MAX_CONCURRENT_TOTAL;
    this.sshTcpConnectTimeoutMs = positiveMs(
      options.sshTcpConnectTimeoutMs,
      DEFAULT_PLUGIN_SSH_TCP_CONNECT_TIMEOUT_MS,
    );
    this.sshAuthReadyTimeoutMs = positiveMs(
      options.sshAuthReadyTimeoutMs,
      DEFAULT_PLUGIN_SSH_AUTH_READY_TIMEOUT_MS,
    );
    this.sshDialEnvelopeMs = positiveMs(
      options.sshDialEnvelopeMs,
      DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS,
    );
    this.clock = options.clock ?? Date.now;
    this.isLocked = options.isLocked ?? (() => false);
    this.getSender = options.getSender ?? (() => null);

    /** @type {Map<string, object>} `${runtimeId}\0${hostId}` -> pooled entry */
    this.connections = new Map();
    /** @type {Map<string, object>} `${runtimeId}\0${hostId}` -> in-flight dial record */
    this.pendingDials = new Map();
    /** @type {Set<{ controller: AbortController, runtimeId: string, pluginId: string, hostId: string }>} */
    this.activeExecs = new Set();
    this.closed = false;

    this.unsubscribeLock = options.subscribeLock?.((state) => {
      if (state?.locked) this.closeAll("Application locked");
    }) ?? null;
  }

  #bridge() {
    return this.portForwardingBridge ?? require("../bridges/portForwardingBridge.cjs");
  }

  #key(runtimeId, hostId) {
    return `${runtimeId}\0${hostId}`;
  }

  #isEntryHealthy(entry) {
    if (!entry || entry.closed || !entry.conn) return false;
    const sock = entry.conn._sock;
    if (sock && (
      sock.destroyed
      || sock.writableEnded
      || sock.readableEnded
      || sock.writableFinished
      || sock.writable === false
      || sock.readyState === "closed"
      || sock.readyState === "readOnly"
    )) {
      return false;
    }
    return true;
  }

  #isDeadlineAbort(signal) {
    if (!signal?.aborted) return false;
    const reason = signal.reason;
    if (!reason) return false;
    if (reason.code === RPC_ERRORS.deadlineExceeded) return true;
    const message = typeof reason === "string" ? reason : String(reason?.message ?? "");
    return /plugin (?:request|notification) deadline exceeded/i.test(message);
  }

  #isConnectTimeoutError(err) {
    if (!err) return false;
    if (err?.code === "ETIMEDOUT" || err?.code === RPC_ERRORS.deadlineExceeded) return true;
    const message = typeof err === "string" ? err : String(err?.message ?? "");
    return /\btimed?\s*out\b|\btimeout\b/i.test(message);
  }

  #callerAbortError(signal, fallbackMessage = "SSH connection was cancelled") {
    if (signal?.reason instanceof PluginRpcError) return signal.reason;
    if (this.#isDeadlineAbort(signal)) {
      return fail("deadlineExceeded", "Plugin request deadline exceeded");
    }
    return fail("cancelled", fallbackMessage);
  }

  #dialAbortError(dialRecord) {
    if (dialRecord.timedOut) {
      return fail("deadlineExceeded", "SSH connection timed out");
    }
    const reason = dialRecord.controller.signal.reason;
    if (reason instanceof PluginRpcError) return reason;
    if (dialRecord.cancelledByWaiters) {
      return fail("cancelled", "SSH connection was cancelled");
    }
    return fail("unavailable", "Host SSH execution is unavailable");
  }

  #isStopConfirmed(result) {
    return result?.success === true;
  }

  #clearStopRetryTimer(dialRecord) {
    if (dialRecord?.stopRetryTimer) {
      clearTimeout(dialRecord.stopRetryTimer);
      dialRecord.stopRetryTimer = null;
    }
  }

  #scheduleStopRetry(dialRecord) {
    if (
      !dialRecord
      || !dialRecord.tunnelId
      || !dialRecord.stopRequested
      || dialRecord.stopConfirmed
      || dialRecord.dialDone
      || dialRecord.settled
      || dialRecord.stopRetryTimer
    ) {
      return;
    }
    const maxAttempts = Math.min(200, Math.max(25, Math.ceil(this.sshDialEnvelopeMs / 100)));
    const attempt = dialRecord.stopRetryAttempts ?? 0;
    if (attempt >= maxAttempts) {
      return;
    }
    const delayMs = Math.min(100, 10 * (2 ** Math.min(attempt, 4)));
    dialRecord.stopRetryAttempts = attempt + 1;
    dialRecord.stopRetryTimer = setTimeout(() => {
      dialRecord.stopRetryTimer = null;
      if (
        !dialRecord.stopRequested
        || dialRecord.stopConfirmed
        || dialRecord.dialDone
        || dialRecord.settled
      ) {
        return;
      }
      void this.#stopDialTunnel(dialRecord);
    }, delayMs);
    dialRecord.stopRetryTimer.unref?.();
  }

  async #stopDialTunnel(dialRecord, { afterDialReturn = false } = {}) {
    if (!dialRecord?.tunnelId) return false;
    dialRecord.stopRequested = true;
    this.#clearStopRetryTimer(dialRecord);
    if (dialRecord.stopConfirmed) return true;

    if (dialRecord.stopInFlight) {
      if (!afterDialReturn) {
        return dialRecord.stopInFlight;
      }
      while (dialRecord.stopInFlight) {
        await dialRecord.stopInFlight;
      }
      if (dialRecord.stopConfirmed) return true;
    }

    const { tunnelId, sender } = dialRecord;
    const stopPromise = (async () => {
      try {
        hostKeyVerifier.cancelRequestsForSession(tunnelId);
      } catch { /* ignore */ }
      let result = null;
      try {
        result = await this.#bridge().stopPortForward({ sender }, { tunnelId });
      } catch {
        result = null;
      }
      if (this.#isStopConfirmed(result)) {
        dialRecord.stopConfirmed = true;
        this.#clearStopRetryTimer(dialRecord);
        return true;
      }
      if (!dialRecord.dialDone && !dialRecord.settled && dialRecord.stopRequested) {
        this.#scheduleStopRetry(dialRecord);
      }
      return false;
    })();
    const tracked = stopPromise.finally(() => {
      if (dialRecord.stopInFlight === tracked) {
        dialRecord.stopInFlight = null;
      }
    });
    dialRecord.stopInFlight = tracked;
    return tracked;
  }

  #cancelPendingDial(dialRecord, reason) {
    if (!dialRecord) return;
    dialRecord.stopRequested = true;
    if (dialRecord.envelopeTimer) {
      clearTimeout(dialRecord.envelopeTimer);
      dialRecord.envelopeTimer = null;
    }
    if (this.pendingDials.get(dialRecord.key) === dialRecord) {
      this.pendingDials.delete(dialRecord.key);
    }
    if (!dialRecord.settled && dialRecord.tunnelId) {
      void this.#stopDialTunnel(dialRecord);
    }
    if (!dialRecord.controller.signal.aborted) {
      dialRecord.controller.abort(reason);
    }
  }

  #touchIdleTimer(entry) {
    if (entry.idleTimer) clearTimeout(entry.idleTimer);
    if (entry.closed || this.idleTtlMs <= 0) return;
    entry.idleTimer = setTimeout(() => {
      entry.idleTimer = null;
      if (entry.activeCount === 0) {
        void this.#closeEntry(entry);
      }
    }, this.idleTtlMs);
    entry.idleTimer.unref?.();
  }

  async #closeEntry(entry) {
    if (!entry || entry.closed) return;
    entry.closed = true;
    if (entry.idleTimer) {
      clearTimeout(entry.idleTimer);
      entry.idleTimer = null;
    }
    if (this.connections.get(entry.key) === entry) {
      this.connections.delete(entry.key);
    }
    hostKeyVerifier.cancelRequestsForSession(entry.tunnelId);
    try {
      await this.#bridge().stopPortForward({ sender: entry.sender }, { tunnelId: entry.tunnelId });
    } catch { /* ignore teardown failures */ }
  }

  async #dialEntry({ runtimeId, pluginId, hostId, prepareConnection, signal }) {
    if (signal?.aborted) {
      throw this.#callerAbortError(signal);
    }
    const key = this.#key(runtimeId, hostId);
    const existing = this.connections.get(key);
    if (this.#isEntryHealthy(existing)) {
      return existing;
    }
    if (existing) {
      void this.#closeEntry(existing);
    }

    const attachWaiter = (dialRecord) => {
      if (signal?.aborted) {
        return Promise.reject(this.#callerAbortError(signal));
      }
      if (dialRecord.controller.signal.aborted && !dialRecord.settled) {
        return Promise.reject(this.#dialAbortError(dialRecord));
      }
      dialRecord.waiterCount += 1;
      let released = false;
      const releaseWaiter = (abortedByCaller) => {
        if (released) return;
        released = true;
        dialRecord.waiterCount = Math.max(0, dialRecord.waiterCount - 1);
        // Tear down the shared dial only when the last waiter leaves while
        // still in flight so retries do not hitchhike on a wedged handshake.
        // Keep dialing when another waiter remains, and never stop a settled entry.
        if (abortedByCaller && dialRecord.waiterCount === 0 && !dialRecord.settled) {
          dialRecord.cancelledByWaiters = true;
          this.#cancelPendingDial(dialRecord, fail("cancelled", "SSH connection was cancelled"));
        }
      };

      return new Promise((resolve, reject) => {
        const dialSignal = dialRecord.controller.signal;
        const cleanup = () => {
          signal?.removeEventListener("abort", onCallerAbort);
          dialSignal.removeEventListener("abort", onDialAbort);
        };
        const onCallerAbort = () => {
          cleanup();
          releaseWaiter(true);
          reject(this.#callerAbortError(signal));
        };
        const onDialAbort = () => {
          cleanup();
          releaseWaiter(false);
          reject(this.#dialAbortError(dialRecord));
        };
        signal?.addEventListener("abort", onCallerAbort, { once: true });
        dialSignal.addEventListener("abort", onDialAbort, { once: true });
        dialRecord.promise.then(
          (val) => {
            cleanup();
            releaseWaiter(false);
            resolve(val);
          },
          (err) => {
            cleanup();
            releaseWaiter(false);
            reject(err);
          },
        );
      });
    };

    const inflight = this.pendingDials.get(key);
    if (inflight) {
      return attachWaiter(inflight);
    }

    const dialStartedAt = this.clock();
    const envelopeMs = this.sshDialEnvelopeMs;
    const dialController = new AbortController();
    const dialRecord = {
      key,
      controller: dialController,
      promise: null,
      runtimeId,
      pluginId,
      hostId,
      waiterCount: 0,
      settled: false,
      cancelledByWaiters: false,
      timedOut: false,
      tunnelId: null,
      sender: null,
      stopRequested: false,
      stopConfirmed: false,
      stopInFlight: null,
      stopRetryTimer: null,
      stopRetryAttempts: 0,
      dialDone: false,
      envelopeTimer: null,
    };
    this.pendingDials.set(key, dialRecord);
    dialRecord.envelopeTimer = setTimeout(() => {
      dialRecord.envelopeTimer = null;
      if (dialRecord.settled) return;
      dialRecord.timedOut = true;
      this.#cancelPendingDial(dialRecord, fail("deadlineExceeded", "SSH connection timed out"));
    }, envelopeMs);
    dialRecord.envelopeTimer.unref?.();

    const dialPromise = (async () => {
      try {
        if (this.closed || this.isLocked() || dialController.signal.aborted) {
          throw this.#dialAbortError(dialRecord);
        }
        let connectionOptions;
        try {
          connectionOptions = await prepareConnection(hostId, dialController.signal);
        } catch (err) {
          if (dialRecord.timedOut || dialController.signal.aborted) {
            throw this.#dialAbortError(dialRecord);
          }
          throw err;
        }
        if (this.closed || this.isLocked() || dialRecord.timedOut || dialController.signal.aborted) {
          throw this.#dialAbortError(dialRecord);
        }
        if (!connectionOptions || typeof connectionOptions !== "object") {
          throw fail("unavailable", "Could not prepare SSH connection for host");
        }
        if (connectionOptions.singleChannelSsh) {
          throw fail("unsupported", "This SSH server does not support multiplexed command execution");
        }

        const detectVendor = await loadVendorDetector();
        if (this.closed || this.isLocked() || dialRecord.timedOut || dialController.signal.aborted) {
          throw this.#dialAbortError(dialRecord);
        }

        const elapsedMs = Math.max(0, this.clock() - dialStartedAt);
        const remainingMs = envelopeMs - elapsedMs;
        if (remainingMs <= 0) {
          dialRecord.timedOut = true;
          throw fail("deadlineExceeded", "SSH connection timed out");
        }
        const minStageMs = Math.min(
          MIN_SSH_CONNECT_STAGE_TIMEOUT_MS,
          this.sshTcpConnectTimeoutMs,
          this.sshAuthReadyTimeoutMs,
        );
        const stageBudgetMs = Math.max(minStageMs, Math.round(remainingMs));
        const sshTcpConnectTimeoutMs = Math.min(this.sshTcpConnectTimeoutMs, stageBudgetMs);
        const sshAuthReadyTimeoutMs = Math.min(this.sshAuthReadyTimeoutMs, stageBudgetMs);

        const sender = this.getSender();
        const bridge = this.#bridge();
        if (this.closed || this.isLocked() || dialRecord.timedOut || dialController.signal.aborted || dialRecord.stopRequested) {
          throw this.#dialAbortError(dialRecord);
        }
        const tunnelId = `plugin-exec-${randomUUID()}`;
        const event = { sender };
        dialRecord.tunnelId = tunnelId;
        dialRecord.sender = sender;

        let liveConn = null;
        let rejectedUnsupported = false;
        let result;
        try {
          result = await bridge.startPortForward(
            event,
            {
              ...connectionOptions,
              tunnelId,
              ruleId: undefined,
              type: "local",
              localPort: 0,
              bindAddress: "127.0.0.1",
              remoteHost: "127.0.0.1",
              remotePort: 1,
              reuseTransport: false,
              sshTcpConnectTimeoutMs,
              sshAuthReadyTimeoutMs,
            },
            {
              bindChannels: async ({ conn, tunnelState, chainConnections }) => {
                tunnelState.conn = conn;
                tunnelState.pendingConn = null;
                tunnelState.chainConnections = chainConnections;
                const remoteVer = typeof conn?._remoteVer === "string" ? conn._remoteVer : "";
                if (detectVendor(remoteVer) || remoteSoftwareRequiresSingleChannel(remoteVer)) {
                  rejectedUnsupported = true;
                  throw new Error("SINGLE_CHANNEL_UNSUPPORTED");
                }
                liveConn = conn;
                tunnelState.status = "active";
                return { success: true };
              },
            },
          );
        } catch (err) {
          dialRecord.dialDone = true;
          this.#clearStopRetryTimer(dialRecord);
          await this.#stopDialTunnel(dialRecord, { afterDialReturn: true });
          if (rejectedUnsupported) {
            throw fail("unsupported", "This SSH server does not support multiplexed command execution");
          }
          if (dialRecord.timedOut || dialController.signal.aborted) {
            throw this.#dialAbortError(dialRecord);
          }
          if (this.#isConnectTimeoutError(err)) {
            throw fail("deadlineExceeded", "SSH connection timed out");
          }
          if (err instanceof PluginRpcError) throw err;
          throw fail("unavailable", "Could not connect to the selected SSH server");
        }
        dialRecord.dialDone = true;
        this.#clearStopRetryTimer(dialRecord);

        if (rejectedUnsupported) {
          await this.#stopDialTunnel(dialRecord, { afterDialReturn: true });
          throw fail("unsupported", "This SSH server does not support multiplexed command execution");
        }
        if (this.closed || this.isLocked() || dialRecord.timedOut || dialController.signal.aborted || dialRecord.stopRequested) {
          await this.#stopDialTunnel(dialRecord, { afterDialReturn: true });
          throw this.#dialAbortError(dialRecord);
        }
        if (!result?.success || !liveConn) {
          await this.#stopDialTunnel(dialRecord, { afterDialReturn: true });
          if (result?.cancelled) {
            throw fail("cancelled", "SSH connection was cancelled");
          }
          if (this.#isConnectTimeoutError(result?.error)) {
            throw fail("deadlineExceeded", "SSH connection timed out");
          }
          throw fail("unavailable", "Could not connect to the selected SSH server");
        }

        const entry = {
          key,
          runtimeId,
          pluginId,
          hostId,
          tunnelId,
          sender,
          conn: liveConn,
          closed: false,
          activeCount: 0,
          idleTimer: null,
        };
        const onConnDead = () => {
          void this.#closeEntry(entry);
        };
        liveConn.once?.("close", onConnDead);
        liveConn.once?.("end", onConnDead);
        liveConn.once?.("error", onConnDead);

        if (this.closed || this.isLocked() || dialRecord.timedOut || dialController.signal.aborted || dialRecord.stopRequested) {
          await this.#closeEntry(entry);
          throw this.#dialAbortError(dialRecord);
        }

        // Publish and mark settled synchronously before resolving so a waiter
        // abort in the settlement microtask cannot tear down the pooled entry.
        dialRecord.settled = true;
        if (dialRecord.envelopeTimer) {
          clearTimeout(dialRecord.envelopeTimer);
          dialRecord.envelopeTimer = null;
        }
        if (this.pendingDials.get(key) === dialRecord) {
          this.pendingDials.delete(key);
        }
        this.connections.set(key, entry);
        this.#touchIdleTimer(entry);
        return entry;
      } finally {
        dialRecord.settled = true;
        dialRecord.dialDone = true;
        this.#clearStopRetryTimer(dialRecord);
        if (dialRecord.envelopeTimer) {
          clearTimeout(dialRecord.envelopeTimer);
          dialRecord.envelopeTimer = null;
        }
        if (this.pendingDials.get(key) === dialRecord) {
          this.pendingDials.delete(key);
        }
      }
    })();

    dialRecord.promise = dialPromise;
    dialPromise.catch(() => {});
    return attachWaiter(dialRecord);
  }

  /**
   * Acquire a borrowed reference to a pooled authenticated SSH2 connection for
   * `(runtimeId, hostId)` so SFTP or other subsystems share the same transport
   * and teardown guarantees. Caller MUST invoke `release()` in a `finally` block.
   */
  async acquireConnection({ runtimeId, pluginId, hostId, prepareConnection, signal, assertActive }) {
    if (this.closed || this.isLocked()) {
      throw fail("unavailable", "Host SSH connection is unavailable");
    }
    const runtimeInflight = [...this.activeExecs].filter((item) => item.runtimeId === runtimeId).length;
    if (runtimeInflight >= this.maxConcurrentPerRuntime || this.activeExecs.size >= this.maxConcurrentTotal) {
      throw fail("resourceExhausted", "Too many concurrent SSH operations");
    }
    const controller = new AbortController();
    const lease = { controller, runtimeId, pluginId, hostId };
    this.activeExecs.add(lease);
    let entry = null;
    let acquired = false;
    const onCallerAbort = () => {
      controller.abort(signal?.reason ?? fail("cancelled", "SSH operation was cancelled"));
      if (entry && acquired && this.#isDeadlineAbort(controller.signal)) {
        void this.#closeEntry(entry);
      }
    };
    if (signal?.aborted) {
      this.activeExecs.delete(lease);
      throw this.#callerAbortError(signal, "SSH operation was cancelled");
    }
    signal?.addEventListener("abort", onCallerAbort, { once: true });
    try {
      await assertActive?.();
      controller.signal.throwIfAborted();
      entry = await this.#dialEntry({
        runtimeId,
        pluginId,
        hostId,
        prepareConnection,
        signal: controller.signal,
      });
      await assertActive?.();
      controller.signal.throwIfAborted();
      if (!this.#isEntryHealthy(entry)) {
        void this.#closeEntry(entry);
        throw fail("unavailable", "Host SSH connection closed before acquisition");
      }
      entry.activeCount += 1;
      acquired = true;
      if (entry.idleTimer) {
        clearTimeout(entry.idleTimer);
        entry.idleTimer = null;
      }
      let released = false;
      return {
        conn: entry.conn,
        signal: controller.signal,
        invalidate: () => { void this.#closeEntry(entry); },
        release: () => {
          if (released) return;
          released = true;
          signal?.removeEventListener("abort", onCallerAbort);
          this.activeExecs.delete(lease);
          entry.activeCount = Math.max(0, entry.activeCount - 1);
          if (entry.activeCount === 0 && !entry.closed) {
            this.#touchIdleTimer(entry);
          }
        },
      };
    } catch (error) {
      signal?.removeEventListener("abort", onCallerAbort);
      this.activeExecs.delete(lease);
      if (entry && acquired) {
        entry.activeCount = Math.max(0, entry.activeCount - 1);
        if (entry.activeCount === 0 && !entry.closed) {
          this.#touchIdleTimer(entry);
        }
      }
      throw error;
    }
  }

  async exec({
    runtimeId,
    pluginId,
    hostId,
    command,
    timeoutMs,
    maxOutputBytes,
    prepareConnection,
    signal,
    assertActive,
  }) {
    if (this.closed || this.isLocked()) {
      throw fail("unavailable", "Host SSH execution is unavailable");
    }
    const runtimeInflight = [...this.activeExecs].filter((item) => item.runtimeId === runtimeId).length;
    if (runtimeInflight >= this.maxConcurrentPerRuntime || this.activeExecs.size >= this.maxConcurrentTotal) {
      throw fail("resourceExhausted", "Too many concurrent SSH commands");
    }

    const controller = new AbortController();
    const lease = { controller, runtimeId, pluginId, hostId };
    this.activeExecs.add(lease);
    const onCallerAbort = () => controller.abort(signal?.reason ?? fail("cancelled", "SSH command was cancelled"));
    if (signal?.aborted) {
      this.activeExecs.delete(lease);
      throw this.#callerAbortError(signal, "SSH command was cancelled");
    }
    signal?.addEventListener("abort", onCallerAbort, { once: true });

    const startedAt = this.clock();
    let entry = null;
    let acquired = false;
    try {
      await assertActive?.();
      controller.signal.throwIfAborted();

      entry = await this.#dialEntry({
        runtimeId,
        pluginId,
        hostId,
        prepareConnection,
        signal: controller.signal,
      });

      await assertActive?.();
      controller.signal.throwIfAborted();
      if (!this.#isEntryHealthy(entry)) {
        void this.#closeEntry(entry);
        throw fail("unavailable", "Host SSH connection closed before execution");
      }

      entry.activeCount += 1;
      acquired = true;
      if (entry.idleTimer) {
        clearTimeout(entry.idleTimer);
        entry.idleTimer = null;
      }

      const execStartAt = this.clock();
      const pingPromise = typeof this.measurePing === "function"
        ? Promise.resolve(this.measurePing(entry.conn, Math.min(timeoutMs, 3000))).catch(() => null)
        : Promise.resolve(null);

      let execResult;
      try {
        execResult = await this.execCommand(entry.conn, command, {
          openingTimeoutMs: Math.min(timeoutMs, 10_000),
          runTimeoutMs: timeoutMs,
          maxOutputBytes,
          signal: controller.signal,
          // Leave transport teardown to this plugin transport so a healthy
          // user cancel preserves the pool while open-timeout/deadline evicts.
          invalidateTransportOnAbort: false,
        });
      } catch (err) {
        const isDeadlineAbort = this.#isDeadlineAbort(controller.signal);
        if (
          !this.#isEntryHealthy(entry)
          || err?.code === "ECONNRESET"
          || err?.code === "EPIPE"
          || err?.code === "SSH_EXEC_OPEN_TIMEOUT"
          || err?.code === "SSH_EXEC_OPEN_PENDING"
          || isDeadlineAbort
        ) {
          void this.#closeEntry(entry);
        }
        if (err instanceof PluginRpcError) throw err;
        if (err?.code === "SSH_EXEC_OUTPUT_LIMIT") {
          throw fail("resourceExhausted", "SSH command output exceeded the configured byte limit");
        }
        if (controller.signal.aborted) {
          throw this.#callerAbortError(controller.signal, "SSH command was cancelled");
        }
        if (/timed out/i.test(String(err?.message ?? ""))) {
          throw fail("deadlineExceeded", "SSH command timed out");
        }
        throw fail("unavailable", "SSH command execution failed");
      }

      const latencyMs = await pingPromise;
      const finishedAt = this.clock();
      const durationMs = Math.max(0, Math.round(finishedAt - startedAt));
      const responseLatencyMs = Math.max(0, Math.round(finishedAt - execStartAt));
      const resolvedExitCode = typeof execResult?.exitCode === "number"
        ? execResult.exitCode
        : (typeof execResult?.code === "number" ? execResult.code : null);

      return {
        stdout: typeof execResult?.stdout === "string" ? execResult.stdout : "",
        stderr: typeof execResult?.stderr === "string" ? execResult.stderr : "",
        exitCode: resolvedExitCode,
        truncated: execResult?.truncated === true,
        durationMs,
        latencyMs: typeof latencyMs === "number" && Number.isFinite(latencyMs) ? Math.max(0, Math.round(latencyMs)) : null,
        responseLatencyMs,
      };
    } finally {
      signal?.removeEventListener("abort", onCallerAbort);
      this.activeExecs.delete(lease);
      if (entry && acquired) {
        entry.activeCount = Math.max(0, entry.activeCount - 1);
        if (entry.activeCount === 0 && !entry.closed) {
          this.#touchIdleTimer(entry);
        }
      }
    }
  }

  releaseHost(pluginId, hostId) {
    for (const dial of [...this.pendingDials.values()]) {
      if (dial.pluginId === pluginId && dial.hostId === hostId) {
        this.#cancelPendingDial(dial, fail("permissionDenied", "Host binding was revoked"));
      }
    }
    for (const lease of [...this.activeExecs]) {
      if (lease.pluginId === pluginId && lease.hostId === hostId) {
        lease.controller.abort(fail("permissionDenied", "Host binding was revoked"));
      }
    }
    for (const entry of [...this.connections.values()]) {
      if (entry.pluginId === pluginId && entry.hostId === hostId) {
        void this.#closeEntry(entry);
      }
    }
  }

  releaseRuntime(runtimeId) {
    for (const dial of [...this.pendingDials.values()]) {
      if (dial.runtimeId === runtimeId) {
        this.#cancelPendingDial(dial, fail("cancelled", "Plugin runtime stopped"));
      }
    }
    for (const lease of [...this.activeExecs]) {
      if (lease.runtimeId === runtimeId) {
        lease.controller.abort(fail("cancelled", "Plugin runtime stopped"));
      }
    }
    for (const entry of [...this.connections.values()]) {
      if (entry.runtimeId === runtimeId) {
        void this.#closeEntry(entry);
      }
    }
  }

  releasePlugin(pluginId) {
    for (const dial of [...this.pendingDials.values()]) {
      if (dial.pluginId === pluginId) {
        this.#cancelPendingDial(dial, fail("permissionDenied", "Plugin SSH execution permission revoked or disabled"));
      }
    }
    for (const lease of [...this.activeExecs]) {
      if (lease.pluginId === pluginId) {
        lease.controller.abort(fail("permissionDenied", "Plugin SSH execution permission revoked or disabled"));
      }
    }
    for (const entry of [...this.connections.values()]) {
      if (entry.pluginId === pluginId) {
        void this.#closeEntry(entry);
      }
    }
  }

  closeAll(reason = "Host SSH execution unavailable") {
    for (const dial of [...this.pendingDials.values()]) {
      this.#cancelPendingDial(dial, fail("unavailable", reason));
    }
    for (const lease of [...this.activeExecs]) {
      lease.controller.abort(fail("unavailable", reason));
    }
    for (const entry of [...this.connections.values()]) {
      void this.#closeEntry(entry);
    }
  }

  shutdown() {
    this.closed = true;
    try { this.unsubscribeLock?.(); } catch { /* ignore */ }
    this.unsubscribeLock = null;
    this.closeAll("Plugin host shutting down");
  }
}

module.exports = {
  PluginHostSshExecTransport,
  DEFAULT_IDLE_TTL_MS,
  DEFAULT_MAX_CONCURRENT_PER_RUNTIME,
  DEFAULT_MAX_CONCURRENT_TOTAL,
  DEFAULT_PLUGIN_SSH_TCP_CONNECT_TIMEOUT_MS,
  DEFAULT_PLUGIN_SSH_AUTH_READY_TIMEOUT_MS,
  DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS,
};
