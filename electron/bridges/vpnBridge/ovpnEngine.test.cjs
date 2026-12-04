"use strict";

const assert = require("node:assert/strict");
const { describe, it, before, after } = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const net = require("node:net");
const dns = require("node:dns");
const dgram = require("node:dgram");
const tls = require("node:tls");
const crypto = require("node:crypto");
const { once } = require("node:events");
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
const { resolveTcpipWasmPath, LwipTunStack } = require("./lwipStack.cjs");
const { OpenVpnClient } = require("./ovpnClient.cjs");
const { VpnTunnelPool, fingerprintVpnConfig } = require("./vpnTunnelPool.cjs");

async function openUnscaledTcpSocket(t) {
  const packets = [];
  const stack = new LwipTunStack({ ip: "10.8.0.2", onPacket: (packet) => packets.push(packet) });
  const connecting = stack.connectTcp("10.8.0.1", 8080, { timeoutMs: 2000 });
  const tcpOffset = (packets[0][0] & 0x0f) * 4;
  const clientPort = packets[0].readUInt16BE(tcpOffset);
  const clientSeq = (packets[0].readUInt32BE(tcpOffset + 4) + 1) >>> 0;
  const peerSeq = 0x33445567;

  const receive = ({ seq = peerSeq, ack = clientSeq, flags = 0x10, payload = Buffer.alloc(0) } = {}) => {
    const packet = Buffer.alloc(40 + payload.length);
    packet[0] = 0x45;
    packet.writeUInt16BE(packet.length, 2);
    packet[8] = 64;
    packet[9] = 6;
    Buffer.from([10, 8, 0, 1, 10, 8, 0, 2]).copy(packet, 12);
    packet.writeUInt16BE(8080, 20);
    packet.writeUInt16BE(clientPort, 22);
    packet.writeUInt32BE(seq >>> 0, 24);
    packet.writeUInt32BE(ack >>> 0, 28);
    packet[32] = 0x50;
    packet[33] = flags;
    packet.writeUInt16BE(65535, 34);
    payload.copy(packet, 40);
    stack.injectPacket(packet);
  };

  receive({ seq: peerSeq - 1, flags: 0x12 });
  const socket = await connecting;
  t.after(() => {
    socket.destroy();
    stack.close();
  });
  return { socket, packets, receive, clientSeq, peerSeq, tcpOffset };
}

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
    pushedTunMtu = null,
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
            if (pushedTunMtu !== null) directives.push(`tun-mtu ${pushedTunMtu}`);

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

  it("connects via TCP + tls-auth + AES-256-GCM (P_DATA_V2), streams TCP echo through lwIP WASM, and reports ECONNREFUSED on closed port", async (t) => {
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
      ovpnContent: `${buildClientOvpn({ pki, port: server.port, proto: "tcp", controlMode: "tls-auth" })}\ntun-mtu 1200\n`,
      connectTimeoutMs: 5000,
    });

    try {
      const snap = await client.connect();
      assert.equal(snap.state, "connected");
      assert.equal(snap.assignedIp, "10.8.0.6");
      assert.equal(snap.cipher, "AES-256-GCM");
      const onPacket = t.mock.method(client.stack, "onPacket");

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
      const packets = onPacket.mock.calls.map(({ arguments: [packet] }) => packet);
      const syn = packets.find((packet) => (packet[33] & 0x02) !== 0);
      assert.equal(syn.readUInt16BE(42), 1160);
      assert.equal(Math.max(...packets.map((packet) => packet.length)), 1200);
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

  it("connects via UDP + tls-crypt + CHACHA20-POLY1305 + tls-ekm + auth-user-pass + VPN DNS resolution", async (t) => {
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
      pushedTunMtu: 1100,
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
      const onPacket = t.mock.method(client.stack, "onPacket");

      // Dial using an internal hostname resolved ONLY by the pushed VPN DNS server
      const sock = await client.dialTcp("db.internal.corp", 5432, { timeoutMs: 5000 });
      const msg = Buffer.from("hello-over-udp-tls-crypt-ekm-dns");
      const reply = await new Promise((resolve, reject) => {
        sock.once("data", resolve);
        sock.once("error", reject);
        sock.write(msg);
      });
      assert.ok(reply.equals(msg));
      const syn = onPacket.mock.calls.map(({ arguments: [packet] }) => packet)
        .find((packet) => packet[9] === 6 && (packet[33] & 0x02) !== 0);
      assert.equal(syn.readUInt16BE(42), 1060);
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
            const st = tcpBridge.get(ch);
            if (st?.sock?.writable) st.sock.write(d);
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

      // Graceful ssh.end() must close the Duplex and release the VPN pool lease cleanly.
      ssh.end();
      // The mock lwIP backend cannot observe a client half-close (its WASM bindings
      // only report fully closed connections), so shut down its write side here to
      // emulate the peer FIN that a real SSH server sends after client EOF.
      for (const ch of tcpBridge.keys()) exp.shutdown_tcp_connection_write(ch);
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

  it("sustains high-throughput RFC 7323 window-scaled downloads & upload retransmission at 90ms RTT", async () => {
    const DOWNLOAD_SIZE = 4 * 1024 * 1024;
    const UPLOAD_SIZE = 256 * 1024;
    const downloadPayload = crypto.randomBytes(DOWNLOAD_SIZE);
    const uploadPayload = crypto.randomBytes(UPLOAD_SIZE);
    const srcIp = Buffer.from([10, 56, 1, 81]);
    const dstIp = Buffer.from([10, 56, 0, 121]);

    const csum16 = (buf, off, len, init = 0) => {
      let s = init;
      for (let i = off; i < off + len - 1; i += 2) s += (buf[i] << 8) | buf[i + 1];
      if (len % 2) s += buf[off + len - 1] << 8;
      while (s > 0xffff) s = (s & 0xffff) + (s >>> 16);
      return (~s) & 0xffff;
    };
    const psum = (a, b, proto, len) => {
      let s = ((a[0] << 8) | a[1]) + ((a[2] << 8) | a[3]) + ((b[0] << 8) | b[1]) + ((b[2] << 8) | b[3]) + proto + len;
      while (s > 0xffff) s = (s & 0xffff) + (s >>> 16);
      return s;
    };
    const buildSrvPkt = (dstPort, seq, ack, flags, win, opts, payload) => {
      const optLen = opts ? opts.length : 0;
      const tcpLen = 20 + optLen + (payload ? payload.length : 0);
      const pkt = Buffer.alloc(20 + tcpLen);
      pkt[0] = 0x45;
      pkt.writeUInt16BE(20 + tcpLen, 2);
      pkt.writeUInt16BE(0x4000, 6);
      pkt[8] = 64;
      pkt[9] = 6;
      srcIp.copy(pkt, 12);
      dstIp.copy(pkt, 16);
      pkt.writeUInt16BE(csum16(pkt, 0, 20), 10);
      pkt.writeUInt16BE(22, 20);
      pkt.writeUInt16BE(dstPort, 22);
      pkt.writeUInt32BE(seq >>> 0, 24);
      pkt.writeUInt32BE(ack >>> 0, 28);
      pkt[32] = ((20 + optLen) / 4) << 4;
      pkt[33] = flags;
      pkt.writeUInt16BE(win, 34);
      if (opts) opts.copy(pkt, 40);
      if (payload) payload.copy(pkt, 40 + optLen);
      pkt.writeUInt16BE(csum16(pkt, 20, tcpLen, psum(srcIp, dstIp, 6, tcpLen)), 36);
      return pkt;
    };

    let srvSeq = 2000000;
    let srvAcked = 2000001;
    let clientPort = 0;
    let clientExpectedSeq = 0;
    let clientWnd = 65535;
    let clientWscale = 0;
    let sentOffset = 0;
    let finSent = false;
    let reorderedDownOnce = false;
    let droppedUpOnce = false;
    const uploadedChunks = [];
    const uploadOoo = new Map();

    const stack = new LwipTunStack({
      ip: "10.56.0.121",
      onPacket: (pkt) => {
        const ihl = (pkt[0] & 0x0f) * 4;
        const sport = pkt.readUInt16BE(ihl);
        const seq = pkt.readUInt32BE(ihl + 4);
        const ack = pkt.readUInt32BE(ihl + 8);
        const flags = pkt[ihl + 13];
        const win = pkt.readUInt16BE(ihl + 14);
        const doff = ((pkt[ihl + 12] >> 4) & 0x0f) * 4;
        const totalLen = pkt.readUInt16BE(2);
        const data = ihl + doff < totalLen ? Buffer.from(pkt.subarray(ihl + doff, totalLen)) : Buffer.alloc(0);

        setTimeout(() => {
          if (flags & 0x02) {
            for (let i = ihl + 20; i < ihl + doff;) {
              const k = pkt[i];
              if (k === 0) break;
              if (k === 1) { i += 1; continue; }
              const l = pkt[i + 1];
              if (k === 3 && l === 3) clientWscale = pkt[i + 2];
              i += l;
            }
            clientPort = sport;
            clientExpectedSeq = (seq + 1) >>> 0;
            const opts = Buffer.from([2, 4, 0x05, 0x50, 1, 3, 3, 7]);
            const synAck = buildSrvPkt(clientPort, srvSeq, clientExpectedSeq, 0x12, 65535, opts, null);
            srvSeq = (srvSeq + 1) >>> 0;
            setTimeout(() => stack.injectPacket(synAck), 45);
            return;
          }

          if (data.length > 0) {
            // Intentionally drop one client upload segment to exercise Fast Retransmit
            if (!droppedUpOnce && uploadedChunks.length >= 2) {
              droppedUpOnce = true;
              return;
            }
            if (seq === clientExpectedSeq) {
              uploadedChunks.push(data);
              clientExpectedSeq = (clientExpectedSeq + data.length) >>> 0;
              while (uploadOoo.has(clientExpectedSeq)) {
                const next = uploadOoo.get(clientExpectedSeq);
                uploadOoo.delete(clientExpectedSeq);
                uploadedChunks.push(next);
                clientExpectedSeq = (clientExpectedSeq + next.length) >>> 0;
              }
            } else if (((seq - clientExpectedSeq) | 0) > 0) {
              uploadOoo.set(seq, data);
            }
            // ACK client upload (duplicate ACK on gap triggers Fast Retransmit)
            const upAck = buildSrvPkt(clientPort, srvSeq, clientExpectedSeq, 0x10, 65535, null, null);
            setTimeout(() => stack.injectPacket(upAck), 45);
          }

          if (flags & 0x10) {
            clientWnd = win << clientWscale;
            if (((ack - srvAcked) | 0) > 0) srvAcked = ack;
            while (!finSent) {
              const inFlight = (srvSeq - srvAcked) | 0;
              const avail = clientWnd - inFlight;
              if (avail < 1360 && sentOffset < DOWNLOAD_SIZE) break;
              if (sentOffset >= DOWNLOAD_SIZE) {
                finSent = true;
                const finPkt = buildSrvPkt(clientPort, srvSeq, clientExpectedSeq, 0x11, 65535, null, null);
                srvSeq = (srvSeq + 1) >>> 0;
                setTimeout(() => stack.injectPacket(finPkt), 45);
                break;
              }
              const n = Math.min(1360, avail, DOWNLOAD_SIZE - sentOffset);
              const chunk = downloadPayload.subarray(sentOffset, sentOffset + n);
              const dataPkt = buildSrvPkt(clientPort, srvSeq, clientExpectedSeq, 0x18, 65535, null, chunk);
              srvSeq = (srvSeq + n) >>> 0;
              sentOffset += n;
              const delay = !reorderedDownOnce && sentOffset > 100000 ? ((reorderedDownOnce = true), 65) : 45;
              setTimeout(() => stack.injectPacket(dataPkt), delay);
            }
          }
        }, 45);
      },
    });

    try {
      const t0 = Date.now();
      const sock = await stack.connectTcp("10.56.1.81", 22, { timeoutMs: 5000 });
      assert.equal(clientWscale, 6, "client must negotiate RFC 7323 window scaling");

      const downChunks = [];
      const downloadDone = new Promise((resolve, reject) => {
        sock.on("data", (d) => downChunks.push(d));
        sock.on("end", resolve);
        sock.on("error", reject);
      });

      // Simultaneously upload 256 KB with a dropped packet while downloading 4 MB at 90ms RTT
      await new Promise((resolve, reject) => {
        sock.write(uploadPayload, (err) => (err ? reject(err) : resolve()));
      });
      await downloadDone;
      const elapsedMs = Date.now() - t0;

      // Wait briefly for the final upload retransmission to land on server
      const deadline = Date.now() + 2000;
      while (Date.now() < deadline && uploadedChunks.reduce((s, b) => s + b.length, 0) < UPLOAD_SIZE) {
        await new Promise((r) => setTimeout(r, 20));
      }

      assert.equal(droppedUpOnce, true, "test must have dropped one upload segment");
      assert.equal(reorderedDownOnce, true, "test must have reordered one download segment");
      assert.ok(Buffer.concat(downChunks).equals(downloadPayload), "4 MB download must be bit-exact");
      assert.ok(Buffer.concat(uploadedChunks).equals(uploadPayload), "256 KB upload must recover from drop bit-exactly");
      assert.ok(elapsedMs < 3000, `4 MB download at 90ms RTT must finish fast (took ${elapsedMs}ms)`);
    } finally {
      stack.close();
    }
  });

  it("testConnection never opens a duplicate tunnel while the same profile is already connected", async () => {
    let createdCount = 0;
    const pool = new VpnTunnelPool({
      clientFactory: () => {
        createdCount += 1;
        const { EventEmitter } = require("node:events");
        const fake = new EventEmitter();
        fake.state = "disconnected";
        fake.closed = false;
        fake.connect = async () => {
          fake.state = "connected";
          return fake.getSnapshot();
        };
        fake.getSnapshot = () => ({
          state: fake.state,
          assignedIp: "10.56.0.121",
          remoteEndpoint: "TCP vpn.example.com:1194",
          cipher: "AES-256-GCM",
          bytesIn: 0,
          bytesOut: 0,
        });
        fake.disconnect = () => {
          fake.closed = true;
          fake.state = "disconnected";
        };
        return fake;
      },
    });

    const baseCfg = {
      profileId: "work-1",
      protocol: "openvpn",
      ovpnContent: "client\ndev tun\nproto tcp\nremote vpn.example.com 1194\n<ca>\nCA\n</ca>\n",
    };

    try {
      await pool.connectProfile(baseCfg);
      assert.equal(createdCount, 1);

      // Identical config while connected: returns alreadyConnected without creating a 2nd client
      const sameRes = await pool.testConnection(baseCfg);
      assert.equal(sameRes.ok, true);
      assert.equal(sameRes.alreadyConnected, true);
      assert.equal(sameRes.assignedIp, "10.56.0.121");
      assert.equal(createdCount, 1, "must not open a duplicate OpenVPN client");

      // Modified config while connected: rejects cleanly without kicking the live tunnel
      const modifiedRes = await pool.testConnection({
        ...baseCfg,
        ovpnContent: baseCfg.ovpnContent.replace("proto tcp", "proto udp"),
      });
      assert.equal(modifiedRes.ok, false);
      assert.match(modifiedRes.error, /Disconnect/i);
      assert.equal(createdCount, 1, "must not open a duplicate client for modified config while active");
    } finally {
      pool.disconnectAll();
    }
  });

  it("cancelTestConnection aborts a stuck in-flight UDP handshake immediately", async () => {
    const pool = new VpnTunnelPool();
    // Point UDP at a local blackhole port that never responds
    const blackhole = dgram.createSocket("udp4");
    await new Promise((r) => blackhole.bind(0, "127.0.0.1", r));
    const port = blackhole.address().port;

    const cfg = {
      profileId: "cancel-test-1",
      testId: "test-abort-1",
      protocol: "openvpn",
      ovpnContent: buildClientOvpn({ pki, port, proto: "udp", controlMode: "tls-auth" }),
      connectTimeoutMs: 15000,
    };

    try {
      const t0 = Date.now();
      const pending = pool.testConnection(cfg);
      await new Promise((r) => setTimeout(r, 80));
      const didCancel = pool.cancelTestConnection("test-abort-1");
      assert.equal(didCancel, true);
      const res = await pending;
      const elapsedMs = Date.now() - t0;
      assert.equal(res.ok, false);
      assert.equal(res.canceled, true);
      assert.ok(elapsedMs < 2000, `cancelled test must return immediately (took ${elapsedMs}ms)`);
    } finally {
      pool.disconnectAll();
      await new Promise((r) => blackhole.close(() => r()));
    }
  });

  it("readAndInlineOvpnFile confines auto-inlining to the .ovpn directory and blocks traversal", () => {
    const { readAndInlineOvpnFile } = require("./index.cjs");
    const rootDir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-ovpn-sec-"));
    const subDir = path.join(rootDir, "profile");
    fs.mkdirSync(subDir, { recursive: true });
    try {
      const secretPath = path.join(rootDir, "outside-secret.txt");
      fs.writeFileSync(secretPath, "TOP-SECRET-OUTSIDE", "utf8");
      fs.writeFileSync(path.join(subDir, "ca.crt"), "-----BEGIN CERTIFICATE-----\nLOCALCA\n-----END CERTIFICATE-----\n", "utf8");
      const ovpnPath = path.join(subDir, "corp.ovpn");
      fs.writeFileSync(
        ovpnPath,
        [
          "client",
          "dev tun",
          "remote vpn.example.com 1194",
          "ca ca.crt",
          "cert ../outside-secret.txt",
          `key ${secretPath}`,
        ].join("\n"),
        "utf8",
      );

      const res = readAndInlineOvpnFile(ovpnPath);
      assert.equal(res.inlinedFiles.length, 1);
      assert.equal(res.inlinedFiles[0].directive, "ca");
      assert.equal(res.missingFiles.length, 2);
      assert.ok(res.ovpnContent.includes("LOCALCA"), "sibling CA should be inlined");
      assert.ok(!res.ovpnContent.includes("TOP-SECRET-OUTSIDE"), "files outside .ovpn directory must never be auto-inlined");
    } finally {
      fs.rmSync(rootDir, { recursive: true, force: true });
    }
  });

  it("disconnectProfile during in-flight connect suppresses stale connected/error status", async () => {
    const { EventEmitter } = require("node:events");
    let rejectConnect;
    const pool = new VpnTunnelPool({
      clientFactory: () => {
        const fake = new EventEmitter();
        fake.state = "connecting";
        fake.closed = false;
        fake.connect = () =>
          new Promise((_resolve, reject) => {
            rejectConnect = reject;
          });
        fake.getSnapshot = () => ({ state: fake.state, bytesIn: 0, bytesOut: 0 });
        fake.disconnect = () => {
          fake.closed = true;
          fake.state = "disconnected";
          rejectConnect?.(new Error("aborted"));
        };
        return fake;
      },
    });

    const statuses = [];
    pool.on("status", (s) => statuses.push(s.state));

    const cfg = {
      profileId: "race-1",
      protocol: "openvpn",
      ovpnContent: "client\ndev tun\nremote vpn.example.com 1194\n<ca>\nCA\n</ca>\n",
    };

    const connectPromise = pool.connectProfile(cfg).catch(() => "rejected");
    pool.disconnectProfile("race-1");
    await connectPromise;
    assert.equal(statuses[statuses.length - 1], "disconnected");
    assert.ok(!statuses.includes("error"), "must not emit stale error status after explicit disconnect");
  });

  it("enforces verify-x509-name subject mode (comma and slash DN) and rejects mismatched or unknown modes", () => {
    const { OvpnControlChannel } = require("./ovpnControlChannel.cjs");
    const cert = {
      subject: { C: "US", O: "ExampleCorp", CN: "vpn.example.com" },
    };

    const mk = (verifyX509Name) =>
      new OvpnControlChannel({
        parsedConfig: { verifyX509Name, remoteCertTls: null },
        proto: "udp",
        sendRawPacket: () => {},
      });

    // Matching subject in comma format and OpenSSL slash format
    assert.equal(
      mk({ name: "C=US, O=ExampleCorp, CN=vpn.example.com", type: "subject" })._verifyServerCert("", cert),
      undefined,
    );
    assert.equal(
      mk({ name: "/C=US/O=ExampleCorp/CN=vpn.example.com", type: "subject" })._verifyServerCert("", cert),
      undefined,
    );
    // Mismatched subject fails closed
    assert.ok(
      mk({ name: "C=US, O=OtherCorp, CN=vpn.example.com", type: "subject" })._verifyServerCert("", cert) instanceof Error,
    );
    // Unknown verify-x509-name mode fails closed
    assert.ok(
      mk({ name: "vpn.example.com", type: "bogus-mode" })._verifyServerCert("", cert) instanceof Error,
    );
  });

  it("re-acknowledges retransmitted TCP SYN-ACK received while already ESTABLISHED", async () => {
    const sentPackets = [];
    const stack = new LwipTunStack({
      ip: "10.8.0.2",
      onPacket: (pkt) => sentPackets.push(Buffer.from(pkt)),
    });

    const dialPromise = stack.connectTcp("10.8.0.1", 5900, { timeoutMs: 2000 });
    assert.equal(sentPackets.length, 1, "SYN should be emitted");

    // Extract client srcPort & ISN from outgoing IPv4+TCP SYN
    const synPkt = sentPackets[0];
    const ihl = (synPkt[0] & 0x0f) * 4;
    const srcPort = synPkt.readUInt16BE(ihl);
    const clientIsn = synPkt.readUInt32BE(ihl + 4);
    const serverIsn = 0x11223344;

    // Craft a server SYN-ACK IPv4+TCP packet (10.8.0.1:5900 -> 10.8.0.2:srcPort)
    const buildSynAck = () => {
      const ipHdr = Buffer.alloc(20);
      ipHdr[0] = 0x45;
      ipHdr.writeUInt16BE(40, 2);
      ipHdr[8] = 64;
      ipHdr[9] = 6; // TCP
      Buffer.from([10, 8, 0, 1]).copy(ipHdr, 12);
      Buffer.from([10, 8, 0, 2]).copy(ipHdr, 16);
      const tcpHdr = Buffer.alloc(20);
      tcpHdr.writeUInt16BE(5900, 0);
      tcpHdr.writeUInt16BE(srcPort, 2);
      tcpHdr.writeUInt32BE(serverIsn, 4);
      tcpHdr.writeUInt32BE((clientIsn + 1) >>> 0, 8);
      tcpHdr[12] = 0x50;
      tcpHdr[13] = 0x12; // SYN | ACK
      tcpHdr.writeUInt16BE(65535, 14);
      // Compute IPv4 and TCP checksums
      const sum16 = (buf) => {
        let s = 0;
        for (let i = 0; i + 1 < buf.length; i += 2) s += buf.readUInt16BE(i);
        if (buf.length & 1) s += buf[buf.length - 1] << 8;
        while (s >>> 16) s = (s & 0xffff) + (s >>> 16);
        return (~s) & 0xffff;
      };
      ipHdr.writeUInt16BE(sum16(ipHdr), 10);
      const pseudo = Buffer.concat([ipHdr.subarray(12, 20), Buffer.from([0, 6, 0, 20]), tcpHdr]);
      tcpHdr.writeUInt16BE(sum16(pseudo), 16);
      return Buffer.concat([ipHdr, tcpHdr]);
    };

    const synAck = buildSynAck();
    stack.injectPacket(synAck);
    const sock = await dialPromise;
    assert.equal(sentPackets.length, 2, "initial handshake ACK should be emitted");

    // Inject retransmitted SYN-ACK as if the first ACK was dropped over UDP
    stack.injectPacket(synAck);
    assert.equal(sentPackets.length, 3, "retransmitted SYN-ACK in ESTABLISHED must trigger an immediate ACK");
    const reAck = sentPackets[2];
    const reIhl = (reAck[0] & 0x0f) * 4;
    assert.equal(reAck[reIhl + 13] & 0x12, 0x10, "re-emitted packet must be a pure ACK");
    assert.equal(reAck.readUInt32BE(reIhl + 8), (serverIsn + 1) >>> 0);

    sock.destroy();
    stack.close();
  });

  it("startTcpRelay forwards local loopback connections over OpenVPN and tears down cleanly", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "tcp",
      controlMode: "tls-auth",
      auth: "SHA1",
      cipher: "AES-256-GCM",
      peerId: 79,
      assignedIp: "10.8.0.9",
      targetIp: "10.56.1.81",
      targetPort: 3389,
    });
    const pool = new VpnTunnelPool();
    const vpnConfig = {
      profileId: "relay-test-1",
      protocol: "openvpn",
      ovpnContent: buildClientOvpn({ pki, port: server.port, proto: "tcp", controlMode: "tls-auth" }),
    };

    try {
      const relay = await pool.startTcpRelay({
        relayId: "rd-vpn-test",
        vpnConfig,
        remoteHost: "10.56.1.81",
        remotePort: 3389,
      });
      assert.equal(relay.success, true);
      assert.ok(relay.localPort > 0);

      // Connect a standard local TCP client to the loopback relay and verify echo over the VPN
      const reply = await new Promise((resolve, reject) => {
        const sock = net.connect(relay.localPort, "127.0.0.1", () => {
          sock.write("hello-via-vpn-relay");
        });
        sock.once("data", (chunk) => {
          sock.destroy();
          resolve(chunk.toString("utf8"));
        });
        sock.once("error", reject);
      });
      assert.equal(reply, "hello-via-vpn-relay");

      const stopped = pool.stopTcpRelay("rd-vpn-test");
      assert.equal(stopped.ok, true);
    } finally {
      pool.disconnectAll();
      await server.close();
    }
  });

  it("requires serverAuth EKU even when ext_key_usage is absent and rejects ProxyCommand+VPN", async () => {
    const { OvpnControlChannel } = require("./ovpnControlChannel.cjs");
    const { createRoutedSocket } = require("../proxyUtils.cjs");

    const ch = new OvpnControlChannel({
      parsedConfig: { remoteCertTls: "server", verifyX509Name: null },
      proto: "udp",
      sendRawPacket: () => {},
    });

    assert.ok(ch._verifyServerCert("", { subject: { CN: "vpn" } }) instanceof Error, "absent EKU must fail remote-cert-tls server");
    assert.ok(ch._verifyServerCert("", { subject: { CN: "vpn" }, ext_key_usage: [] }) instanceof Error, "empty EKU must fail");
    assert.equal(ch._verifyServerCert("", { subject: { CN: "vpn" }, ext_key_usage: ["1.3.6.1.5.5.7.3.1"] }), undefined);

    await assert.rejects(
      () =>
        createRoutedSocket({
          vpnConfig: { profileId: "v1", protocol: "openvpn", ovpnContent: "client\nremote 127.0.0.1 1194\n" },
          proxyConfig: { type: "command", command: "nc %h %p" },
          targetHost: "10.0.0.1",
          targetPort: 22,
        }),
      /ProxyCommand cannot be combined with a Netcatty VPN/i,
    );
  });

  it("acknowledges payload-free TCP keepalive probes (seq = rcvNxt - 1)", async () => {
    const sentPackets = [];
    const stack = new LwipTunStack({
      ip: "10.8.0.2",
      onPacket: (pkt) => sentPackets.push(Buffer.from(pkt)),
    });

    const dialPromise = stack.connectTcp("10.8.0.1", 5900, { timeoutMs: 2000 });
    const synPkt = sentPackets[0];
    const ihl = (synPkt[0] & 0x0f) * 4;
    const srcPort = synPkt.readUInt16BE(ihl);
    const clientIsn = synPkt.readUInt32BE(ihl + 4);
    const serverIsn = 0x22334455;

    const sum16 = (buf) => {
      let s = 0;
      for (let i = 0; i + 1 < buf.length; i += 2) s += buf.readUInt16BE(i);
      if (buf.length & 1) s += buf[buf.length - 1] << 8;
      while (s >>> 16) s = (s & 0xffff) + (s >>> 16);
      return (~s) & 0xffff;
    };
    const buildServerSeg = (seq, ack, flags) => {
      const ipHdr = Buffer.alloc(20);
      ipHdr[0] = 0x45;
      ipHdr.writeUInt16BE(40, 2);
      ipHdr[8] = 64;
      ipHdr[9] = 6;
      Buffer.from([10, 8, 0, 1]).copy(ipHdr, 12);
      Buffer.from([10, 8, 0, 2]).copy(ipHdr, 16);
      const tcpHdr = Buffer.alloc(20);
      tcpHdr.writeUInt16BE(5900, 0);
      tcpHdr.writeUInt16BE(srcPort, 2);
      tcpHdr.writeUInt32BE(seq >>> 0, 4);
      tcpHdr.writeUInt32BE(ack >>> 0, 8);
      tcpHdr[12] = 0x50;
      tcpHdr[13] = flags;
      tcpHdr.writeUInt16BE(65535, 14);
      ipHdr.writeUInt16BE(sum16(ipHdr), 10);
      const pseudo = Buffer.concat([ipHdr.subarray(12, 20), Buffer.from([0, 6, 0, 20]), tcpHdr]);
      tcpHdr.writeUInt16BE(sum16(pseudo), 16);
      return Buffer.concat([ipHdr, tcpHdr]);
    };

    stack.injectPacket(buildServerSeg(serverIsn, clientIsn + 1, 0x12)); // SYN-ACK
    const sock = await dialPromise;
    assert.equal(sentPackets.length, 2);

    // Inject zero-payload TCP keepalive probe: seq = rcvNxt - 1 = serverIsn, flags = ACK
    stack.injectPacket(buildServerSeg(serverIsn, clientIsn + 1, 0x10));
    assert.equal(sentPackets.length, 3, "payload-free TCP keepalive probe must be ACKed immediately");
    const kaAck = sentPackets[2];
    const kaIhl = (kaAck[0] & 0x0f) * 4;
    assert.equal(kaAck.readUInt32BE(kaIhl + 8), (serverIsn + 1) >>> 0);

    sock.destroy();
    stack.close();
  });

  it("isolates SSH reuse predicates by vpnFingerprint and drops stale-epoch control packets", () => {
    const sshPool = require("../sshConnectionPool.cjs");
    const { OvpnControlChannel } = require("./ovpnControlChannel.cjs");
    const { OPCODES } = require("./ovpnCrypto.cjs");

    const baseEp = sshPool.buildConnectionReuseEndpoint({
      hostId: "host-1",
      hostname: "10.56.1.81",
      port: 22,
      username: "alice",
    });
    const vpnAEp = sshPool.buildConnectionReuseEndpoint({
      hostId: "host-1",
      hostname: "10.56.1.81",
      port: 22,
      username: "alice",
      vpnConfig: { profileId: "vpn-a", protocol: "openvpn", ovpnContent: "client\nremote a.example 1194\n" },
    });
    const vpnBEp = sshPool.buildConnectionReuseEndpoint({
      hostId: "host-1",
      hostname: "10.56.1.81",
      port: 22,
      username: "alice",
      vpnConfig: { profileId: "vpn-b", protocol: "openvpn", ovpnContent: "client\nremote b.example 1194\n" },
    });

    assert.equal(sshPool.sameEndpoint(baseEp, vpnAEp), false);
    assert.equal(sshPool.endpointAllowsReuse(baseEp, vpnAEp, "channel"), false);
    assert.equal(sshPool.sameEndpoint(vpnAEp, vpnBEp), false);
    assert.equal(sshPool.endpointAllowsReuse(vpnAEp, vpnBEp, "channel"), false);
    assert.equal(sshPool.sameEndpoint(vpnAEp, vpnAEp), true);
    assert.equal(sshPool.endpointAllowsReuse(vpnAEp, vpnAEp, "channel"), true);

    // Stale-epoch control/ACK packet (keyId=0 while currentKeyId=1) must be ignored
    const ch = new OvpnControlChannel({
      parsedConfig: { remoteCertTls: null, verifyX509Name: null },
      proto: "udp",
      sendRawPacket: () => {},
    });
    ch.currentKeyId = 1;
    ch.keyExchangeState = "tls_handshake";
    ch.serverSid = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);
    ch.expectedRxPacketId = 0;
    ch.unacked.set(0, { opcode: OPCODES.P_CONTROL_V1, payload: Buffer.from("cur"), retries: 0, nextRetryAt: 0 });
    let delivered = false;
    ch._pushControlPayloadToTls = () => {
      delivered = true;
    };

    // Craft a stale keyId=0 P_CONTROL_V1 packet carrying ACK for pid 0 and payload "stale"
    const stalePkt = Buffer.concat([
      Buffer.from([(OPCODES.P_CONTROL_V1 << 3) | 0]), // opcode + stale keyId=0
      ch.serverSid,
      Buffer.from([1]), // ackCount = 1
      Buffer.from([0, 0, 0, 0]), // ackPid = 0
      ch.clientSid,
      Buffer.from([0, 0, 0, 0]), // msgPid = 0
      Buffer.from("stale-tls"),
    ]);
    ch.handlePacket(stalePkt);
    assert.equal(ch.unacked.has(0), true, "stale-epoch packet must not clear current-epoch unacked entry");
    assert.equal(delivered, false, "stale-epoch packet must not deliver payload into active TLS epoch");
  });

  it("rejects new leases with modified VPN config while an active session holds the old tunnel", async () => {
    const { EventEmitter } = require("node:events");
    let created = 0;
    const pool = new VpnTunnelPool({
      clientFactory: () => {
        created += 1;
        const fake = new EventEmitter();
        fake.state = "connected";
        fake.closed = false;
        fake.connect = async () => ({ state: "connected", assignedIp: "10.8.0.2" });
        fake.getSnapshot = () => ({ state: fake.state, assignedIp: "10.8.0.2", bytesIn: 0, bytesOut: 0 });
        fake.disconnect = () => {
          fake.closed = true;
          fake.state = "disconnected";
        };
        return fake;
      },
    });

    const cfgA = {
      profileId: "stale-lease-1",
      protocol: "openvpn",
      ovpnContent: "client\ndev tun\nremote vpn-a.example 1194\n<ca>\nCA\n</ca>\n",
    };
    const cfgB = {
      profileId: "stale-lease-1",
      protocol: "openvpn",
      ovpnContent: "client\ndev tun\nremote vpn-b.example 1194\n<ca>\nCA\n</ca>\n",
    };

    try {
      const leaseA = await pool.acquire(cfgA);
      assert.equal(created, 1);

      // While leaseA is active, a new acquire with modified config must fail closed
      await assert.rejects(() => pool.acquire(cfgB), /active tunnel.*earlier settings|Disconnect/i);
      assert.equal(created, 1);

      // Once leaseA is released (idle), acquiring cfgB tears down the stale idle tunnel and connects cfgB
      leaseA.release();
      const leaseB = await pool.acquire(cfgB);
      assert.equal(created, 2);
      leaseB.release();
    } finally {
      pool.disconnectAll();
    }
  });

  it("refuses to wrap data-channel packet IDs, reuses pushed auth-token, coordinates active tests with acquire, and supports IPv6 UDP", async () => {
    const { DataChannelCipher } = require("./ovpnCrypto.cjs");
    const { OvpnControlChannel, parsePushReplyDirectives, readOvpnString } = require("./ovpnControlChannel.cjs");
    const { parseOvpnConfig } = require("../../../domain/ovpnParser.shared.cjs");

    // 1. Data-channel packet ID exhaustion fails closed instead of wrapping to 1
    const dc = new DataChannelCipher({
      cipherName: "AES-256-GCM",
      authName: "SHA1",
      keyId: 0,
      peerId: 1,
      keys: {
        encrypt: { cipherKey: Buffer.alloc(32, 1), hmacKey: Buffer.alloc(32, 2) },
        decrypt: { cipherKey: Buffer.alloc(32, 3), hmacKey: Buffer.alloc(32, 4) },
      },
    });
    dc.txPacketId = 0xfffffffe;
    dc.encrypt(Buffer.from("last-valid-packet"));
    assert.equal(dc.txPacketId, 0xffffffff);
    assert.throws(
      () => dc.encrypt(Buffer.from("would-wrap")),
      (err) => err && err.code === "OVPN_PACKET_ID_EXHAUSTED",
    );

    // 2. Pushed auth-token replaces initial OTP password during renegotiation
    const pr = { dnsServers: [], routes: [] };
    parsePushReplyDirectives(
      ["ifconfig 10.8.0.5 255.255.255.0", "auth-token sess-tok-123", `auth-token-user ${Buffer.from("tokuser").toString("base64")}`],
      pr,
    );
    assert.equal(pr.authToken, "sess-tok-123");
    assert.equal(pr.authTokenUser, "tokuser");

    const ch = new OvpnControlChannel({
      parsedConfig: { cipher: "AES-256-GCM", auth: "SHA1", pull: true, devType: "tun", mtu: 1500, tunMtu: 1500 },
      proto: "udp",
      username: "alice",
      password: "one-time-otp",
      sendRawPacket: () => {},
    });
    ch.authToken = pr.authToken;
    ch.authTokenUser = pr.authTokenUser;
    let writtenHello = null;
    ch.tlsSocket = { write: (buf) => { writtenHello = buf; } };
    ch._sendKeyMethod2ClientHello();
    assert.ok(writtenHello);
    const optParsed = readOvpnString(writtenHello, 5 + 48 + 32 + 32);
    const userParsed = readOvpnString(writtenHello, optParsed.nextOffset);
    const passParsed = readOvpnString(writtenHello, userParsed.nextOffset);
    assert.equal(userParsed.value, "tokuser");
    assert.equal(passParsed.value, "sess-tok-123");

    // 3. Production acquire cancels an in-flight testConnection for the same profileId
    const { EventEmitter } = require("node:events");
    let testCanceled = false;
    let rejectTest;
    let callIdx = 0;
    const pool = new VpnTunnelPool({
      clientFactory: () => {
        callIdx += 1;
        const fake = new EventEmitter();
        fake.state = "connecting";
        fake.closed = false;
        if (callIdx === 1) {
          fake.connect = () => new Promise((_res, rej) => { rejectTest = rej; });
          fake.disconnect = () => {
            testCanceled = true;
            fake.closed = true;
            fake.state = "disconnected";
            rejectTest?.(new Error("canceled"));
          };
        } else {
          fake.connect = async () => {
            fake.state = "connected";
            return { state: "connected", assignedIp: "10.8.0.2" };
          };
          fake.disconnect = () => {
            fake.closed = true;
            fake.state = "disconnected";
          };
        }
        fake.getSnapshot = () => ({ state: fake.state, assignedIp: "10.8.0.2", bytesIn: 0, bytesOut: 0 });
        return fake;
      },
    });
    const cfg = {
      profileId: "coord-1",
      protocol: "openvpn",
      ovpnContent: "client\ndev tun\nremote vpn.example 1194\n<ca>\nCA\n</ca>\n",
    };
    const testPromise = pool.testConnection({ ...cfg, testId: "t-coord" });
    const lease = await pool.acquire(cfg);
    const testRes = await testPromise;
    assert.equal(testCanceled, true, "acquiring a profile must cancel an in-flight test for the same profile");
    assert.equal(testRes.canceled, true);
    lease.release();
    pool.disconnectAll();

    // 4. Parser retains IPv6 family for proto udp6 / tcp6
    const parsedV6 = parseOvpnConfig("client\ndev tun\nproto udp6\nremote ::1 1194\n<ca>\nCA\n</ca>\n");
    assert.equal(parsedV6.remotes[0].proto, "udp");
    assert.equal(parsedV6.remotes[0].family, 6);
  });

  for (const firstToClose of ["client", "peer"]) {
    it(`drains buffered TCP response bytes when the ${firstToClose} closes first`, async (t) => {
      const { socket, receive, clientSeq, peerSeq } = await openUnscaledTcpSocket(t);
      socket.pause();
      const response = Buffer.from("FINAL-RESPONSE");
      const finished = once(socket, "finish");

      if (firstToClose === "client") {
        socket.end();
        await finished;
        receive({ ack: clientSeq + 1, flags: 0x19, payload: response });
      } else {
        receive({ flags: 0x19, payload: response });
        await finished;
        receive({ seq: peerSeq + response.length + 1, ack: clientSeq + 1 });
      }

      assert.equal(socket.destroyed, false, "the buffered response has not been consumed");
      const chunks = [];
      const closed = once(socket, "close");
      socket.on("data", (chunk) => chunks.push(chunk));
      socket.resume();
      await closed;
      assert.deepEqual(Buffer.concat(chunks), response);
    });
  }

  it("validates TCP reset sequences against the receive window", (t) => {
    const stack = new LwipTunStack({ ip: "10.8.0.2", onPacket() {} });
    const challenge = t.mock.method(stack, "_sendPureAck", () => {});
    const abort = t.mock.method(stack, "_abortConn", () => {});
    const conn = {
      state: "ESTABLISHED",
      rcvNxt: 0xfffffff0,
      wscaleEnabled: false,
      recvQueueBytes: 65503,
      oooQueueBytes: 0,
    };

    stack._handleTcpReset(conn, conn.rcvNxt - 1);
    stack._handleTcpReset(conn, (conn.rcvNxt + 32) >>> 0);
    assert.equal(challenge.mock.callCount(), 0);
    assert.equal(abort.mock.callCount(), 0);

    stack._handleTcpReset(conn, (conn.rcvNxt + 31) >>> 0);
    assert.equal(challenge.mock.callCount(), 1);
    assert.equal(abort.mock.callCount(), 0);

    stack._handleTcpReset(conn, conn.rcvNxt);
    assert.equal(abort.mock.callCount(), 1);
    assert.equal(abort.mock.calls[0].arguments[1].code, "ECONNRESET");

    stack._handleTcpReset({ ...conn, state: "TIME_WAIT" }, conn.rcvNxt);
    assert.equal(abort.mock.callCount(), 1);
  });

  it("retransmits the request and local FIN after the peer half-closes", async (t) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const { socket, packets, receive, clientSeq, peerSeq, tcpOffset } = await openUnscaledTcpSocket(t);
    const request = Buffer.from("request requiring retransmission");
    const finished = once(socket, "finish");
    socket.end(request);
    await finished;

    const ended = once(socket, "end");
    socket.resume();
    receive({ flags: 0x11 }); // The peer FIN does not acknowledge the request or our FIN.
    await ended;

    assert.equal(socket.destroyed, false);
    let packetCount = packets.length;
    t.mock.timers.tick(1000);
    assert.ok(packets.slice(packetCount).some((packet) => (
      packet.readUInt32BE(tcpOffset + 4) === clientSeq
      && packet.subarray(tcpOffset + 20).equals(request)
    )), "the request must remain eligible for retransmission after readable end");

    const clientFin = (clientSeq + request.length) >>> 0;
    receive({ seq: peerSeq + 1, ack: clientFin });
    assert.equal(socket.destroyed, false);
    packetCount = packets.length;
    t.mock.timers.tick(1000);
    assert.ok(packets.slice(packetCount).some((packet) => (
      packet.readUInt32BE(tcpOffset + 4) === clientFin
      && packet[tcpOffset + 13] === 0x11
    )), "the local FIN must remain eligible for retransmission until acknowledged");

    const closed = once(socket, "close");
    receive({ seq: peerSeq + 1, ack: clientFin + 1 });
    await closed;
    packetCount = packets.length;
    t.mock.timers.tick(1000);
    assert.equal(packets.length, packetCount);
  });

  it("reopens a full unscaled receive window when a paused reader resumes", async (t) => {
    const { socket, packets, receive, peerSeq, tcpOffset } = await openUnscaledTcpSocket(t);
    socket.pause();
    const window = 65535;
    for (let offset = 0; offset < window; offset += 1024) {
      receive({ seq: peerSeq + offset, payload: Buffer.alloc(Math.min(1024, window - offset)) });
    }
    assert.equal(socket.readableLength, window);
    assert.equal(packets.at(-1).readUInt16BE(tcpOffset + 14), 0);

    const packetCount = packets.length;
    let bytesRead = 0;
    socket.on("data", (chunk) => { bytesRead += chunk.length; });
    socket.resume();
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(bytesRead, window);
    assert.equal(socket.readableLength, 0);
    assert.ok(packets.slice(packetCount).some((packet) => (
      packet[tcpOffset + 13] === 0x10
      && packet.readUInt32BE(tcpOffset + 8) === peerSeq + window
      && packet.readUInt16BE(tcpOffset + 14) > 0
    )), "consuming buffered bytes must send a window update without a peer probe");
  });

  it("keeps hostname queries in the tunnel when VPN DNS is configured", async (t) => {
    const stack = new LwipTunStack({ ip: "10.8.0.2", onPacket() {} });
    t.after(() => stack.close());
    const systemLookup = t.mock.method(dns.promises, "lookup", async () => ({ address: "192.0.2.1" }));
    const vpnLookup = t.mock.method(stack, "_queryDnsA", async (_host, serverIp) => {
      if (serverIp === "10.8.0.4") return "10.8.0.10";
      throw new Error("fixture VPN lookup failed");
    });

    const hostname = "private.example";
    assert.equal(await stack.resolveHost(hostname, ["10.8.0.3", "10.8.0.4"]), "10.8.0.10");
    assert.equal(vpnLookup.mock.callCount(), 2);
    await assert.rejects(stack.resolveHost(hostname, ["10.8.0.3"]), /VPN DNS could not resolve/);
    await assert.rejects(stack.resolveHost(hostname, ["2001:db8::53"]), /requires an IPv4 resolver/);
    assert.equal(systemLookup.mock.callCount(), 0);
    assert.equal(await stack.resolveHost(hostname), "192.0.2.1");
  });

  it("keeps a half-closed TCP duplex alive for responses that arrive after two seconds", async (t) => {
    const { socket, receive, clientSeq } = await openUnscaledTcpSocket(t);
    const chunks = [];
    socket.on("data", (chunk) => chunks.push(chunk));
    const closed = once(socket, "close");

    socket.end();
    await new Promise((resolve) => setTimeout(resolve, 2200));
    assert.equal(socket.destroyed, false, "half-close must not impose a fixed 2s response deadline");

    const response = Buffer.from("LATE-RESPONSE");
    receive({ ack: clientSeq + 1, flags: 0x19, payload: response });
    await closed;
    assert.deepEqual(Buffer.concat(chunks), response);
  });

  it("retries remaining DNS addresses for UDP remotes when the first address fails", async () => {
    const server = await startMockOpenVpnServer({
      pki,
      proto: "udp",
      controlMode: "tls-auth",
      auth: "SHA1",
      cipher: "AES-256-GCM",
      peerId: 80,
      assignedIp: "10.8.0.10",
      targetIp: "10.56.1.81",
      targetPort: 2222,
    });

    const client = new OpenVpnClient({
      ovpnContent: buildClientOvpn({ pki, port: server.port, proto: "udp", controlMode: "tls-auth" })
        .replace("remote 127.0.0.1", "remote dualstack.example.invalid"),
      connectTimeoutMs: 5000,
    });
    // Stub multi-record resolution returning unreachable IPv6 first, then reachable IPv4 server
    client._resolveRemoteCandidates = async (remote) => [
      { ...remote, resolvedHost: "::1", resolvedFamily: 6 },
      { ...remote, resolvedHost: "127.0.0.1", resolvedFamily: 4 },
    ];

    try {
      const snap = await client.connect();
      assert.equal(snap.state, "connected");
      assert.equal(snap.assignedIp, "10.8.0.10");
    } finally {
      client.disconnect();
      await server.close();
    }
  });
});
