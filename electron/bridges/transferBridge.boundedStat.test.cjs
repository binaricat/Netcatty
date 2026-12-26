"use strict";

/**
 * Regression tests for the bounded SFTP wrapper/raw stat helpers added to fix
 * the probabilistic SFTP UI freeze. After an SSH/SFTP channel dies silently,
 * ssh2 drops subsequent requests and the callback never fires — an unguarded
 * `client.stat()` then hangs forever, pinning the transfer IPC handler.
 */

const test = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const transferBridge = require("./transferBridge.cjs");

function createChannel({ readable = true } = {}) {
  const sftp = new EventEmitter();
  sftp.readable = readable;
  return sftp;
}

test("boundedClientStat rejects immediately when the channel is already ended", async () => {
  const sftp = createChannel({ readable: false });
  let statCalled = false;
  const client = {
    sftp,
    stat: () => {
      statCalled = true;
      return Promise.resolve({ size: 1 });
    },
  };

  await assert.rejects(
    transferBridge._boundedClientStatForTests(client, "/a"),
    (error) => error?.code === "ERR_SFTP_CHANNEL_CLOSED",
  );
  assert.equal(statCalled, false, "an already-ended channel must not issue a stat request");
});

test("boundedClientStat rejects when the channel closes during the stat", async () => {
  const sftp = createChannel();
  const client = {
    sftp,
    stat: () => new Promise(() => {}),
  };

  const pending = transferBridge._boundedClientStatForTests(client, "/a");
  sftp.emit("close");

  await assert.rejects(pending, /SFTP channel closed/);
  assert.equal(sftp.listenerCount("close"), 0);
  assert.equal(sftp.listenerCount("end"), 0);
  assert.equal(sftp.listenerCount("error"), 0);
});

test("boundedClientStat rejects with a timeout when the stat hangs", async () => {
  const sftp = createChannel();
  const client = {
    sftp,
    stat: () => new Promise(() => {}),
  };

  await assert.rejects(
    transferBridge._boundedClientStatForTests(client, "/a", { timeoutMs: 30 }),
    (error) => error?.code === "SFTP_REQUEST_TIMEOUT",
  );
  assert.equal(sftp.listenerCount("close"), 0);
  assert.equal(sftp.listenerCount("error"), 0);
});

test("boundedClientStat resolves the wrapper result and cleans up its watchers", async () => {
  const sftp = createChannel();
  const client = {
    sftp,
    stat: async () => ({ size: 123, mode: 0o644 }),
  };

  const result = await transferBridge._boundedClientStatForTests(client, "/a");
  assert.equal(result.size, 123);
  assert.equal(result.mode, 0o644);
  assert.equal(sftp.listenerCount("close"), 0);
  assert.equal(sftp.listenerCount("end"), 0);
  assert.equal(sftp.listenerCount("error"), 0);
});

test("boundedClientLstat rejects when the channel ends during the lstat", async () => {
  const sftp = createChannel();
  const client = {
    sftp,
    lstat: () => new Promise(() => {}),
  };

  const pending = transferBridge._boundedClientLstatForTests(client, "/a");
  sftp.emit("end");

  await assert.rejects(pending, /SFTP channel closed/);
  assert.equal(sftp.listenerCount("close"), 0);
  assert.equal(sftp.listenerCount("end"), 0);
  assert.equal(sftp.listenerCount("error"), 0);
});

test("runBoundedRawSftpCall rejects with a timeout when the raw callback never fires", async () => {
  const sftp = createChannel();
  sftp.setstat = (_path, _attrs, _callback) => {};

  await assert.rejects(
    transferBridge._runBoundedRawSftpCallForTests(sftp, (finish) => {
      sftp.setstat("/a", { size: 5 }, (err) => finish(err || null));
    }, { timeoutMs: 30 }),
    (error) => error?.code === "SFTP_REQUEST_TIMEOUT",
  );
  assert.equal(sftp.listenerCount("close"), 0);
});

test("runBoundedRawSftpCall rejects when the channel closes before the callback", async () => {
  const sftp = createChannel();
  sftp.setstat = (_path, _attrs, _callback) => {};

  const pending = transferBridge._runBoundedRawSftpCallForTests(sftp, (finish) => {
    sftp.setstat("/a", { size: 5 }, (err) => finish(err || null));
  });
  sftp.emit("close");

  await assert.rejects(pending, /SFTP channel closed/);
  assert.equal(sftp.listenerCount("close"), 0);
  assert.equal(sftp.listenerCount("end"), 0);
  assert.equal(sftp.listenerCount("error"), 0);
});

test("runBoundedRawSftpCall resolves when the raw callback succeeds", async () => {
  const sftp = createChannel();
  sftp.setstat = (_path, _attrs, callback) => queueMicrotask(() => callback(null));

  await transferBridge._runBoundedRawSftpCallForTests(sftp, (finish) => {
    sftp.setstat("/a", { size: 5 }, (err) => finish(err || null));
  });
  assert.equal(sftp.listenerCount("close"), 0);
});

test("concurrent stat and lstat share transport listeners and settle on disconnect", async () => {
  const SftpClient = require("ssh2-sftp-client");
  const client = new SftpClient();
  const transport = client.client;
  const channel = createChannel();
  channel._client = transport;
  client.sftp = channel;
  const events = ["error", "close", "end"];
  const counts = () => events.map(name => transport.listenerCount(name));
  const before = counts();
  const calls = [];
  channel.stat = () => calls.push("stat");
  channel.lstat = () => calls.push("lstat");
  const requests = Array.from({ length: 16 }, (_, index) => (
    index % 2 ? transferBridge._boundedClientStatForTests : transferBridge._boundedClientLstatForTests
  )(client, "/file", { timeoutMs: 500 }));
  const during = counts();
  transport.emit("close");
  const results = await Promise.allSettled(requests);
  assert.equal(calls.filter(name => name === "stat").length, 8);
  assert.equal(calls.filter(name => name === "lstat").length, 8);
  assert.deepEqual(during, before.map(n => n + 1));
  assert.deepEqual(counts(), before);
  for (const result of results) {
    assert.equal(result.status, "rejected");
    assert.equal(result.reason.code, "ERR_SFTP_CHANNEL_CLOSED");
  }
});
