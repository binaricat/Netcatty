"use strict";

const crypto = require("node:crypto");
const tls = require("node:tls");
const { Duplex } = require("node:stream");
const { EventEmitter } = require("node:events");
const {
  OPCODES,
  TlsAuthCodec,
  TlsCryptCodec,
  deriveKeyMethod2Keys,
  deriveEkmKeys,
  DataChannelCipher,
} = require("./ovpnCrypto.cjs");

const MAX_CONTROL_PAYLOAD_BYTES = 1000;
const CONTROL_RETRANSMIT_INITIAL_MS = 1000;
const CONTROL_RETRANSMIT_MAX_MS = 8000;
const CONTROL_ACK_MAX = 4;

// IV_PROTO bitmask (OpenVPN 2.5 / 2.6):
//   2  = IV_PROTO_DATA_V2
//   4  = IV_PROTO_REQUEST_PUSH
//   32 = IV_PROTO_TLS_KEY_EXPORT (RFC 5705 tls-ekm)
const IV_PROTO_VALUE = 2 | 4 | 32;

const SUPPORTED_DATA_CIPHERS = [
  "AES-256-GCM",
  "AES-128-GCM",
  "CHACHA20-POLY1305",
  "AES-256-CBC",
  "AES-128-CBC",
];

function writeOvpnString(str) {
  if (!str) return Buffer.from([0x00, 0x00]);
  const buf = Buffer.from(str, "utf8");
  const out = Buffer.allocUnsafe(2 + buf.length + 1);
  out.writeUInt16BE(buf.length + 1, 0);
  buf.copy(out, 2);
  out[2 + buf.length] = 0x00;
  return out;
}

function readOvpnString(buf, offset) {
  if (offset + 2 > buf.length) return null;
  const len = buf.readUInt16BE(offset);
  if (len === 0) return { value: "", nextOffset: offset + 2 };
  if (offset + 2 + len > buf.length) return null;
  let end = offset + 2 + len;
  if (buf[end - 1] === 0x00) end -= 1;
  return {
    value: buf.subarray(offset + 2, end).toString("utf8"),
    nextOffset: offset + 2 + len,
  };
}

function parseServerOptionsString(optStr) {
  const result = {};
  for (const part of String(optStr || "").split(",")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const spaceIdx = trimmed.indexOf(" ");
    if (spaceIdx === -1) {
      result[trimmed] = true;
    } else {
      result[trimmed.slice(0, spaceIdx)] = trimmed.slice(spaceIdx + 1).trim();
    }
  }
  return result;
}

/**
 * Parse one or more `PUSH_REPLY,...` directives into structured tunnel parameters.
 */
function parsePushReplyDirectives(directives, target) {
  for (const rawDirective of directives) {
    const trimmed = rawDirective.trim();
    if (!trimmed) continue;
    const tokens = trimmed.split(/\s+/);
    const cmd = tokens[0].toLowerCase();
    if (cmd === "ifconfig" && tokens[1]) {
      target.ifconfigIp = tokens[1];
      target.ifconfigParam2 = tokens[2] || null;
    } else if (cmd === "topology" && tokens[1]) {
      target.topology = tokens[1].toLowerCase();
    } else if (cmd === "cipher" && tokens[1]) {
      target.cipher = tokens[1].toUpperCase();
    } else if (cmd === "peer-id" && tokens[1] !== undefined) {
      const id = Number.parseInt(tokens[1], 10);
      if (Number.isInteger(id) && id >= 0) target.peerId = id;
    } else if (cmd === "dhcp-option" && tokens[1]?.toUpperCase() === "DNS" && tokens[2]) {
      target.dnsServers.push(tokens[2]);
    } else if (cmd === "route" && tokens[1]) {
      target.routes.push({
        network: tokens[1],
        netmask: tokens[2] || "255.255.255.255",
        gateway: tokens[3] || null,
      });
    } else if (cmd === "route-gateway" && tokens[1]) {
      target.routeGateway = tokens[1];
    } else if (cmd === "tun-mtu" && tokens[1]) {
      const mtu = Number(tokens[1]);
      if (Number.isInteger(mtu) && mtu >= 576 && mtu <= 9000) target.tunMtu = mtu;
    } else if (cmd === "ping" && tokens[1]) {
      const n = Number.parseInt(tokens[1], 10);
      if (Number.isInteger(n) && n >= 0) target.ping = n;
    } else if (cmd === "ping-restart" && tokens[1]) {
      const n = Number.parseInt(tokens[1], 10);
      if (Number.isInteger(n) && n >= 0) target.pingRestart = n;
    } else if (cmd === "key-derivation" && tokens[1]) {
      target.keyDerivation = tokens[1].toLowerCase();
    } else if (cmd === "compress") {
      target.compress = (tokens[1] || "stub-v2").toLowerCase();
    } else if (cmd === "comp-lzo") {
      target.compress = tokens[1]?.toLowerCase() === "no" ? "stub" : "lzo";
    } else if (cmd === "auth-token" && tokens[1]) {
      target.authToken = trimmed.slice(tokens[0].length).trim();
    } else if (cmd === "auth-token-user" && tokens[1]) {
      try {
        target.authTokenUser = Buffer.from(tokens[1].trim(), "base64").toString("utf8");
      } catch {
        // Ignore malformed auth-token-user
      }
    } else if (cmd === "push-continuation") {
      target.pushContinuation = Number.parseInt(tokens[1] || "1", 10);
    }
  }
}

/**
 * Reliable OpenVPN control channel + TLS key-exchange + PUSH negotiation + key rotation.
 *
 * Emits:
 * - 'ready' ({ assignedIp, tunMtu, cipher, peerId, dnsServers, routes, ping, pingRestart, keyId, dataCipher })
 * - 'rekey' ({ keyId, dataCipher })
 * - 'error' (Error)
 * - 'close' ()
 */
class OvpnControlChannel extends EventEmitter {
  /**
   * @param {{
   *   parsedConfig: import('../../../domain/ovpnParser.shared.cjs').ParsedOvpnConfig,
   *   proto: 'tcp' | 'udp',
   *   username?: string,
   *   password?: string,
   *   privateKeyPassphrase?: string,
   *   sendRawPacket: (pkt: Buffer) => void,
   * }} options
   */
  constructor({ parsedConfig, proto, username, password, privateKeyPassphrase, sendRawPacket }) {
    super();
    this.config = parsedConfig;
    this.proto = proto;
    this.username = username || "";
    this.password = password || "";
    this.authToken = null;
    this.authTokenUser = null;
    this.privateKeyPassphrase = privateKeyPassphrase || undefined;
    this.sendRawPacket = sendRawPacket;

    // Control-channel authentication/encryption wrapper
    this.controlCodec = null;
    if (parsedConfig.tlsCrypt) {
      this.controlCodec = new TlsCryptCodec({
        staticKey: parsedConfig.tlsCrypt,
        isServer: false,
      });
    } else if (parsedConfig.tlsAuth) {
      this.controlCodec = new TlsAuthCodec({
        staticKey: parsedConfig.tlsAuth,
        keyDirection: parsedConfig.keyDirection,
        auth: parsedConfig.auth || "SHA1",
      });
    }

    this.clientSid = crypto.randomBytes(8);
    this.serverSid = null;
    this.closed = false;

    // Negotiated session state (persisted across soft-reset renegotiations)
    this.initialReady = false;
    this.negotiatedCipher = parsedConfig.cipher || "AES-256-GCM";
    this.negotiatedAuth = parsedConfig.auth || "SHA1";
    this.negotiatedPeerId = null;
    this.negotiatedKeyDerivation = "prf"; // 'prf' | 'tls-ekm'
    this.negotiatedCompress = parsedConfig.compress || null;
    this.assignedIp = null;
    this.pushedDns = [...(parsedConfig.dnsServers || [])];
    this.pushedRoutes = [...(parsedConfig.routes || [])];
    this.pingIntervalSec = parsedConfig.ping || 0;
    this.pingRestartSec = parsedConfig.pingRestart || 0;

    // Current TLS key-exchange epoch state
    this.currentKeyId = 0;
    this.txPacketId = 0;
    this.expectedRxPacketId = 0;
    this.rxReorderBuf = new Map();
    this.pendingAcks = [];
    this.ackFlushTimer = null;
    this.unacked = new Map(); // pid -> { packet, sentAt, retries, nextRetryAt }
    this.retransmitTimer = null;

    this.tlsTransport = null;
    this.tlsSocket = null;
    this.tlsRxBuffer = Buffer.alloc(0);
    this.keyExchangeState = "idle"; // 'idle' | 'hard_reset' | 'tls_handshake' | 'key_exchange' | 'push_wait' | 'established'
    this.pendingKeyMaterial = null;
    this.pushReplyState = null;
    this.pushRetryTimer = null;
    this.renegTimer = null;
  }

  start() {
    if (this.closed) return;
    this._startKeyEpoch(0, false);
  }

  _startKeyEpoch(keyId, isSoftReset) {
    this._teardownTlsEpoch();
    this.currentKeyId = keyId & 0x07;
    this.txPacketId = 0;
    this.expectedRxPacketId = 0;
    this.rxReorderBuf.clear();
    this.pendingAcks = [];
    this.unacked.clear();
    this.tlsRxBuffer = Buffer.alloc(0);
    this.pendingKeyMaterial = null;
    this.keyExchangeState = "hard_reset";

    if (!isSoftReset) {
      this.serverSid = null;
    }

    const opcode = isSoftReset
      ? OPCODES.P_CONTROL_SOFT_RESET_V1
      : OPCODES.P_CONTROL_HARD_RESET_CLIENT_V2;
    this._sendReliableControl(opcode, Buffer.alloc(0));

    this.retransmitTimer = setInterval(() => this._checkRetransmits(), 250);
    this.retransmitTimer.unref?.();
  }

  _buildControlPacket(opcode, msgPid, payload) {
    const header = (opcode << 3) | (this.currentKeyId & 0x07);
    const headerAndSid = Buffer.concat([Buffer.from([header]), this.clientSid]);

    const acks = this.pendingAcks.splice(0, CONTROL_ACK_MAX);
    const bodyParts = [Buffer.from([acks.length])];
    for (const ackPid of acks) {
      const b = Buffer.allocUnsafe(4);
      b.writeUInt32BE(ackPid, 0);
      bodyParts.push(b);
    }
    if (acks.length > 0 && this.serverSid) {
      bodyParts.push(this.serverSid);
    }
    if (opcode !== OPCODES.P_ACK_V1) {
      const pidBuf = Buffer.allocUnsafe(4);
      pidBuf.writeUInt32BE(msgPid, 0);
      bodyParts.push(pidBuf);
      if (payload && payload.length > 0) {
        bodyParts.push(payload);
      }
    }
    const body = Buffer.concat(bodyParts);

    if (this.controlCodec) {
      return this.controlCodec.wrap(headerAndSid, body);
    }
    return Buffer.concat([headerAndSid, body]);
  }

  _sendReliableControl(opcode, payload) {
    if (this.closed) return;
    const pid = this.txPacketId;
    this.txPacketId = (this.txPacketId + 1) >>> 0;
    const rawPacket = this._buildControlPacket(opcode, pid, payload);
    const now = Date.now();
    this.unacked.set(pid, {
      opcode,
      payload,
      rawPacket,
      sentAt: now,
      retries: 0,
      nextRetryAt: now + CONTROL_RETRANSMIT_INITIAL_MS,
    });
    this.sendRawPacket(rawPacket);
  }

  _scheduleAckFlush() {
    if (this.closed || this.ackFlushTimer || !this.serverSid) return;
    this.ackFlushTimer = setTimeout(() => {
      this.ackFlushTimer = null;
      if (this.closed || this.pendingAcks.length === 0 || !this.serverSid) return;
      while (this.pendingAcks.length > 0) {
        const pkt = this._buildControlPacket(OPCODES.P_ACK_V1, 0, null);
        this.sendRawPacket(pkt);
      }
    }, 10);
    this.ackFlushTimer.unref?.();
  }

  _checkRetransmits() {
    if (this.closed) return;
    const now = Date.now();
    for (const [pid, entry] of this.unacked.entries()) {
      if (now < entry.nextRetryAt) continue;
      entry.retries += 1;
      // Rebuild packet so tls-auth/tls-crypt gets a fresh replay packet ID
      const packet = this._buildControlPacket(entry.opcode, pid, entry.payload);
      entry.rawPacket = packet;
      const delay = Math.min(
        CONTROL_RETRANSMIT_INITIAL_MS * Math.pow(2, Math.min(entry.retries, 3)),
        CONTROL_RETRANSMIT_MAX_MS,
      );
      entry.nextRetryAt = now + delay;
      this.sendRawPacket(packet);
    }
  }

  /**
   * Handle an incoming control/ACK packet from the network transport.
   * @param {Buffer} rawPacket
   */
  handlePacket(rawPacket) {
    if (this.closed || !rawPacket || rawPacket.length < 10) return;

    let headerAndSid;
    let body;
    try {
      if (this.controlCodec) {
        const unwrapped = this.controlCodec.unwrap(rawPacket);
        headerAndSid = unwrapped.headerAndSid;
        body = unwrapped.body;
      } else {
        headerAndSid = rawPacket.subarray(0, 9);
        body = rawPacket.subarray(9);
      }
    } catch (err) {
      // Invalid HMAC or replay on UDP can be dropped; on TCP fail cleanly if handshake never started
      if (this.proto === "tcp" && !this.initialReady) {
        this._fail(err);
      }
      return;
    }

    const opcode = headerAndSid[0] >> 3;
    const keyId = headerAndSid[0] & 0x07;
    const remoteSid = headerAndSid.subarray(1, 9);

    const isNewEpochSoftReset =
      opcode === OPCODES.P_CONTROL_SOFT_RESET_V1 &&
      this.keyExchangeState === "established" &&
      keyId !== this.currentKeyId;

    // Drop delayed/retransmitted control or ACK packets from a previous TLS key epoch
    // so they cannot acknowledge current-epoch messages or corrupt the active TLS stream.
    if (keyId !== this.currentKeyId && !isNewEpochSoftReset) {
      return;
    }

    if (body.length < 1) return;
    let offset = 0;
    const ackCount = body[offset++];
    if (offset + ackCount * 4 > body.length) return;

    const ackIds = [];
    for (let i = 0; i < ackCount; i += 1) {
      ackIds.push(body.readUInt32BE(offset));
      offset += 4;
    }

    if (ackCount > 0) {
      if (offset + 8 > body.length) return;
      const ackRemoteSid = body.subarray(offset, offset + 8);
      offset += 8;
      if (keyId === this.currentKeyId && ackRemoteSid.equals(this.clientSid)) {
        for (const ackPid of ackIds) {
          this.unacked.delete(ackPid);
        }
      }
    }

    if (opcode === OPCODES.P_ACK_V1) {
      return;
    }

    if (offset + 4 > body.length) return;
    const msgPid = body.readUInt32BE(offset);
    offset += 4;
    const payload = body.subarray(offset);

    // Record server session ID on first server hard-reset
    if (
      opcode === OPCODES.P_CONTROL_HARD_RESET_SERVER_V2 ||
      opcode === OPCODES.P_CONTROL_HARD_RESET_SERVER_V1
    ) {
      if (!this.serverSid) {
        this.serverSid = Buffer.from(remoteSid);
      }
      this.pendingAcks.push(msgPid);
      this._scheduleAckFlush();

      if (this.keyExchangeState === "hard_reset") {
        this.expectedRxPacketId = msgPid + 1;
        this._beginTlsHandshake();
      }
      return;
    }

    // Server-initiated soft reset (rekey)
    if (opcode === OPCODES.P_CONTROL_SOFT_RESET_V1) {
      if (this.serverSid && !remoteSid.equals(this.serverSid)) return;
      if (isNewEpochSoftReset) {
        this._teardownTlsEpoch();
        this.currentKeyId = keyId;
        this.txPacketId = 0;
        this.expectedRxPacketId = msgPid + 1;
        this.rxReorderBuf.clear();
        this.pendingAcks = [msgPid];
        this.unacked.clear();
        this.tlsRxBuffer = Buffer.alloc(0);
        this.pendingKeyMaterial = null;
        this.keyExchangeState = "hard_reset";
        this._sendReliableControl(OPCODES.P_CONTROL_SOFT_RESET_V1, Buffer.alloc(0));
        this.retransmitTimer = setInterval(() => this._checkRetransmits(), 250);
        this.retransmitTimer.unref?.();
        this._beginTlsHandshake();
      } else {
        this.pendingAcks.push(msgPid);
        this._scheduleAckFlush();
        if (this.keyExchangeState === "hard_reset") {
          this.expectedRxPacketId = msgPid + 1;
          this._beginTlsHandshake();
        }
      }
      return;
    }

    if (opcode !== OPCODES.P_CONTROL_V1) return;
    if (this.serverSid && !remoteSid.equals(this.serverSid)) return;

    // Acknowledge immediately
    this.pendingAcks.push(msgPid);
    this._scheduleAckFlush();

    // Deliver strictly in-order into the TLS Duplex stream
    if (msgPid < this.expectedRxPacketId) {
      return; // Duplicate packet
    }
    if (msgPid === this.expectedRxPacketId) {
      this._pushControlPayloadToTls(payload);
      this.expectedRxPacketId = (this.expectedRxPacketId + 1) >>> 0;
      while (this.rxReorderBuf.has(this.expectedRxPacketId)) {
        const queued = this.rxReorderBuf.get(this.expectedRxPacketId);
        this.rxReorderBuf.delete(this.expectedRxPacketId);
        this._pushControlPayloadToTls(queued);
        this.expectedRxPacketId = (this.expectedRxPacketId + 1) >>> 0;
      }
    } else if (!this.rxReorderBuf.has(msgPid)) {
      this.rxReorderBuf.set(msgPid, Buffer.from(payload));
    }
  }

  _pushControlPayloadToTls(payload) {
    if (!this.tlsTransport || !payload || payload.length === 0) return;
    this.tlsTransport.push(Buffer.from(payload));
  }

  _verifyServerCert(_host, cert) {
    if (this.config.remoteCertTls === "server") {
      const eku = cert?.ext_key_usage;
      // OpenVPN requires Extended Key Usage to include serverAuth OID (1.3.6.1.5.5.7.3.1);
      // absent EKU must not pass remote-cert-tls server.
      if (!Array.isArray(eku) || !eku.includes("1.3.6.1.5.5.7.3.1")) {
        return new Error(
          "Server certificate failed remote-cert-tls server check (missing TLS Web Server Authentication EKU)",
        );
      }
    }
    if (this.config.verifyX509Name) {
      const { name, type } = this.config.verifyX509Name;
      const cn = typeof cert?.subject?.CN === "string" ? cert.subject.CN : "";
      if (type === "name") {
        if (cn !== name) {
          return new Error(`Server certificate CN "${cn}" does not match verify-x509-name "${name}"`);
        }
        return undefined;
      }
      if (type === "name-prefix") {
        if (!cn.startsWith(name)) {
          return new Error(`Server certificate CN "${cn}" does not start with "${name}"`);
        }
        return undefined;
      }
      if (type === "subject" || type === "subject-prefix") {
        let rdns = [];
        if (cert?.raw && typeof crypto.X509Certificate === "function") {
          try {
            const x509 = new crypto.X509Certificate(cert.raw);
            rdns = String(x509.subject || "")
              .split(/\r?\n/)
              .map((line) => line.trim())
              .filter(Boolean);
          } catch {
            rdns = [];
          }
        }
        if (rdns.length === 0 && cert?.subject && typeof cert.subject === "object") {
          for (const [k, v] of Object.entries(cert.subject)) {
            if (Array.isArray(v)) {
              for (const item of v) rdns.push(`${k}=${item}`);
            } else if (v !== undefined && v !== null) {
              rdns.push(`${k}=${v}`);
            }
          }
        }
        const commaSubject = rdns.join(", ");
        const slashSubject = rdns.length > 0 ? `/${rdns.join("/")}` : "";
        const expected = String(name || "").trim();
        const isSlash = expected.startsWith("/");
        const actualNormalized = isSlash ? slashSubject : commaSubject;
        const expectedNormalized = isSlash
          ? expected
          : expected.split(/\s*,\s*/).filter(Boolean).join(", ");
        const matched =
          type === "subject"
            ? actualNormalized.length > 0 && actualNormalized === expectedNormalized
            : actualNormalized.length > 0 && actualNormalized.startsWith(expectedNormalized);
        if (!matched) {
          return new Error(
            `Server certificate subject "${actualNormalized}" does not match verify-x509-name "${expected}" (${type})`,
          );
        }
        return undefined;
      }
      return new Error(`Unsupported verify-x509-name mode: "${type}"`);
    }
    return undefined;
  }

  _beginTlsHandshake() {
    if (this.closed) return;
    this.keyExchangeState = "tls_handshake";

    const self = this;
    this.tlsTransport = new Duplex({
      read() {},
      write(chunk, _enc, cb) {
        const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
        for (let off = 0; off < buf.length; off += MAX_CONTROL_PAYLOAD_BYTES) {
          const slice = buf.subarray(off, Math.min(off + MAX_CONTROL_PAYLOAD_BYTES, buf.length));
          self._sendReliableControl(OPCODES.P_CONTROL_V1, slice);
        }
        cb();
      },
    });

    const clientCertChain =
      this.config.cert && this.config.extraCerts
        ? `${this.config.cert.trimEnd()}\n${this.config.extraCerts.trimStart()}`
        : this.config.cert || undefined;

    const tlsOpts = {
      socket: this.tlsTransport,
      ca: this.config.ca || undefined,
      cert: clientCertChain,
      key: this.config.key || undefined,
      passphrase: this.privateKeyPassphrase,
      rejectUnauthorized: true,
      checkServerIdentity: (host, cert) => this._verifyServerCert(host, cert),
    };
    if (this.config.tlsMinVersion === "1.3") tlsOpts.minVersion = "TLSv1.3";
    else if (this.config.tlsMinVersion === "1.2") tlsOpts.minVersion = "TLSv1.2";

    const tlsSocket = tls.connect(tlsOpts);
    this.tlsSocket = tlsSocket;

    tlsSocket.on("secureConnect", () => {
      if (this.closed || this.tlsSocket !== tlsSocket) return;
      this._sendKeyMethod2ClientHello();
    });

    tlsSocket.on("data", (chunk) => {
      if (this.closed || this.tlsSocket !== tlsSocket) return;
      this._onTlsPlaintext(chunk);
    });

    tlsSocket.on("error", (err) => {
      if (this.closed || this.tlsSocket !== tlsSocket) return;
      this._fail(new Error(`OpenVPN TLS error: ${err.message}`));
    });
  }

  _buildClientOptionsString() {
    const protoStr = this.proto === "tcp" ? "TCPv4_CLIENT" : "UDPv4";
    const cipher = this.config.cipher || "AES-256-CBC";
    const auth = this.config.auth || "SHA1";
    const parts = [
      "V4",
      "dev-type tun",
      `link-mtu ${this.config.mtu || 1559}`,
      `tun-mtu ${this.config.tunMtu || 1500}`,
      `proto ${protoStr}`,
      `cipher ${cipher}`,
      `auth ${auth}`,
      "keysize 256",
      "key-method 2",
      "tls-client",
    ];
    return parts.join(",");
  }

  _buildPeerInfo() {
    const ciphers = this.config.dataCiphers?.length
      ? this.config.dataCiphers.filter((c) => SUPPORTED_DATA_CIPHERS.includes(c))
      : SUPPORTED_DATA_CIPHERS;
    const cipherList = ciphers.length > 0 ? ciphers.join(":") : SUPPORTED_DATA_CIPHERS.join(":");
    const plat =
      process.platform === "darwin" ? "mac" : process.platform === "win32" ? "win" : "linux";
    return [
      "IV_VER=2.6.0",
      `IV_PLAT=${plat}`,
      "IV_NCP=2",
      `IV_CIPHERS=${cipherList}`,
      `IV_PROTO=${IV_PROTO_VALUE}`,
      "",
    ].join("\n");
  }

  _sendKeyMethod2ClientHello() {
    this.keyExchangeState = "key_exchange";
    const preMaster = crypto.randomBytes(48);
    const clientRandom1 = crypto.randomBytes(32);
    const clientRandom2 = crypto.randomBytes(32);

    this.pendingKeyMaterial = {
      preMaster,
      clientRandom1,
      clientRandom2,
      serverRandom1: null,
      serverRandom2: null,
      serverOptions: null,
    };

    const optionsBuf = writeOvpnString(this._buildClientOptionsString());
    const userBuf = writeOvpnString(this.authTokenUser ?? this.username);
    const passBuf = writeOvpnString(this.authToken ?? this.password);
    const peerInfoBuf = writeOvpnString(this._buildPeerInfo());

    const msg = Buffer.concat([
      Buffer.from([0x00, 0x00, 0x00, 0x00, 0x02]),
      preMaster,
      clientRandom1,
      clientRandom2,
      optionsBuf,
      userBuf,
      passBuf,
      peerInfoBuf,
    ]);

    this.tlsSocket.write(msg);
  }

  _onTlsPlaintext(chunk) {
    this.tlsRxBuffer = this.tlsRxBuffer.length === 0
      ? Buffer.from(chunk)
      : Buffer.concat([this.tlsRxBuffer, chunk]);

    if (this.keyExchangeState === "key_exchange") {
      // Server Key Method 2 reply: [4B zero][1B method=2][32B r1][32B r2][optStr][optional user/pass]
      if (this.tlsRxBuffer.length < 4 + 1 + 32 + 32 + 2) return;
      const keyMethod = this.tlsRxBuffer[4];
      if (keyMethod !== 2) {
        this._fail(new Error(`Unsupported OpenVPN server key method: ${keyMethod}`));
        return;
      }
      const serverRandom1 = Buffer.from(this.tlsRxBuffer.subarray(5, 37));
      const serverRandom2 = Buffer.from(this.tlsRxBuffer.subarray(37, 69));
      const optParsed = readOvpnString(this.tlsRxBuffer, 69);
      if (!optParsed) return; // Wait for more TLS bytes

      let nextOffset = optParsed.nextOffset;
      // OpenVPN servers often append two empty 0x0000 strings for username/password
      if (nextOffset + 4 <= this.tlsRxBuffer.length) {
        const u = readOvpnString(this.tlsRxBuffer, nextOffset);
        if (u) {
          const p = readOvpnString(this.tlsRxBuffer, u.nextOffset);
          if (p) nextOffset = p.nextOffset;
        }
      }

      this.tlsRxBuffer = this.tlsRxBuffer.subarray(nextOffset);
      this.pendingKeyMaterial.serverRandom1 = serverRandom1;
      this.pendingKeyMaterial.serverRandom2 = serverRandom2;
      this.pendingKeyMaterial.serverOptions = parseServerOptionsString(optParsed.value);

      if (this.pendingKeyMaterial.serverOptions.cipher && !this.initialReady) {
        this.negotiatedCipher = this.pendingKeyMaterial.serverOptions.cipher.toUpperCase();
      }
      if (this.pendingKeyMaterial.serverOptions.auth && !this.initialReady) {
        this.negotiatedAuth = this.pendingKeyMaterial.serverOptions.auth.toUpperCase();
      }

      if (this.initialReady || !this.config.pull) {
        // Renegotiation (soft reset) or non-pull mode: finalize keys immediately
        this._finalizeDataChannel();
        return;
      }

      // Initial pull negotiation: send PUSH_REQUEST\0
      this.keyExchangeState = "push_wait";
      this.pushReplyState = {
        ifconfigIp: null,
        ifconfigParam2: null,
        topology: "net30",
        cipher: null,
        peerId: null,
        dnsServers: [],
        routes: [],
        routeGateway: null,
        ping: null,
        pingRestart: null,
        keyDerivation: null,
        compress: null,
        pushContinuation: 1,
      };
      this._sendPushRequest();
    }

    // Drain NUL-terminated control messages (PUSH_REPLY, AUTH_FAILED, RESTART, etc.)
    if (this.keyExchangeState === "push_wait" || this.keyExchangeState === "established") {
      this._drainTlsControlMessages();
    }
  }

  _sendPushRequest() {
    if (this.closed || !this.tlsSocket || this.keyExchangeState !== "push_wait") return;
    this.tlsSocket.write(Buffer.from("PUSH_REQUEST\0", "ascii"));
    if (this.pushRetryTimer) clearTimeout(this.pushRetryTimer);
    this.pushRetryTimer = setTimeout(() => {
      if (this.keyExchangeState === "push_wait" && !this.closed) {
        this._sendPushRequest();
      }
    }, 2000);
    this.pushRetryTimer.unref?.();
  }

  _drainTlsControlMessages() {
    while (this.tlsRxBuffer.length > 0) {
      const nulIdx = this.tlsRxBuffer.indexOf(0x00);
      if (nulIdx === -1) break;
      const msg = this.tlsRxBuffer.subarray(0, nulIdx).toString("utf8").trim();
      this.tlsRxBuffer = this.tlsRxBuffer.subarray(nulIdx + 1);
      if (!msg) continue;

      if (msg.startsWith("AUTH_FAILED")) {
        const reason = msg.includes(",") ? msg.slice(msg.indexOf(",") + 1).trim() : "";
        this._fail(
          new Error(
            reason
              ? `OpenVPN authentication failed: ${reason}`
              : "OpenVPN authentication failed (check username, password, or client certificate)",
          ),
        );
        return;
      }

      if (msg.startsWith("PUSH_REPLY")) {
        if (this.pushRetryTimer) {
          clearTimeout(this.pushRetryTimer);
          this.pushRetryTimer = null;
        }
        const rawBody = msg.slice("PUSH_REPLY".length).replace(/^,/, "");
        const directives = rawBody.split(",");
        if (!this.pushReplyState) {
          this.pushReplyState = {
            ifconfigIp: null,
            ifconfigParam2: null,
            topology: "net30",
            cipher: null,
            peerId: null,
            dnsServers: [],
            routes: [],
            routeGateway: null,
            ping: null,
            pingRestart: null,
            keyDerivation: null,
            compress: null,
            pushContinuation: 1,
          };
        }
        this.pushReplyState.pushContinuation = 1;
        parsePushReplyDirectives(directives, this.pushReplyState);

        if (this.pushReplyState.pushContinuation === 2) {
          // Multi-part PUSH_REPLY: wait for final part
          continue;
        }

        const pr = this.pushReplyState;
        if (pr.ifconfigIp) this.assignedIp = pr.ifconfigIp;
        if (pr.cipher) this.negotiatedCipher = pr.cipher;
        if (pr.peerId !== null) this.negotiatedPeerId = pr.peerId;
        if (pr.keyDerivation === "tls-ekm") this.negotiatedKeyDerivation = "tls-ekm";
        if (pr.compress) this.negotiatedCompress = pr.compress;
        if (pr.authToken) this.authToken = pr.authToken;
        if (pr.authTokenUser) this.authTokenUser = pr.authTokenUser;
        if (pr.dnsServers.length > 0) {
          this.pushedDns = [...new Set([...pr.dnsServers, ...this.pushedDns])];
        }
        if (!this.config.routeNoPull && pr.routes.length > 0) {
          this.pushedRoutes.push(...pr.routes);
        }
        if (pr.ping !== null) this.pingIntervalSec = pr.ping;
        if (pr.pingRestart !== null) this.pingRestartSec = pr.pingRestart;

        if (this.negotiatedCompress && !["stub", "stub-v2", "migrate"].includes(this.negotiatedCompress)) {
          this._fail(
            new Error(
              `Server pushed unsupported compression mode "${this.negotiatedCompress}". Configure the server or profile without LZO/LZ4 compression.`,
            ),
          );
          return;
        }

        this._finalizeDataChannel();
      }
    }
  }

  _finalizeDataChannel() {
    if (!this.pendingKeyMaterial) return;
    let keys;
    try {
      if (this.negotiatedKeyDerivation === "tls-ekm") {
        keys = deriveEkmKeys(this.tlsSocket, false);
      } else {
        keys = deriveKeyMethod2Keys({
          preMaster: this.pendingKeyMaterial.preMaster,
          clientRandom1: this.pendingKeyMaterial.clientRandom1,
          serverRandom1: this.pendingKeyMaterial.serverRandom1,
          clientRandom2: this.pendingKeyMaterial.clientRandom2,
          serverRandom2: this.pendingKeyMaterial.serverRandom2,
          clientSid: this.clientSid,
          serverSid: this.serverSid,
          isServer: false,
        });
      }
    } catch (err) {
      this._fail(new Error(`OpenVPN key derivation failed: ${err.message}`));
      return;
    }

    let dataCipher;
    try {
      dataCipher = new DataChannelCipher({
        cipherName: this.negotiatedCipher,
        authName: this.negotiatedAuth,
        keyId: this.currentKeyId,
        peerId: this.negotiatedPeerId,
        compress: this.negotiatedCompress,
        keys,
      });
    } catch (err) {
      this._fail(err);
      return;
    }

    this.pendingKeyMaterial = null;
    this.keyExchangeState = "established";
    this._scheduleRenegotiation();

    if (!this.initialReady) {
      this.initialReady = true;
      const configuredMtu = this.config.tunMtu || 1500;
      this.emit("ready", {
        assignedIp: this.assignedIp || "10.8.0.2",
        tunMtu: Math.min(configuredMtu, this.pushReplyState?.tunMtu ?? configuredMtu),
        cipher: this.negotiatedCipher,
        peerId: this.negotiatedPeerId,
        dnsServers: [...this.pushedDns],
        routes: [...this.pushedRoutes],
        ping: this.pingIntervalSec,
        pingRestart: this.pingRestartSec,
        keyId: this.currentKeyId,
        dataCipher,
      });
    } else {
      this.emit("rekey", {
        keyId: this.currentKeyId,
        dataCipher,
      });
    }
  }

  _scheduleRenegotiation() {
    if (this.renegTimer) {
      clearTimeout(this.renegTimer);
      this.renegTimer = null;
    }
    const sec = this.config.renegSec;
    if (!sec || sec <= 0) return;
    this.renegTimer = setTimeout(() => {
      if (this.closed || this.keyExchangeState !== "established") return;
      // Next key_id wraps 1..7 (0 is reserved for initial hard reset)
      const nextKeyId = (this.currentKeyId % 7) + 1;
      this._startKeyEpoch(nextKeyId, true);
    }, sec * 1000);
    this.renegTimer.unref?.();
  }

  _teardownTlsEpoch() {
    if (this.retransmitTimer) {
      clearInterval(this.retransmitTimer);
      this.retransmitTimer = null;
    }
    if (this.ackFlushTimer) {
      clearTimeout(this.ackFlushTimer);
      this.ackFlushTimer = null;
    }
    if (this.pushRetryTimer) {
      clearTimeout(this.pushRetryTimer);
      this.pushRetryTimer = null;
    }
    if (this.tlsSocket) {
      try {
        this.tlsSocket.removeAllListeners();
        this.tlsSocket.destroy();
      } catch {
        // Ignore
      }
      this.tlsSocket = null;
    }
    if (this.tlsTransport) {
      try {
        this.tlsTransport.destroy();
      } catch {
        // Ignore
      }
      this.tlsTransport = null;
    }
  }

  _fail(err) {
    if (this.closed) return;
    this.close();
    this.emit("error", err instanceof Error ? err : new Error(String(err)));
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    if (this.renegTimer) {
      clearTimeout(this.renegTimer);
      this.renegTimer = null;
    }
    this._teardownTlsEpoch();
    this.unacked.clear();
    this.rxReorderBuf.clear();
    this.emit("close");
  }
}

module.exports = {
  OvpnControlChannel,
  writeOvpnString,
  readOvpnString,
  parsePushReplyDirectives,
};
