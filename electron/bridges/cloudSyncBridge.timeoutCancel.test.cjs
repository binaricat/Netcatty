const test = require("node:test");
const assert = require("node:assert/strict");
const http = require("node:http");
const { URL } = require("node:url");

const {
  handleWebdavUpload,
  handleWebdavDownload,
  cancelCloudSyncRequest,
  buildS3Client,
} = require("./cloudSyncBridge.cjs");

const sampleSyncedFile = {
  meta: {
    version: 1,
    updatedAt: 1000,
    deviceId: "dev-1",
    deviceName: "Test",
    appVersion: "1.2.1",
    iv: "aaaaaaaaaaaaaaaaaaaaaa==",
    salt: "bbbbbbbbbbbbbbbbbbbbbb==",
    algorithm: "AES-256-GCM",
    kdf: "PBKDF2",
    kdfIterations: 100000,
  },
  payload: "encrypted-payload-data",
};

function startInstrumentedWebdavServer({ hangOnMethod = null } = {}) {
  const files = new Map();
  const methodCounts = { GET: 0, PUT: 0, MOVE: 0, PROPFIND: 0, DELETE: 0 };
  const openSockets = new Set();

  const normalizePath = (reqUrl) => {
    const u = new URL(reqUrl, "http://127.0.0.1");
    let p = decodeURIComponent(u.pathname);
    if (!p.startsWith("/")) p = `/${p}`;
    return p;
  };

  const propfindResponse = (path, length) =>
    `<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>${path}</D:href>
    <D:propstat>
      <D:prop>
        <D:displayname>${path.split("/").pop()}</D:displayname>
        <D:getlastmodified>Sat, 10 May 2026 00:00:00 GMT</D:getlastmodified>
        <D:getcontentlength>${length}</D:getcontentlength>
        <D:getetag>"etag-${length}"</D:getetag>
        <D:resourcetype/>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>`;

  const readBody = (req) =>
    new Promise((resolve, reject) => {
      const chunks = [];
      req.on("data", (c) => chunks.push(c));
      req.on("end", () => resolve(Buffer.concat(chunks)));
      req.on("error", reject);
    });

  const server = http.createServer(async (req, res) => {
    const path = normalizePath(req.url || "/");
    const method = (req.method || "GET").toUpperCase();
    methodCounts[method] = (methodCounts[method] || 0) + 1;

    if (hangOnMethod && method === hangOnMethod) {
      // Intentionally never respond to simulate a stalled network/proxy.
      return;
    }

    if (method === "PROPFIND") {
      if (!files.has(path)) {
        res.writeHead(404);
        res.end("Not Found");
        return;
      }
      const body = files.get(path);
      res.writeHead(207, { "Content-Type": "application/xml; charset=utf-8" });
      res.end(propfindResponse(path, body.length));
      return;
    }

    if (method === "PUT") {
      const incoming = await readBody(req);
      files.set(path, incoming);
      res.writeHead(201);
      res.end("Created");
      return;
    }

    if (method === "MOVE") {
      const destUrl = new URL(req.headers.destination);
      const destPath = normalizePath(destUrl.pathname);
      files.set(destPath, Buffer.from(files.get(path)));
      files.delete(path);
      res.writeHead(201);
      res.end("Created");
      return;
    }

    if (method === "GET") {
      if (!files.has(path)) {
        res.writeHead(404);
        res.end("Not Found");
        return;
      }
      const body = files.get(path);
      res.writeHead(200, {
        "Content-Type": "application/octet-stream",
        "Content-Length": String(body.length),
        ETag: `"etag-${body.length}"`,
      });
      res.end(body);
      return;
    }

    res.writeHead(405);
    res.end();
  });

  server.on("connection", (socket) => {
    openSockets.add(socket);
    socket.on("close", () => openSockets.delete(socket));
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({
        endpoint: `http://127.0.0.1:${port}`,
        files,
        methodCounts,
        close: () =>
          new Promise((done) => {
            for (const s of openSockets) s.destroy();
            server.close(done);
          }),
      });
    });
  });
}

test("WebDAV atomic PUT + MOVE verifies via PROPFIND stat without redundant full-file GET readback", async () => {
  const srv = await startInstrumentedWebdavServer();
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    const res = await handleWebdavUpload(config, sampleSyncedFile);
    assert.equal(res.resourceId, "/netcatty-vault.json");
    assert.ok(res.etag, "expected etag from PROPFIND stat");
    assert.equal(srv.methodCounts.GET, 0, "atomic PUT + MOVE must not issue a full-file GET readback");
    assert.equal(srv.methodCounts.PUT, 1);
    assert.equal(srv.methodCounts.MOVE, 1);
  } finally {
    await srv.close();
  }
});

test("WebDAV download times out with SYNC_TIMEOUT instead of hanging forever", async () => {
  const srv = await startInstrumentedWebdavServer({ hangOnMethod: "GET" });
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    await assert.rejects(
      () => handleWebdavDownload(config, undefined, { timeoutMs: 120 }),
      (err) => {
        assert.equal(err.code, "SYNC_TIMEOUT");
        assert.match(err.message, /timed out/i);
        return true;
      }
    );
  } finally {
    await srv.close();
  }
});

test("WebDAV upload can be cancelled immediately via cancelCloudSyncRequest(requestId)", async () => {
  const srv = await startInstrumentedWebdavServer({ hangOnMethod: "PUT" });
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    const requestId = "test-cancel-req-1";
    const uploadPromise = handleWebdavUpload(config, sampleSyncedFile, {
      requestId,
      timeoutMs: 30_000,
    });
    setTimeout(() => {
      const out = cancelCloudSyncRequest(requestId);
      assert.equal(out.cancelled, 1);
    }, 60);

    await assert.rejects(
      () => uploadPromise,
      (err) => {
        assert.equal(err.code, "SYNC_CANCELLED");
        assert.match(err.message, /cancelled/i);
        return true;
      }
    );
    // Must not have fallen back to a second PUT after cancellation.
    assert.equal(srv.methodCounts.PUT, 1);
  } finally {
    await srv.close();
  }
});

test("buildS3Client always configures NodeHttpHandler with connectionTimeout and requestTimeout", async () => {
  const client = await buildS3Client(
    {
      endpoint: "https://s3.example.test",
      region: "us-east-1",
      bucket: "test-bucket",
      accessKeyId: "ak",
      secretAccessKey: "sk",
    },
    { requestTimeoutMs: 45_000 }
  );
  assert.ok(client.config.requestHandler, "expected explicit NodeHttpHandler");
  const handlerConfig = await client.config.requestHandler.configProvider;
  assert.ok(handlerConfig.connectionTimeout > 0, "expected connectionTimeout > 0");
  assert.equal(handlerConfig.requestTimeout, 45_000);
});
