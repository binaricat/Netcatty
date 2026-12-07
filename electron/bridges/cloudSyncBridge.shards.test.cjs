const test = require("node:test");
const assert = require("node:assert/strict");
const http = require("node:http");
const { URL } = require("node:url");

const {
  handleWebdavShardExists,
  handleWebdavPutShard,
  handleWebdavGetShard,
} = require("./cloudSyncBridge.cjs");

const VALID_HASH = "a".repeat(64);
const sampleShard = {
  meta: {
    version: 0,
    updatedAt: 1000,
    deviceId: "dev-1",
    deviceName: "Test",
    appVersion: "1.2.2",
    iv: "aaaaaaaaaaaaaaaaaaaaaa==",
    salt: "bbbbbbbbbbbbbbbbbbbbbb==",
    algorithm: "AES-256-GCM",
    kdf: "PBKDF2",
    kdfIterations: 100000,
  },
  payload: "encrypted-shard-body",
};

function startShardWebdavServer() {
  const files = new Map();
  const dirs = new Set(["/"]);

  const normalizePath = (reqUrl) => {
    const u = new URL(reqUrl, "http://127.0.0.1");
    let p = decodeURIComponent(u.pathname);
    if (!p.startsWith("/")) p = `/${p}`;
    if (p.length > 1 && p.endsWith("/")) p = p.slice(0, -1);
    return p;
  };

  const propfind = (path, isDir, length = 0) =>
    `<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>${path}</D:href>
    <D:propstat>
      <D:prop>
        <D:displayname>${path.split("/").pop()}</D:displayname>
        <D:getlastmodified>Sat, 10 May 2026 00:00:00 GMT</D:getlastmodified>
        ${isDir ? "<D:resourcetype><D:collection/></D:resourcetype>" : `<D:getcontentlength>${length}</D:getcontentlength><D:resourcetype/>`}
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>`;

  const server = http.createServer((req, res) => {
    const path = normalizePath(req.url || "/");
    const method = (req.method || "GET").toUpperCase();

    if (method === "PROPFIND") {
      if (dirs.has(path)) {
        res.writeHead(207, { "Content-Type": "application/xml; charset=utf-8" });
        res.end(propfind(path, true));
        return;
      }
      if (files.has(path)) {
        res.writeHead(207, { "Content-Type": "application/xml; charset=utf-8" });
        res.end(propfind(path, false, files.get(path).length));
        return;
      }
      res.writeHead(404);
      res.end("Not Found");
      return;
    }

    if (method === "MKCOL") {
      dirs.add(path);
      res.writeHead(201);
      res.end("Created");
      return;
    }

    if (method === "PUT") {
      const chunks = [];
      req.on("data", (c) => chunks.push(c));
      req.on("end", () => {
        files.set(path, Buffer.concat(chunks));
        res.writeHead(201);
        res.end("Created");
      });
      return;
    }

    if (method === "GET") {
      if (!files.has(path)) {
        res.writeHead(404);
        res.end("Not Found");
        return;
      }
      const body = files.get(path);
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(body);
      return;
    }

    res.writeHead(405);
    res.end();
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({
        endpoint: `http://127.0.0.1:${port}`,
        files,
        dirs,
        close: () => new Promise((done) => server.close(done)),
      });
    });
  });
}

test("WebDAV shard exists/put/get roundtrips under /ai-shards/<sha256>.json and rejects invalid hashes", async () => {
  const srv = await startShardWebdavServer();
  const config = { endpoint: srv.endpoint, authType: "basic", username: "u", password: "p" };
  try {
    assert.deepEqual(await handleWebdavShardExists(config, VALID_HASH), { exists: false });
    assert.deepEqual(await handleWebdavGetShard(config, VALID_HASH), { syncedFile: null });

    await handleWebdavPutShard(config, VALID_HASH, sampleShard);
    assert.equal(srv.dirs.has("/ai-shards"), true);
    assert.deepEqual(await handleWebdavShardExists(config, VALID_HASH), { exists: true });

    const fetched = await handleWebdavGetShard(config, VALID_HASH);
    assert.deepEqual(fetched.syncedFile, sampleShard);

    await assert.rejects(
      () => handleWebdavPutShard(config, "../escape", sampleShard),
      /Invalid shard hash/i
    );
  } finally {
    await srv.close();
  }
});
