"use strict";

const net = require("node:net");
const dgram = require("node:dgram");
const dns = require("node:dns");
const { EventEmitter } = require("node:events");
const { parseOvpnConfig } = require("../../../domain/ovpnParser.shared.cjs");
const { OPCODES, OVPN_PING_PAYLOAD, isOvpnPingPacket } = require("./ovpnCrypto.cjs");
const { OvpnControlChannel } = require("./ovpnControlChannel.cjs");
const { LwipTunStack } = require("./lwipStack.cjs");

const DEFAULT_CONNECT_TIMEOUT_MS = 20000;

/**
 * Self-contained userspace OpenVPN client (TCP & UDP, rootless, zero OS route changes).
 * All traffic dialed via `dialTcp()` passes through lwIP WASM TUN -> OpenVPN data channel.
 */
class OpenVpnClient extends EventEmitter {
  /**
   * @param {{
   *   ovpnContent: string,
   *   username?: string,
   *   password?: string,
   *   privateKeyPassphrase?: string,
   *   dnsServers?: string[],
   *   connectTimeoutMs?: number,
   * }} config
   */
  constructor(config) {
    super();
    this.rawConfig = config;
    this.parsed = parseOvpnConfig(config.ovpnContent);
    this.connectTimeoutMs =
      Number.isFinite(config.connectTimeoutMs) && config.connectTimeoutMs > 0
        ? Number(config.connectTimeoutMs)
        : DEFAULT_CONNECT_TIMEOUT_MS;

    this.state = "disconnected";
    this.assignedIp = null;
    this.remoteEndpoint = null;
    this.cipher = null;
    this.dnsServers = [];
    this.connectedAt = null;
    this.bytesIn = 0;
    this.bytesOut = 0;
    this.lastRxAt = 0;
    this.lastError = null;

    this.tcpSocket = null;
    this.tcpRxBuffer = Buffer.alloc(0);
    this.udpSocket = null;
    this.udpRemote = null;
    this.controlChannel = null;
    this.dataCiphersByKeyId = new Map();
    this.activeTxKeyId = 0;
    this.stack = null;
    this.pingTimer = null;
    this.watchdogTimer = null;
    this._abortPendingConnect = null;
    this.closed = false;
  }

  async connect() {
    if (this.closed) {
      throw new Error("OpenVPN client has been closed");
    }
    if (this.parsed.errors.length > 0) {
      throw new Error(this.parsed.errors[0]);
    }
    if (this.parsed.externalFiles.length > 0) {
      const missing = this.parsed.externalFiles.map((f) => f.filePath).join(", ");
      throw new Error(`OpenVPN config references un-inlined files: ${missing}`);
    }

    this.state = "connecting";
    this.emit("status", this.getSnapshot());

    let lastErr = null;
    for (const remote of this.parsed.remotes) {
      if (this.closed) {
        throw new Error("OpenVPN connection cancelled");
      }
      let candidates;
      try {
        candidates = await this._resolveRemoteCandidates(remote);
      } catch (err) {
        lastErr = err instanceof Error ? err : new Error(String(err));
        continue;
      }
      const perAttemptTimeoutMs =
        candidates.length > 1
          ? Math.min(this.connectTimeoutMs, Math.max(2500, Math.floor(this.connectTimeoutMs / candidates.length)))
          : this.connectTimeoutMs;
      for (const candidate of candidates) {
        if (this.closed) {
          throw new Error("OpenVPN connection cancelled");
        }
        try {
          await this._connectToRemote(candidate, perAttemptTimeoutMs);
          return this.getSnapshot();
        } catch (err) {
          lastErr = err instanceof Error ? err : new Error(String(err));
          this._cleanupTransportOnly();
        }
      }
    }

    this.state = "error";
    this.lastError = lastErr?.message || "Failed to connect to OpenVPN server";
    this.emit("status", this.getSnapshot());
    throw lastErr || new Error("Failed to connect to OpenVPN server");
  }

  async _resolveRemoteCandidates(remote) {
    const rawHost = String(remote.host || "").replace(/^\[|\]$/g, "");
    const endpointStr = `${remote.proto.toUpperCase()} ${remote.host}:${remote.port}`;
    const literalFamily = net.isIP(rawHost);
    if (literalFamily === 4 || literalFamily === 6) {
      if (remote.family && remote.family !== literalFamily) {
        throw new Error(`OpenVPN remote ${endpointStr} is IPv${literalFamily} but profile requires IPv${remote.family}`);
      }
      return [{ ...remote, resolvedHost: rawHost, resolvedFamily: literalFamily }];
    }
    if (remote.proto === "tcp") {
      // Node's net.connect handles dual-stack DNS resolution (and explicit family constraint).
      return [{ ...remote, resolvedHost: rawHost, resolvedFamily: remote.family || null }];
    }
    const lookupOpts = {
      all: true,
      ...(remote.family === 4 || remote.family === 6 ? { family: remote.family } : {}),
    };
    const records = await dns.promises.lookup(rawHost, lookupOpts);
    const seen = new Set();
    const out = [];
    for (const rec of Array.isArray(records) ? records : []) {
      if (!rec?.address || seen.has(rec.address)) continue;
      seen.add(rec.address);
      out.push({
        ...remote,
        resolvedHost: rec.address,
        resolvedFamily: rec.family === 6 ? 6 : 4,
      });
    }
    if (out.length === 0) {
      throw new Error(`OpenVPN DNS lookup failed (${endpointStr}): no address`);
    }
    return out;
  }

  _connectToRemote(remote, attemptTimeoutMs = this.connectTimeoutMs) {
    const endpointStr = `${remote.proto.toUpperCase()} ${remote.host}:${remote.port}`;
    this.remoteEndpoint = endpointStr;

    return new Promise((resolve, reject) => {
      let settled = false;
      const fail = (err) => {
        if (settled) return;
        settled = true;
        this._abortPendingConnect = null;
        clearTimeout(timer);
        reject(err instanceof Error ? err : new Error(String(err)));
      };
      const succeed = () => {
        if (settled) return;
        settled = true;
        this._abortPendingConnect = null;
        clearTimeout(timer);
        resolve();
      };
      this._abortPendingConnect = () => {
        fail(new Error("OpenVPN connection cancelled"));
      };

      const timer = setTimeout(() => {
        fail(new Error(`OpenVPN handshake timed out (${endpointStr})`));
      }, attemptTimeoutMs);
      timer.unref?.();

      const startControlChannel = () => {
        if (settled || this.closed) return;
        const cc = new OvpnControlChannel({
          parsedConfig: this.parsed,
          proto: remote.proto,
          username: this.rawConfig.username,
          password: this.rawConfig.password,
          privateKeyPassphrase: this.rawConfig.privateKeyPassphrase,
          sendRawPacket: (pkt) => this._sendRawWirePacket(pkt),
        });
        this.controlChannel = cc;

        cc.on("ready", (info) => {
          if (this.closed) return;
          this.assignedIp = info.assignedIp;
          this.cipher = info.cipher;
          this.dnsServers = [
            ...(Array.isArray(this.rawConfig.dnsServers) ? this.rawConfig.dnsServers : []),
            ...(info.dnsServers || []),
          ];
          this.activeTxKeyId = info.keyId;
          this.dataCiphersByKeyId.set(info.keyId, info.dataCipher);

          try {
            this.stack = new LwipTunStack({
              ip: this.assignedIp,
              mtu: info.tunMtu,
              onPacket: (ipPkt) => this._sendDataPacket(ipPkt),
            });
          } catch (err) {
            fail(err);
            return;
          }

          this.state = "connected";
          this.connectedAt = Date.now();
          this.lastRxAt = Date.now();
          this.lastError = null;
          this._startKeepalive(info.ping, info.pingRestart);
          this.emit("status", this.getSnapshot());
          succeed();
        });

        cc.on("rekey", ({ keyId, dataCipher }) => {
          if (this.closed) return;
          this.dataCiphersByKeyId.set(keyId, dataCipher);
          this.activeTxKeyId = keyId;
          // Retain the previous key briefly for in-flight packets, drop older ones
          if (this.dataCiphersByKeyId.size > 2) {
            for (const oldKey of this.dataCiphersByKeyId.keys()) {
              if (oldKey !== keyId && this.dataCiphersByKeyId.size > 2) {
                this.dataCiphersByKeyId.delete(oldKey);
              }
            }
          }
        });

        cc.on("error", (err) => {
          if (!settled) {
            fail(err);
          } else if (!this.closed) {
            this._handleRuntimeDisconnect(err);
          }
        });

        cc.start();
      };

      if (remote.proto === "tcp") {
        const rawHost = remote.resolvedHost || String(remote.host || "").replace(/^\[|\]$/g, "");
        const family = remote.resolvedFamily || remote.family || null;
        const sock = net.connect({
          host: rawHost,
          port: remote.port,
          ...(family === 4 || family === 6 ? { family } : { autoSelectFamily: true }),
        });
        sock.setNoDelay(true);
        sock.setKeepAlive(true, 15000);
        this.tcpSocket = sock;
        this.tcpRxBuffer = Buffer.alloc(0);

        sock.once("connect", () => {
          startControlChannel();
        });

        sock.on("data", (chunk) => {
          this._onTcpData(chunk);
        });

        sock.on("error", (err) => {
          if (!settled) fail(new Error(`OpenVPN TCP error (${endpointStr}): ${err.message}`));
          else this._handleRuntimeDisconnect(err);
        });

        sock.on("close", () => {
          if (!settled) fail(new Error(`OpenVPN server closed TCP connection (${endpointStr})`));
          else if (!this.closed) this._handleRuntimeDisconnect(new Error("OpenVPN server closed connection"));
        });
      } else {
        // UDP transport: candidate address and family were resolved in _resolveRemoteCandidates
        const resolvedHost = remote.resolvedHost || String(remote.host || "").replace(/^\[|\]$/g, "");
        const family = remote.resolvedFamily || (net.isIP(resolvedHost) === 6 ? 6 : 4);
        const socketType = family === 6 ? "udp6" : "udp4";
        const udp = dgram.createSocket(socketType);
        this.udpSocket = udp;
        this.udpRemote = { host: resolvedHost, port: remote.port };

        udp.on("message", (msg) => {
          this._onRawWirePacket(msg);
        });

        udp.on("error", (err) => {
          if (!settled) fail(new Error(`OpenVPN UDP error (${endpointStr}): ${err.message}`));
          else this._handleRuntimeDisconnect(err);
        });

        udp.bind(0, () => {
          if (settled || this.closed) return;
          startControlChannel();
        });
      }
    });
  }

  _sendRawWirePacket(pkt) {
    if (this.closed || !pkt || pkt.length === 0) return;
    this.bytesOut += pkt.length;

    if (this.tcpSocket && !this.tcpSocket.destroyed) {
      const frame = Buffer.allocUnsafe(2 + pkt.length);
      frame.writeUInt16BE(pkt.length, 0);
      pkt.copy(frame, 2);
      this.tcpSocket.write(frame);
    } else if (this.udpSocket && this.udpRemote) {
      this.udpSocket.send(pkt, this.udpRemote.port, this.udpRemote.host, (err) => {
        if (err && !this.closed && err.code === "EINVAL") {
          this._handleRuntimeDisconnect(err);
        }
      });
    }
  }

  _onTcpData(chunk) {
    this.tcpRxBuffer = this.tcpRxBuffer.length === 0
      ? Buffer.from(chunk)
      : Buffer.concat([this.tcpRxBuffer, chunk]);

    while (this.tcpRxBuffer.length >= 2) {
      const frameLen = this.tcpRxBuffer.readUInt16BE(0);
      if (frameLen === 0) {
        this.tcpRxBuffer = this.tcpRxBuffer.subarray(2);
        continue;
      }
      if (this.tcpRxBuffer.length < 2 + frameLen) break;
      const packet = Buffer.from(this.tcpRxBuffer.subarray(2, 2 + frameLen));
      this.tcpRxBuffer = this.tcpRxBuffer.subarray(2 + frameLen);
      this._onRawWirePacket(packet);
    }
  }

  _onRawWirePacket(packet) {
    if (this.closed || !packet || packet.length < 1) return;
    this.bytesIn += packet.length;
    this.lastRxAt = Date.now();

    const opcode = packet[0] >> 3;
    const keyId = packet[0] & 0x07;

    if (opcode === OPCODES.P_DATA_V1 || opcode === OPCODES.P_DATA_V2) {
      const cipher =
        this.dataCiphersByKeyId.get(keyId) ||
        this.dataCiphersByKeyId.get(this.activeTxKeyId);
      if (!cipher) return;

      let plain;
      try {
        plain = cipher.decrypt(packet);
      } catch {
        // Drop malformed/replayed/old-key data packets
        return;
      }

      if (isOvpnPingPacket(plain)) {
        return;
      }

      if (this.stack && plain.length >= 20 && (plain[0] >> 4) === 4) {
        this.stack.injectPacket(plain);
      }
      return;
    }

    if (this.controlChannel) {
      this.controlChannel.handlePacket(packet);
    }
  }

  _sendDataPacket(payload) {
    if (this.closed || this.state !== "connected") return;
    const cipher = this.dataCiphersByKeyId.get(this.activeTxKeyId);
    if (!cipher) return;
    try {
      const wirePkt = cipher.encrypt(payload);
      this._sendRawWirePacket(wirePkt);
    } catch (err) {
      if (err?.code === "OVPN_PACKET_ID_EXHAUSTED") {
        this._handleRuntimeDisconnect(err);
      }
      // Ignore transient encryption errors during teardown
    }
  }

  _startKeepalive(pingSec, pingRestartSec) {
    if (this.pingTimer) {
      clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
    if (this.watchdogTimer) {
      clearInterval(this.watchdogTimer);
      this.watchdogTimer = null;
    }

    const effectivePing = pingSec > 0 ? pingSec : 15;
    this.pingTimer = setInterval(() => {
      if (this.closed || this.state !== "connected") return;
      this._sendDataPacket(OVPN_PING_PAYLOAD);
    }, effectivePing * 1000);
    this.pingTimer.unref?.();

    if (pingRestartSec > 0) {
      const timeoutMs = pingRestartSec * 1000;
      this.watchdogTimer = setInterval(() => {
        if (this.closed || this.state !== "connected") return;
        if (Date.now() - this.lastRxAt > timeoutMs) {
          this._handleRuntimeDisconnect(new Error("OpenVPN keepalive timeout (peer stopped responding)"));
        }
      }, Math.min(5000, Math.max(1000, Math.floor(timeoutMs / 4))));
      this.watchdogTimer.unref?.();
    }
  }

  /**
   * Dial an outbound TCP stream through the live OpenVPN tunnel.
   * @param {string} targetHost hostname or IPv4
   * @param {number} targetPort
   * @param {{ timeoutMs?: number }} [options]
   * @returns {Promise<import('node:stream').Duplex>}
   */
  async dialTcp(targetHost, targetPort, options = {}) {
    if (this.closed || this.state !== "connected" || !this.stack) {
      throw new Error("OpenVPN tunnel is not connected");
    }
    const targetIp = await this.stack.resolveHost(targetHost, this.dnsServers, {
      timeoutMs: options.timeoutMs,
    });
    return this.stack.connectTcp(targetIp, targetPort, options);
  }

  getSnapshot() {
    return {
      state: this.state,
      assignedIp: this.assignedIp || undefined,
      remoteEndpoint: this.remoteEndpoint || undefined,
      cipher: this.cipher || undefined,
      bytesIn: this.bytesIn,
      bytesOut: this.bytesOut,
      connectedAt: this.connectedAt || undefined,
      ...(this.lastError ? { error: this.lastError } : {}),
    };
  }

  _handleRuntimeDisconnect(err) {
    if (this.closed) return;
    this.lastError = err?.message || "OpenVPN tunnel disconnected";
    this.state = "error";
    this._cleanupAll();
    this.emit("status", this.getSnapshot());
    this.emit("error", err instanceof Error ? err : new Error(this.lastError));
    this.emit("close");
  }

  _cleanupTransportOnly() {
    if (this.controlChannel) {
      this.controlChannel.removeAllListeners();
      this.controlChannel.close();
      this.controlChannel = null;
    }
    if (this.tcpSocket) {
      try {
        this.tcpSocket.removeAllListeners();
        this.tcpSocket.destroy();
      } catch {
        // Ignore
      }
      this.tcpSocket = null;
    }
    if (this.udpSocket) {
      try {
        this.udpSocket.removeAllListeners();
        this.udpSocket.close();
      } catch {
        // Ignore
      }
      this.udpSocket = null;
    }
    this.tcpRxBuffer = Buffer.alloc(0);
    this.dataCiphersByKeyId.clear();
  }

  _cleanupAll() {
    this.closed = true;
    const abortPending = this._abortPendingConnect;
    this._abortPendingConnect = null;
    if (this.pingTimer) {
      clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
    if (this.watchdogTimer) {
      clearInterval(this.watchdogTimer);
      this.watchdogTimer = null;
    }
    if (this.stack) {
      this.stack.close();
      this.stack = null;
    }
    this._cleanupTransportOnly();
    abortPending?.();
  }

  disconnect() {
    if (this.closed) return;
    this.state = "disconnected";
    this.lastError = null;
    this._cleanupAll();
    this.emit("status", this.getSnapshot());
    this.emit("close");
  }
}

module.exports = {
  OpenVpnClient,
};
