"use strict";

const crypto = require("node:crypto");

const OPCODES = {
  P_CONTROL_HARD_RESET_CLIENT_V1: 1,
  P_CONTROL_HARD_RESET_SERVER_V1: 2,
  P_CONTROL_SOFT_RESET_V1: 3,
  P_CONTROL_V1: 4,
  P_ACK_V1: 5,
  P_DATA_V1: 6,
  P_CONTROL_HARD_RESET_CLIENT_V2: 7,
  P_CONTROL_HARD_RESET_SERVER_V2: 8,
  P_DATA_V2: 9,
  P_CONTROL_HARD_RESET_CLIENT_V3: 10,
};

// OpenVPN standard keepalive ping payload (16 bytes)
const OVPN_PING_PAYLOAD = Buffer.from([
  0x2a, 0x18, 0x7b, 0xf3, 0x64, 0x1e, 0xb4, 0xcb,
  0x07, 0xed, 0x2d, 0x0a, 0x98, 0x1f, 0xc7, 0x48,
]);

const DIGEST_INFO = {
  MD5: { nodeName: "md5", length: 16 },
  SHA1: { nodeName: "sha1", length: 20 },
  SHA224: { nodeName: "sha224", length: 28 },
  SHA256: { nodeName: "sha256", length: 32 },
  SHA384: { nodeName: "sha384", length: 48 },
  SHA512: { nodeName: "sha512", length: 64 },
};

const CIPHER_SPECS = {
  "AES-256-GCM": { nodeName: "aes-256-gcm", keyLen: 32, ivLen: 12, tagLen: 16, aead: true },
  "AES-192-GCM": { nodeName: "aes-192-gcm", keyLen: 24, ivLen: 12, tagLen: 16, aead: true },
  "AES-128-GCM": { nodeName: "aes-128-gcm", keyLen: 16, ivLen: 12, tagLen: 16, aead: true },
  "CHACHA20-POLY1305": { nodeName: "chacha20-poly1305", keyLen: 32, ivLen: 12, tagLen: 16, aead: true },
  "AES-256-CBC": { nodeName: "aes-256-cbc", keyLen: 32, ivLen: 16, tagLen: 0, aead: false },
  "AES-192-CBC": { nodeName: "aes-192-cbc", keyLen: 24, ivLen: 16, tagLen: 0, aead: false },
  "AES-128-CBC": { nodeName: "aes-128-cbc", keyLen: 16, ivLen: 16, tagLen: 0, aead: false },
};

function getDigestInfo(authName) {
  const key = String(authName || "SHA1").trim().toUpperCase().replace(/[^A-Z0-9]/g, "");
  const info = DIGEST_INFO[key];
  if (!info) {
    throw new Error(`Unsupported OpenVPN HMAC digest: ${authName}`);
  }
  return info;
}

function getCipherSpec(cipherName) {
  const normalized = String(cipherName || "AES-256-GCM").trim().toUpperCase();
  const spec = CIPHER_SPECS[normalized];
  if (!spec) {
    throw new Error(`Unsupported OpenVPN data cipher: ${cipherName}`);
  }
  return { name: normalized, ...spec };
}

/**
 * Parse an `-----BEGIN OpenVPN Static key V1-----` PEM/hex block into 256 bytes
 * split into directional send/receive cipher and HMAC keys.
 * @param {string} staticKeyText
 * @param {0 | 1 | null} keyDirection
 * @returns {{ sendCipherKey: Buffer, sendHmacKey: Buffer, recvCipherKey: Buffer, recvHmacKey: Buffer }}
 */
function parseStaticKey(staticKeyText, keyDirection) {
  const lines = String(staticKeyText || "").split(/\r?\n/);
  const hexParts = [];
  let inside = false;
  for (const raw of lines) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    if (line.includes("BEGIN OpenVPN Static key")) {
      inside = true;
      continue;
    }
    if (line.includes("END OpenVPN Static key")) {
      break;
    }
    if (inside || /^[0-9a-fA-F]+$/.test(line)) {
      hexParts.push(line);
    }
  }
  const hex = hexParts.join("");
  if (hex.length !== 512) {
    throw new Error(`Invalid OpenVPN static key length (${hex.length / 2} bytes, expected 256)`);
  }
  const rawKey = Buffer.from(hex, "hex");
  const cipher0 = rawKey.subarray(0, 64);
  const hmac0 = rawKey.subarray(64, 128);
  const cipher1 = rawKey.subarray(128, 192);
  const hmac1 = rawKey.subarray(192, 256);

  if (keyDirection === 1) {
    // Client (KEY_DIRECTION_INVERSE): send with key1, recv with key0
    return {
      sendCipherKey: cipher1,
      sendHmacKey: hmac1,
      recvCipherKey: cipher0,
      recvHmacKey: hmac0,
    };
  }
  if (keyDirection === 0) {
    // Server (KEY_DIRECTION_NORMAL): send with key0, recv with key1
    return {
      sendCipherKey: cipher0,
      sendHmacKey: hmac0,
      recvCipherKey: cipher1,
      recvHmacKey: hmac1,
    };
  }
  // Bidirectional: both directions use key0
  return {
    sendCipherKey: cipher0,
    sendHmacKey: hmac0,
    recvCipherKey: cipher0,
    recvHmacKey: hmac0,
  };
}

/**
 * 64-entry sliding window replay detector for 32-bit unsigned packet IDs.
 */
class ReplayWindow {
  constructor() {
    this.maxId = 0;
    this.bitmap = 0n;
  }

  /**
   * Check and record `packetId`. Returns true if valid (not a replay), false if duplicate/too old.
   * @param {number} packetId
   * @returns {boolean}
   */
  accept(packetId) {
    if (packetId === 0) return false;
    if (packetId > this.maxId) {
      const shift = BigInt(packetId - this.maxId);
      if (shift >= 64n) {
        this.bitmap = 1n;
      } else {
        this.bitmap = ((this.bitmap << shift) | 1n) & ((1n << 64n) - 1n);
      }
      this.maxId = packetId;
      return true;
    }
    const diff = this.maxId - packetId;
    if (diff >= 64) return false;
    const mask = 1n << BigInt(diff);
    if ((this.bitmap & mask) !== 0n) return false;
    this.bitmap |= mask;
    return true;
  }
}

/**
 * OpenVPN `tls-auth` control-channel HMAC wrapper/unwrapper.
 */
class TlsAuthCodec {
  /**
   * @param {{ staticKey: string, keyDirection: 0 | 1 | null, auth?: string }} options
   */
  constructor({ staticKey, keyDirection, auth = "SHA1" }) {
    const digest = getDigestInfo(auth);
    this.algo = digest.nodeName;
    this.digestLen = digest.length;
    const keys = parseStaticKey(staticKey, keyDirection);
    this.sendHmacKey = keys.sendHmacKey.subarray(0, this.digestLen);
    this.recvHmacKey = keys.recvHmacKey.subarray(0, this.digestLen);
    this.txPacketId = 0;
    this.txTimestamp = Math.floor(Date.now() / 1000);
    this.rxReplay = new ReplayWindow();
  }

  /**
   * Wrap a plain control packet `[header(1B)][sessionId(8B)][body...]` with tls-auth HMAC.
   * Wire output: `[header(1B)][sessionId(8B)][hmac(digestLen)][pid(4B)][ts(4B)][body...]`
   * @param {Buffer} headerAndSid 9-byte `[header, sessionId]`
   * @param {Buffer} body control packet body starting at ack_count
   * @returns {Buffer}
   */
  wrap(headerAndSid, body) {
    this.txPacketId = (this.txPacketId + 1) >>> 0;
    const pidTs = Buffer.allocUnsafe(8);
    pidTs.writeUInt32BE(this.txPacketId, 0);
    pidTs.writeUInt32BE(this.txTimestamp, 4);

    // OpenVPN swap_hmac computes HMAC over: pidTs || headerAndSid || body
    const hmac = crypto.createHmac(this.algo, this.sendHmacKey);
    hmac.update(pidTs);
    hmac.update(headerAndSid);
    hmac.update(body);
    const digest = hmac.digest();

    return Buffer.concat([headerAndSid, digest, pidTs, body]);
  }

  /**
   * Unwrap and authenticate a tls-auth control packet.
   * @param {Buffer} packet full raw OpenVPN packet
   * @returns {{ headerAndSid: Buffer, body: Buffer }}
   */
  unwrap(packet) {
    const minLen = 9 + this.digestLen + 8;
    if (packet.length < minLen) {
      throw new Error("tls-auth packet too short");
    }
    const headerAndSid = packet.subarray(0, 9);
    const recvHmac = packet.subarray(9, 9 + this.digestLen);
    const pidTs = packet.subarray(9 + this.digestLen, 9 + this.digestLen + 8);
    const body = packet.subarray(9 + this.digestLen + 8);

    const hmac = crypto.createHmac(this.algo, this.recvHmacKey);
    hmac.update(pidTs);
    hmac.update(headerAndSid);
    hmac.update(body);
    const expected = hmac.digest();

    if (!crypto.timingSafeEqual(recvHmac, expected)) {
      throw new Error("tls-auth HMAC verification failed");
    }

    const pid = pidTs.readUInt32BE(0);
    // Note: replay checks on control channel are lenient across hard resets if pid === 1
    if (pid !== 1 && !this.rxReplay.accept(pid)) {
      throw new Error(`tls-auth replay packet detected (pid=${pid})`);
    }

    return { headerAndSid, body };
  }
}

/**
 * OpenVPN `tls-crypt` control-channel AES-256-CTR + HMAC-SHA256 wrapper/unwrapper.
 */
class TlsCryptCodec {
  /**
   * @param {{ staticKey: string, isServer?: boolean }} options
   */
  constructor({ staticKey, isServer = false }) {
    // tls-crypt always uses direction 1 for client and direction 0 for server
    const keys = parseStaticKey(staticKey, isServer ? 0 : 1);
    this.sendCipherKey = keys.sendCipherKey.subarray(0, 32);
    this.sendHmacKey = keys.sendHmacKey.subarray(0, 32);
    this.recvCipherKey = keys.recvCipherKey.subarray(0, 32);
    this.recvHmacKey = keys.recvHmacKey.subarray(0, 32);
    this.txPacketId = 0;
    this.txTimestamp = Math.floor(Date.now() / 1000);
    this.rxReplay = new ReplayWindow();
  }

  /**
   * Wire output: `[header(1B)][sessionId(8B)][pid(4B)][ts(4B)][hmac_sha256(32B)][ciphertext]`
   * @param {Buffer} headerAndSid 9-byte `[header, sessionId]`
   * @param {Buffer} body control packet body starting at ack_count
   * @returns {Buffer}
   */
  wrap(headerAndSid, body) {
    this.txPacketId = (this.txPacketId + 1) >>> 0;
    const pidTs = Buffer.allocUnsafe(8);
    pidTs.writeUInt32BE(this.txPacketId, 0);
    pidTs.writeUInt32BE(this.txTimestamp, 4);

    const hmac = crypto.createHmac("sha256", this.sendHmacKey);
    hmac.update(headerAndSid);
    hmac.update(pidTs);
    hmac.update(body);
    const tag = hmac.digest(); // 32 bytes

    const iv = tag.subarray(0, 16);
    const cipher = crypto.createCipheriv("aes-256-ctr", this.sendCipherKey, iv);
    const ciphertext = Buffer.concat([cipher.update(body), cipher.final()]);

    return Buffer.concat([headerAndSid, pidTs, tag, ciphertext]);
  }

  /**
   * Decrypt and verify a tls-crypt control packet.
   * @param {Buffer} packet
   * @returns {{ headerAndSid: Buffer, body: Buffer }}
   */
  unwrap(packet) {
    const minLen = 9 + 8 + 32;
    if (packet.length < minLen) {
      throw new Error("tls-crypt packet too short");
    }
    const headerAndSid = packet.subarray(0, 9);
    const pidTs = packet.subarray(9, 17);
    const tag = packet.subarray(17, 49);
    const ciphertext = packet.subarray(49);

    const iv = tag.subarray(0, 16);
    const decipher = crypto.createDecipheriv("aes-256-ctr", this.recvCipherKey, iv);
    const body = Buffer.concat([decipher.update(ciphertext), decipher.final()]);

    const hmac = crypto.createHmac("sha256", this.recvHmacKey);
    hmac.update(headerAndSid);
    hmac.update(pidTs);
    hmac.update(body);
    const expected = hmac.digest();

    if (!crypto.timingSafeEqual(tag, expected)) {
      throw new Error("tls-crypt HMAC verification failed");
    }

    const pid = pidTs.readUInt32BE(0);
    if (pid !== 1 && !this.rxReplay.accept(pid)) {
      throw new Error(`tls-crypt replay packet detected (pid=${pid})`);
    }

    return { headerAndSid, body };
  }
}

/**
 * TLS 1.0 P_hash helper used by OpenVPN Key Method 2 PRF.
 */
function pHash(algo, secret, seed, outLen) {
  const chunks = [];
  let total = 0;
  let a = seed;
  while (total < outLen) {
    a = crypto.createHmac(algo, secret).update(a).digest();
    const block = crypto.createHmac(algo, secret).update(a).update(seed).digest();
    chunks.push(block);
    total += block.length;
  }
  return Buffer.concat(chunks).subarray(0, outLen);
}

/**
 * OpenVPN Key Method 2 PRF (TLS 1.0 PRF: P_MD5 XOR P_SHA1).
 */
function openvpnPrf(secret, label, clientSeed, serverSeed, clientSid, serverSid, outLen) {
  const half = Math.ceil(secret.length / 2);
  const s1 = secret.subarray(0, half);
  const s2 = secret.subarray(secret.length - half);
  const seedParts = [Buffer.from(label, "ascii"), clientSeed, serverSeed];
  if (clientSid) seedParts.push(clientSid);
  if (serverSid) seedParts.push(serverSid);
  const seed = Buffer.concat(seedParts);

  const md5Out = pHash("md5", s1, seed, outLen);
  const sha1Out = pHash("sha1", s2, seed, outLen);
  const out = Buffer.allocUnsafe(outLen);
  for (let i = 0; i < outLen; i += 1) {
    out[i] = md5Out[i] ^ sha1Out[i];
  }
  return out;
}

/**
 * Split a 256-byte `key2` buffer into directional cipher + HMAC/implicit-IV keys.
 * In OpenVPN Key Method 2 / TLS-EKM:
 * - Client encrypts with [0..63] / [64..127] and decrypts with [128..191] / [192..255]
 * - Server encrypts with [128..191] / [192..255] and decrypts with [0..63] / [64..127]
 */
function splitKey2(key2, isServer = false) {
  if (!Buffer.isBuffer(key2) || key2.length < 256) {
    throw new Error("key2 must be at least 256 bytes");
  }
  const c2s = { cipherKey: Buffer.from(key2.subarray(0, 64)), hmacKey: Buffer.from(key2.subarray(64, 128)) };
  const s2c = { cipherKey: Buffer.from(key2.subarray(128, 192)), hmacKey: Buffer.from(key2.subarray(192, 256)) };
  return isServer ? { encrypt: s2c, decrypt: c2s } : { encrypt: c2s, decrypt: s2c };
}

/**
 * Derive OpenVPN data-channel key material via Key Method 2 PRF.
 */
function deriveKeyMethod2Keys({
  preMaster,
  clientRandom1,
  serverRandom1,
  clientRandom2,
  serverRandom2,
  clientSid,
  serverSid,
  isServer = false,
}) {
  const master = openvpnPrf(
    preMaster,
    "OpenVPN master secret",
    clientRandom1,
    serverRandom1,
    null,
    null,
    48,
  );
  const key2 = openvpnPrf(
    master,
    "OpenVPN key expansion",
    clientRandom2,
    serverRandom2,
    clientSid,
    serverSid,
    256,
  );
  return splitKey2(key2, isServer);
}

/**
 * Derive OpenVPN data-channel key material via RFC 5705 TLS Exported Keying Material (`tls-ekm`).
 */
function deriveEkmKeys(tlsSocket, isServer = false) {
  if (typeof tlsSocket?.exportKeyingMaterial !== "function") {
    throw new Error("TLS socket does not support exportKeyingMaterial (tls-ekm)");
  }
  const key2 = tlsSocket.exportKeyingMaterial(256, "EXPORTER-OpenVPN-datakeys");
  return splitKey2(key2, isServer);
}

/**
 * OpenVPN Data Channel cipher handling AEAD (AES-GCM / ChaCha20-Poly1305) and CBC+HMAC,
 * with P_DATA_V1 / P_DATA_V2 framing and optional stub/stub-v2 compression headers.
 */
class DataChannelCipher {
  /**
   * @param {{
   *   cipherName: string,
   *   authName?: string,
   *   keyId?: number,
   *   peerId?: number | null,
   *   compress?: string | null,
   *   keys: { encrypt: { cipherKey: Buffer, hmacKey: Buffer }, decrypt: { cipherKey: Buffer, hmacKey: Buffer } }
   * }} options
   */
  constructor({ cipherName, authName = "SHA1", keyId = 0, peerId = null, compress = null, keys }) {
    this.spec = getCipherSpec(cipherName);
    this.keyId = keyId & 0x07;
    this.peerId = Number.isInteger(peerId) && peerId >= 0 ? peerId & 0xffffff : null;
    this.compress = compress ? String(compress).toLowerCase() : null;

    this.encCipherKey = keys.encrypt.cipherKey.subarray(0, this.spec.keyLen);
    this.decCipherKey = keys.decrypt.cipherKey.subarray(0, this.spec.keyLen);

    if (this.spec.aead) {
      this.encImplicitIv = keys.encrypt.hmacKey.subarray(0, 8);
      this.decImplicitIv = keys.decrypt.hmacKey.subarray(0, 8);
      this.digestInfo = null;
    } else {
      this.digestInfo = getDigestInfo(authName);
      this.encHmacKey = keys.encrypt.hmacKey.subarray(0, this.digestInfo.length);
      this.decHmacKey = keys.decrypt.hmacKey.subarray(0, this.digestInfo.length);
    }

    this.txPacketId = 0;
    this.rxReplay = new ReplayWindow();
  }

  _applyCompressionFraming(payload) {
    if (this.compress === "stub") {
      return Buffer.concat([Buffer.from([0xfa]), payload]);
    }
    if (this.compress === "stub-v2") {
      if (payload.length > 0 && payload[0] === 0x50) {
        return Buffer.concat([Buffer.from([0x50, 0xfa]), payload]);
      }
      return payload;
    }
    return payload;
  }

  _stripCompressionFraming(payload) {
    if (this.compress === "stub") {
      if (payload.length >= 1 && payload[0] === 0xfa) {
        return payload.subarray(1);
      }
      return payload;
    }
    if (this.compress === "stub-v2") {
      if (payload.length >= 2 && payload[0] === 0x50 && payload[1] === 0xfa) {
        return payload.subarray(2);
      }
      return payload;
    }
    return payload;
  }

  _buildHeader() {
    if (this.peerId !== null) {
      return Buffer.from([
        (OPCODES.P_DATA_V2 << 3) | this.keyId,
        (this.peerId >> 16) & 0xff,
        (this.peerId >> 8) & 0xff,
        this.peerId & 0xff,
      ]);
    }
    return Buffer.from([(OPCODES.P_DATA_V1 << 3) | this.keyId]);
  }

  /**
   * Encrypt a raw IPv4 packet (or OCC ping) into an OpenVPN P_DATA_V1/V2 wire packet.
   * @param {Buffer} plaintextPayload
   * @returns {Buffer}
   */
  encrypt(plaintextPayload) {
    if (this.txPacketId >= 0xffffffff) {
      const err = new Error("OpenVPN data-channel packet ID space exhausted; rekey required");
      err.code = "OVPN_PACKET_ID_EXHAUSTED";
      throw err;
    }
    this.txPacketId = (this.txPacketId + 1) >>> 0;

    const header = this._buildHeader();
    const payload = this._applyCompressionFraming(plaintextPayload);

    if (this.spec.aead) {
      const pidBuf = Buffer.allocUnsafe(4);
      pidBuf.writeUInt32BE(this.txPacketId, 0);
      const iv = Buffer.concat([pidBuf, this.encImplicitIv]);
      // OpenVPN AEAD AAD:
      // - P_DATA_V2: [header(4B)][pid(4B)] (8 bytes)
      // - P_DATA_V1: [pid(4B)] (4 bytes)
      const aad = this.peerId !== null ? Buffer.concat([header, pidBuf]) : pidBuf;

      const cipher = crypto.createCipheriv(this.spec.nodeName, this.encCipherKey, iv, {
        authTagLength: this.spec.tagLen,
      });
      cipher.setAAD(aad);
      const ciphertext = Buffer.concat([cipher.update(payload), cipher.final()]);
      const tag = cipher.getAuthTag();

      // OpenVPN wire layout: [header][pid(4B)][tag(16B)][ciphertext]
      return Buffer.concat([header, pidBuf, tag, ciphertext]);
    }

    // CBC + HMAC mode
    const pidBuf = Buffer.allocUnsafe(4);
    pidBuf.writeUInt32BE(this.txPacketId, 0);
    const iv = crypto.randomBytes(this.spec.ivLen);
    const cipher = crypto.createCipheriv(this.spec.nodeName, this.encCipherKey, iv);
    const ciphertext = Buffer.concat([cipher.update(pidBuf), cipher.update(payload), cipher.final()]);
    const hmac = crypto
      .createHmac(this.digestInfo.nodeName, this.encHmacKey)
      .update(iv)
      .update(ciphertext)
      .digest();

    // Wire layout: [header][hmac][iv][ciphertext]
    return Buffer.concat([header, hmac, iv, ciphertext]);
  }

  /**
   * Decrypt a P_DATA_V1 or P_DATA_V2 wire packet back to raw payload bytes.
   * @param {Buffer} packet
   * @returns {Buffer}
   */
  decrypt(packet) {
    if (!packet || packet.length < 2) {
      throw new Error("Data packet too short");
    }
    const opcode = packet[0] >> 3;
    const isV2 = opcode === OPCODES.P_DATA_V2;
    const headerLen = isV2 ? 4 : 1;
    if (packet.length <= headerLen) {
      throw new Error("Data packet missing body");
    }

    if (this.spec.aead) {
      const minLen = headerLen + 4 + this.spec.tagLen;
      if (packet.length < minLen) {
        throw new Error("AEAD data packet too short");
      }
      const header = packet.subarray(0, headerLen);
      const pidBuf = packet.subarray(headerLen, headerLen + 4);
      const tag = packet.subarray(headerLen + 4, headerLen + 4 + this.spec.tagLen);
      const ciphertext = packet.subarray(headerLen + 4 + this.spec.tagLen);

      const pid = pidBuf.readUInt32BE(0);
      const iv = Buffer.concat([pidBuf, this.decImplicitIv]);
      const aad = isV2 ? Buffer.concat([header, pidBuf]) : pidBuf;

      const decipher = crypto.createDecipheriv(this.spec.nodeName, this.decCipherKey, iv, {
        authTagLength: this.spec.tagLen,
      });
      decipher.setAAD(aad);
      decipher.setAuthTag(tag);
      const plain = Buffer.concat([decipher.update(ciphertext), decipher.final()]);

      if (!this.rxReplay.accept(pid)) {
        throw new Error(`Data packet replay detected (pid=${pid})`);
      }

      return this._stripCompressionFraming(plain);
    }

    // CBC + HMAC mode
    const hmacLen = this.digestInfo.length;
    const ivLen = this.spec.ivLen;
    if (packet.length < headerLen + hmacLen + ivLen + 16) {
      throw new Error("CBC data packet too short");
    }
    const recvHmac = packet.subarray(headerLen, headerLen + hmacLen);
    const iv = packet.subarray(headerLen + hmacLen, headerLen + hmacLen + ivLen);
    const ciphertext = packet.subarray(headerLen + hmacLen + ivLen);

    const expected = crypto
      .createHmac(this.digestInfo.nodeName, this.decHmacKey)
      .update(iv)
      .update(ciphertext)
      .digest();
    if (!crypto.timingSafeEqual(recvHmac, expected)) {
      throw new Error("Data packet HMAC verification failed");
    }

    const decipher = crypto.createDecipheriv(this.spec.nodeName, this.decCipherKey, iv);
    const decrypted = Buffer.concat([decipher.update(ciphertext), decipher.final()]);
    if (decrypted.length < 4) {
      throw new Error("Decrypted CBC payload too short");
    }
    const pid = decrypted.readUInt32BE(0);
    if (!this.rxReplay.accept(pid)) {
      throw new Error(`Data packet replay detected (pid=${pid})`);
    }
    return this._stripCompressionFraming(decrypted.subarray(4));
  }
}

function isOvpnPingPacket(payload) {
  return (
    payload &&
    payload.length === OVPN_PING_PAYLOAD.length &&
    payload.equals(OVPN_PING_PAYLOAD)
  );
}

module.exports = {
  OPCODES,
  OVPN_PING_PAYLOAD,
  getDigestInfo,
  getCipherSpec,
  parseStaticKey,
  ReplayWindow,
  TlsAuthCodec,
  TlsCryptCodec,
  openvpnPrf,
  splitKey2,
  deriveKeyMethod2Keys,
  deriveEkmKeys,
  DataChannelCipher,
  isOvpnPingPacket,
};
