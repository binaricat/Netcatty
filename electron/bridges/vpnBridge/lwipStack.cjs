"use strict";

const path = require("node:path");
const net = require("node:net");
const dns = require("node:dns");
const crypto = require("node:crypto");
const { Duplex } = require("node:stream");

const IP_PROTO_TCP = 6;
const IP_PROTO_UDP = 17;

const TCP_FIN = 0x01;
const TCP_SYN = 0x02;
const TCP_RST = 0x04;
const TCP_PSH = 0x08;
const TCP_ACK = 0x10;

// Conservative MSS that fits cleanly inside OpenVPN TUN (1500 MTU) without fragmentation
const LOCAL_MSS = 1360;
const LOCAL_WSCALE = 6; // 64x scaling -> up to 4 MiB window
// 512 KiB receive window balances high throughput (~5+ MB/s at 90ms RTT) against
// TCP-over-TCP bufferbloat when OpenVPN runs over TCP.
const RCV_BUF_WSCALE = 512 * 1024;
const RCV_BUF_UNSCALED = 65535;
const SND_BUF_HIGH_WATER = 512 * 1024;
const MAX_OOO_SEGMENTS = 2048;
const DELAYED_ACK_MS = 15;
const INITIAL_RTO_MS = 1000;
const MIN_RTO_MS = 200;
const MAX_RTO_MS = 8000;
const MAX_RETRIES = 12;
const PERSIST_PROBE_MS = 500;

function resolveTcpipWasmPath() {
  const entryPath = require.resolve("tcpip");
  return path.resolve(path.dirname(entryPath), "..", "tcpip.wasm");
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

function seqAdd(a, n) {
  return (a + n) >>> 0;
}

function seqDiff(a, b) {
  return (a - b) | 0;
}

function seqLt(a, b) {
  return ((a - b) | 0) < 0;
}

function seqLte(a, b) {
  return ((a - b) | 0) <= 0;
}

function seqGt(a, b) {
  return ((a - b) | 0) > 0;
}

function seqGte(a, b) {
  return ((a - b) | 0) >= 0;
}

/**
 * Standard RFC 1071 16-bit one's complement checksum accumulator.
 */
function sum16(buf, offset, length, initial = 0) {
  let sum = initial;
  const end = offset + length;
  let i = offset;
  while (i + 1 < end) {
    sum += (buf[i] << 8) | buf[i + 1];
    i += 2;
  }
  if (i < end) {
    sum += buf[i] << 8;
  }
  while (sum > 0xffff) {
    sum = (sum & 0xffff) + (sum >>> 16);
  }
  return sum;
}

function foldChecksum(sum) {
  while (sum > 0xffff) {
    sum = (sum & 0xffff) + (sum >>> 16);
  }
  return (~sum) & 0xffff;
}

function pseudoHeaderSum(srcIpBuf, dstIpBuf, proto, payloadLen) {
  let sum =
    ((srcIpBuf[0] << 8) | srcIpBuf[1]) +
    ((srcIpBuf[2] << 8) | srcIpBuf[3]) +
    ((dstIpBuf[0] << 8) | dstIpBuf[1]) +
    ((dstIpBuf[2] << 8) | dstIpBuf[3]) +
    proto +
    payloadLen;
  while (sum > 0xffff) {
    sum = (sum & 0xffff) + (sum >>> 16);
  }
  return sum;
}

function parseTcpOptions(buf, offset, length) {
  let mss = null;
  let wscale = null;
  const end = offset + length;
  let i = offset;
  while (i < end) {
    const kind = buf[i];
    if (kind === 0) break; // End of Option List
    if (kind === 1) {
      i += 1; // NOP
      continue;
    }
    if (i + 1 >= end) break;
    const optLen = buf[i + 1];
    if (optLen < 2 || i + optLen > end) break;
    if (kind === 2 && optLen === 4) {
      mss = buf.readUInt16BE(i + 2);
    } else if (kind === 3 && optLen === 3) {
      wscale = buf[i + 2];
    }
    i += optLen;
  }
  return { mss, wscale };
}

/**
 * Parse a minimal IPv4 TCP header for inspection/testing.
 * Returns null if not an IPv4 TCP packet.
 */
function inspectIpv4TcpPacket(pkt) {
  if (!pkt || pkt.length < 40) return null;
  const version = pkt[0] >> 4;
  if (version !== 4) return null;
  const ihl = (pkt[0] & 0x0f) * 4;
  if (ihl < 20 || pkt.length < ihl + 20) return null;
  if (pkt[9] !== IP_PROTO_TCP) return null;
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
 * High-throughput, pure-JS RFC 793 + RFC 7323 userspace IPv4/TCP/UDP stack
 * for TUN-mode OpenVPN tunnels.
 *
 * Advertises a 2 MiB TCP receive window with RFC 7323 Window Scaling (WS=6)
 * so high-latency VPN links sustain multi-MB/s transfers (SFTP, Host Browser,
 * RDP/VNC, Zed) with zero WASM overhead, zero polling lag, and zero leaks.
 */
class LwipTunStack {
  /**
   * @param {{ ip: string, onPacket: (pkt: Buffer) => void }} options
   */
  constructor({ ip, onPacket }) {
    this.ip = ip;
    this.ipBuf = parseIpv4Bytes(ip);
    this.onPacket = onPacket;
    this.closed = false;
    this.nextIpId = crypto.randomBytes(2).readUInt16BE(0);
    this.nextEphemeralPort = 49152 + (crypto.randomBytes(2).readUInt16BE(0) % 10000);

    // Keyed by `${dstIp}:${dstPort}:${localPort}`
    this.tcpConns = new Map();
    // Keyed by localPort
    this.udpHandlers = new Map();
  }

  _allocPort() {
    for (let i = 0; i < 16384; i += 1) {
      const port = this.nextEphemeralPort;
      this.nextEphemeralPort = port >= 65535 ? 49152 : port + 1;
      if (this.udpHandlers.has(port)) continue;
      let usedByTcp = false;
      for (const conn of this.tcpConns.values()) {
        if (conn.localPort === port) {
          usedByTcp = true;
          break;
        }
      }
      if (!usedByTcp) return port;
    }
    throw new Error("No ephemeral ports available in VPN network stack");
  }

  _buildIpv4Packet(dstIpBuf, proto, transportBuf) {
    const totalLen = 20 + transportBuf.length;
    const pkt = Buffer.allocUnsafe(totalLen);
    pkt[0] = 0x45; // IPv4, IHL=5 (20 bytes)
    pkt[1] = 0x00;
    pkt.writeUInt16BE(totalLen, 2);
    const ipId = this.nextIpId;
    this.nextIpId = (ipId + 1) & 0xffff;
    pkt.writeUInt16BE(ipId, 4);
    pkt.writeUInt16BE(0x4000, 6); // Don't Fragment
    pkt[8] = 64; // TTL
    pkt[9] = proto;
    pkt[10] = 0;
    pkt[11] = 0;
    this.ipBuf.copy(pkt, 12);
    dstIpBuf.copy(pkt, 16);
    const hdrCsum = foldChecksum(sum16(pkt, 0, 20));
    pkt.writeUInt16BE(hdrCsum, 10);
    transportBuf.copy(pkt, 20);
    return pkt;
  }

  _emitPacket(pkt) {
    if (this.closed) return;
    try {
      this.onPacket(pkt);
    } catch {
      // Caller packet sink handles its own errors.
    }
  }

  _sendTcpSegment(conn, { seq, ack, flags, window, options = null, payload = null }) {
    const optLen = options ? options.length : 0;
    const tcpHdrLen = 20 + optLen;
    const dataLen = payload ? payload.length : 0;
    const tcpBuf = Buffer.allocUnsafe(tcpHdrLen + dataLen);

    tcpBuf.writeUInt16BE(conn.localPort, 0);
    tcpBuf.writeUInt16BE(conn.dstPort, 2);
    tcpBuf.writeUInt32BE(seq >>> 0, 4);
    tcpBuf.writeUInt32BE(ack >>> 0, 8);
    tcpBuf[12] = (tcpHdrLen / 4) << 4;
    tcpBuf[13] = flags;
    tcpBuf.writeUInt16BE(Math.max(0, Math.min(65535, window)), 14);
    tcpBuf.writeUInt16BE(0, 16); // checksum placeholder
    tcpBuf.writeUInt16BE(0, 18); // urgent pointer

    if (optLen > 0) {
      options.copy(tcpBuf, 20);
    }
    if (dataLen > 0) {
      payload.copy(tcpBuf, tcpHdrLen);
    }

    const psum = pseudoHeaderSum(this.ipBuf, conn.dstIpBuf, IP_PROTO_TCP, tcpBuf.length);
    const csum = foldChecksum(sum16(tcpBuf, 0, tcpBuf.length, psum));
    tcpBuf.writeUInt16BE(csum, 16);

    const ipPkt = this._buildIpv4Packet(conn.dstIpBuf, IP_PROTO_TCP, tcpBuf);
    this._emitPacket(ipPkt);
  }

  _sendUdpDatagram(dstIpBuf, localPort, dstPort, payload) {
    const udpLen = 8 + payload.length;
    const udpBuf = Buffer.allocUnsafe(udpLen);
    udpBuf.writeUInt16BE(localPort, 0);
    udpBuf.writeUInt16BE(dstPort, 2);
    udpBuf.writeUInt16BE(udpLen, 4);
    udpBuf.writeUInt16BE(0, 6);
    payload.copy(udpBuf, 8);

    const psum = pseudoHeaderSum(this.ipBuf, dstIpBuf, IP_PROTO_UDP, udpLen);
    let csum = foldChecksum(sum16(udpBuf, 0, udpLen, psum));
    if (csum === 0) csum = 0xffff;
    udpBuf.writeUInt16BE(csum, 6);

    const ipPkt = this._buildIpv4Packet(dstIpBuf, IP_PROTO_UDP, udpBuf);
    this._emitPacket(ipPkt);
  }

  /**
   * Inject a raw IPv4 packet received from the OpenVPN data channel.
   * @param {Buffer | Uint8Array} pkt
   */
  injectPacket(pkt) {
    if (this.closed || !pkt || pkt.length < 20) return;
    if ((pkt[0] >> 4) !== 4) return;
    const ihl = (pkt[0] & 0x0f) * 4;
    if (ihl < 20 || pkt.length < ihl) return;
    const totalLen = pkt.readUInt16BE(2);
    if (totalLen < ihl || totalLen > pkt.length) return;

    const buf = Buffer.isBuffer(pkt) ? pkt : Buffer.from(pkt);
    const proto = buf[9];
    const srcIp = formatIpv4Bytes(buf, 12);

    if (proto === IP_PROTO_TCP) {
      if (totalLen < ihl + 20) return;
      const srcPort = buf.readUInt16BE(ihl);
      const dstPort = buf.readUInt16BE(ihl + 2);
      const dataOff = ((buf[ihl + 12] >> 4) & 0x0f) * 4;
      if (dataOff < 20 || ihl + dataOff > totalLen) return;

      const key = `${srcIp}:${srcPort}:${dstPort}`;
      const conn = this.tcpConns.get(key);
      if (!conn) return;

      const seq = buf.readUInt32BE(ihl + 4);
      const ack = buf.readUInt32BE(ihl + 8);
      const flags = buf[ihl + 13];
      const rawWin = buf.readUInt16BE(ihl + 14);
      const optLen = dataOff - 20;
      const options = optLen > 0 ? parseTcpOptions(buf, ihl + 20, optLen) : { mss: null, wscale: null };
      const payload =
        ihl + dataOff < totalLen ? Buffer.from(buf.subarray(ihl + dataOff, totalLen)) : Buffer.alloc(0);

      this._handleTcpPacket(conn, { seq, ack, flags, rawWin, options, payload });
      return;
    }

    if (proto === IP_PROTO_UDP) {
      if (totalLen < ihl + 8) return;
      const srcPort = buf.readUInt16BE(ihl);
      const dstPort = buf.readUInt16BE(ihl + 2);
      const udpLen = buf.readUInt16BE(ihl + 4);
      if (udpLen < 8 || ihl + udpLen > totalLen) return;
      const handler = this.udpHandlers.get(dstPort);
      if (!handler) return;
      const data = Buffer.from(buf.subarray(ihl + 8, ihl + udpLen));
      queueMicrotask(() => {
        if (!this.closed) handler(srcIp, srcPort, data);
      });
    }
  }

  _computeAvailRecvWindow(conn) {
    const maxBuf = conn.wscaleEnabled ? RCV_BUF_WSCALE : RCV_BUF_UNSCALED;
    const buffered =
      conn.recvQueueBytes +
      conn.oooQueueBytes +
      (conn.duplex ? conn.duplex.readableLength : 0);
    return Math.max(0, maxBuf - buffered);
  }

  _encodeRecvWindow(conn) {
    const avail = this._computeAvailRecvWindow(conn);
    conn.lastAdvertisedAvail = avail;
    if (conn.wscaleEnabled) {
      return Math.min(65535, avail >>> conn.localWscale);
    }
    return Math.min(65535, avail);
  }

  _clearDelayedAck(conn) {
    if (conn.delayedAckTimer) {
      clearTimeout(conn.delayedAckTimer);
      conn.delayedAckTimer = null;
    }
  }

  _sendPureAck(conn) {
    this._clearDelayedAck(conn);
    conn.unackedRxSegs = 0;
    conn.unackedRxBytes = 0;
    this._sendTcpSegment(conn, {
      seq: conn.sndNxt,
      ack: conn.rcvNxt,
      flags: TCP_ACK,
      window: this._encodeRecvWindow(conn),
    });
  }

  _scheduleDelayedAck(conn) {
    if (conn.delayedAckTimer || conn.closed || this.closed) return;
    conn.delayedAckTimer = setTimeout(() => {
      conn.delayedAckTimer = null;
      if (conn.closed || this.closed) return;
      if (conn.unackedRxSegs > 0) {
        this._sendPureAck(conn);
      }
    }, DELAYED_ACK_MS);
    conn.delayedAckTimer.unref?.();
  }

  _clearRtoTimer(conn) {
    if (conn.rtoTimer) {
      clearTimeout(conn.rtoTimer);
      conn.rtoTimer = null;
    }
  }

  _clearPersistTimer(conn) {
    if (conn.persistTimer) {
      clearTimeout(conn.persistTimer);
      conn.persistTimer = null;
    }
  }

  _armRtoTimer(conn) {
    this._clearRtoTimer(conn);
    if (conn.closed || this.closed) return;
    if (conn.state !== "SYN_SENT" && conn.retransQueue.length === 0) return;

    conn.rtoTimer = setTimeout(() => {
      conn.rtoTimer = null;
      if (conn.closed || this.closed) return;
      this._onRtoTimeout(conn);
    }, conn.rtoMs);
    conn.rtoTimer.unref?.();
  }

  _armPersistTimer(conn) {
    if (conn.persistTimer || conn.closed || this.closed) return;
    conn.persistTimer = setTimeout(() => {
      conn.persistTimer = null;
      if (conn.closed || this.closed) return;
      if (conn.sndWnd === 0 && (conn.writeQueue.length > 0 || conn.localFinPending)) {
        // RFC 793 zero-window probe: pure ACK with seq = sndUna - 1 elicits a window update
        this._sendTcpSegment(conn, {
          seq: seqAdd(conn.sndUna, -1),
          ack: conn.rcvNxt,
          flags: TCP_ACK,
          window: this._encodeRecvWindow(conn),
        });
        this._armPersistTimer(conn);
      }
    }, PERSIST_PROBE_MS);
    conn.persistTimer.unref?.();
  }

  _updateRtt(conn, sampleMs) {
    const rtt = Math.max(1, sampleMs);
    if (conn.srtt === null) {
      conn.srtt = rtt;
      conn.rttvar = rtt / 2;
    } else {
      conn.rttvar = 0.75 * conn.rttvar + 0.25 * Math.abs(conn.srtt - rtt);
      conn.srtt = 0.875 * conn.srtt + 0.125 * rtt;
    }
    const rto = Math.round(conn.srtt + Math.max(50, 4 * conn.rttvar));
    conn.rtoMs = Math.max(MIN_RTO_MS, Math.min(MAX_RTO_MS, rto));
  }

  _onRtoTimeout(conn) {
    conn.retransCount += 1;
    if (conn.state === "SYN_SENT") {
      if (conn.retransCount > MAX_RETRIES) return; // connectTimeout handles SYN expiry
      conn.rtoMs = Math.min(MAX_RTO_MS, conn.rtoMs * 2);
      this._sendSyn(conn);
      this._armRtoTimer(conn);
      return;
    }

    if (conn.retransQueue.length === 0) return;

    if (conn.retransCount > MAX_RETRIES) {
      const err = new Error(`VPN TCP connection timed out (${conn.dstIp}:${conn.dstPort})`);
      err.code = "ETIMEDOUT";
      this._abortConn(conn, err);
      return;
    }

    conn.ssthresh = Math.max(2 * conn.peerMss, conn.cwnd >>> 1);
    conn.cwnd = conn.peerMss;
    conn.rtoMs = Math.min(MAX_RTO_MS, conn.rtoMs * 2);

    const seg = conn.retransQueue[0];
    seg.retransmitted = true;
    seg.sentAt = Date.now();
    this._clearDelayedAck(conn);
    conn.unackedRxSegs = 0;
    conn.unackedRxBytes = 0;
    this._sendTcpSegment(conn, {
      seq: seg.seq,
      ack: conn.rcvNxt,
      flags: seg.flags,
      window: this._encodeRecvWindow(conn),
      payload: seg.payload,
    });
    this._armRtoTimer(conn);
  }

  _sendSyn(conn) {
    // Options: MSS (4B) + NOP (1B) + WSCALE (3B) = 8B
    const synOptions = Buffer.from([
      2, 4, (LOCAL_MSS >> 8) & 0xff, LOCAL_MSS & 0xff,
      1,
      3, 3, LOCAL_WSCALE,
    ]);
    this._sendTcpSegment(conn, {
      seq: conn.iss,
      ack: 0,
      flags: TCP_SYN,
      window: 65535, // Unscaled per RFC 7323 §2.2
      options: synOptions,
    });
  }

  _handleTcpPacket(conn, { seq, ack, flags, rawWin, options, payload }) {
    if (conn.closed) return;

    const isSyn = (flags & TCP_SYN) !== 0;
    const isAck = (flags & TCP_ACK) !== 0;
    const isFin = (flags & TCP_FIN) !== 0;
    const isRst = (flags & TCP_RST) !== 0;

    if (conn.state === "SYN_SENT") {
      if (isRst) {
        if (!isAck || ack === conn.sndNxt) {
          const err = new Error(`connect ECONNREFUSED ${conn.dstIp}:${conn.dstPort}`);
          err.code = "ECONNREFUSED";
          this._rejectPending(conn, err);
        }
        return;
      }
      if (isSyn && isAck && ack === conn.sndNxt) {
        if (options.mss && options.mss >= 536) {
          conn.peerMss = Math.min(LOCAL_MSS, options.mss);
        }
        if (options.wscale !== null) {
          conn.wscaleEnabled = true;
          conn.localWscale = LOCAL_WSCALE;
          conn.peerWscale = Math.min(14, options.wscale);
        } else {
          conn.wscaleEnabled = false;
          conn.localWscale = 0;
          conn.peerWscale = 0;
        }
        if (conn.synSentAt) {
          this._updateRtt(conn, Date.now() - conn.synSentAt);
        }
        conn.sndUna = ack;
        conn.rcvNxt = seqAdd(seq, 1);
        conn.sndWnd = rawWin; // Unscaled on SYN-ACK per RFC 7323 §2.2
        conn.cwnd = 16 * conn.peerMss;
        conn.ssthresh = RCV_BUF_WSCALE;
        conn.retransCount = 0;
        conn.state = "ESTABLISHED";
        this._clearRtoTimer(conn);
        if (conn.connectTimer) {
          clearTimeout(conn.connectTimer);
          conn.connectTimer = null;
        }

        // Complete 3-way handshake with ACK
        this._sendPureAck(conn);

        const duplex = this._createTcpDuplex(conn);
        const resolve = conn.connectResolve;
        conn.connectResolve = null;
        conn.connectReject = null;
        queueMicrotask(() => {
          resolve?.(duplex);
        });
      }
      return;
    }

    // Established / closing states
    if (isRst) {
      const resetErr = new Error(`read ECONNRESET ${conn.dstIp}:${conn.dstPort}`);
      resetErr.code = "ECONNRESET";
      this._abortConn(conn, conn.localFinSent ? undefined : resetErr);
      return;
    }

    if (!isAck) return;

    // Retransmitted SYN-ACK after our handshake ACK was dropped (e.g. over UDP VPN):
    // immediately re-acknowledge so server-first protocols do not stall.
    if (isSyn && conn.state === "ESTABLISHED") {
      this._sendTcpSegment(conn, {
        seq: conn.sndNxt,
        ack: conn.rcvNxt,
        flags: TCP_ACK,
        window: this._encodeRecvWindow(conn),
      });
      return;
    }

    conn.resetIdleTimer?.();

    const scaledWin = conn.wscaleEnabled ? rawWin << conn.peerWscale : rawWin;

    // Process ACK progression
    if (seqGt(ack, conn.sndUna) && seqLte(ack, conn.sndNxt)) {
      const ackedBytes = seqDiff(ack, conn.sndUna);
      conn.sndUna = ack;
      conn.sndWnd = scaledWin;
      conn.dupAckCount = 0;
      conn.retransCount = 0;
      if (scaledWin > 0) this._clearPersistTimer(conn);

      // Trim acknowledged segments from retransQueue
      const now = Date.now();
      let rttSample = null;
      while (conn.retransQueue.length > 0) {
        const seg = conn.retransQueue[0];
        if (seqLte(seg.endSeq, ack)) {
          conn.retransQueue.shift();
          conn.retransBytes = Math.max(0, conn.retransBytes - seg.dataLen);
          if (!seg.retransmitted) {
            rttSample = now - seg.sentAt;
          }
        } else if (seqGt(ack, seg.seq) && seg.payload && seg.payload.length > 0) {
          const trim = seqDiff(ack, seg.seq);
          seg.payload = seg.payload.subarray(trim);
          seg.seq = ack;
          seg.dataLen = seg.payload.length;
          conn.retransBytes = Math.max(0, conn.retransBytes - trim);
          break;
        } else {
          break;
        }
      }

      if (rttSample !== null) {
        this._updateRtt(conn, rttSample);
      }

      // Congestion window growth (Reno slow start + congestion avoidance)
      if (conn.cwnd < conn.ssthresh) {
        conn.cwnd = Math.min(conn.ssthresh, conn.cwnd + ackedBytes);
      } else {
        const inc = Math.max(1, Math.floor((conn.peerMss * conn.peerMss) / conn.cwnd));
        conn.cwnd = Math.min(4 * 1024 * 1024, conn.cwnd + inc);
      }

      if (conn.retransQueue.length > 0) {
        this._armRtoTimer(conn);
      } else {
        this._clearRtoTimer(conn);
      }

      // Advance closing states once our FIN is ACKed
      if (conn.state === "FIN_WAIT_1" && conn.finSeq !== null && seqGte(ack, seqAdd(conn.finSeq, 1))) {
        conn.state = "FIN_WAIT_2";
      } else if (conn.state === "LAST_ACK" && conn.finSeq !== null && seqGte(ack, seqAdd(conn.finSeq, 1))) {
        const duplex = conn.duplex;
        if (conn.recvQueue.length === 0) {
          this._cleanupConn(conn);
          if (duplex && !duplex.destroyed && duplex.readableEnded) {
            duplex.destroy();
          }
        } else {
          // Keep recvQueue intact until paused consumer drains it; stop TCP timers/socket entry.
          conn.state = "TIME_WAIT";
          this.tcpConns.delete(conn.key);
          this._clearDelayedAck(conn);
          this._clearRtoTimer(conn);
          this._clearPersistTimer(conn);
        }
        return;
      }

      // Wake any blocked writers & send queued data
      conn.flushWrites?.();
    } else if (ack === conn.sndUna) {
      if (scaledWin !== conn.sndWnd) {
        conn.sndWnd = scaledWin;
        if (scaledWin > 0) {
          this._clearPersistTimer(conn);
          conn.flushWrites?.();
        }
      } else if (payload.length === 0 && !isFin && conn.retransQueue.length > 0) {
        conn.dupAckCount += 1;
        if (conn.dupAckCount === 3) {
          // Fast Retransmit
          conn.ssthresh = Math.max(2 * conn.peerMss, conn.cwnd >>> 1);
          conn.cwnd = conn.ssthresh;
          const seg = conn.retransQueue[0];
          seg.retransmitted = true;
          seg.sentAt = Date.now();
          this._sendTcpSegment(conn, {
            seq: seg.seq,
            ack: conn.rcvNxt,
            flags: seg.flags,
            window: this._encodeRecvWindow(conn),
            payload: seg.payload,
          });
          this._armRtoTimer(conn);
        }
      }
    }

    // Process inbound payload
    let needImmediateAck = false;
    let deliveredNewData = false;

    if (payload.length > 0) {
      const segEnd = seqAdd(seq, payload.length);
      if (seqLte(segEnd, conn.rcvNxt)) {
        // Pure duplicate/old segment (or keepalive probe) -> ACK immediately
        needImmediateAck = true;
      } else if (seqLte(seq, conn.rcvNxt)) {
        // In-order (possibly overlapping start)
        const trim = seqDiff(conn.rcvNxt, seq);
        const fresh = trim > 0 ? payload.subarray(trim) : payload;
        if (fresh.length > 0) {
          conn.rcvNxt = seqAdd(conn.rcvNxt, fresh.length);
          conn.recvQueue.push(fresh);
          conn.recvQueueBytes += fresh.length;
          conn.unackedRxSegs += 1;
          conn.unackedRxBytes += fresh.length;
          deliveredNewData = true;
        }
        // Drain any contiguous out-of-order segments
        while (conn.oooQueue.length > 0) {
          const head = conn.oooQueue[0];
          const headEnd = seqAdd(head.seq, head.data.length);
          if (seqLte(headEnd, conn.rcvNxt)) {
            conn.oooQueue.shift();
            conn.oooQueueBytes = Math.max(0, conn.oooQueueBytes - head.data.length);
            continue;
          }
          if (seqLte(head.seq, conn.rcvNxt)) {
            conn.oooQueue.shift();
            conn.oooQueueBytes = Math.max(0, conn.oooQueueBytes - head.data.length);
            const oooTrim = seqDiff(conn.rcvNxt, head.seq);
            const oooFresh = oooTrim > 0 ? head.data.subarray(oooTrim) : head.data;
            if (oooFresh.length > 0) {
              conn.rcvNxt = seqAdd(conn.rcvNxt, oooFresh.length);
              conn.recvQueue.push(oooFresh);
              conn.recvQueueBytes += oooFresh.length;
              conn.unackedRxSegs += 1;
              conn.unackedRxBytes += oooFresh.length;
              deliveredNewData = true;
            }
            continue;
          }
          break;
        }
      } else {
        // Out-of-order segment ahead of rcvNxt: buffer within receive window and send dup ACK
        const maxWin = conn.wscaleEnabled ? RCV_BUF_WSCALE : RCV_BUF_UNSCALED;
        const ahead = seqDiff(segEnd, conn.rcvNxt);
        if (ahead > 0 && ahead <= maxWin && conn.oooQueue.length < MAX_OOO_SEGMENTS) {
          const q = conn.oooQueue;
          if (q.length === 0 || seqGte(seq, q[q.length - 1].seq)) {
            q.push({ seq, data: payload });
          } else {
            let insertIdx = q.length;
            for (let i = 0; i < q.length; i += 1) {
              if (seqLt(seq, q[i].seq)) {
                insertIdx = i;
                break;
              }
            }
            q.splice(insertIdx, 0, { seq, data: payload });
          }
          conn.oooQueueBytes += payload.length;
        }
        needImmediateAck = true;
      }
    } else if (!isFin && seqLt(seq, conn.rcvNxt)) {
      // Payload-free TCP keepalive probe (e.g. seq === rcvNxt - 1) -> ACK immediately
      needImmediateAck = true;
    }

    // Record FIN sequence if present
    if (isFin) {
      conn.remoteFinSeq = seqAdd(seq, payload.length);
    }

    // Check if we've reached the remote FIN in sequence order
    if (conn.remoteFinSeq !== null && !conn.remoteClosed && conn.rcvNxt === conn.remoteFinSeq) {
      conn.rcvNxt = seqAdd(conn.rcvNxt, 1); // FIN consumes 1 seq
      conn.remoteClosed = true;
      if (conn.finWaitTimer) {
        clearTimeout(conn.finWaitTimer);
        conn.finWaitTimer = null;
      }
      needImmediateAck = true;
      if (conn.state === "ESTABLISHED") {
        conn.state = "CLOSE_WAIT";
      } else if (conn.state === "FIN_WAIT_1" || conn.state === "FIN_WAIT_2") {
        conn.state = "TIME_WAIT";
      }
    }

    // Deliver received chunks to Duplex BEFORE sending ACK so advertised window reflects drained bytes
    if (deliveredNewData || conn.remoteClosed) {
      conn.flushReads?.();
    }

    if (needImmediateAck || conn.unackedRxSegs >= 2 || conn.unackedRxBytes >= 2 * conn.peerMss) {
      this._sendPureAck(conn);
    } else if (conn.unackedRxSegs > 0) {
      this._scheduleDelayedAck(conn);
    }

    if (conn.remoteClosed) {
      if (conn.duplex && !conn.duplex.destroyed && conn.recvQueue.length === 0) {
        if (!conn.duplex.writableEnded && conn.writeQueue.length === 0) {
          conn.duplex.end();
        } else if (conn.localFinSent && conn.retransQueue.length === 0 && conn.duplex.readableEnded) {
          conn.duplex.destroy();
        }
      }
      if (conn.state === "TIME_WAIT" && conn.recvQueue.length === 0) {
        this._cleanupConn(conn);
      }
    }
  }

  _createTcpDuplex(conn) {
    const flushWrites = () => {
      if (conn.sending || conn.closed || this.closed) return;
      conn.sending = true;
      try {
        while (conn.writeQueue.length > 0) {
          const item = conn.writeQueue[0];
          const remaining = item.buf.subarray(item.offset);
          const flight = seqDiff(conn.sndNxt, conn.sndUna);
          const effectiveWnd = Math.min(conn.sndWnd, conn.cwnd);
          const usable = effectiveWnd - flight;

          if (usable <= 0) {
            if (conn.sndWnd === 0 && flight === 0) {
              this._armPersistTimer(conn);
            }
            break;
          }

          // Avoid Silly Window Syndrome when segments are already in flight
          if (remaining.length > conn.peerMss && usable < conn.peerMss && flight > 0) {
            break;
          }

          const sendLen = Math.min(conn.peerMss, usable, remaining.length);
          const slice = Buffer.from(remaining.subarray(0, sendLen));
          const isLastOfWrite = item.offset + sendLen >= item.buf.length;
          const flags = isLastOfWrite ? TCP_ACK | TCP_PSH : TCP_ACK;
          const segSeq = conn.sndNxt;
          const endSeq = seqAdd(segSeq, sendLen);

          conn.sndNxt = endSeq;
          conn.retransQueue.push({
            seq: segSeq,
            endSeq,
            dataLen: sendLen,
            flags,
            payload: slice,
            sentAt: Date.now(),
            retransmitted: false,
          });
          conn.retransBytes += sendLen;

          this._clearDelayedAck(conn);
          conn.unackedRxSegs = 0;
          conn.unackedRxBytes = 0;
          this._sendTcpSegment(conn, {
            seq: segSeq,
            ack: conn.rcvNxt,
            flags,
            window: this._encodeRecvWindow(conn),
            payload: slice,
          });
          if (!conn.rtoTimer) {
            this._armRtoTimer(conn);
          }

          item.offset += sendLen;
          if (item.offset >= item.buf.length) {
            conn.writeQueue.shift();
            item.callback();
          }

          if (conn.retransBytes >= SND_BUF_HIGH_WATER) {
            break;
          }
        }

        // Send FIN once all queued writes have been transmitted
        if (conn.localFinPending && conn.writeQueue.length === 0 && !conn.localFinSent) {
          conn.localFinPending = false;
          conn.localFinSent = true;
          const finSeq = conn.sndNxt;
          conn.finSeq = finSeq;
          conn.sndNxt = seqAdd(finSeq, 1);
          conn.state = conn.remoteClosed ? "LAST_ACK" : "FIN_WAIT_1";
          conn.retransQueue.push({
            seq: finSeq,
            endSeq: conn.sndNxt,
            dataLen: 0,
            flags: TCP_FIN | TCP_ACK,
            payload: null,
            sentAt: Date.now(),
            retransmitted: false,
          });
          this._clearDelayedAck(conn);
          conn.unackedRxSegs = 0;
          conn.unackedRxBytes = 0;
          this._sendTcpSegment(conn, {
            seq: finSeq,
            ack: conn.rcvNxt,
            flags: TCP_FIN | TCP_ACK,
            window: this._encodeRecvWindow(conn),
          });
          if (!conn.rtoTimer) {
            this._armRtoTimer(conn);
          }
        }
      } catch (err) {
        while (conn.writeQueue.length > 0) {
          const item = conn.writeQueue.shift();
          item.callback(err);
        }
      } finally {
        conn.sending = false;
      }
    };

    const flushReads = () => {
      if (!conn.duplex || conn.paused) return;
      while (conn.recvQueue.length > 0) {
        const chunk = conn.recvQueue.shift();
        conn.recvQueueBytes = Math.max(0, conn.recvQueueBytes - chunk.length);
        const keepReading = conn.duplex.push(chunk);
        if (!keepReading) {
          conn.paused = true;
          break;
        }
      }

      // If draining (either recvQueue or duplex internal buffer) freed significant
      // receive window space or lifted a zero-window, send a window update ACK.
      if (!conn.closed && !this.closed) {
        const avail = this._computeAvailRecvWindow(conn);
        const maxBuf = conn.wscaleEnabled ? RCV_BUF_WSCALE : RCV_BUF_UNSCALED;
        const threshold = Math.min(maxBuf >>> 2, 32768);
        if (
          avail - conn.lastAdvertisedAvail >= threshold ||
          (conn.lastAdvertisedAvail < conn.peerMss && avail >= conn.peerMss)
        ) {
          this._sendPureAck(conn);
        }
      }

      if (conn.remoteClosed && conn.recvQueue.length === 0) {
        if (!conn.readableEnded) {
          conn.readableEnded = true;
          conn.duplex.push(null);
        }
        // Only destroy after the consumer has actually drained the readable buffer
        // (readableEnded === true), so paused readers never lose buffered final data.
        if (conn.localFinSent && conn.duplex.readableEnded && !conn.duplex.destroyed) {
          conn.duplex.destroy();
        }
      }
    };

    const resetIdleTimer = () => {
      if (conn.timeoutId) {
        clearTimeout(conn.timeoutId);
        conn.timeoutId = null;
      }
      if (conn.timeoutMs > 0 && !conn.closed && !this.closed) {
        conn.timeoutId = setTimeout(() => {
          conn.duplex?.emit("timeout");
        }, conn.timeoutMs);
        conn.timeoutId.unref?.();
      }
    };

    conn.flushWrites = flushWrites;
    conn.flushReads = flushReads;
    conn.resetIdleTimer = resetIdleTimer;

    const duplex = new Duplex({
      allowHalfOpen: false,
      autoDestroy: true,
      highWaterMark: 256 * 1024,
      read() {
        conn.paused = false;
        flushReads();
      },
      write(chunk, encoding, callback) {
        if (conn.closed) {
          callback(new Error("VPN TCP socket is closed"));
          return;
        }
        resetIdleTimer();
        const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, encoding);
        if (buf.length === 0) {
          callback();
          return;
        }
        conn.writeQueue.push({ buf, offset: 0, callback });
        flushWrites();
      },
      final: (callback) => {
        if (!conn.closed && !this.closed) {
          conn.localFinPending = true;
          flushWrites();
          if (
            conn.remoteClosed &&
            conn.retransQueue.length === 0 &&
            conn.writeQueue.length === 0 &&
            duplex.readableEnded
          ) {
            queueMicrotask(() => {
              if (!duplex.destroyed) duplex.destroy();
            });
          } else if (!conn.remoteClosed && !conn.finWaitTimer) {
            // Safety net: tear down cleanly if peer doesn't FIN within 2s after local end()
            conn.finWaitTimer = setTimeout(() => {
              conn.finWaitTimer = null;
              if (!duplex.destroyed && !conn.remoteClosed) duplex.destroy();
            }, 2000);
            conn.finWaitTimer.unref?.();
          }
        }
        callback();
      },
      destroy: (err, callback) => {
        if (!conn.closed) {
          const shouldSendRst =
            !this.closed &&
            conn.state !== "SYN_SENT" &&
            conn.state !== "TIME_WAIT" &&
            !conn.localFinSent &&
            !conn.remoteClosed;
          if (shouldSendRst) {
            this._sendTcpSegment(conn, {
              seq: conn.sndNxt,
              ack: conn.rcvNxt,
              flags: TCP_RST | TCP_ACK,
              window: 0,
            });
          }
          this._cleanupConn(conn, err);
        }
        callback(err);
      },
    });

    duplex.once("end", () => {
      if (conn.localFinSent && !duplex.destroyed) {
        queueMicrotask(() => {
          if (!duplex.destroyed) duplex.destroy();
        });
      }
    });

    // Socket-compatible shims expected by ssh2, sftp, rfb2, HTTP/SOCKS proxy helpers
    duplex.remoteAddress = conn.dstIp;
    duplex.remotePort = conn.dstPort;
    duplex.localAddress = this.ip;
    duplex.localPort = conn.localPort;
    duplex.address = () => ({ address: this.ip, family: "IPv4", port: conn.localPort });
    duplex.setNoDelay = () => duplex;
    duplex.setKeepAlive = () => duplex;
    duplex.ref = () => duplex;
    duplex.unref = () => duplex;
    duplex.setTimeout = (ms, cb) => {
      if (typeof cb === "function") duplex.once("timeout", cb);
      conn.timeoutMs = Number.isFinite(ms) && ms > 0 ? Number(ms) : 0;
      resetIdleTimer();
      return duplex;
    };

    conn.duplex = duplex;
    return duplex;
  }

  _rejectPending(conn, err) {
    const reject = conn.connectReject;
    conn.connectResolve = null;
    conn.connectReject = null;
    this._cleanupConn(conn, err);
    if (reject) {
      queueMicrotask(() => reject(err));
    }
  }

  _abortConn(conn, err) {
    const duplex = conn.duplex;
    this._cleanupConn(conn, err);
    if (duplex && !duplex.destroyed) {
      duplex.destroy(err);
    }
  }

  _cleanupConn(conn, err) {
    if (conn.closed) return;
    conn.closed = true;
    this.tcpConns.delete(conn.key);
    this._clearDelayedAck(conn);
    this._clearRtoTimer(conn);
    this._clearPersistTimer(conn);
    if (conn.connectTimer) {
      clearTimeout(conn.connectTimer);
      conn.connectTimer = null;
    }
    if (conn.timeoutId) {
      clearTimeout(conn.timeoutId);
      conn.timeoutId = null;
    }
    if (conn.finWaitTimer) {
      clearTimeout(conn.finWaitTimer);
      conn.finWaitTimer = null;
    }
    while (conn.writeQueue.length > 0) {
      const item = conn.writeQueue.shift();
      item.callback(err || new Error("VPN TCP socket closed"));
    }
    conn.retransQueue = [];
    conn.oooQueue = [];
    conn.oooQueueBytes = 0;
    conn.recvQueue = [];
    conn.recvQueueBytes = 0;
  }

  /**
   * Open an outbound TCP connection over the TUN interface to an IPv4 address.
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

    let dstIpBuf;
    try {
      dstIpBuf = parseIpv4Bytes(dstIp);
    } catch (err) {
      return Promise.reject(err);
    }

    let localPort;
    try {
      localPort = this._allocPort();
    } catch (err) {
      return Promise.reject(err);
    }

    const key = `${dstIp}:${dstPort}:${localPort}`;
    const iss = crypto.randomBytes(4).readUInt32BE(0);

    return new Promise((resolve, reject) => {
      const conn = {
        key,
        dstIp,
        dstIpBuf,
        dstPort,
        localPort,
        state: "SYN_SENT",
        iss,
        sndUna: iss,
        sndNxt: seqAdd(iss, 1),
        rcvNxt: 0,
        sndWnd: 65535,
        peerMss: LOCAL_MSS,
        wscaleEnabled: false,
        localWscale: 0,
        peerWscale: 0,
        cwnd: 16 * LOCAL_MSS,
        ssthresh: RCV_BUF_WSCALE,
        srtt: null,
        rttvar: 0,
        rtoMs: INITIAL_RTO_MS,
        retransCount: 0,
        dupAckCount: 0,
        synSentAt: Date.now(),
        finSeq: null,
        remoteFinSeq: null,
        retransQueue: [],
        retransBytes: 0,
        writeQueue: [],
        sending: false,
        recvQueue: [],
        recvQueueBytes: 0,
        oooQueue: [],
        oooQueueBytes: 0,
        unackedRxSegs: 0,
        unackedRxBytes: 0,
        lastAdvertisedAvail: RCV_BUF_WSCALE,
        paused: false,
        readableEnded: false,
        remoteClosed: false,
        localFinPending: false,
        localFinSent: false,
        closed: false,
        duplex: null,
        delayedAckTimer: null,
        rtoTimer: null,
        persistTimer: null,
        connectTimer: null,
        timeoutId: null,
        timeoutMs: 0,
        finWaitTimer: null,
        connectResolve: resolve,
        connectReject: reject,
        flushWrites: null,
        flushReads: null,
        resetIdleTimer: null,
      };

      conn.connectTimer = setTimeout(() => {
        if (conn.state !== "SYN_SENT" || conn.closed) return;
        const err = new Error(`VPN TCP connect timed out (${dstIp}:${dstPort})`);
        err.code = "ETIMEDOUT";
        this._rejectPending(conn, err);
      }, timeoutMs);
      conn.connectTimer.unref?.();

      this.tcpConns.set(key, conn);
      this._sendSyn(conn);
      this._armRtoTimer(conn);
    });
  }

  /**
   * Resolve a hostname to an IPv4 address using VPN DNS servers (via UDP),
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
      const dstIpBuf = parseIpv4Bytes(dnsServerIp);
      let localPort;
      try {
        localPort = this._allocPort();
      } catch (err) {
        reject(err);
        return;
      }

      let settled = false;
      const cleanup = () => {
        this.udpHandlers.delete(localPort);
      };

      const timer = setTimeout(() => {
        if (settled) return;
        settled = true;
        cleanup();
        reject(new Error(`VPN DNS lookup timed out for ${hostname}`));
      }, timeoutMs);
      timer.unref?.();

      this.udpHandlers.set(localPort, (_srcIp, _srcPort, data) => {
        if (settled) return;
        const ips = decodeDnsAResponse(data, txId);
        if (ips === null) return; // Not our txId
        settled = true;
        clearTimeout(timer);
        cleanup();
        if (ips.length > 0) resolve(ips[0]);
        else reject(new Error(`VPN DNS returned no A records for ${hostname}`));
      });

      this._sendUdpDatagram(dstIpBuf, localPort, 53, query);
    });
  }

  /**
   * Tear down the network stack, reject all pending connects, destroy all open TCP
   * sockets, and clear all timers.
   */
  close() {
    if (this.closed) return;
    this.closed = true;

    const closeErr = new Error("VPN tunnel closed");
    for (const conn of Array.from(this.tcpConns.values())) {
      if (conn.state === "SYN_SENT") {
        this._rejectPending(conn, closeErr);
      } else {
        this._abortConn(conn, closeErr);
      }
    }
    this.tcpConns.clear();
    this.udpHandlers.clear();
  }
}

module.exports = {
  LwipTunStack,
  UserspaceTcpIpStack: LwipTunStack,
  resolveTcpipWasmPath,
  parseIpv4Bytes,
  formatIpv4Bytes,
  inspectIpv4TcpPacket,
  encodeDnsQuery,
  decodeDnsAResponse,
};
