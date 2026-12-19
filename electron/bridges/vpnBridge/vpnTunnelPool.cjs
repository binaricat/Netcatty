"use strict";

const crypto = require("node:crypto");
const net = require("node:net");
const { EventEmitter } = require("node:events");
const { OpenVpnClient } = require("./ovpnClient.cjs");
const { createRoutedSocket } = require("../proxyUtils.cjs");

const DEFAULT_IDLE_TIMEOUT_SEC = 300;

/**
 * Compute a stable non-secret SHA-256 fingerprint of a resolved VPN runtime config.
 * Used both for tunnel recycling on profile edits and for SSH pool transport isolation.
 * @param {object | null | undefined} vpnConfig
 * @returns {string}
 */
function fingerprintVpnConfig(vpnConfig) {
  if (!vpnConfig || typeof vpnConfig !== "object") return "-";
  const profileId = String(vpnConfig.profileId || "");
  const protocol = String(vpnConfig.protocol || "");
  const ovpnContent = String(vpnConfig.ovpnContent || "");
  if (!profileId && !ovpnContent) return "-";
  const h = crypto.createHash("sha256");
  h.update(
    JSON.stringify({
      profileId,
      protocol,
      ovpnContent,
      username: vpnConfig.username || "",
      password: vpnConfig.password || "",
      privateKeyPassphrase: vpnConfig.privateKeyPassphrase || "",
      dnsServers: Array.isArray(vpnConfig.dnsServers) ? vpnConfig.dnsServers : [],
    }),
  );
  return h.digest("hex");
}

/**
 * Ref-counted userspace VPN tunnel pool.
 * Lazily opens one tunnel per VPN profile, shares it across SSH/SFTP/PF/RDP/VNC
 * sessions, parks it for `idleTimeoutSec` after the last session closes, and tears
 * down cleanly on explicit disconnect or app quit.
 */
class VpnTunnelPool extends EventEmitter {
  /**
   * @param {{ clientFactory?: (config: object) => OpenVpnClient }} [options]
   */
  constructor(options = {}) {
    super();
    this.clientFactory = options.clientFactory || ((cfg) => new OpenVpnClient(cfg));
    this.entries = new Map(); // profileId -> TunnelEntry
    this.activeTests = new Map(); // testId -> OpenVpnClient
    this.activeRelays = new Map(); // relayId -> { server, sockets }
  }

  _buildStatus(profileId, entry) {
    if (!entry) {
      return {
        profileId,
        state: "disconnected",
        activeSessions: 0,
        pinned: false,
        bytesIn: 0,
        bytesOut: 0,
      };
    }
    const snap = entry.client ? entry.client.getSnapshot() : {
      state: entry.state || "disconnected",
      bytesIn: 0,
      bytesOut: 0,
      ...(entry.lastError ? { error: entry.lastError } : {}),
    };
    return {
      profileId,
      state: snap.state,
      ...(snap.assignedIp ? { assignedIp: snap.assignedIp } : {}),
      ...(snap.remoteEndpoint ? { remoteEndpoint: snap.remoteEndpoint } : {}),
      ...(snap.cipher ? { cipher: snap.cipher } : {}),
      activeSessions: entry.activeSessions,
      pinned: entry.pinned,
      bytesIn: snap.bytesIn || 0,
      bytesOut: snap.bytesOut || 0,
      ...(snap.connectedAt ? { connectedAt: snap.connectedAt } : {}),
      ...(snap.error ? { error: snap.error } : {}),
    };
  }

  _emitStatus(profileId, entry) {
    this.emit("status", this._buildStatus(profileId, entry));
  }

  _clearIdleTimer(entry) {
    if (entry?.idleTimer) {
      clearTimeout(entry.idleTimer);
      entry.idleTimer = null;
    }
  }

  _clearStatsTimer(entry) {
    if (entry?.statsTimer) {
      clearInterval(entry.statsTimer);
      entry.statsTimer = null;
    }
  }

  _startStatsTimer(profileId, entry) {
    this._clearStatsTimer(entry);
    entry.lastEmittedBytesIn = entry.client?.bytesIn || 0;
    entry.lastEmittedBytesOut = entry.client?.bytesOut || 0;
    entry.statsTimer = setInterval(() => {
      if (this.entries.get(profileId) !== entry || !entry.client || entry.client.closed) {
        this._clearStatsTimer(entry);
        return;
      }
      const bIn = entry.client.bytesIn || 0;
      const bOut = entry.client.bytesOut || 0;
      if (bIn !== entry.lastEmittedBytesIn || bOut !== entry.lastEmittedBytesOut) {
        entry.lastEmittedBytesIn = bIn;
        entry.lastEmittedBytesOut = bOut;
        this._emitStatus(profileId, entry);
      }
    }, 2000);
    entry.statsTimer.unref?.();
  }

  _scheduleIdleDisconnect(profileId, entry) {
    this._clearIdleTimer(entry);
    if (entry.activeSessions > 0 || entry.pinned) return;
    const ttlSec =
      typeof entry.idleTimeoutSec === "number" && Number.isFinite(entry.idleTimeoutSec) && entry.idleTimeoutSec >= 0
        ? entry.idleTimeoutSec
        : DEFAULT_IDLE_TIMEOUT_SEC;

    if (ttlSec === 0) {
      this._teardownEntry(profileId, entry, false);
      return;
    }

    entry.idleTimer = setTimeout(() => {
      entry.idleTimer = null;
      if (this.entries.get(profileId) !== entry) return;
      if (entry.activeSessions > 0 || entry.pinned) return;
      this._teardownEntry(profileId, entry, false);
    }, ttlSec * 1000);
    entry.idleTimer.unref?.();
  }

  _teardownEntry(profileId, entry, keepErrorState) {
    this._clearIdleTimer(entry);
    this._clearStatsTimer(entry);
    if (this.entries.get(profileId) === entry) {
      if (!keepErrorState) {
        this.entries.delete(profileId);
      }
    }
    const client = entry.client;
    entry.client = null;
    entry.pendingConnect = null;
    if (client) {
      client.removeAllListeners();
      try {
        client.disconnect();
      } catch {
        // Ignore
      }
    }
    if (!keepErrorState) {
      this._emitStatus(profileId, null);
    }
  }

  _validateConfig(vpnConfig) {
    if (!vpnConfig || typeof vpnConfig !== "object") {
      throw new Error("VPN configuration is missing");
    }
    if (vpnConfig.protocol && vpnConfig.protocol !== "openvpn") {
      throw new Error(`Unsupported VPN protocol: ${vpnConfig.protocol}`);
    }
    if (!vpnConfig.profileId) {
      throw new Error("VPN profileId is required");
    }
    if (!vpnConfig.ovpnContent || typeof vpnConfig.ovpnContent !== "string") {
      throw new Error("OpenVPN configuration content is empty");
    }
  }

  /**
   * Ensure a connected tunnel exists for `vpnConfig`, reusing any matching live
   * tunnel or joining an in-flight connect.
   * @param {object} vpnConfig
   * @param {{ pin?: boolean }} [opts]
   */
  async _ensureConnectedEntry(vpnConfig, opts = {}) {
    this._validateConfig(vpnConfig);
    const profileId = vpnConfig.profileId;
    const fingerprint = fingerprintVpnConfig(vpnConfig);
    const idleTimeoutSec =
      typeof vpnConfig.idleTimeoutSec === "number" && Number.isFinite(vpnConfig.idleTimeoutSec)
        ? vpnConfig.idleTimeoutSec
        : DEFAULT_IDLE_TIMEOUT_SEC;

    let entry = this.entries.get(profileId);

    // If profile config changed, tear down stale idle tunnel (or reject new leases while active)
    if (entry && entry.fingerprint !== fingerprint) {
      if (entry.activeSessions === 0 && !entry.pendingConnect) {
        this._teardownEntry(profileId, entry, false);
        entry = null;
      } else {
        throw new Error(
          "This VPN profile has an active tunnel using earlier settings. Disconnect the VPN profile before connecting with updated settings.",
        );
      }
    }

    // Replace dead/errored entry
    if (entry && (!entry.client || entry.client.closed || entry.client.state === "error" || entry.client.state === "disconnected")) {
      if (!entry.pendingConnect) {
        this._teardownEntry(profileId, entry, false);
        entry = null;
      }
    }

    if (!entry) {
      // Cancel any in-flight Test Connection for the same profile before dialing
      // a production tunnel so the test cannot evict it on non-duplicate-cn servers.
      this._cancelTestsForProfile(profileId);
      const client = this.clientFactory(vpnConfig);
      entry = {
        profileId,
        fingerprint,
        idleTimeoutSec,
        client,
        activeSessions: 0,
        pinned: Boolean(opts.pin),
        idleTimer: null,
        pendingConnect: null,
        state: "connecting",
        lastError: null,
      };
      this.entries.set(profileId, entry);

      client.on("status", () => {
        if (this.entries.get(profileId) !== entry) return;
        this._emitStatus(profileId, entry);
      });

      client.on("error", (err) => {
        if (this.entries.get(profileId) !== entry) return;
        entry.lastError = err?.message || "VPN connection error";
        entry.state = "error";
        entry.pinned = false;
        this._clearIdleTimer(entry);
        this._clearStatsTimer(entry);
        this._emitStatus(profileId, entry);
      });

      client.on("close", () => {
        if (this.entries.get(profileId) !== entry) return;
        this._clearIdleTimer(entry);
        this._clearStatsTimer(entry);
        if (entry.state !== "error") {
          this.entries.delete(profileId);
          this._emitStatus(profileId, null);
        }
      });

      entry.pendingConnect = client
        .connect()
        .then(() => {
          entry.pendingConnect = null;
          if (this.entries.get(profileId) !== entry) {
            try {
              client.disconnect();
            } catch {
              // Ignore
            }
            return entry;
          }
          entry.state = "connected";
          entry.lastError = null;
          this._startStatsTimer(profileId, entry);
          this._emitStatus(profileId, entry);
          return entry;
        })
        .catch((err) => {
          entry.pendingConnect = null;
          if (this.entries.get(profileId) !== entry) {
            throw err;
          }
          entry.state = "error";
          entry.lastError = err?.message || "Failed to connect to OpenVPN";
          entry.pinned = false;
          this._emitStatus(profileId, entry);
          throw err;
        });
    } else {
      entry.idleTimeoutSec = idleTimeoutSec;
      this._clearIdleTimer(entry);
      if (opts.pin) {
        entry.pinned = true;
      }
    }

    if (entry.pendingConnect) {
      await entry.pendingConnect;
    }

    if (!entry.client || entry.client.closed || entry.client.state !== "connected") {
      throw new Error(entry.lastError || "OpenVPN tunnel is not connected");
    }

    return entry;
  }

  /**
   * Acquire a ref-counted lease on a VPN tunnel. Call `lease.release()` when done.
   * @param {object} vpnConfig
   */
  async acquire(vpnConfig) {
    const entry = await this._ensureConnectedEntry(vpnConfig, { pin: false });
    entry.activeSessions += 1;
    this._clearIdleTimer(entry);
    this._emitStatus(entry.profileId, entry);

    let released = false;
    const release = () => {
      if (released) return;
      released = true;
      entry.activeSessions = Math.max(0, entry.activeSessions - 1);
      if (this.entries.get(entry.profileId) === entry) {
        this._emitStatus(entry.profileId, entry);
        this._scheduleIdleDisconnect(entry.profileId, entry);
      }
    };

    return {
      profileId: entry.profileId,
      fingerprint: entry.fingerprint,
      client: entry.client,
      dialTcp: (host, port, opts) => entry.client.dialTcp(host, port, opts),
      release,
    };
  }

  /**
   * Dial a TCP socket through the pooled VPN tunnel, automatically holding a
   * lease for the socket's lifetime and releasing it on close/error.
   * @param {object} vpnConfig
   * @param {string} targetHost
   * @param {number} targetPort
   * @param {{ timeoutMs?: number }} [options]
   */
  async dialTcp(vpnConfig, targetHost, targetPort, options = {}) {
    const lease = await this.acquire(vpnConfig);
    try {
      const socket = await lease.dialTcp(targetHost, targetPort, options);
      let cleaned = false;
      const onDone = () => {
        if (cleaned) return;
        cleaned = true;
        lease.release();
      };
      socket.once("close", onDone);
      socket.once("error", onDone);
      return socket;
    } catch (err) {
      lease.release();
      throw err;
    }
  }

  /**
   * Manually connect and pin a VPN profile (e.g., from Vault -> VPNs UI).
   * @param {object} vpnConfig
   */
  async connectProfile(vpnConfig) {
    const entry = await this._ensureConnectedEntry(vpnConfig, { pin: true });
    this._emitStatus(entry.profileId, entry);
    return this._buildStatus(entry.profileId, entry);
  }

  /**
   * Manually disconnect a VPN profile, tearing down its tunnel immediately.
   * @param {string} profileId
   */
  disconnectProfile(profileId) {
    const entry = this.entries.get(profileId);
    if (!entry) {
      const status = this._buildStatus(profileId, null);
      this.emit("status", status);
      return status;
    }
    entry.pinned = false;
    entry.activeSessions = 0;
    this._teardownEntry(profileId, entry, false);
    return this._buildStatus(profileId, null);
  }

  /**
   * Test connecting a VPN config without keeping it pinned (disconnects right after handshake).
   * If this profile already has a live tunnel, never open a duplicate connection
   * with the same client certificate (non-duplicate-cn servers would kick the active tunnel).
   * @param {object} vpnConfig
   */
  async testConnection(vpnConfig) {
    this._validateConfig(vpnConfig);
    const existing = this.entries.get(vpnConfig.profileId);
    if (existing) {
      if (existing.pendingConnect) {
        return {
          ok: false,
          latencyMs: 0,
          error: "This VPN profile is currently connecting. Wait for it to finish or disconnect before testing.",
        };
      }
      if (existing.client && !existing.client.closed && existing.client.state === "connected") {
        const fingerprint = fingerprintVpnConfig(vpnConfig);
        if (existing.fingerprint === fingerprint) {
          const snap = existing.client.getSnapshot();
          return {
            ok: true,
            latencyMs: 0,
            assignedIp: snap.assignedIp,
            remoteEndpoint: snap.remoteEndpoint,
            cipher: snap.cipher,
            alreadyConnected: true,
          };
        }
        return {
          ok: false,
          latencyMs: 0,
          error: "Disconnect this VPN profile before testing modified settings so your active tunnel is not interrupted.",
        };
      }
    }

    const testId =
      typeof vpnConfig.testId === "string" && vpnConfig.testId.trim()
        ? vpnConfig.testId.trim()
        : crypto.randomUUID();
    if (this.activeTests.has(testId)) {
      this.cancelTestConnection(testId);
    }
    this._cancelTestsForProfile(vpnConfig.profileId);
    const client = this.clientFactory({
      ...vpnConfig,
      connectTimeoutMs: vpnConfig.connectTimeoutMs || 15000,
    });
    const entry = { client, profileId: vpnConfig.profileId, canceled: false };
    this.activeTests.set(testId, entry);
    const startedAt = Date.now();
    try {
      const snapshot = await client.connect();
      if (entry.canceled) {
        return {
          ok: false,
          canceled: true,
          latencyMs: Date.now() - startedAt,
        };
      }
      return {
        ok: true,
        latencyMs: Date.now() - startedAt,
        assignedIp: snapshot.assignedIp,
        remoteEndpoint: snapshot.remoteEndpoint,
        cipher: snapshot.cipher,
      };
    } catch (err) {
      if (entry.canceled) {
        return {
          ok: false,
          canceled: true,
          latencyMs: Date.now() - startedAt,
        };
      }
      return {
        ok: false,
        latencyMs: Date.now() - startedAt,
        error: err?.message || String(err),
      };
    } finally {
      if (this.activeTests.get(testId) === entry) {
        this.activeTests.delete(testId);
      }
      try {
        client.disconnect();
      } catch {
        // Ignore
      }
    }
  }

  _cancelTestsForProfile(profileId) {
    if (!profileId) return false;
    let canceledAny = false;
    for (const [id, entry] of Array.from(this.activeTests.entries())) {
      if (entry.profileId !== profileId) continue;
      entry.canceled = true;
      this.activeTests.delete(id);
      canceledAny = true;
      try {
        entry.client.disconnect();
      } catch {
        // Ignore
      }
    }
    return canceledAny;
  }

  /**
   * Cancel an in-flight `testConnection` attempt (or all in-flight tests if omitted).
   * @param {string} [testId]
   * @returns {boolean}
   */
  cancelTestConnection(testId) {
    if (testId) {
      const entry = this.activeTests.get(testId);
      if (!entry) return false;
      entry.canceled = true;
      this.activeTests.delete(testId);
      try {
        entry.client.disconnect();
      } catch {
        // Ignore
      }
      return true;
    }
    let canceledAny = false;
    for (const [id, entry] of Array.from(this.activeTests.entries())) {
      entry.canceled = true;
      this.activeTests.delete(id);
      canceledAny = true;
      try {
        entry.client.disconnect();
      } catch {
        // Ignore
      }
    }
    return canceledAny;
  }

  /**
   * Return live status snapshots for all active/known VPN tunnels.
   */
  listStatuses() {
    const out = [];
    for (const [profileId, entry] of this.entries.entries()) {
      out.push(this._buildStatus(profileId, entry));
    }
    return out;
  }

  /**
   * Start a local loopback TCP relay (`127.0.0.1:0`) that forwards connections
   * through a pooled VPN tunnel (and optional proxy). Used by external OS
   * RDP/VNC clients that cannot dial the in-app userspace VPN directly.
   * @param {{ relayId?: string, vpnConfig: object, remoteHost: string, remotePort: number, proxy?: object }} options
   */
  async startTcpRelay(options = {}) {
    const { vpnConfig, remoteHost, remotePort, proxy } = options;
    this._validateConfig(vpnConfig);
    if (!remoteHost || !Number.isFinite(Number(remotePort)) || Number(remotePort) <= 0) {
      throw new Error("Valid remoteHost and remotePort are required for VPN relay");
    }
    const relayId =
      typeof options.relayId === "string" && options.relayId.trim()
        ? options.relayId.trim()
        : `vpn-relay-${crypto.randomUUID()}`;
    if (this.activeRelays.has(relayId)) {
      this.stopTcpRelay(relayId);
    }

    // Fail closed before spawning external clients if the VPN cannot connect.
    const lease = await this.acquire(vpnConfig);
    const sockets = new Set();
    const server = net.createServer((localSocket) => {
      sockets.add(localSocket);
      localSocket.pause();
      let remoteSocket = null;
      const cleanup = () => {
        sockets.delete(localSocket);
        if (remoteSocket) sockets.delete(remoteSocket);
        try {
          if (!localSocket.destroyed) localSocket.destroy();
        } catch {
          // Ignore
        }
        try {
          if (remoteSocket && !remoteSocket.destroyed) remoteSocket.destroy();
        } catch {
          // Ignore
        }
      };
      localSocket.once("error", cleanup);
      localSocket.once("close", cleanup);

      const dialPromise = proxy
        ? createRoutedSocket({
            vpnConfig,
            proxyConfig: proxy,
            targetHost: remoteHost,
            targetPort: Number(remotePort),
            timeoutMs: 20000,
          })
        : this.dialTcp(vpnConfig, remoteHost, Number(remotePort), { timeoutMs: 20000 });

      Promise.resolve(dialPromise)
        .then((sock) => {
          if (localSocket.destroyed) {
            try {
              sock.destroy();
            } catch {
              // Ignore
            }
            return;
          }
          remoteSocket = sock;
          sockets.add(remoteSocket);
          remoteSocket.once("error", cleanup);
          remoteSocket.once("close", cleanup);
          localSocket.pipe(remoteSocket);
          remoteSocket.pipe(localSocket);
          localSocket.resume();
        })
        .catch(() => {
          cleanup();
        });
    });

    try {
      await new Promise((resolve, reject) => {
        server.once("error", reject);
        server.listen(0, "127.0.0.1", () => {
          server.removeListener("error", reject);
          resolve();
        });
      });
    } catch (err) {
      lease.release();
      try {
        server.close();
      } catch {
        // Ignore
      }
      throw err;
    }

    const addr = server.address();
    const localPort = typeof addr === "object" && addr ? addr.port : 0;
    this.activeRelays.set(relayId, { server, sockets, lease });
    server.once("close", () => {
      const current = this.activeRelays.get(relayId);
      if (current?.server === server) {
        this.activeRelays.delete(relayId);
      }
      lease.release();
    });
    return { success: true, relayId, localPort };
  }

  /**
   * Stop an active loopback VPN TCP relay.
   * @param {string} relayId
   */
  stopTcpRelay(relayId) {
    const relay = this.activeRelays.get(relayId);
    if (!relay) return { ok: false };
    this.activeRelays.delete(relayId);
    for (const sock of Array.from(relay.sockets)) {
      try {
        sock.destroy();
      } catch {
        // Ignore
      }
    }
    relay.sockets.clear();
    try {
      relay.server.close();
    } catch {
      // Ignore
    }
    relay.lease?.release?.();
    return { ok: true };
  }

  /**
   * Disconnect all active VPN tunnels (called on app quit).
   */
  disconnectAll() {
    this.cancelTestConnection();
    for (const relayId of Array.from(this.activeRelays.keys())) {
      this.stopTcpRelay(relayId);
    }
    for (const [profileId, entry] of Array.from(this.entries.entries())) {
      entry.pinned = false;
      entry.activeSessions = 0;
      this._teardownEntry(profileId, entry, false);
    }
  }
}

const defaultVpnTunnelPool = new VpnTunnelPool();

module.exports = {
  VpnTunnelPool,
  defaultVpnTunnelPool,
  fingerprintVpnConfig,
};
