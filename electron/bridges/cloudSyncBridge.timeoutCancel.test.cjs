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
const googleAuthBridge = require("./googleAuthBridge.cjs");
const onedriveAuthBridge = require("./onedriveAuthBridge.cjs");
const githubAuthBridge = require("./githubAuthBridge.cjs");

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

function startInstrumentedWebdavServer({ hangOnMethod = null, swapTmpOnMove = null, denyTmp = false, bumpEtagOnSecondGet = false } = {}) {
  const files = new Map();
  const methodCounts = { GET: 0, PUT: 0, MOVE: 0, PROPFIND: 0, DELETE: 0 };
  let totalGetBytes = 0;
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

    if (denyTmp && path.endsWith(".tmp")) {
      res.writeHead(403, { "Content-Type": "text/plain" });
      res.end("Forbidden");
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
      let sourceBuf = Buffer.from(files.get(path));
      if (typeof swapTmpOnMove === "function") {
        sourceBuf = swapTmpOnMove(sourceBuf);
      }
      files.set(destPath, sourceBuf);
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
      const rangeHeader = req.headers.range;
      if (typeof rangeHeader === "string" && /^bytes=(\d+)-(\d+)$/i.test(rangeHeader)) {
        const [, startStr, endStr] = /^bytes=(\d+)-(\d+)$/i.exec(rangeHeader);
        const start = Number(startStr);
        const end = Math.min(Number(endStr), body.length - 1);
        const slice = body.subarray(start, end + 1);
        totalGetBytes += slice.length;
        const etag =
          bumpEtagOnSecondGet && methodCounts.GET >= 2
            ? `"etag-${body.length}-rev2"`
            : `"etag-${body.length}"`;
        res.writeHead(206, {
          "Content-Type": "application/octet-stream",
          "Content-Length": String(slice.length),
          "Content-Range": `bytes ${start}-${end}/${body.length}`,
          ETag: etag,
        });
        res.end(slice);
        return;
      }
      totalGetBytes += body.length;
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
        getTotalGetBytes: () => totalGetBytes,
        close: () =>
          new Promise((done) => {
            for (const s of openSockets) s.destroy();
            server.close(done);
          }),
      });
    });
  });
}

test("WebDAV atomic PUT + MOVE verifies via PROPFIND stat + head/tail 512B Range probes without full-file GET readback", async () => {
  const srv = await startInstrumentedWebdavServer();
  const largeFile = {
    ...sampleSyncedFile,
    payload: "x".repeat(64 * 1024),
  };
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    const res = await handleWebdavUpload(config, largeFile);
    assert.equal(res.resourceId, "/netcatty-vault.json");
    assert.ok(res.etag, "expected etag from PROPFIND/Range verification");
    assert.equal(srv.methodCounts.PUT, 1);
    assert.equal(srv.methodCounts.MOVE, 1);
    assert.ok(
      srv.getTotalGetBytes() <= 1024,
      `expected head+tail Range probes <= 1024 bytes, got ${srv.getTotalGetBytes()} bytes`
    );
  } finally {
    await srv.close();
  }
});

test("WebDAV atomic MOVE detects tail corruption even when size and head 512B match", async () => {
  const largeFile = {
    ...sampleSyncedFile,
    payload: "x".repeat(64 * 1024),
  };
  const srv = await startInstrumentedWebdavServer({
    swapTmpOnMove: (buf) => {
      const corrupted = Buffer.from(buf);
      corrupted[corrupted.length - 2] = 0x21; // corrupt closing quote
      return corrupted;
    },
  });
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    await handleWebdavUpload(config, largeFile);
    assert.equal(srv.files.get("/netcatty-vault.json").toString("utf8"), JSON.stringify(largeFile));
    assert.ok(srv.methodCounts.PUT >= 2, "expected fallback PUT after tail corruption detected");
  } finally {
    await srv.close();
  }
});

test("WebDAV atomic MOVE rejects mismatched ETag between head and tail Range probes and falls back safely", async () => {
  const largeFile = {
    ...sampleSyncedFile,
    payload: "x".repeat(64 * 1024),
  };
  const srv = await startInstrumentedWebdavServer({ bumpEtagOnSecondGet: true });
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    await handleWebdavUpload(config, largeFile);
    assert.equal(srv.files.get("/netcatty-vault.json").toString("utf8"), JSON.stringify(largeFile));
    assert.ok(srv.methodCounts.PUT >= 2, "expected fallback PUT when ETag changed between head and tail probes");
  } finally {
    await srv.close();
  }
});

test("WebDAV 403 on .tmp path falls back to padded in-place PUT instead of being misclassified as abort", async () => {
  const srv = await startInstrumentedWebdavServer({ denyTmp: true });
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    const res = await handleWebdavUpload(config, sampleSyncedFile);
    assert.equal(res.resourceId, "/netcatty-vault.json");
    assert.equal(
      srv.files.get("/netcatty-vault.json").toString("utf8"),
      JSON.stringify(sampleSyncedFile)
    );
  } finally {
    await srv.close();
  }
});

test("WebDAV atomic MOVE detects concurrent equal-sized .tmp overwrite instead of reporting false success", async () => {
  let swapped = false;
  const otherFile = {
    ...sampleSyncedFile,
    meta: { ...sampleSyncedFile.meta, deviceId: "dev-2" },
    payload: "y".repeat(64 * 1024),
  };
  const myFile = {
    ...sampleSyncedFile,
    meta: { ...sampleSyncedFile.meta, deviceId: "dev-1" },
    payload: "x".repeat(64 * 1024),
  };
  const srv = await startInstrumentedWebdavServer({
    swapTmpOnMove: () => {
      swapped = true;
      return Buffer.from(JSON.stringify(otherFile), "utf8");
    },
  });
  const config = {
    endpoint: srv.endpoint,
    authType: "basic",
    username: "u",
    password: "p",
  };
  try {
    await handleWebdavUpload(config, myFile);
    assert.equal(swapped, true);
    // Range probe caught the equal-sized overwrite and fell back to padded PUT,
    // which overwrote destination with myFile.
    assert.equal(srv.files.get("/netcatty-vault.json").toString("utf8"), JSON.stringify(myFile));
    assert.ok(srv.methodCounts.PUT >= 2, "expected fallback PUT after concurrent .tmp overwrite");
  } finally {
    await srv.close();
  }
});

test("OneDrive main-process upload IPC aborts underlying fetch when cancelCloudSyncRequest(requestId) is called", async () => {
  const { registerHandlers: registerOneDrive } = require("./onedriveAuthBridge.cjs");
  const handlers = new Map();
  const ipcMain = { handle: (ch, fn) => handlers.set(ch, fn) };
  let fetchAborted = false;

  registerOneDrive(ipcMain, {
    net: {
      fetch: (_url, init) =>
        new Promise((_resolve, reject) => {
          init?.signal?.addEventListener("abort", () => {
            fetchAborted = true;
            const err = new Error("aborted");
            err.name = "AbortError";
            reject(err);
          });
        }),
    },
  });

  const uploadHandler = handlers.get("netcatty:onedrive:drive:uploadSyncFile");
  const requestId = "onedrive-cancel-1";
  const uploadPromise = uploadHandler(null, {
    accessToken: "tok",
    syncedFile: sampleSyncedFile,
    requestId,
    timeoutMs: 30_000,
  });

  setTimeout(() => {
    const out = cancelCloudSyncRequest(requestId);
    assert.equal(out.cancelled, 1);
  }, 30);

  await assert.rejects(
    () => uploadPromise,
    (err) => {
      assert.equal(err.code, "SYNC_CANCELLED");
      return true;
    }
  );
  assert.equal(fetchAborted, true, "expected main-process OneDrive fetch signal to abort");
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

test("OAuth bridge requests scope cancellation to the originating renderer senderId", async () => {
  const handlers = new Map();
  const mockIpcMain = {
    handle: (channel, fn) => {
      handlers.set(channel, fn);
    },
  };
  const hangingFetch = (_url, opts = {}) =>
    new Promise((_resolve, reject) => {
      const onAbort = () => {
        const err = new Error("aborted");
        err.name = "AbortError";
        reject(err);
      };
      if (opts.signal?.aborted) {
        onAbort();
        return;
      }
      opts.signal?.addEventListener("abort", onAbort, { once: true });
    });

  googleAuthBridge.registerHandlers(mockIpcMain, { fetch: hangingFetch });
  onedriveAuthBridge.registerHandlers(mockIpcMain, { fetch: hangingFetch });
  githubAuthBridge.registerHandlers(mockIpcMain, { fetch: hangingFetch });

  const cases = [
    {
      channel: "netcatty:google:drive:findSyncFile",
      payload: { accessToken: "tok", requestId: "oauth-google-1", timeoutMs: 30_000 },
    },
    {
      channel: "netcatty:onedrive:drive:findSyncFile",
      payload: { accessToken: "tok", requestId: "oauth-onedrive-1", timeoutMs: 30_000 },
    },
    {
      channel: "netcatty:github:gistRawContent",
      payload: {
        accessToken: "tok",
        rawUrl: "https://gist.githubusercontent.com/user/123/raw/file.json",
        requestId: "oauth-github-1",
        timeoutMs: 30_000,
      },
    },
  ];

  for (const { channel, payload } of cases) {
    const fn = handlers.get(channel);
    assert.ok(fn, `expected handler for ${channel}`);
    const reqPromise = fn({ sender: { id: 101 } }, payload);
    // A different renderer's cancel-all or targeted cancel must not abort sender 101's request.
    assert.equal(cancelCloudSyncRequest(undefined, 202).cancelled, 0);
    assert.equal(cancelCloudSyncRequest(payload.requestId, 202).cancelled, 0);
    // Originating renderer can cancel its own request.
    assert.equal(cancelCloudSyncRequest(undefined, 101).cancelled, 1);
    await assert.rejects(
      () => reqPromise,
      (err) => {
        assert.equal(err.code, "SYNC_CANCELLED");
        return true;
      }
    );
  }
});
