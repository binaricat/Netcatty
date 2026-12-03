"use strict";

const fs = require("node:fs");
const path = require("node:path");
const net = require("node:net");
const dns = require("node:dns");
const crypto = require("node:crypto");
const { Duplex } = require("node:stream");

const ERR_OK = 0;
const ERR_MEM = -1;

let cachedWasmModule = null;

function resolveTcpipWasmPath() {
  const entryPath = require.resolve("tcpip");
  return path.resolve(path.dirname(entryPath), "..", "tcpip.wasm");
}

function loadTcpipWasmModule() {
  if (cachedWasmModule) return cachedWasmModule;
  const wasmPath = resolveTcpipWasmPath();
  const wasmBytes = fs.readFileSync(wasmPath);
  cachedWasmModule = new WebAssembly.Module(wasmBytes);
  return cachedWasmModule;
}

function parseIpv4Bytes(ipStr) {
  const parts = String(ipStr || "").trim().split(".");
  if (parts.length !== 4) {
    throw new Error(`Invalid IPv4 address: ${ipStr}`);
  }
  const out = Buffer.allocUnsafe(4);
  for (let i = 0; i < 4; i += 1) {
    const n = Number(parts[i]);
    if (!Number.isInteger(n) || n < 0 || n > 255) {
      throw new Error(`Invalid IPv4 address: ${ipStr}`);
    }
    out[i] = n;
  }
  return out;
}

function formatIpv4Bytes(buf, offset = 0) {
  return `${buf[offset]}.${buf[offset + 1]}.${buf[offset + 2]}.${buf[offset + 3]}`;
}

/**
 * Parse a minimal IPv4 TCP header for RST / SYN correlation.
 * Returns null if not an IPv4 TCP packet.
 */
function inspectIpv4TcpPacket(pkt) {
  if (!pkt || pkt.length < 40) return null;
  const version = pkt[0] >> 4;
  if (version !== 4) return null;
  const ihl = (pkt[0] & 0x0f) * 4;
  if (ihl < 20 || pkt.length < ihl + 20) return null;
  if (pkt[9] !== 6) return null; // TCP
  return {
    srcIp: formatIpv4Bytes(pkt, 12),
    dstIp: formatIpv4Bytes(pkt, 16),
    srcPort: pkt.readUInt16BE(ihl),
    dstPort: pkt.readUInt16BE(ihl + 2),
    flags: pkt[ihl + 13],
  };
}

/**
 * Encode an RFC 1035 DNS A-record query packet.
 */
function encodeDnsQuery(txId, hostname) {
  const labels = String(hostname || "")
    .replace(/\.$/, "")
    .split(".")
    .filter(Boolean);
  let qnameLen = 1;
  for (const label of labels) {
    const bufLen = Buffer.byteLength(label, "utf8");
    if (bufLen > 63) throw new Error(`DNS label too long: ${label}`);
    qnameLen += 1 + bufLen;
  }
  const pkt = Buffer.alloc(12 + qnameLen + 4);
  pkt.writeUInt16BE(txId, 0);
  pkt.writeUInt16BE(0x0100, 2); // Standard query, Recursion Desired
  pkt.writeUInt16BE(1, 4); // QDCOUNT = 1
  let off = 12;
  for (const label of labels) {
    const b = Buffer.from(label, "utf8");
    pkt[off++] = b.length;
    b.copy(pkt, off);
    off += b.length;
  }
  pkt[off++] = 0; // root terminator
  pkt.writeUInt16BE(1, off); // QTYPE = A
  pkt.writeUInt16BE(1, off + 2); // QCLASS = IN
  return pkt;
}

/**
 * Decode IPv4 A records from an RFC 1035 DNS response packet.
 */
function decodeDnsAResponse(buf, expectedTxId) {
  if (!buf || buf.length < 12) return null;
  const txId = buf.readUInt16BE(0);
  if (txId !== expectedTxId) return null;
  const flags = buf.readUInt16BE(2);
  const rcode = flags & 0x0f;
  if (rcode !== 0) return [];
  const qdCount = buf.readUInt16BE(4);
  const anCount = buf.readUInt16BE(6);

  const skipName = (start) => {
    let off = start;
    let jumps = 0;
    while (off < buf.length && jumps < 64) {
      const len = buf[off];
      if (len === 0) return off + 1;
      if ((len & 0xc0) === 0xc0) {
        return off + 2;
      }
      off += 1 + len;
      jumps += 1;
    }
    return buf.length;
  };

  let off = 12;
  for (let i = 0; i < qdCount && off < buf.length; i += 1) {
    off = skipName(off) + 4;
  }

  const ips = [];
  for (let i = 0; i < anCount && off + 10 <= buf.length; i += 1) {
    off = skipName(off);
    if (off + 10 > buf.length) break;
    const type = buf.readUInt16BE(off);
    const cls = buf.readUInt16BE(off + 2);
    const rdLen = buf.readUInt16BE(off + 8);
    off += 10;
    if (off + rdLen > buf.length) break;
    if (type === 1 && cls === 1 && rdLen === 4) {
      ips.push(formatIpv4Bytes(buf, off));
    }
    off += rdLen;
  }
  return ips;
}

/**
 * Userspace IPv4/TCP/UDP stack backed by lwIP compiled to WebAssembly (`tcpip.wasm`).
 * Zero native addons, zero root privileges, zero WASM memory leaks, and clean teardown.
 */
class LwipTunStack {
  /**
   * @param {{ ip: string, onPacket: (pkt: Buffer) => void }} options
   */
  constructor({ ip, onPacket }) {
    this.ip = ip;
    this.onPacket = onPacket;
    this.closed = false;
    this.exports = null;
    this.tunHandle = 0;
    this.tickTimer = null;
    this._inFlush = false;
    this._needsFlush = false;

    // Active/pending TCP tracking
    this.pendingConnects = new Map(); // handle -> { dstIp, dstPort, localPort, resolve, reject, timer }
    this.pendingByDest = new Map(); // `${dstIp}:${dstPort}` -> Array<pending>
    this.tcpSockets = new Map(); // handle -> { duplex, localPort, dstIp, dstPort, onSent, writeQueue, writing, remoteClosed }
    this.udpHandlers = new Map(); // handle -> (srcIp, srcPort, data) => void

    this._initWasm(ip);
  }

  _initWasm(ipStr) {
    const wasmModule = loadTcpipWasmModule();
    let exportsRef = null;

    const imports = {
      wasi_snapshot_preview1: {
        clock_time_get: (_id, _precision, outPtr) => {
          const dv = new DataView(exportsRef.memory.buffer);
          dv.setBigUint64(outPtr, BigInt(Date.now()) * 1000000n, true);
          return 0;
        },
        fd_close: () => 0,
        fd_fdstat_get: () => 0,
        fd_seek: () => 0,
        fd_write: (_fd, iovs, iovsLen, nwrittenPtr) => {
          const dv = new DataView(exportsRef.memory.buffer);
          let total = 0;
          for (let i = 0; i < iovsLen; i += 1) {
            total += dv.getUint32(iovs + i * 8 + 4, true);
          }
          dv.setUint32(nwrittenPtr, total, true);
          return 0;
        },
      },
      env: {
        register_loopback_interface: () => {},
        register_tap_interface: () => {},
        receive_frame: () => {},
        register_tun_interface: () => {},
        receive_packet: (_tunHandle, ptr, len) => {
          if (this.closed || len <= 0) return;
          const pkt = Buffer.from(exportsRef.memory.buffer.slice(ptr, ptr + len));
          this._inspectOutboundPacket(pkt);
          queueMicrotask(() => {
            if (this.closed) return;
            try {
              this.onPacket(pkt);
            } catch {
              // Caller packet sink handles its own errors.
            }
          });
        },
        connected_tcp_connection: (handle) => {
          queueMicrotask(() => {
            if (!this.closed) this._onTcpConnected(handle);
          });
        },
        closed_tcp_connection: (handle) => {
          queueMicrotask(() => {
            if (!this.closed) this._onTcpClosed(handle);
          });
        },
        receive_tcp_chunk: (handle, ptr, len) => {
          if (this.closed || len <= 0) return;
          const chunk = Buffer.from(exportsRef.memory.buffer.slice(ptr, ptr + len));
          queueMicrotask(() => {
            if (!this.closed) this._onTcpData(handle, chunk);
          });
        },
        sent_tcp_chunk: (handle, len) => {
          queueMicrotask(() => {
            if (!this.closed) this._onTcpSent(handle, len);
          });
        },
        accept_tcp_connection: () => {},
        receive_udp_datagram: (handle, ipPtr, port, dataPtr, dataLen) => {
          if (this.closed) return;
          const handler = this.udpHandlers.get(handle);
          if (!handler) return;
          const ipBytes = Buffer.from(exportsRef.memory.buffer.slice(ipPtr, ipPtr + 4));
          const data = Buffer.from(exportsRef.memory.buffer.slice(dataPtr, dataPtr + dataLen));
          queueMicrotask(() => {
            if (!this.closed) handler(formatIpv4Bytes(ipBytes, 0), port, data);
          });
        },
        receive_icmp_echo_reply: () => 0,
      },
    };

    const instance = new WebAssembly.Instance(wasmModule, imports);
    exportsRef = instance.exports;
    this.exports = exportsRef;
    exportsRef._initialize();

    // Configure TUN interface with 0.0.0.0 netmask so lwIP routes ALL IPv4
    // destinations through this TUN interface (point-to-point L3 VPN semantics).
    const ipBuf = parseIpv4Bytes(ipStr);
    const maskBuf = Buffer.from([0, 0, 0, 0]);
    const ipPtr = this._copyToWasm(ipBuf);
    const maskPtr = this._copyToWasm(maskBuf);
    try {
      this.tunHandle = exportsRef.create_tun_interface(ipPtr, maskPtr);
    } finally {
      exportsRef.free(ipPtr);
      exportsRef.free(maskPtr);
    }

    // Drive lwIP TCP retransmission, delayed-ACK, and TIME_WAIT timers.
    // Unref'd so idle test processes or exiting workers are never kept alive.
    this.tickTimer = setInterval(() => {
      if (this.closed) return;
      this._flushQueuedPackets(true);
    }, 25);
    this.tickTimer.unref?.();
  }

  _flushQueuedPackets(withTimeouts = false) {
    if (this.closed || !this.exports) return;
    if (this._inFlush) {
      this._needsFlush = true;
      return;
    }
    this._inFlush = true;
    try {
      do {
        this._needsFlush = false;
        this.exports.process_queued_packets();
        if (withTimeouts) {
          this.exports.process_timeouts();
          withTimeouts = false;
        }
      } while (this._needsFlush && !this.closed && this.exports);
    } catch {
      // Ignore teardown race.
    } finally {
      this._inFlush = false;
    }
  }

  _copyToWasm(buf) {
    const ptr = this.exports.malloc(buf.length);
    if (!ptr && buf.length > 0) {
      throw new Error("lwIP WASM allocation failed");
    }
    if (buf.length > 0) {
      new Uint8Array(this.exports.memory.buffer, ptr, buf.length).set(buf);
    }
    return ptr;
  }

  _inspectOutboundPacket(pkt) {
    const tcp = inspectIpv4TcpPacket(pkt);
    if (!tcp) return;
    // Outbound SYN (without ACK) -> bind localPort to oldest unassigned pending connect for (dstIp, dstPort)
    if ((tcp.flags & 0x12) === 0x02) {
      const key = `${tcp.dstIp}:${tcp.dstPort}`;
      const list = this.pendingByDest.get(key);
      if (list && list.length > 0) {
        const entry = list.find((p) => p.localPort === null);
        if (entry) {
          entry.localPort = tcp.srcPort;
        }
      }
    }
  }

  _inspectInboundPacket(pkt) {
    const tcp = inspectIpv4TcpPacket(pkt);
    if (!tcp) return;
    // Inbound RST -> lwIP silently drops embryonic PCBs without invoking closed_tcp_connection,
    // and may also drop established PCBs on RST. Handle both promptly.
    if ((tcp.flags & 0x04) !== 0) {
      const key = `${tcp.srcIp}:${tcp.srcPort}`;
      const list = this.pendingByDest.get(key);
      if (list && list.length > 0) {
        const idx = list.findIndex((p) => p.localPort === tcp.dstPort || p.localPort === null);
        if (idx !== -1) {
          const entry = list[idx];
          list.splice(idx, 1);
          if (list.length === 0) this.pendingByDest.delete(key);
          this.pendingConnects.delete(entry.handle);
          if (entry.timer) clearTimeout(entry.timer);
          const err = new Error(`connect ECONNREFUSED ${tcp.srcIp}:${tcp.srcPort}`);
          err.code = "ECONNREFUSED";
          entry.reject(err);
          return;
        }
      }
      for (const state of this.tcpSockets.values()) {
        if (
          state.dstIp === tcp.srcIp &&
          state.dstPort === tcp.srcPort &&
          (state.localPort === tcp.dstPort || !state.localPort)
        ) {
          state.remoteClosed = true;
          const resetErr = new Error(`read ECONNRESET ${tcp.srcIp}:${tcp.srcPort}`);
          resetErr.code = "ECONNRESET";
          if (state.duplex && !state.duplex.destroyed) {
            // If we already initiated graceful shutdown (local FIN), destroy cleanly without error
            state.duplex.destroy(state.localFinSent ? undefined : resetErr);
          }
          break;
        }
      }
    }
  }

  /**
   * Inject a raw IPv4 packet received from the OpenVPN data channel into lwIP.
   * @param {Buffer | Uint8Array} pkt
   */
  injectPacket(pkt) {
    if (this.closed || !pkt || pkt.length < 20) return;
    // Only IPv4 packets are supported by lwIP TUN interface
    if ((pkt[0] >> 4) !== 4) return;
    const buf = Buffer.isBuffer(pkt) ? pkt : Buffer.from(pkt);
    const ptr = this._copyToWasm(buf);
    try {
      this.exports.send_tun_interface(this.tunHandle, ptr, buf.length);
      this._flushQueuedPackets(false);
    } finally {
      this.exports.free(ptr);
    }
    this._inspectInboundPacket(buf);
  }

  _removePending(entry) {
    this.pendingConnects.delete(entry.handle);
    const key = `${entry.dstIp}:${entry.dstPort}`;
    const list = this.pendingByDest.get(key);
    if (list) {
      const idx = list.indexOf(entry);
      if (idx !== -1) list.splice(idx, 1);
      if (list.length === 0) this.pendingByDest.delete(key);
    }
    if (entry.timer) {
      clearTimeout(entry.timer);
      entry.timer = null;
    }
  }

  _onTcpConnected(handle) {
    const pending = this.pendingConnects.get(handle);
    if (!pending) {
      // Connection timed out or was cancelled before SYN-ACK arrived.
      try {
        this.exports.close_tcp_connection(handle);
      } catch {
        // Ignore
      }
      return;
    }
    this._removePending(pending);
    const duplex = this._createTcpDuplex(handle, pending.dstIp, pending.dstPort, pending.localPort);
    pending.resolve(duplex);
  }

  _createTcpDuplex(handle, dstIp, dstPort, localPort) {
    const state = {
      handle,
      dstIp,
      dstPort,
      localPort,
      duplex: null,
      paused: false,
      recvQueue: [],
      pendingRecvAck: 0,
      writeQueue: [],
      sending: false,
      remoteClosed: false,
      localClosed: false,
      localFinSent: false,
      finWaitTimer: null,
      timeoutId: null,
      timeoutMs: 0,
    };

    const flushWrites = () => {
      if (state.sending || state.localClosed || this.closed) return;
      state.sending = true;
      try {
        while (state.writeQueue.length > 0) {
          const item = state.writeQueue[0];
          const remaining = item.buf.subarray(item.offset);
          const ptr = this._copyToWasm(remaining);
          let written = 0;
          try {
            written = this.exports.send_tcp_chunk(handle, ptr, remaining.length);
            this._flushQueuedPackets(false);
          } finally {
            this.exports.free(ptr);
          }
          if (written <= 0) {
            // Send buffer full — wait for sent_tcp_chunk callback
            break;
          }
          item.offset += written;
          if (item.offset >= item.buf.length) {
            state.writeQueue.shift();
            item.callback();
          }
        }
      } catch (err) {
        while (state.writeQueue.length > 0) {
          const item = state.writeQueue.shift();
          item.callback(err);
        }
      } finally {
        state.sending = false;
      }
    };

    const flushReads = () => {
      if (!state.duplex || state.paused) return;
      let acked = 0;
      while (state.recvQueue.length > 0) {
        const chunk = state.recvQueue.shift();
        acked += chunk.length;
        const keepReading = state.duplex.push(chunk);
        if (!keepReading) {
          state.paused = true;
          break;
        }
      }
      if (acked > 0 && !this.closed && !state.localClosed) {
        try {
          this.exports.update_tcp_receive_buffer(handle, acked);
          this._flushQueuedPackets(false);
        } catch {
          // Ignore if already closed
        }
      }
      if (state.remoteClosed && state.recvQueue.length === 0) {
        if (!state.readableEnded) {
          state.readableEnded = true;
          state.duplex.push(null);
        }
        // Mirror net.Socket (allowHalfOpen: false): if local side already ended
        // or isn't keeping half-open alive, ensure the Duplex finishes & emits 'close'.
        if (state.localFinSent && !state.duplex.destroyed) {
          state.duplex.destroy();
        }
      }
    };

    state.flushWrites = flushWrites;
    state.flushReads = flushReads;

    const resetIdleTimer = () => {
      if (state.timeoutId) {
        clearTimeout(state.timeoutId);
        state.timeoutId = null;
      }
      if (state.timeoutMs > 0 && !state.localClosed && !this.closed) {
        state.timeoutId = setTimeout(() => {
          state.duplex?.emit("timeout");
        }, state.timeoutMs);
        state.timeoutId.unref?.();
      }
    };

    const duplex = new Duplex({
      allowHalfOpen: false,
      autoDestroy: true,
      highWaterMark: 64 * 1024,
      read() {
        state.paused = false;
        flushReads();
      },
      write(chunk, encoding, callback) {
        if (state.localClosed || state.remoteClosed) {
          callback(new Error("VPN TCP socket is closed"));
          return;
        }
        resetIdleTimer();
        const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, encoding);
        if (buf.length === 0) {
          callback();
          return;
        }
        state.writeQueue.push({ buf, offset: 0, callback });
        flushWrites();
      },
      final: (callback) => {
        state.localFinSent = true;
        if (!this.closed && !state.localClosed) {
          try {
            const rc = this.exports.shutdown_tcp_connection_write(handle);
            this._flushQueuedPackets(false);
            if (rc !== ERR_OK && rc !== ERR_MEM) {
              // Non-fatal on half-close
            }
          } catch {
            // Ignore
          }
          if (state.remoteClosed) {
            queueMicrotask(() => {
              if (!duplex.destroyed) duplex.destroy();
            });
          } else if (!state.finWaitTimer) {
            // Safety net: if peer doesn't send FIN within 2s after local end(),
            // tear down cleanly so VPN tunnel leases never leak.
            state.finWaitTimer = setTimeout(() => {
              state.finWaitTimer = null;
              if (!duplex.destroyed) duplex.destroy();
            }, 2000);
            state.finWaitTimer.unref?.();
          }
        }
        callback();
      },
      destroy: (err, callback) => {
        if (!state.localClosed) {
          state.localClosed = true;
          if (state.timeoutId) {
            clearTimeout(state.timeoutId);
            state.timeoutId = null;
          }
          if (state.finWaitTimer) {
            clearTimeout(state.finWaitTimer);
            state.finWaitTimer = null;
          }
          this.tcpSockets.delete(handle);
          while (state.writeQueue.length > 0) {
            const item = state.writeQueue.shift();
            item.callback(err || new Error("VPN TCP socket destroyed"));
          }
          if (!this.closed) {
            try {
              this.exports.close_tcp_connection(handle);
              this._flushQueuedPackets(false);
            } catch {
              // Ignore
            }
          }
        }
        callback(err);
      },
    });

    // Socket-compatible shims expected by ssh2, sftp, rfb2, HTTP/SOCKS proxy helpers
    duplex.remoteAddress = dstIp;
    duplex.remotePort = dstPort;
    duplex.localAddress = this.ip;
    duplex.localPort = localPort || 0;
    duplex.setNoDelay = () => duplex;
    duplex.setKeepAlive = () => duplex;
    duplex.ref = () => duplex;
    duplex.unref = () => duplex;
    duplex.setTimeout = (ms, cb) => {
      if (typeof cb === "function") duplex.once("timeout", cb);
      state.timeoutMs = Number.isFinite(ms) && ms > 0 ? Number(ms) : 0;
      resetIdleTimer();
      return duplex;
    };

    state.duplex = duplex;
    state.resetIdleTimer = resetIdleTimer;
    this.tcpSockets.set(handle, state);
    return duplex;
  }

  _onTcpData(handle, chunk) {
    const state = this.tcpSockets.get(handle);
    if (!state || state.localClosed) return;
    state.resetIdleTimer?.();
    state.recvQueue.push(chunk);
    state.flushReads();
  }

  _onTcpSent(handle) {
    const state = this.tcpSockets.get(handle);
    if (!state || state.localClosed) return;
    state.resetIdleTimer?.();
    state.flushWrites();
  }

  _onTcpClosed(handle) {
    const pending = this.pendingConnects.get(handle);
    if (pending) {
      this._removePending(pending);
      const err = new Error(`connect ECONNREFUSED ${pending.dstIp}:${pending.dstPort}`);
      err.code = "ECONNREFUSED";
      pending.reject(err);
      return;
    }
    const state = this.tcpSockets.get(handle);
    if (!state) return;
    state.remoteClosed = true;
    state.flushReads();
    while (state.writeQueue.length > 0) {
      const item = state.writeQueue.shift();
      item.callback(new Error("VPN TCP connection closed by remote peer"));
    }
    if (state.duplex && !state.duplex.destroyed && state.recvQueue.length === 0) {
      if (!state.duplex.writableEnded) {
        state.duplex.end();
      } else if (state.localFinSent) {
        state.duplex.destroy();
      }
    }
  }

  /**
   * Open an outbound TCP connection over the lwIP TUN interface to an IPv4 address.
   * @param {string} dstIp
   * @param {number} dstPort
   * @param {{ timeoutMs?: number }} [options]
   * @returns {Promise<Duplex>}
   */
  connectTcp(dstIp, dstPort, options = {}) {
    if (this.closed) {
      return Promise.reject(new Error("VPN network stack is closed"));
    }
    const timeoutMs =
      Number.isFinite(options.timeoutMs) && options.timeoutMs > 0
        ? Number(options.timeoutMs)
        : 15000;

    let ipBuf;
    try {
      ipBuf = parseIpv4Bytes(dstIp);
    } catch (err) {
      return Promise.reject(err);
    }

    return new Promise((resolve, reject) => {
      const ipPtr = this._copyToWasm(ipBuf);
      let handle;
      try {
        handle = this.exports.create_tcp_connection(ipPtr, dstPort);
      } finally {
        this.exports.free(ipPtr);
      }

      if (!handle) {
        reject(new Error(`Failed to allocate TCP connection to ${dstIp}:${dstPort}`));
        return;
      }

      const entry = {
        handle,
        dstIp,
        dstPort,
        localPort: null,
        resolve,
        reject,
        timer: null,
      };

      entry.timer = setTimeout(() => {
        if (!this.pendingConnects.has(handle)) return;
        this._removePending(entry);
        try {
          this.exports.close_tcp_connection(handle);
          this._flushQueuedPackets(false);
        } catch {
          // Ignore
        }
        const err = new Error(`VPN TCP connect timed out (${dstIp}:${dstPort})`);
        err.code = "ETIMEDOUT";
        reject(err);
      }, timeoutMs);
      entry.timer.unref?.();

      this.pendingConnects.set(handle, entry);
      const key = `${dstIp}:${dstPort}`;
      let list = this.pendingByDest.get(key);
      if (!list) {
        list = [];
        this.pendingByDest.set(key, list);
      }
      list.push(entry);

      this._flushQueuedPackets(false);
    });
  }

  /**
   * Resolve a hostname to an IPv4 address using VPN DNS servers (via lwIP UDP),
   * falling back to host DNS if no VPN DNS servers are configured or resolution fails.
   * @param {string} hostname
   * @param {string[]} dnsServers
   * @param {{ timeoutMs?: number }} [options]
   * @returns {Promise<string>}
   */
  async resolveHost(hostname, dnsServers = [], options = {}) {
    const trimmed = String(hostname || "").trim();
    if (!trimmed) throw new Error("Target hostname is required");
    if (net.isIPv4(trimmed)) return trimmed;

    const validDns = (Array.isArray(dnsServers) ? dnsServers : []).filter((ip) => net.isIPv4(ip));
    const timeoutMs =
      Number.isFinite(options.timeoutMs) && options.timeoutMs > 0
        ? Math.min(Number(options.timeoutMs), 5000)
        : 3000;

    for (const serverIp of validDns) {
      try {
        const ip = await this._queryDnsA(trimmed, serverIp, timeoutMs);
        if (ip) return ip;
      } catch {
        // Try next DNS server or host fallback
      }
    }

    // Fallback to OS DNS lookup for IPv4
    const lookupRes = await dns.promises.lookup(trimmed, { family: 4 });
    return lookupRes.address;
  }

  _queryDnsA(hostname, dnsServerIp, timeoutMs) {
    if (this.closed) return Promise.reject(new Error("VPN stack closed"));
    return new Promise((resolve, reject) => {
      const txId = crypto.randomBytes(2).readUInt16BE(0);
      const query = encodeDnsQuery(txId, hostname);
      const udpHandle = this.exports.open_udp_socket(0, 0);
      if (!udpHandle) {
        reject(new Error("Failed to open lwIP UDP socket for DNS"));
        return;
      }

      let settled = false;
      const cleanup = () => {
        this.udpHandlers.delete(udpHandle);
        if (!this.closed) {
          try {
            this.exports.close_udp_socket(udpHandle);
          } catch {
            // Ignore
          }
        }
      };

      const timer = setTimeout(() => {
        if (settled) return;
        settled = true;
        cleanup();
        reject(new Error(`VPN DNS lookup timed out for ${hostname}`));
      }, timeoutMs);
      timer.unref?.();

      this.udpHandlers.set(udpHandle, (_srcIp, _srcPort, data) => {
        if (settled) return;
        const ips = decodeDnsAResponse(data, txId);
        if (ips === null) return; // Not our txId
        settled = true;
        clearTimeout(timer);
        cleanup();
        if (ips.length > 0) resolve(ips[0]);
        else reject(new Error(`VPN DNS returned no A records for ${hostname}`));
      });

      const dstPtr = this._copyToWasm(parseIpv4Bytes(dnsServerIp));
      const dataPtr = this._copyToWasm(query);
      try {
        const rc = this.exports.send_udp_datagram(udpHandle, dstPtr, 53, dataPtr, query.length);
        this._flushQueuedPackets(false);
        if (rc !== ERR_OK) {
          settled = true;
          clearTimeout(timer);
          cleanup();
          reject(new Error(`Failed to send VPN DNS query: ${rc}`));
        }
      } finally {
        this.exports.free(dstPtr);
        this.exports.free(dataPtr);
      }
    });
  }

  /**
   * Tear down the lwIP stack, reject all pending connects, destroy all open TCP
   * sockets, and clear the background timeout timer.
   */
  close() {
    if (this.closed) return;
    this.closed = true;

    if (this.tickTimer) {
      clearInterval(this.tickTimer);
      this.tickTimer = null;
    }

    const closeErr = new Error("VPN tunnel closed");
    for (const entry of Array.from(this.pendingConnects.values())) {
      this._removePending(entry);
      entry.reject(closeErr);
    }
    this.pendingConnects.clear();
    this.pendingByDest.clear();

    for (const state of Array.from(this.tcpSockets.values())) {
      state.localClosed = true;
      if (state.timeoutId) {
        clearTimeout(state.timeoutId);
        state.timeoutId = null;
      }
      if (state.finWaitTimer) {
        clearTimeout(state.finWaitTimer);
        state.finWaitTimer = null;
      }
      state.duplex?.destroy(closeErr);
    }
    this.tcpSockets.clear();
    this.udpHandlers.clear();

    try {
      if (this.tunHandle && this.exports) {
        this.exports.remove_tun_interface(this.tunHandle);
      }
    } catch {
      // Ignore
    }
    this.tunHandle = 0;
    this.exports = null;
  }
}

module.exports = {
  LwipTunStack,
  resolveTcpipWasmPath,
  parseIpv4Bytes,
  formatIpv4Bytes,
  encodeDnsQuery,
  decodeDnsAResponse,
};
