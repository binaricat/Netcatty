"use strict";

const assert = require("node:assert/strict");
const { describe, it, before, after } = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const net = require("node:net");
const dgram = require("node:dgram");
const tls = require("node:tls");
const crypto = require("node:crypto");
const { Duplex } = require("node:stream");
const { execFileSync } = require("node:child_process");

const {
  OPCODES,
  TlsAuthCodec,
  TlsCryptCodec,
  deriveKeyMethod2Keys,
  deriveEkmKeys,
  DataChannelCipher,
} = require("./ovpnCrypto.cjs");
const { readOvpnString, writeOvpnString } = require("./ovpnControlChannel.cjs");
const { resolveTcpipWasmPath } = require("./lwipStack.cjs");
const { OpenVpnClient } = require("./ovpnClient.cjs");
const { VpnTunnelPool, fingerprintVpnConfig } = require("./vpnTunnelPool.cjs");

function generateTestPki() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ovpn-test-"));
  const run = (args) => execFileSync("openssl", args, { cwd: dir, stdio: "pipe" });

  // CA
  run(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.crt", "-days", "1", "-subj", "/CN=TestVPN-CA"]);

  // Server cert with EKU = serverAuth
  fs.writeFileSync(
    path.join(dir, "server.ext"),
    "basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n",
  );
  run(["req", "-newkey", "rsa:2048", "-nodes", "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=vpn-server"]);
  run(["x509", "-req", "-in", "server.csr", "-CA", "ca.crt", "-CAkey", "ca.key", "-CAcreateserial", "-out", "server.crt", "-days", "1", "-extfile", "server.ext"]);

  // Client cert with EKU = clientAuth
  fs.writeFileSync(
    path.join(dir, "client.ext"),
    "basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=clientAuth\n",
  );
  run(["req", "-newkey", "rsa:2048", "-nodes", "-keyout", "client.key", "-out", "client.csr", "-subj", "/CN=vpn-client"]);
  run(["x509", "-req", "-in", "client.csr", "-CA", "ca.crt", "-CAkey", "ca.key", "-CAcreateserial", "-out", "client.crt", "-days", "1", "-extfile", "client.ext"]);

  // 256-byte OpenVPN Static Key V1
  const keyHex = crypto.randomBytes(256).toString("hex");
  const lines = [];
  for (let i = 0; i < keyHex.length; i += 32) {
    lines.push(keyHex.slice(i, i + 32));
  }
  const staticKey = [
    "-----BEGIN OpenVPN Static key V1-----",
    ...lines,
    "-----END OpenVPN Static key V1-----",
  ].join("\n");

  const pki = {
    caCert: fs.readFileSync(path.join(dir, "ca.crt"), "utf8"),
    serverCert: fs.readFileSync(path.join(dir, "server.crt"), "utf8"),
    serverKey: fs.readFileSync(path.join(dir, "server.key"), "utf8"),
    clientCert: fs.readFileSync(path.join(dir, "client.crt"), "utf8"),
    clientKey: fs.readFileSync(path.join(dir, "client.key"), "utf8"),
    staticKey,
    cleanup() {
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
  return pki;
}

/**
 * Create a lightweight server-side lwIP WASM node hosting an echo TCP server
 * on `targetIp:targetPort` and an optional DNS responder on `dnsIp:53`.
 */
function createMockVpnBackend({ targetIp, targetPort, dnsIp, dnsRecords = {} }) {
  const wasmBytes = fs.readFileSync(resolveTcpipWasmPath());
  let exportsRef = null;
  let onPacketOut = null;
  const tcpDataQueues = new Map();
  const tcpSending = new Set();

  const copy = (buf) => {
    const ptr = exportsRef.malloc(buf.length);
    new Uint8Array(exportsRef.memory.buffer, ptr, buf.length).set(buf);
    return ptr;
  };

  const flushServerTcp = (ch) => {
    if (tcpSending.has(ch)) return;
    tcpSending.add(ch);
    try {
      const q = tcpDataQueues.get(ch);
      while (q && q.length > 0) {
        const buf = q[0];
        const p = copy(buf);
        const n = exportsRef.send_tcp_chunk(ch, p, buf.length);
        exportsRef.free(p);
        exportsRef.process_queued_packets();
        if (n <= 0) break;
        if (n < buf.length) q[0] = buf.subarray(n);
        else q.shift();
      }
    } finally {
      tcpSending.delete(ch);
    }
  };

  let dnsUdpHandle = 0;

  const imports = {
    wasi_snapshot_preview1: {
      clock_time_get: (_id, _prec, outPtr) => {
        new DataView(exportsRef.memory.buffer).setBigUint64(outPtr, BigInt(Date.now()) * 1000000n, true);
        return 0;
      },
      fd_close: () => 0,
      fd_fdstat_get: () => 0,
      fd_seek: () => 0,
      fd_write: (_fd, iovs, iovsLen, nwrittenPtr) => {
        const dv = new DataView(exportsRef.memory.buffer);
        let total = 0;
        for (let i = 0; i < iovsLen; i += 1) total += dv.getUint32(iovs + i * 8 + 4, true);
        dv.setUint32(nwrittenPtr, total, true);
        return 0;
      },
    },
    env: {
      register_loopback_interface: () => {},
      register_tap_interface: () => {},
      receive_frame: () => {},
      register_tun_interface: () => {},
      receive_packet: (_h, ptr, len) => {
        const pkt = Buffer.from(exportsRef.memory.buffer.slice(ptr, ptr + len));
        onPacketOut?.(pkt);
      },
      connected_tcp_connection: () => {},
      closed_tcp_connection: (ch) => {
        tcpDataQueues.delete(ch);
      },
      accept_tcp_connection: (_lh, ch) => {
        tcpDataQueues.set(ch, []);
      },
      receive_tcp_chunk: (ch, ptr, len) => {
        const chunk = Buffer.from(exportsRef.memory.buffer.slice(ptr, ptr + len));
        exportsRef.update_tcp_receive_buffer(ch, len);
        // Echo back prefixed or raw
        let q = tcpDataQueues.get(ch);
        if (!q) {
          q = [];
          tcpDataQueues.set(ch, q);
        }
        q.push(chunk);
        flushServerTcp(ch);
      },
      sent_tcp_chunk: (ch) => {
        flushServerTcp(ch);
      },
      receive_udp_datagram: (_h, ipPtr, port, dataPtr, dataLen) => {
        const srcIp = Buffer.from(exportsRef.memory.buffer.slice(ipPtr, ipPtr + 4));
        const req = Buffer.from(exportsRef.memory.buffer.slice(dataPtr, dataPtr + dataLen));
        // Parse QNAME from DNS query
        let off = 12;
        const labels = [];
        while (off < req.length && req[off] !== 0) {
          const l = req[off++];
          labels.push(req.subarray(off, off + l).toString("utf8"));
          off += l;
        }
        const qname = labels.join(".");
        const resolvedIp = dnsRecords[qname];
        const txId = req.readUInt16BE(0);
        const question = req.subarray(12, off + 5);
        const respParts = [Buffer.alloc(12), question];
        respParts[0].writeUInt16BE(txId, 0);
        respParts[0].writeUInt16BE(resolvedIp ? 0x8180 : 0x8183, 2);
        respParts[0].writeUInt16BE(1, 4);
        respParts[0].writeUInt16BE(resolvedIp ? 1 : 0, 6);
        if (resolvedIp) {
          const ans = Buffer.alloc(16);
          ans.writeUInt16BE(0xc00c, 0); // pointer to QNAME
          ans.writeUInt16BE(1, 2); // A
          ans.writeUInt16BE(1, 4); // IN
          ans.writeUInt32BE(60, 6); // TTL
          ans.writeUInt16BE(4, 10); // RDLENGTH
          const ipParts = resolvedIp.split(".").map(Number);
          ans[12] = ipParts[0];
          ans[13] = ipParts[1];
          ans[14] = ipParts[2];
          ans[15] = ipParts[3];
          respParts.push(ans);
        }
        const resp = Buffer.concat(respParts);
        const dp = copy(srcIp);
        const rp = copy(resp);
        exportsRef.send_udp_datagram(dnsUdpHandle, dp, port, rp, resp.length);
        exportsRef.free(dp);
        exportsRef.free(rp);
        exportsRef.process_queued_packets();
      },
      receive_icmp_echo_reply: () => 0,
    },
  };

  const inst = new WebAssembly.Instance(new WebAssembly.Module(wasmBytes), imports);
  exportsRef = inst.exports;
  exportsRef._initialize();

  const ipBytes = Buffer.from(targetIp.split(".").map(Number));
  const maskBytes = Buffer.from([0, 0, 0, 0]);
  const ipP = copy(ipBytes);
  const maskP = copy(maskBytes);
  const tun = exportsRef.create_tun_interface(ipP, maskP);
  exportsRef.free(ipP);
  exportsRef.free(maskP);

  // Start echo TCP listener on targetIp:targetPort
  const lip = copy(ipBytes);
  exportsRef.create_tcp_listener(lip, targetPort);
  exportsRef.free(lip);

  if (dnsIp) {
    const dip = copy(Buffer.from(dnsIp.split(".").map(Number)));
    dnsUdpHandle = exportsRef.open_udp_socket(dip, 53);
    exportsRef.free(dip);
  }

  let closed = false;
  let inFlush = false;
  const flushBackend = () => {
    if (closed || inFlush) return;
    inFlush = true;
    try {
      exportsRef.process_queued_packets();
    } finally {
      inFlush = false;
    }
  };

  const timer = setInterval(() => {
    if (closed) return;
    flushBackend();
    exportsRef.process_timeouts();
  }, 15);
  timer.unref?.();

  return {
    setPacketSink(fn) {
      onPacketOut = fn;
    },
    injectPacket(pkt) {
      if (closed) return;
      const p = copy(pkt);
      try {
        exportsRef.send_tun_interface(tun, p, pkt.length);
        flushBackend();
      } finally {
        exportsRef.free(p);
      }
    },
    close() {
      if (closed) return;
      closed = true;
      clearInterval(timer);
      exportsRef.remove_tun_interface(tun);
    },
  };
}

/**
 * Minimal spec-compliant OpenVPN mock server (supports TCP & UDP, tls-auth, tls-crypt,
 * Key Method 2 PRF & tls-ekm, AES-256-GCM / CHACHA20-POLY1305 / AES-256-CBC, peer-id,
 * auth-user-pass, and real L3 IP packet forwarding into `createMockVpnBackend`).
 */
async function startMockOpenVpnServer(options) {
  const {
    pki,
    proto = "tcp",
    controlMode = "tls-auth", // 'none' | 'tls-auth' | 'tls-crypt'
    auth = "SHA1",
    cipher = "AES-256-GCM",
    peerId = 42,
    useEkm = false,
    assignedIp = "10.8.0.6",
    targetIp = "10.56.1.81",
    targetPort = 2222,
    dnsIp = null,
    dnsRecords = {},
    expectedUser = null,
    expectedPass = null,
  } = options;

  const backend = createMockVpnBackend({ targetIp, targetPort, dnsIp, dnsRecords });

  function createSessionHandler(sendRaw) {
    const serverSid = crypto.randomBytes(8);
    let clientSid = null;
    let txPid = 0;
    let rxExpectedPid = 1;
    let dataCipher = null;
    let tlsServer = null;
    let tlsDuplex = null;
    let tlsBuf = Buffer.alloc(0);
    let km2Done = false;
    let clientPreMaster = null;
    let clientR1 = null;
    let clientR2 = null;
    let serverR1 = null;
    let serverR2 = null;

    let codec = null;
    if (controlMode === "tls-auth") {
      codec = new TlsAuthCodec({ staticKey: pki.staticKey, keyDirection: 0, auth });
    } else if (controlMode === "tls-crypt") {
      codec = new TlsCryptCodec({ staticKey: pki.staticKey, isServer: true });
    }

    const sendControl = (opcode, acks, msgPid, payload) => {
      const headerAndSid = Buffer.concat([Buffer.from([(opcode << 3) | 0]), serverSid]);
      const parts = [Buffer.from([acks.length])];
      for (const a of acks) {
        const b = Buffer.allocUnsafe(4);
        b.writeUInt32BE(a, 0);
        parts.push(b);
      }
      if (acks.length > 0 && clientSid) parts.push(clientSid);
      if (opcode !== OPCODES.P_ACK_V1) {
        const b = Buffer.allocUnsafe(4);
        b.writeUInt32BE(msgPid, 0);
        parts.push(b);
        if (payload?.length) parts.push(payload);
      }
      const body = Buffer.concat(parts);
      const wire = codec ? codec.wrap(headerAndSid, body) : Buffer.concat([headerAndSid, body]);
      sendRaw(wire);
    };

    backend.setPacketSink((ipPkt) => {
      if (!dataCipher) return;
      sendRaw(dataCipher.encrypt(ipPkt));
    });

    const startTls = () => {
      tlsDuplex = new Duplex({
        read() {},
        write(chunk, _enc, cb) {
          const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
          for (let off = 0; off < buf.length; off += 900) {
            const slice = buf.subarray(off, Math.min(off + 900, buf.length));
            sendControl(OPCODES.P_CONTROL_V1, [], txPid++, slice);
          }
          cb();
        },
      });
      tlsServer = new tls.TLSSocket(tlsDuplex, {
        isServer: true,
        ca: pki.caCert,
        cert: pki.serverCert,
        key: pki.serverKey,
        requestCert: true,
        rejectUnauthorized: true,
      });
      tlsServer.on("data", (chunk) => {
        tlsBuf = Buffer.concat([tlsBuf, chunk]);
        if (!km2Done) {
          if (tlsBuf.length < 4 + 1 + 48 + 32 + 32 + 2) return;
          clientPreMaster = Buffer.from(tlsBuf.subarray(5, 53));
          clientR1 = Buffer.from(tlsBuf.subarray(53, 85));
          clientR2 = Buffer.from(tlsBuf.subarray(85, 117));
          const opt = readOvpnString(tlsBuf, 117);
          if (!opt) return;
          const user = readOvpnString(tlsBuf, opt.nextOffset);
          if (!user) return;
          const pass = readOvpnString(tlsBuf, user.nextOffset);
          if (!pass) return;
          const peerInfo = readOvpnString(tlsBuf, pass.nextOffset);
          if (!peerInfo) return;
          tlsBuf = tlsBuf.subarray(peerInfo.nextOffset);
          km2Done = true;

          if (expectedUser !== null && (user.value !== expectedUser || pass.value !== expectedPass)) {
            serverR1 = crypto.randomBytes(32);
            serverR2 = crypto.randomBytes(32);
            const km2Reply = Buffer.concat([
              Buffer.from([0, 0, 0, 0, 2]),
              serverR1,
              serverR2,
              writeOvpnString("V4,dev-type tun"),
              writeOvpnString(""),
              writeOvpnString(""),
            ]);
            tlsServer.write(km2Reply);
            tlsServer.write(Buffer.from("AUTH_FAILED,Bad credentials\0", "utf8"));
            return;
          }

          serverR1 = crypto.randomBytes(32);
          serverR2 = crypto.randomBytes(32);
          const km2Reply = Buffer.concat([
            Buffer.from([0, 0, 0, 0, 2]),
            serverR1,
            serverR2,
            writeOvpnString(`V4,dev-type tun,cipher ${cipher},auth ${auth}`),
            writeOvpnString(""),
            writeOvpnString(""),
          ]);
          tlsServer.write(km2Reply);
        }

        // Check for PUSH_REQUEST\0
        const nul = tlsBuf.indexOf(0x00);
        if (nul !== -1) {
          const msg = tlsBuf.subarray(0, nul).toString("utf8");
          tlsBuf = tlsBuf.subarray(nul + 1);
          if (msg === "PUSH_REQUEST") {
            const directives = [
              `ifconfig ${assignedIp} 255.255.255.0`,
              "topology subnet",
              `cipher ${cipher}`,
              "ping 10",
              "ping-restart 60",
            ];
            if (peerId !== null) directives.push(`peer-id ${peerId}`);
            if (useEkm) directives.push("key-derivation tls-ekm");
            if (dnsIp) directives.push(`dhcp-option DNS ${dnsIp}`);

            const keys = useEkm
              ? deriveEkmKeys(tlsServer, true)
              : deriveKeyMethod2Keys({
                  preMaster: clientPreMaster,
                  clientRandom1: clientR1,
                  serverRandom1: serverR1,
                  clientRandom2: clientR2,
                  serverRandom2: serverR2,
                  clientSid,
                  serverSid,
                  isServer: true,
                });

            dataCipher = new DataChannelCipher({
              cipherName: cipher,
              authName: auth,
              keyId: 0,
              peerId,
              keys,
            });

            tlsServer.write(Buffer.from(`PUSH_REPLY,${directives.join(",")}\0`, "utf8"));
          }
        }
      });
    };

    return {
      onWirePacket(pkt) {
        const opcode = pkt[0] >> 3;
        if (opcode === OPCODES.P_DATA_V1 || opcode === OPCODES.P_DATA_V2) {
          if (!dataCipher) return;
          const plain = dataCipher.decrypt(pkt);
          if (plain.length >= 20 && (plain[0] >> 4) === 4) {
            backend.injectPacket(plain);
          }
          return;
        }
        const { headerAndSid, body } = codec ? codec.unwrap(pkt) : { headerAndSid: pkt.subarray(0, 9), body: pkt.subarray(9) };
        const op = headerAndSid[0] >> 3;
        const sid = headerAndSid.subarray(1, 9);
        let off = 0;
        const ackCnt = body[off++];
        off += ackCnt * 4;
        if (ackCnt > 0) off += 8;
        if (op === OPCODES.P_ACK_V1) return;
        const msgPid = body.readUInt32BE(off);
        off += 4;
        const payload = body.subarray(off);

        if (op === OPCODES.P_CONTROL_HARD_RESET_CLIENT_V2) {
          clientSid = Buffer.from(sid);
          sendControl(OPCODES.P_CONTROL_HARD_RESET_SERVER_V2, [msgPid], txPid++, Buffer.alloc(0));
          startTls();
          return;
        }
        if (op === OPCODES.P_CONTROL_V1) {
          sendControl(OPCODES.P_ACK_V1, [msgPid], 0, null);
          if (msgPid === rxExpectedPid) {
            rxExpectedPid += 1;
            tlsDuplex?.push(Buffer.from(payload));
          }
        }
      },
      close() {
        try { tlsServer?.destroy(); } catch { /* ignore */ }
      },
    };
  }

  if (proto === "tcp") {
    const activeSessions = new Set();
    const server = net.createServer((sock) => {
      sock.on("error", () => {});
      let rx = Buffer.alloc(0);
      const handler = createSessionHandler((pkt) => {
        if (sock.destroyed || !sock.writable) return;
        const frame = Buffer.allocUnsafe(2 + pkt.length);
        frame.writeUInt16BE(pkt.length, 0);
        pkt.copy(frame, 2);
        sock.write(frame);
      });
      activeSessions.add(handler);
      sock.on("data", (chunk) => {
        rx = Buffer.concat([rx, chunk]);
        while (rx.length >= 2) {
          const len = rx.readUInt16BE(0);
          if (rx.length < 2 + len) break;
          const pkt = Buffer.from(rx.subarray(2, 2 + len));
          rx = rx.subarray(2 + len);
          handler.onWirePacket(pkt);
        }
      });
      sock.on("close", () => {
        handler.close();
        activeSessions.delete(handler);
      });
    });

    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    const port = server.address().port;
    return {
      port,
      close: () =>
        new Promise((resolve) => {
          for (const s of activeSessions) s.close();
          backend.close();
          server.close(() => resolve());
        }),
    };
  }

  // UDP server
  const udp = dgram.createSocket("udp4");
  let handler = null;
  udp.on("message", (msg, rinfo) => {
    if (!handler) {
      handler = createSessionHandler((pkt) => {
        udp.send(pkt, rinfo.port, rinfo.address);
      });
    }
    handler.onWirePacket(msg);
  });
  await new Promise((resolve) => udp.bind(0, "127.0.0.1", resolve));
  const port = udp.address().port;
  return {
    port,
    close: () =>
      new Promise((resolve) => {
        handler?.close();
        backend.close();
        udp.close(() => resolve());
      }),
  };
}

function buildClientOvpn({ pki, port, proto, controlMode, auth = "SHA1", cipher = "AES-256-GCM", authUserPass = false }) {
  const parts = [
    "client",
    "dev tun",
    `proto ${proto}`,
    `remote 127.0.0.1 ${port}`,
    "remote-cert-tls server",
    `cipher ${cipher}`,
    `auth ${auth}`,
    authUserPass ? "auth-user-pass" : "",
    controlMode === "tls-auth" ? "key-direction 1" : "",
    `<ca>\n${pki.caCert.trim()}\n</ca>`,
    `<cert>\n${pki.clientCert.trim()}\n</cert>`,
    `<key>\n${pki.clientKey.trim()}\n</key>`,
    controlMode === "tls-auth" ? `<tls-auth>\n${pki.staticKey}\n</tls-auth>` : "",
    controlMode === "tls-crypt" ? `<tls-crypt>\n${pki.staticKey}\n</tls-crypt>` : "",
  ];
  return parts.filter(Boolean).join("\n");
}

describe("OpenVPN userspace engine (end-to-end)", () => {
  let pki;

  before(() => {
    pki = generateTestPki();
  });

  after(() => {
    pki?.cleanup();
  });

  it("connects via TCP + tls-auth + AES-256-GCM (P_DATA_V2), streams TCP echo through lwIP WASM, and reports ECONNREFUSED on closed port", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "tcp",
      controlMode: "tls-auth",
      auth: "SHA1",
      cipher: "AES-256-GCM",
      peerId: 77,
      assignedIp: "10.8.0.6",
      targetIp: "10.56.1.81",
      targetPort: 2222,
    });

    const client = new OpenVpnClient({
      ovpnContent: buildClientOvpn({ pki, port: server.port, proto: "tcp", controlMode: "tls-auth" }),
      connectTimeoutMs: 5000,
    });

    try {
      const snap = await client.connect();
      assert.equal(snap.state, "connected");
      assert.equal(snap.assignedIp, "10.8.0.6");
      assert.equal(snap.cipher, "AES-256-GCM");

      // Stream 256 KB through the encrypted OpenVPN tunnel & lwIP TCP stack
      const sock = await client.dialTcp("10.56.1.81", 2222, { timeoutMs: 5000 });
      const payload = crypto.randomBytes(256 * 1024);
      const chunks = [];
      let received = 0;

      await new Promise((resolve, reject) => {
        sock.on("data", (c) => {
          chunks.push(c);
          received += c.length;
          if (received >= payload.length) resolve();
        });
        sock.on("error", reject);
        sock.write(payload);
      });

      assert.ok(Buffer.concat(chunks).equals(payload), "Echoed TCP payload must match byte-for-byte");
      sock.destroy();

      // Verify RST on closed port rejects cleanly with ECONNREFUSED
      await assert.rejects(
        () => client.dialTcp("10.56.1.81", 2223, { timeoutMs: 3000 }),
        (err) => err && err.code === "ECONNREFUSED",
      );
    } finally {
      client.disconnect();
      await server.close();
    }
  });

  it("connects via UDP + tls-crypt + CHACHA20-POLY1305 + tls-ekm + auth-user-pass + VPN DNS resolution", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "udp",
      controlMode: "tls-crypt",
      cipher: "CHACHA20-POLY1305",
      peerId: 9,
      useEkm: true,
      assignedIp: "10.9.0.12",
      targetIp: "10.9.0.50",
      targetPort: 5432,
      dnsIp: "10.9.0.50",
      dnsRecords: { "db.internal.corp": "10.9.0.50" },
      expectedUser: "alice",
      expectedPass: "s3cr3t!",
    });

    const client = new OpenVpnClient({
      ovpnContent: buildClientOvpn({
        pki,
        port: server.port,
        proto: "udp",
        controlMode: "tls-crypt",
        cipher: "CHACHA20-POLY1305",
        authUserPass: true,
      }),
      username: "alice",
      password: "s3cr3t!",
      connectTimeoutMs: 5000,
    });

    try {
      const snap = await client.connect();
      assert.equal(snap.state, "connected");
      assert.equal(snap.assignedIp, "10.9.0.12");
      assert.equal(snap.cipher, "CHACHA20-POLY1305");

      // Dial using an internal hostname resolved ONLY by the pushed VPN DNS server
      const sock = await client.dialTcp("db.internal.corp", 5432, { timeoutMs: 5000 });
      const msg = Buffer.from("hello-over-udp-tls-crypt-ekm-dns");
      const reply = await new Promise((resolve, reject) => {
        sock.once("data", resolve);
        sock.once("error", reject);
        sock.write(msg);
      });
      assert.ok(reply.equals(msg));
      sock.destroy();
    } finally {
      client.disconnect();
      await server.close();
    }
  });

  it("connects via TCP + AES-256-CBC + SHA256 (P_DATA_V1 without peer-id)", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "tcp",
      controlMode: "none",
      auth: "SHA256",
      cipher: "AES-256-CBC",
      peerId: null,
      assignedIp: "10.10.0.4",
      targetIp: "10.10.0.99",
      targetPort: 22,
    });

    const client = new OpenVpnClient({
      ovpnContent: buildClientOvpn({
        pki,
        port: server.port,
        proto: "tcp",
        controlMode: "none",
        auth: "SHA256",
        cipher: "AES-256-CBC",
      }),
      connectTimeoutMs: 5000,
    });

    try {
      const snap = await client.connect();
      assert.equal(snap.cipher, "AES-256-CBC");
      const sock = await client.dialTcp("10.10.0.99", 22, { timeoutMs: 5000 });
      const msg = Buffer.from("SSH-2.0-OpenSSH_9.9\r\n");
      const reply = await new Promise((resolve, reject) => {
        sock.once("data", resolve);
        sock.once("error", reject);
        sock.write(msg);
      });
      assert.ok(reply.equals(msg));
      sock.destroy();
    } finally {
      client.disconnect();
      await server.close();
    }
  });

  it("surfaces AUTH_FAILED clearly on bad credentials", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "tcp",
      controlMode: "tls-auth",
      expectedUser: "alice",
      expectedPass: "correct",
    });

    const client = new OpenVpnClient({
      ovpnContent: buildClientOvpn({ pki, port: server.port, proto: "tcp", controlMode: "tls-auth", authUserPass: true }),
      username: "alice",
      password: "wrong",
      connectTimeoutMs: 5000,
    });

    try {
      await assert.rejects(() => client.connect(), /authentication failed/i);
    } finally {
      client.disconnect();
      await server.close();
    }
  });

  it("pools and deduplicates concurrent dials, ref-counts sessions, and tears down on idle expiry", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "tcp",
      controlMode: "tls-auth",
      targetIp: "10.56.1.81",
      targetPort: 2222,
    });

    let createdClients = 0;
    const pool = new VpnTunnelPool({
      clientFactory: (cfg) => {
        createdClients += 1;
        return new OpenVpnClient(cfg);
      },
    });

    const vpnConfig = {
      profileId: "corp-vpn",
      protocol: "openvpn",
      ovpnContent: buildClientOvpn({ pki, port: server.port, proto: "tcp", controlMode: "tls-auth" }),
      idleTimeoutSec: 0, // immediate teardown when last lease releases
    };

    try {
      assert.notEqual(fingerprintVpnConfig(vpnConfig), "-");

      // Launch 3 concurrent dials — must create only ONE OpenVPN tunnel!
      const [s1, s2, s3] = await Promise.all([
        pool.dialTcp(vpnConfig, "10.56.1.81", 2222, { timeoutMs: 5000 }),
        pool.dialTcp(vpnConfig, "10.56.1.81", 2222, { timeoutMs: 5000 }),
        pool.dialTcp(vpnConfig, "10.56.1.81", 2222, { timeoutMs: 5000 }),
      ]);
      assert.equal(createdClients, 1, "Concurrent dials must share one OpenVPN tunnel");
      assert.equal(pool.listStatuses()[0].activeSessions, 3);

      // Destroy sockets -> activeSessions drops to 0 -> idleTimeoutSec: 0 tears down cleanly
      s1.destroy();
      s2.destroy();
      s3.destroy();
      await new Promise((r) => setTimeout(r, 50));
      assert.equal(pool.listStatuses().length, 0, "Tunnel should disconnect once idle TTL expires");
    } finally {
      pool.disconnectAll();
      await server.close();
    }
  });

  it("completes a full ssh2 handshake, userauth, and command exec over OpenVPN + lwIP without re-entrancy stall", async () => {
    const { Client, Server } = require("ssh2");
    const sshHostKey = crypto.generateKeyPairSync("rsa", {
      modulusLength: 2048,
      privateKeyEncoding: { type: "pkcs1", format: "pem" },
      publicKeyEncoding: { type: "spki", format: "pem" },
    }).privateKey;

    const sshServer = new Server({ hostKeys: [sshHostKey] }, (client) => {
      client.on("authentication", (ctx) => {
        if (ctx.method === "password" && ctx.password === "vpn-pass") ctx.accept();
        else ctx.reject(["password"]);
      });
      client.on("ready", () => {
        client.on("session", (accept) => {
          const session = accept();
          session.on("exec", (acceptExec, _rejectExec, info) => {
            const stream = acceptExec();
            stream.write(`ok:${info.command}`);
            stream.exit(0);
            stream.end();
          });
        });
      });
    });
    await new Promise((r) => sshServer.listen(0, "127.0.0.1", r));
    const sshPort = sshServer.address().port;

    // Spin up an lwIP server-side backend forwarding 10.56.1.81:22 -> sshServer
    const wasmBytes = fs.readFileSync(resolveTcpipWasmPath());
    let exp = null;
    let onPkt = null;
    let closed = false;
    const tcpBridge = new Map();
    const copy = (b) => {
      const p = exp.malloc(b.length);
      new Uint8Array(exp.memory.buffer, p, b.length).set(b);
      return p;
    };
    const inst = new WebAssembly.Instance(new WebAssembly.Module(wasmBytes), {
      wasi_snapshot_preview1: {
        clock_time_get: (_a, _b, out) => {
          new DataView(exp.memory.buffer).setBigUint64(out, BigInt(Date.now()) * 1000000n, true);
          return 0;
        },
        fd_close: () => 0,
        fd_fdstat_get: () => 0,
        fd_seek: () => 0,
        fd_write: (_f, iovs, len, nw) => {
          const dv = new DataView(exp.memory.buffer);
          let t = 0;
          for (let i = 0; i < len; i += 1) t += dv.getUint32(iovs + i * 8 + 4, true);
          dv.setUint32(nw, t, true);
          return 0;
        },
      },
      env: {
        register_loopback_interface: () => {},
        register_tap_interface: () => {},
        receive_frame: () => {},
        register_tun_interface: () => {},
        receive_packet: (_h, p, l) => {
          const b = Buffer.from(exp.memory.buffer.slice(p, p + l));
          queueMicrotask(() => { if (!closed) onPkt?.(b); });
        },
        connected_tcp_connection: () => {},
        closed_tcp_connection: (ch) => queueMicrotask(() => {
          tcpBridge.get(ch)?.sock?.destroy();
          tcpBridge.delete(ch);
        }),
        accept_tcp_connection: (_lh, ch) => queueMicrotask(() => {
          if (closed) return;
          const sock = net.connect(sshPort, "127.0.0.1");
          const st = { sock, q: [], sending: false };
          const flush = () => {
            if (closed || st.sending) return;
            st.sending = true;
            try {
              while (st.q.length > 0) {
                const b = st.q[0];
                const p = copy(b);
                const n = exp.send_tcp_chunk(ch, p, b.length);
                exp.free(p);
                exp.process_queued_packets();
                if (n <= 0) break;
                if (n < b.length) st.q[0] = b.subarray(n);
                else st.q.shift();
              }
            } finally {
              st.sending = false;
            }
          };
          st.flush = flush;
          sock.on("data", (d) => { st.q.push(d); flush(); });
          sock.on("end", () => { if (!closed) exp.shutdown_tcp_connection_write(ch); });
          tcpBridge.set(ch, st);
        }),
        receive_tcp_chunk: (ch, p, l) => {
          const d = Buffer.from(exp.memory.buffer.slice(p, p + l));
          queueMicrotask(() => {
            if (closed) return;
            exp.update_tcp_receive_buffer(ch, l);
            tcpBridge.get(ch)?.sock?.write(d);
          });
        },
        sent_tcp_chunk: (ch) => queueMicrotask(() => { if (!closed) tcpBridge.get(ch)?.flush?.(); }),
        receive_udp_datagram: () => {},
        receive_icmp_echo_reply: () => 0,
      },
    });
    exp = inst.exports;
    exp._initialize();
    const ipP = copy(Buffer.from([10, 56, 1, 81]));
    const mP = copy(Buffer.from([0, 0, 0, 0]));
    const tun = exp.create_tun_interface(ipP, mP);
    exp.create_tcp_listener(ipP, 22);
    exp.free(ipP);
    exp.free(mP);
    const tmr = setInterval(() => {
      if (closed) return;
      exp.process_queued_packets();
      exp.process_timeouts();
    }, 15);
    tmr.unref?.();

    const ovpnServer = net.createServer((sock) => {
      sock.on("error", () => {});
      const codec = new TlsAuthCodec({ staticKey: pki.staticKey, keyDirection: 0, auth: "SHA1" });
      const serverSid = crypto.randomBytes(8);
      let clientSid, txPid = 0, rxExp = 1, dataCipher, tlsSrv, tlsDup, tlsBuf = Buffer.alloc(0);
      let km2 = false, preM, cr1, cr2, sr1, sr2;
      const sendRaw = (pkt) => {
        if (sock.destroyed || !sock.writable) return;
        const f = Buffer.allocUnsafe(2 + pkt.length);
        f.writeUInt16BE(pkt.length, 0);
        pkt.copy(f, 2);
        sock.write(f);
      };
      const sendCtrl = (op, acks, pid, pl) => {
        const hs = Buffer.concat([Buffer.from([op << 3]), serverSid]);
        const parts = [Buffer.from([acks.length]), ...acks.map((a) => {
          const b = Buffer.allocUnsafe(4);
          b.writeUInt32BE(a, 0);
          return b;
        })];
        if (acks.length && clientSid) parts.push(clientSid);
        if (op !== OPCODES.P_ACK_V1) {
          const b = Buffer.allocUnsafe(4);
          b.writeUInt32BE(pid, 0);
          parts.push(b);
          if (pl?.length) parts.push(pl);
        }
        sendRaw(codec.wrap(hs, Buffer.concat(parts)));
      };
      onPkt = (ip) => { if (dataCipher) sendRaw(dataCipher.encrypt(ip)); };
      let rx = Buffer.alloc(0);
      sock.on("data", (c) => {
        rx = Buffer.concat([rx, c]);
        while (rx.length >= 2) {
          const len = rx.readUInt16BE(0);
          if (rx.length < 2 + len) break;
          const pkt = Buffer.from(rx.subarray(2, 2 + len));
          rx = rx.subarray(2 + len);
          const op = pkt[0] >> 3;
          if (op === OPCODES.P_DATA_V1 || op === OPCODES.P_DATA_V2) {
            if (!dataCipher || closed) continue;
            const plain = dataCipher.decrypt(pkt);
            if (plain.length >= 20 && (plain[0] >> 4) === 4) {
              const p = copy(plain);
              try {
                exp.send_tun_interface(tun, p, plain.length);
                exp.process_queued_packets();
              } finally {
                exp.free(p);
              }
            }
            continue;
          }
          const { headerAndSid, body } = codec.unwrap(pkt);
          const cop = headerAndSid[0] >> 3;
          let off = 0;
          const ac = body[off++];
          off += ac * 4 + (ac ? 8 : 0);
          if (cop === OPCODES.P_ACK_V1) continue;
          const pid = body.readUInt32BE(off);
          off += 4;
          const pl = body.subarray(off);
          if (cop === OPCODES.P_CONTROL_HARD_RESET_CLIENT_V2) {
            clientSid = Buffer.from(headerAndSid.subarray(1, 9));
            sendCtrl(OPCODES.P_CONTROL_HARD_RESET_SERVER_V2, [pid], txPid++, Buffer.alloc(0));
            tlsDup = new Duplex({
              read() {},
              write(ch, _e, cb) {
                for (let o = 0; o < ch.length; o += 900) {
                  sendCtrl(OPCODES.P_CONTROL_V1, [], txPid++, ch.subarray(o, o + 900));
                }
                cb();
              },
            });
            tlsSrv = new tls.TLSSocket(tlsDup, {
              isServer: true,
              ca: pki.caCert,
              cert: pki.serverCert,
              key: pki.serverKey,
              requestCert: true,
              rejectUnauthorized: true,
            });
            tlsSrv.on("data", (d) => {
              tlsBuf = Buffer.concat([tlsBuf, d]);
              if (!km2) {
                if (tlsBuf.length < 119) return;
                preM = Buffer.from(tlsBuf.subarray(5, 53));
                cr1 = Buffer.from(tlsBuf.subarray(53, 85));
                cr2 = Buffer.from(tlsBuf.subarray(85, 117));
                const o1 = readOvpnString(tlsBuf, 117);
                if (!o1) return;
                const o2 = readOvpnString(tlsBuf, o1.nextOffset);
                if (!o2) return;
                const o3 = readOvpnString(tlsBuf, o2.nextOffset);
                if (!o3) return;
                const o4 = readOvpnString(tlsBuf, o3.nextOffset);
                if (!o4) return;
                tlsBuf = tlsBuf.subarray(o4.nextOffset);
                km2 = true;
                sr1 = crypto.randomBytes(32);
                sr2 = crypto.randomBytes(32);
                tlsSrv.write(Buffer.concat([
                  Buffer.from([0, 0, 0, 0, 2]),
                  sr1,
                  sr2,
                  writeOvpnString("V4,dev-type tun,cipher AES-256-GCM"),
                  writeOvpnString(""),
                  writeOvpnString(""),
                ]));
              }
              const nul = tlsBuf.indexOf(0);
              if (nul !== -1) {
                const m = tlsBuf.subarray(0, nul).toString();
                tlsBuf = tlsBuf.subarray(nul + 1);
                if (m === "PUSH_REQUEST") {
                  const keys = deriveKeyMethod2Keys({
                    preMaster: preM,
                    clientRandom1: cr1,
                    serverRandom1: sr1,
                    clientRandom2: cr2,
                    serverRandom2: sr2,
                    clientSid,
                    serverSid,
                    isServer: true,
                  });
                  dataCipher = new DataChannelCipher({ cipherName: "AES-256-GCM", keyId: 0, peerId: 5, keys });
                  tlsSrv.write(Buffer.from("PUSH_REPLY,ifconfig 10.8.0.6 255.255.255.0,topology subnet,cipher AES-256-GCM,peer-id 5\0"));
                }
              }
            });
          } else if (cop === OPCODES.P_CONTROL_V1) {
            sendCtrl(OPCODES.P_ACK_V1, [pid], 0, null);
            if (pid === rxExp) {
              rxExp += 1;
              tlsDup.push(Buffer.from(pl));
            }
          }
        }
      });
      sock.on("close", () => { try { tlsSrv?.destroy(); } catch { /* ignore */ } });
    });
    await new Promise((r) => ovpnServer.listen(0, "127.0.0.1", r));
    const ovpnPort = ovpnServer.address().port;

    const pool = new VpnTunnelPool();
    const vpnConfig = {
      profileId: "ssh-lease-test",
      protocol: "openvpn",
      ovpnContent: buildClientOvpn({ pki, port: ovpnPort, proto: "tcp", controlMode: "tls-auth" }),
      idleTimeoutSec: 30,
    };

    try {
      const vpnSock = await pool.dialTcp(vpnConfig, "10.56.1.81", 22, { timeoutMs: 5000 });
      assert.equal(pool.listStatuses()[0].activeSessions, 1);

      const ssh = new Client();
      const execOut = await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("SSH ready timeout")), 8000);
        ssh.on("ready", () => {
          ssh.exec("echo hi", (err, stream) => {
            if (err) { clearTimeout(timer); reject(err); return; }
            let out = "";
            stream.on("data", (d) => { out += d.toString(); });
            stream.on("close", () => { clearTimeout(timer); resolve(out); });
          });
        });
        ssh.on("error", (err) => { clearTimeout(timer); reject(err); });
        ssh.connect({ sock: vpnSock, username: "alice", password: "vpn-pass" });
      });
      assert.equal(execOut, "ok:echo hi");

      // Graceful ssh.end() must close the Duplex and release the VPN pool lease cleanly
      ssh.end();
      const deadline = Date.now() + 3000;
      while (Date.now() < deadline && (pool.listStatuses()[0]?.activeSessions ?? 0) > 0) {
        await new Promise((r) => setTimeout(r, 25));
      }
      assert.equal(
        pool.listStatuses()[0]?.activeSessions ?? 0,
        0,
        "activeSessions must drop to 0 promptly after ssh.end()",
      );
    } finally {
      closed = true;
      clearInterval(tmr);
      for (const st of tcpBridge.values()) st.sock.destroy();
      pool.disconnectAll();
      exp.remove_tun_interface(tun);
      await new Promise((r) => ovpnServer.close(() => r()));
      await new Promise((r) => sshServer.close(() => r()));
    }
  });
});
