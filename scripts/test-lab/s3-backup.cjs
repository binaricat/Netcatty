// Exercise the reference Electron entry points with a temporary loopback object store.
const assert = require("node:assert/strict");
const http = require("node:http");
const path = require("node:path");
const reference = path.resolve(process.argv[2] || path.join(__dirname, "../../../netcatty"));
const { registerHandlers } = require(path.join(reference, "electron/bridges/cloudSyncBridge.cjs"));
const handlers = new Map();
registerHandlers({ handle: (name, handler) => handlers.set(name, handler) });
const expectedPath = "/gateway/netcatty-bucket/%E5%90%8C%E6%AD%A5%20A/%23%3F%25/netcatty-vault.json";

async function run() {
  let stored, forcedStatus, otherRequests = 0;
  const visited = [];
  const other = http.createServer((req, res) => { otherRequests++; res.end(); });
  await new Promise(resolve => other.listen(0, "127.0.0.1", resolve));
  const server = http.createServer(async (req, res) => {
    assert.equal(req.url.split("?")[0], expectedPath);
    assert.equal(req.headers["x-amz-security-token"], "fixture-session-token");
    assert.match(req.headers.authorization, /SignedHeaders=[^,]*x-amz-security-token/);
    visited.push(req.method);
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    if (forcedStatus) {
      if (forcedStatus === 307) res.setHeader("Location", "http://127.0.0.1:" + other.address().port + "/elsewhere");
      res.statusCode = forcedStatus;
    } else if (req.method === "PUT") stored = Buffer.concat(chunks);
    else if (req.method === "DELETE") stored = undefined;
    else if (!stored) res.statusCode = 404;
    res.end(req.method === "GET" ? stored : undefined);
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  try {
    const config = {endpoint: "http://127.0.0.1:" + server.address().port + "/gateway",
      bucket: "netcatty-bucket", region:"local", accessKeyId: "fixture-id", secretAccessKey:" fixture secret ",
      prefix:" /同步 A/#?%/ ", sessionToken:"fixture-session-token", forcePathStyle:true};
    const call = (name, data) => handlers.get("netcatty:cloudSync:s3:" + name)(null, {config,...data});
    const file = {data:"fixture-ciphertext"};
    assert.equal((await call("initialize")).resourceId, "同步 A/#?%/netcatty-vault.json");
    await call("upload",{syncedFile:file});
    await call("initialize");
    assert.deepEqual((await call("download")).syncedFile, file);
    await call("delete");
    assert.equal((await call("download")).syncedFile, null);
    forcedStatus = 403;
    await assert.rejects(call("initialize"), /access denied/i);
    forcedStatus = 307;
    await assert.rejects(call("initialize"));
    assert.equal(otherRequests, 0);
    assert.deepEqual(visited, ["HEAD","PUT","HEAD","GET","DELETE","GET","HEAD","HEAD"]);
    console.log("Verified eight original requests, nested object path, temporary credentials, missing file, denied access and redirect.");
  } finally {
    for (const service of [server, other]) {
      service.closeAllConnections();
      await new Promise(resolve => service.close(resolve));
    }
  }
}
run().catch(error => {console.error(error);process.exitCode = 1;});
