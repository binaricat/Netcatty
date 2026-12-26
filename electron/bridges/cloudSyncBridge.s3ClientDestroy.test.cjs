const test = require("node:test");
const assert = require("node:assert/strict");
const http = require("node:http");
const { S3Client } = require("@aws-sdk/client-s3");
const { registerHandlers } = require("./cloudSyncBridge.cjs");

const sampleSyncedFile = {
  meta: { version: 1, updatedAt: 1700000000000 },
  payload: "encrypted-vault-payload",
};

const xmlError = (code, message) =>
  `<?xml version="1.0" encoding="UTF-8"?><Error><Code>${code}</Code><Message>${message}</Message></Error>`;

function getRegisteredHandlers() {
  const handlers = new Map();
  const fakeIpcMain = {
    handle(channel, fn) {
      handlers.set(channel, fn);
    },
  };
  registerHandlers(fakeIpcMain);
  return handlers;
}

function installS3ClientSpy(t, { onSendResult, onDestroy } = {}) {
  const origSend = S3Client.prototype.send;
  const origDestroy = S3Client.prototype.destroy;
  const seenClients = new Set();
  const destroyCounts = new Map();

  S3Client.prototype.send = async function (...args) {
    seenClients.add(this);
    const result = await origSend.apply(this, args);
    if (onSendResult) onSendResult(this, result);
    return result;
  };

  S3Client.prototype.destroy = function (...args) {
    seenClients.add(this);
    destroyCounts.set(this, (destroyCounts.get(this) || 0) + 1);
    if (onDestroy) onDestroy(this);
    return origDestroy.apply(this, args);
  };

  t.after(() => {
    S3Client.prototype.send = origSend;
    S3Client.prototype.destroy = origDestroy;
  });

  return {
    seenClients,
    destroyCounts,
    assertSingleClientDestroyedOnce() {
      assert.equal(seenClients.size, 1, "expected exactly one S3Client instance");
      for (const client of seenClients) {
        assert.equal(
          destroyCounts.get(client) || 0,
          1,
          "expected S3Client.destroy() to be called exactly once"
        );
      }
    },
  };
}

async function startMockS3Server(t, responder) {
  const server = http.createServer((req, res) => {
    responder(req, res);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => {
    server.closeAllConnections?.();
    return new Promise((resolve) => server.close(resolve));
  });

  return {
    server,
    config: {
      endpoint: `http://127.0.0.1:${server.address().port}`,
      region: "us-east-1",
      bucket: "netcatty-test",
      accessKeyId: "test-access-key",
      secretAccessKey: "test-secret-key",
      forcePathStyle: true,
    },
  };
}

const handlers = getRegisteredHandlers();
const s3Initialize = handlers.get("netcatty:cloudSync:s3:initialize");
const s3Upload = handlers.get("netcatty:cloudSync:s3:upload");
const s3Download = handlers.get("netcatty:cloudSync:s3:download");
const s3Delete = handlers.get("netcatty:cloudSync:s3:delete");

for (const operation of ["shardExists", "putShard", "getShard"]) {
  for (const status of [200, 400]) {
    test(`S3 ${operation} releases its client once after HTTP ${status}`, async (t) => {
      const spy = installS3ClientSpy(t);
      const { config } = await startMockS3Server(t, (req, res) => {
        req.resume();
        req.on("end", () => {
          res.writeHead(status);
          if (status === 400) res.end(xmlError("InvalidRequest", "bad shard request"));
          else res.end(operation === "getShard" ? JSON.stringify(sampleSyncedFile) : "");
        });
      });
      const request = handlers.get(`netcatty:cloudSync:s3:${operation}`)(null, {
        config, hash: "a".repeat(64), syncedFile: sampleSyncedFile,
      });
      if (status === 400) await assert.rejects(request);
      else if (operation === "getShard") assert.deepEqual(await request, { syncedFile: sampleSyncedFile });
      else assert.deepEqual(await request, operation === "shardExists" ? { exists: true } : { ok: true });
      spy.assertSingleClientDestroyedOnce();
    });
  }
}

test("S3 initialize destroys client once on success", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (req, res) => {
    assert.equal(req.method, "HEAD");
    res.writeHead(200, { "Content-Length": "12", ETag: '"etag-1"' });
    res.end();
  });

  const result = await s3Initialize(null, { config });
  assert.deepEqual(result, { resourceId: "netcatty-vault.json" });
  spy.assertSingleClientDestroyedOnce();
});

test("S3 initialize destroys client once on 404 not found", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(404);
    res.end();
  });

  const result = await s3Initialize(null, { config });
  assert.deepEqual(result, { resourceId: "netcatty-vault.json" });
  spy.assertSingleClientDestroyedOnce();
});

test("S3 initialize destroys client once on 403 access denied", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(403);
    res.end();
  });

  await assert.rejects(() => s3Initialize(null, { config }), /S3 access denied/);
  spy.assertSingleClientDestroyedOnce();
});

test("S3 initialize destroys client once on 500 server error", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(500);
    res.end();
  });

  await assert.rejects(() => s3Initialize(null, { config }), /S3 initialize failed/);
  spy.assertSingleClientDestroyedOnce();
});

test("S3 upload destroys client once on success", async (t) => {
  const spy = installS3ClientSpy(t);
  let receivedBody = "";
  const { config } = await startMockS3Server(t, (req, res) => {
    assert.equal(req.method, "PUT");
    const chunks = [];
    req.on("data", (chunk) => chunks.push(chunk));
    req.on("end", () => {
      receivedBody = Buffer.concat(chunks).toString("utf8");
      res.writeHead(200, { ETag: '"etag-upload"' });
      res.end();
    });
  });

  const result = await s3Upload(null, { config, syncedFile: sampleSyncedFile });
  assert.deepEqual(result, { resourceId: "netcatty-vault.json" });
  assert.deepEqual(JSON.parse(receivedBody), sampleSyncedFile);
  spy.assertSingleClientDestroyedOnce();
});

test("S3 upload destroys client once on 500 server error", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (req, res) => {
    req.resume();
    req.on("end", () => {
      res.writeHead(500, { "Content-Type": "application/xml" });
      res.end(xmlError("InternalError", "Simulated upload failure"));
    });
  });

  await assert.rejects(
    () => s3Upload(null, { config, syncedFile: sampleSyncedFile }),
    /S3 upload failed/
  );
  spy.assertSingleClientDestroyedOnce();
});

test("S3 download destroys client once on success", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (req, res) => {
    assert.equal(req.method, "GET");
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify(sampleSyncedFile));
  });

  const result = await s3Download(null, { config });
  assert.deepEqual(result, { syncedFile: sampleSyncedFile });
  spy.assertSingleClientDestroyedOnce();
});

test("S3 download destroys client once on 404 not found", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(404, { "Content-Type": "application/xml" });
    res.end(xmlError("NoSuchKey", "The specified key does not exist."));
  });

  const result = await s3Download(null, { config });
  assert.deepEqual(result, { syncedFile: null });
  spy.assertSingleClientDestroyedOnce();
});

test("S3 download destroys client once on 500 server error", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(500, { "Content-Type": "application/xml" });
    res.end(xmlError("InternalError", "Simulated download failure"));
  });

  await assert.rejects(() => s3Download(null, { config }), /S3 download failed/);
  spy.assertSingleClientDestroyedOnce();
});

test("S3 download destroys client only after chunked body is fully read", async (t) => {
  const events = [];
  let serverFinishedSending = false;
  let serverFinishedBeforeDestroy = false;

  const spy = installS3ClientSpy(t, {
    onSendResult(_client, response) {
      assert.equal(typeof response?.Body?.on, "function", "expected stream response body");
      response.Body.on("end", () => {
        events.push("body-end");
      });
    },
    onDestroy() {
      serverFinishedBeforeDestroy = serverFinishedSending;
      events.push("destroy");
    },
  });

  const serialized = JSON.stringify(sampleSyncedFile);
  const splitAt = Math.floor(serialized.length / 2);
  const firstChunk = serialized.slice(0, splitAt);
  const secondChunk = serialized.slice(splitAt);

  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.write(firstChunk);
    setTimeout(() => {
      serverFinishedSending = true;
      res.end(secondChunk);
    }, 50);
  });

  const result = await s3Download(null, { config });
  assert.deepEqual(result, { syncedFile: sampleSyncedFile });
  assert.equal(
    serverFinishedBeforeDestroy,
    true,
    "expected S3Client.destroy() to wait until the final response chunk was sent"
  );
  assert.deepEqual(
    events,
    ["body-end", "destroy"],
    "expected response body stream to end before S3Client.destroy()"
  );
  spy.assertSingleClientDestroyedOnce();
});

test("S3 delete destroys client once on success", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (req, res) => {
    assert.equal(req.method, "DELETE");
    res.writeHead(204);
    res.end();
  });

  const result = await s3Delete(null, { config });
  assert.deepEqual(result, { ok: true });
  spy.assertSingleClientDestroyedOnce();
});

test("S3 delete destroys client once on 404 not found", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(404, { "Content-Type": "application/xml" });
    res.end(xmlError("NoSuchKey", "The specified key does not exist."));
  });

  const result = await s3Delete(null, { config });
  assert.deepEqual(result, { ok: true });
  spy.assertSingleClientDestroyedOnce();
});

test("S3 delete destroys client once on 500 server error", async (t) => {
  const spy = installS3ClientSpy(t);
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(500, { "Content-Type": "application/xml" });
    res.end(xmlError("InternalError", "Simulated delete failure"));
  });

  await assert.rejects(() => s3Delete(null, { config }), /S3 delete failed/);
  spy.assertSingleClientDestroyedOnce();
});

test("S3 download times out on a stalled body but allows ongoing progress", async (t) => {
  let keepSending = false;
  const { config } = await startMockS3Server(t, (_req, res) => {
    res.writeHead(200);
    res.write('{"payload":"');
    const finish = setTimeout(() => res.end('ok"}'), 600);
    const progress = keepSending && setInterval(() => res.write("x"), 40);
    res.on("close", () => {
      clearTimeout(finish);
      clearInterval(progress);
    });
  });

  // Shorten only the response inactivity timer, leaving SDK request setup
  // and real client/server sockets intact.
  const setTimeoutOnBody = http.IncomingMessage.prototype.setTimeout;
  t.mock.method(http.IncomingMessage.prototype, "setTimeout", function (ms, cb) {
    return setTimeoutOnBody.call(this, ms === 120_000 ? 250 : ms, cb);
  });

  await assert.rejects(s3Download(null, { config }), /timed out/i);
  keepSending = true;
  const result = await s3Download(null, { config });
  assert.match(result.syncedFile.payload, /^x+ok$/);
});

test("S3 applies connect and idle timeouts before response headers", async (t) => {
  const { buildS3Client } = require("./cloudSyncBridge.cjs");
  const { HeadObjectCommand } = require("@aws-sdk/client-s3");
  const { config } = await startMockS3Server(t, (_req, res) => {
    const finish = setTimeout(() => res.end(), 1200);
    res.on("close", () => clearTimeout(finish));
  });
  const client = await buildS3Client(config);
  t.after(() => client.destroy());
  const opts = await client.config.requestHandler.configProvider;
  assert.equal(opts.connectionTimeout, 15_000);
  assert.equal(opts.socketTimeout, 120_000);
  opts.socketTimeout = 250;
  await assert.rejects(
    client.send(new HeadObjectCommand({ Bucket: config.bucket, Key: "test" })),
    /inactivity/i,
  );
});
