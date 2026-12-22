"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const { Client, Server } = require("ssh2");
const {
  DEFAULT_KEX,
  SUPPORTED_KEX,
  MESSAGE,
  mlkem768Supported,
} = require("ssh2/lib/protocol/constants.js");
const {
  KexInit,
  HANDLERS: KEX_HANDLERS,
} = require("ssh2/lib/protocol/kex.js");
const { buildAlgorithms } = require("./sshAlgorithms.cjs");

const MLKEM_KEX = "mlkem768x25519-sha256";
const MLKEM768_SPKI_HEADER = Buffer.from(
  "308204b2300b0609608648016503040402038204a100",
  "hex",
);
const X25519_SPKI_HEADER = Buffer.from("302a300506032b656e032100", "hex");

const { privateKey: rsaHostPriv } = crypto.generateKeyPairSync("rsa", {
  modulusLength: 2048,
});
const rsaHostKeyPem = rsaHostPriv.export({ type: "pkcs1", format: "pem" });

const mlkemSkip = mlkem768Supported
  ? false
  : "runtime crypto lacks native ml-kem-768 support";

function buildKexInit(kexList) {
  return new KexInit({
    kex: kexList,
    serverHostKey: ["ssh-ed25519"],
    cs: {
      cipher: ["aes128-gcm@openssh.com"],
      mac: ["hmac-sha2-256"],
      compress: ["none"],
      lang: [],
    },
    sc: {
      cipher: ["aes128-gcm@openssh.com"],
      mac: ["hmac-sha2-256"],
      compress: ["none"],
      lang: [],
    },
  });
}

function kexPayloadFrom(init) {
  const payload = Buffer.alloc(1 + 16 + init.totalSize + 1 + 4);
  payload[0] = MESSAGE.KEXINIT;
  init.copyAllTo(payload, 17);
  return payload;
}

function createHarnessProtocol({ isServer }) {
  const writtenPackets = [];
  const offer = buildKexInit([MLKEM_KEX]);
  const protocol = {
    _server: isServer,
    _compatFlags: 0,
    _offer: offer,
    _debug: undefined,
    _strictMode: false,
    _kex: undefined,
    _kexinit: kexPayloadFrom(offer),
    _identRaw: Buffer.from("SSH-2.0-netcatty-test"),
    _remoteIdentRaw: Buffer.from("SSH-2.0-peer-test"),
    _packetRW: {
      write: {
        allocStartKEX: 0,
        alloc(size) {
          return Buffer.alloc(size);
        },
        finalize(packet) {
          return packet;
        },
      },
    },
    _cipher: {
      encrypt(packet) {
        writtenPackets.push(Buffer.from(packet));
      },
    },
    disconnect() {},
    _destruct() {},
    _onError(err) {
      protocol._lastError = err;
    },
  };

  KEX_HANDLERS[MESSAGE.KEXINIT](protocol, kexPayloadFrom(buildKexInit([MLKEM_KEX])));
  return { protocol, writtenPackets };
}

test("ssh2 constants expose hybrid KEX opcodes and runtime-gated mlkem768x25519-sha256", () => {
  assert.equal(MESSAGE.KEXHYBRID_INIT, 30);
  assert.equal(MESSAGE.KEXHYBRID_REPLY, 31);
  assert.equal(typeof mlkem768Supported, "boolean");

  if (mlkem768Supported) {
    assert.equal(DEFAULT_KEX[0], MLKEM_KEX);
    assert.equal(SUPPORTED_KEX.includes(MLKEM_KEX), true);
  } else {
    assert.equal(DEFAULT_KEX.includes(MLKEM_KEX), false);
    assert.equal(SUPPORTED_KEX.includes(MLKEM_KEX), false);
  }
});

test("MLKEM768X25519Exchange client init size and raw string K derivation (never mpint)", { skip: mlkemSkip }, () => {
  // Cover SSH string encoding with the high bit set.
  let sawHighBit = false;
  for (let attempt = 0; attempt < 32; attempt += 1) {
    const { protocol, writtenPackets } = createHarnessProtocol({ isServer: false });
    assert.equal(protocol._lastError, undefined);
    assert.equal(writtenPackets.length, 1);

    const initPacket = writtenPackets[0];
    assert.equal(initPacket[0], MESSAGE.KEXHYBRID_INIT);
    const cInitLen = initPacket.readUInt32BE(1);
    assert.equal(cInitLen, 1184 + 32);
    const cInit = initPacket.subarray(5, 5 + cInitLen);
    assert.equal(cInit.length, 1216);

    const clientEk = cInit.subarray(0, 1184);
    const clientX25519 = cInit.subarray(1184);

    const clientMlkemPub = crypto.createPublicKey({
      key: Buffer.concat([MLKEM768_SPKI_HEADER, clientEk]),
      type: "spki",
      format: "der",
    });
    const { ciphertext, sharedKey: mlkemSS } = crypto.encapsulate(clientMlkemPub);
    assert.equal(ciphertext.length, 1088);

    const serverX25519 = crypto.generateKeyPairSync("x25519");
    const serverX25519Raw = serverX25519.publicKey
      .export({ type: "spki", format: "der" })
      .subarray(X25519_SPKI_HEADER.length);
    const clientX25519Pub = crypto.createPublicKey({
      key: Buffer.concat([X25519_SPKI_HEADER, clientX25519]),
      type: "spki",
      format: "der",
    });
    const x25519SS = crypto.diffieHellman({
      privateKey: serverX25519.privateKey,
      publicKey: clientX25519Pub,
    });

    const expectedK = crypto.createHash("sha256")
      .update(mlkemSS)
      .update(x25519SS)
      .digest();

    const sReply = Buffer.concat([ciphertext, serverX25519Raw]);
    assert.equal(sReply.length, 1120);

    assert.equal(protocol._kex.convertPublicKey(sReply), sReply);

    const derivedK = protocol._kex.computeSecret(sReply);
    assert.equal(derivedK instanceof Error, false, derivedK instanceof Error ? derivedK.message : "");
    assert.equal(derivedK.length, 32, "RFC 10042 K must stay 32 raw bytes, never mpint-encoded");
    assert.deepEqual(derivedK, expectedK);

    if (derivedK[0] >= 0x80) {
      sawHighBit = true;
      break;
    }
  }
  assert.equal(sawHighBit, true, "expected to exercise a K_raw with MSB >= 0x80");
});

test("MLKEM768X25519Exchange rejects invalid reply/init lengths and bad keys", { skip: mlkemSkip }, () => {
  for (const badLen of [0, 32, 1088, 1119, 1121]) {
    const { protocol } = createHarnessProtocol({ isServer: false });
    const result = protocol._kex.computeSecret(Buffer.alloc(badLen, 1));
    assert.ok(result instanceof Error, `expected error for S_REPLY length ${badLen}`);
    assert.match(result.message, /Invalid server hybrid reply length/);
  }

  {
    const { protocol, writtenPackets } = createHarnessProtocol({ isServer: false });
    const cInit = writtenPackets[0].subarray(5);
    const clientMlkemPub = crypto.createPublicKey({
      key: Buffer.concat([MLKEM768_SPKI_HEADER, cInit.subarray(0, 1184)]),
      type: "spki",
      format: "der",
    });
    const { ciphertext } = crypto.encapsulate(clientMlkemPub);
    const badReply = Buffer.concat([ciphertext, Buffer.alloc(32, 0)]);
    const result = protocol._kex.computeSecret(badReply);
    assert.ok(result instanceof Error, "expected all-zero X25519 server key to be rejected");
  }

  for (const badLen of [0, 32, 1184, 1215, 1217]) {
    const { protocol } = createHarnessProtocol({ isServer: true });
    const result = protocol._kex.computeSecret(Buffer.alloc(badLen, 1));
    assert.ok(result instanceof Error, `expected error for C_INIT length ${badLen}`);
    assert.match(result.message, /Invalid client hybrid init length/);
  }

  {
    const { protocol } = createHarnessProtocol({ isServer: true });
    const validX25519 = crypto.generateKeyPairSync("x25519").publicKey
      .export({ type: "spki", format: "der" })
      .subarray(X25519_SPKI_HEADER.length);
    const badInit = Buffer.concat([Buffer.alloc(1184, 0xff), validX25519]);
    const result = protocol._kex.computeSecret(badInit);
    assert.ok(result instanceof Error, "expected invalid ML-KEM-768 ek to be rejected");
  }

  {
    const { protocol } = createHarnessProtocol({ isServer: true });
    const validEk = crypto.generateKeyPairSync("ml-kem-768").publicKey
      .export({ type: "spki", format: "der" })
      .subarray(MLKEM768_SPKI_HEADER.length);
    const badInit = Buffer.concat([validEk, Buffer.alloc(32, 0)]);
    const result = protocol._kex.computeSecret(badInit);
    assert.ok(result instanceof Error, "expected all-zero X25519 client key to be rejected");
  }
});

test("ssh2 Client and Server complete mlkem768x25519-sha256 handshake, exec, and rekey", { skip: mlkemSkip }, async (t) => {
  const serverHandshakes = [];
  const server = new Server({
    hostKeys: [rsaHostKeyPem],
    algorithms: { kex: [MLKEM_KEX] },
  }, (client) => {
    client.on("error", () => {});
    client.on("handshake", (info) => serverHandshakes.push(info.kex));
    client.on("authentication", (ctx) => ctx.accept());
    client.on("ready", () => {
      client.on("session", (accept) => {
        const session = accept();
        session.on("exec", (acceptExec, _rejectExec, info) => {
          const stream = acceptExec();
          stream.write(`OK:${info.command}\n`);
          stream.exit(0);
          stream.end();
        });
      });
    });
  });
  t.after(() => server.close());

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });

  const clientHandshakes = [];
  const conn = new Client();
  t.after(() => conn.end());

  const runExec = (cmd) => new Promise((resolve, reject) => {
    conn.exec(cmd, (err, stream) => {
      if (err) return reject(err);
      let out = "";
      stream.on("data", (d) => { out += d.toString("utf8"); });
      stream.on("close", (code) => {
        if (code !== 0) return reject(new Error(`exit code ${code}`));
        resolve(out.trim());
      });
    });
  });

  await new Promise((resolve, reject) => {
    conn.on("handshake", (info) => clientHandshakes.push(info.kex));
    conn.once("error", reject);
    conn.once("ready", resolve);
    conn.connect({
      host: "127.0.0.1",
      port: server.address().port,
      username: "netcatty",
      algorithms: buildAlgorithms(false),
    });
  });

  assert.equal(await runExec("first"), "OK:first");

  await new Promise((resolve, reject) => {
    conn.once("error", reject);
    conn.once("handshake", () => resolve());
    conn._protocol.rekey();
  });

  assert.equal(await runExec("after-rekey"), "OK:after-rekey");
  assert.deepEqual(clientHandshakes, [MLKEM_KEX, MLKEM_KEX]);
  assert.deepEqual(serverHandshakes, [MLKEM_KEX, MLKEM_KEX]);
});

test("Netcatty default KEX list falls back cleanly to curve25519-sha256 on classical-only servers", async (t) => {
  const server = new Server({
    hostKeys: [rsaHostKeyPem],
    algorithms: { kex: ["curve25519-sha256"] },
  }, (client) => {
    client.on("error", () => {});
    client.on("authentication", (ctx) => ctx.accept());
    client.on("ready", () => {
      client.on("session", (accept) => {
        const session = accept();
        session.on("exec", (acceptExec) => {
          const stream = acceptExec();
          stream.write("CLASSICAL_OK\n");
          stream.exit(0);
          stream.end();
        });
      });
    });
  });
  t.after(() => server.close());

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });

  const conn = new Client();
  t.after(() => conn.end());
  let negotiatedKex;

  await new Promise((resolve, reject) => {
    conn.on("handshake", (info) => { negotiatedKex = info.kex; });
    conn.once("error", reject);
    conn.once("ready", resolve);
    conn.connect({
      host: "127.0.0.1",
      port: server.address().port,
      username: "netcatty",
      algorithms: buildAlgorithms(false),
    });
  });

  const output = await new Promise((resolve, reject) => {
    conn.exec("check", (err, stream) => {
      if (err) return reject(err);
      let out = "";
      stream.on("data", (d) => { out += d.toString("utf8"); });
      stream.on("close", () => resolve(out.trim()));
    });
  });

  assert.equal(negotiatedKex, "curve25519-sha256");
  assert.equal(output, "CLASSICAL_OK");
});
