const assert = require("node:assert/strict");
const test = require("node:test");

const {
  isValidUtf8,
  hasThreeOrFourByteUtf8,
  detectEncodingFromList,
} = require("./filenameEncoding.cjs");
const { createFileOpsApi } = require("./fileOps.cjs");

// Exact UTF-8 bytes from issue report:
// DB照片生成工具 and 数据制作工具 under /geoway/release/gtdcy/tools
const UTF8_DB_PHOTO_TOOL = Buffer.from("4442e785a7e78987e7949fe68890e5b7a5e585b7", "hex");
const UTF8_DATA_MAKE_TOOL = Buffer.from("e695b0e68daee588b6e4bd9ce5b7a5e585b7", "hex");
// GB18030/GBK bytes for "中文" (0xd6 0xd0 0xce 0xc4) - invalid UTF-8
const GB18030_CHINESE_NAME = Buffer.from("d6d0cec4", "hex");
// GB18030 bytes for "毛.txt" (0xc3 0xab 0x2e 0x74 0x78 0x74) - ALSO valid 2-byte UTF-8 ("ë.txt")
const AMBIGUOUS_2BYTE_GB18030_NAME = Buffer.from("c3ab2e747874", "hex");

function createEncodingHarness() {
  const sftpEncodingState = new Map();
  const normalizeEncoding = (encoding) => {
    if (!encoding) return "auto";
    const normalized = String(encoding).toLowerCase();
    if (normalized === "utf8") return "utf-8";
    return normalized;
  };
  const resolveEncodingForRequest = (sftpId, requestedEncoding) => {
    const requested = normalizeEncoding(requestedEncoding);
    if (requested && requested !== "auto") {
      sftpEncodingState.set(sftpId, { requested, resolved: requested });
      return requested;
    }
    const existing = sftpEncodingState.get(sftpId);
    const resolved = existing?.resolved || "utf-8";
    sftpEncodingState.set(sftpId, { requested: "auto", resolved });
    return resolved;
  };
  const updateResolvedEncoding = (sftpId, requestedEncoding, resolvedEncoding) => {
    const requested = normalizeEncoding(requestedEncoding);
    const resolved = normalizeEncoding(resolvedEncoding);
    const finalResolved = resolved === "auto" ? "utf-8" : resolved;
    sftpEncodingState.set(sftpId, {
      requested: requested || "auto",
      resolved: finalResolved,
    });
    return finalResolved;
  };
  return {
    sftpEncodingState,
    normalizeEncoding,
    resolveEncodingForRequest,
    updateResolvedEncoding,
  };
}

test("detectEncodingFromList returns utf-8 for valid 3-byte UTF-8 Chinese names", () => {
  assert.equal(UTF8_DB_PHOTO_TOOL.toString("utf8"), "DB照片生成工具");
  assert.equal(UTF8_DATA_MAKE_TOOL.toString("utf8"), "数据制作工具");
  assert.equal(isValidUtf8(UTF8_DB_PHOTO_TOOL), true);
  assert.equal(hasThreeOrFourByteUtf8(UTF8_DB_PHOTO_TOOL), true);

  const detected = detectEncodingFromList([
    { filenameRaw: UTF8_DB_PHOTO_TOOL },
    { filenameRaw: UTF8_DATA_MAKE_TOOL },
  ]);
  assert.equal(detected, "utf-8");
});

test("detectEncodingFromList returns utf-8 for valid 4-byte UTF-8 names", () => {
  const emojiName = Buffer.from("😀.txt", "utf8");
  assert.equal(isValidUtf8(emojiName), true);
  assert.equal(hasThreeOrFourByteUtf8(emojiName), true);
  assert.equal(detectEncodingFromList([{ filenameRaw: emojiName }]), "utf-8");
});

test("detectEncodingFromList returns null for 2-byte-only UTF-8 that collides with GB18030 (毛.txt / ë.txt)", () => {
  assert.equal(isValidUtf8(AMBIGUOUS_2BYTE_GB18030_NAME), true);
  assert.equal(AMBIGUOUS_2BYTE_GB18030_NAME.toString("utf8"), "ë.txt");
  assert.equal(new TextDecoder("gb18030").decode(AMBIGUOUS_2BYTE_GB18030_NAME), "毛.txt");
  assert.equal(hasThreeOrFourByteUtf8(AMBIGUOUS_2BYTE_GB18030_NAME), false);

  assert.equal(
    detectEncodingFromList([{ filenameRaw: AMBIGUOUS_2BYTE_GB18030_NAME }]),
    null,
  );
  assert.equal(
    detectEncodingFromList([
      { filenameRaw: Buffer.from("README.md", "ascii") },
      { filenameRaw: AMBIGUOUS_2BYTE_GB18030_NAME },
      { filenameRaw: Buffer.from("bin", "ascii") },
    ]),
    null,
  );
});

test("detectEncodingFromList returns utf-8 for mixed ASCII and valid UTF-8 Chinese names", () => {
  const detected = detectEncodingFromList([
    { filenameRaw: Buffer.from("README.md", "ascii") },
    { filenameRaw: UTF8_DB_PHOTO_TOOL },
    { filenameRaw: Buffer.from("bin", "ascii") },
  ]);
  assert.equal(detected, "utf-8");
});

test("detectEncodingFromList returns null for all-ASCII listings", () => {
  const detected = detectEncodingFromList([
    { filenameRaw: Buffer.from("bin", "ascii") },
    { filenameRaw: Buffer.from("README.md", "ascii") },
    { filename: "notes.txt" },
  ]);
  assert.equal(detected, null);
});

test("detectEncodingFromList returns null for empty lists and missing names", () => {
  assert.equal(detectEncodingFromList([]), null);
  assert.equal(detectEncodingFromList(null), null);
  assert.equal(detectEncodingFromList(undefined), null);
  assert.equal(detectEncodingFromList([null, {}, { filename: "" }, { filenameRaw: Buffer.alloc(0) }]), null);
});

test("detectEncodingFromList returns gb18030 for invalid-UTF-8 GB18030 Chinese name", () => {
  assert.equal(isValidUtf8(GB18030_CHINESE_NAME), false);
  const detected = detectEncodingFromList([
    { filenameRaw: GB18030_CHINESE_NAME },
  ]);
  assert.equal(detected, "gb18030");
});

test("detectEncodingFromList prefers gb18030 when valid UTF-8 Chinese is mixed with invalid UTF-8", () => {
  assert.equal(
    detectEncodingFromList([
      { filenameRaw: UTF8_DB_PHOTO_TOOL },
      { filenameRaw: UTF8_DATA_MAKE_TOOL },
      { filenameRaw: GB18030_CHINESE_NAME },
    ]),
    "gb18030",
  );
  assert.equal(
    detectEncodingFromList([
      { filenameRaw: GB18030_CHINESE_NAME },
      { filenameRaw: UTF8_DB_PHOTO_TOOL },
    ]),
    "gb18030",
  );
});

test("listSftp (SFTP) demotes sticky gb18030 back to utf-8 on valid non-ASCII UTF-8 directory", async () => {
  const encoding = createEncodingHarness();
  encoding.updateResolvedEncoding("sftp-1", "auto", "gb18030");

  const decodeCalls = [];
  const channel = {
    readdir(_path, callback) {
      callback(null, [
        {
          filenameRaw: UTF8_DB_PHOTO_TOOL,
          attrs: { size: 4096, mtime: 1700000000, mode: 0o040755, isDirectory: () => true, isSymbolicLink: () => false },
        },
        {
          filenameRaw: UTF8_DATA_MAKE_TOOL,
          attrs: { size: 4096, mtime: 1700000000, mode: 0o040755, isDirectory: () => true, isSymbolicLink: () => false },
        },
      ]);
    },
  };

  const api = createFileOpsApi({
    sftpClients: new Map([["sftp-1", { sftp: channel }]]),
    path: require("node:path"),
    ...encoding,
    encodePath: (remotePath) => remotePath,
    requireSftpChannel: async () => channel,
    detectEncodingFromList,
    decodeName: (raw, enc) => {
      decodeCalls.push(enc);
      if (!raw) return "";
      return enc === "utf-8" ? Buffer.from(raw).toString("utf8") : `GB18030:${Buffer.from(raw).toString("hex")}`;
    },
    isAsciiString: () => true,
  });

  const entries = await api.listSftp(null, {
    sftpId: "sftp-1",
    path: "/geoway/release/gtdcy/tools",
    encoding: "auto",
  });

  assert.equal(encoding.sftpEncodingState.get("sftp-1")?.resolved, "utf-8");
  assert.deepEqual(entries.map((e) => e.name), ["DB照片生成工具", "数据制作工具"]);
  assert.ok(decodeCalls.every((enc) => enc === "utf-8"));
});

test("listSftp (SFTP) preserves sticky gb18030 on ASCII-only, empty, and 2-byte-only UTF-8/GB18030 directories", async () => {
  const encoding = createEncodingHarness();
  encoding.updateResolvedEncoding("sftp-1", "auto", "gb18030");

  let items = [
    {
      filenameRaw: Buffer.from("readme.txt", "ascii"),
      attrs: { size: 10, mtime: 1700000000, mode: 0o100644, isDirectory: () => false, isSymbolicLink: () => false },
    },
  ];
  const channel = {
    readdir(_path, callback) {
      callback(null, items);
    },
  };

  const api = createFileOpsApi({
    sftpClients: new Map([["sftp-1", { sftp: channel }]]),
    path: require("node:path"),
    ...encoding,
    encodePath: (remotePath) => remotePath,
    requireSftpChannel: async () => channel,
    detectEncodingFromList,
    decodeName: (raw, enc) => {
      if (!raw) return "";
      return enc === "gb18030"
        ? new TextDecoder("gb18030").decode(raw)
        : Buffer.from(raw).toString("utf8");
    },
    isAsciiString: () => true,
  });

  await api.listSftp(null, { sftpId: "sftp-1", path: "/ascii", encoding: "auto" });
  assert.equal(encoding.sftpEncodingState.get("sftp-1")?.resolved, "gb18030");

  items = [];
  await api.listSftp(null, { sftpId: "sftp-1", path: "/empty", encoding: "auto" });
  assert.equal(encoding.sftpEncodingState.get("sftp-1")?.resolved, "gb18030");

  // 毛.txt (c3 ab 2e 74 78 74) is valid 2-byte UTF-8 ("ë.txt") AND valid GB18030 ("毛.txt")
  items = [
    {
      filenameRaw: AMBIGUOUS_2BYTE_GB18030_NAME,
      attrs: { size: 10, mtime: 1700000000, mode: 0o100644, isDirectory: () => false, isSymbolicLink: () => false },
    },
  ];
  const gbEntries = await api.listSftp(null, { sftpId: "sftp-1", path: "/gb-subdir", encoding: "auto" });
  assert.equal(encoding.sftpEncodingState.get("sftp-1")?.resolved, "gb18030");
  assert.deepEqual(gbEntries.map((e) => e.name), ["毛.txt"]);
});

test("listSftp (SFTP) respects explicit gb18030 encoding even on valid non-ASCII UTF-8 listings", async () => {
  const encoding = createEncodingHarness();
  const channel = {
    readdir(_path, callback) {
      callback(null, [
        {
          filenameRaw: UTF8_DB_PHOTO_TOOL,
          attrs: { size: 4096, mtime: 1700000000, mode: 0o040755, isDirectory: () => true, isSymbolicLink: () => false },
        },
      ]);
    },
  };
  const decodeEncodings = [];
  const api = createFileOpsApi({
    sftpClients: new Map([["sftp-1", { sftp: channel }]]),
    path: require("node:path"),
    ...encoding,
    encodePath: (remotePath) => remotePath,
    requireSftpChannel: async () => channel,
    detectEncodingFromList,
    decodeName: (raw, enc) => {
      decodeEncodings.push(enc);
      return raw ? Buffer.from(raw).toString("utf8") : "";
    },
    isAsciiString: () => true,
  });

  await api.listSftp(null, {
    sftpId: "sftp-1",
    path: "/geoway/release/gtdcy/tools",
    encoding: "gb18030",
  });

  assert.equal(encoding.sftpEncodingState.get("sftp-1")?.resolved, "gb18030");
  assert.ok(decodeEncodings.every((enc) => enc === "gb18030"));
});

test("listSftp (SCP auto probe) demotes sticky gb18030 on 3-byte UTF-8 and preserves on ASCII-only and 2-byte-only UTF-8/GB18030", async () => {
  const encoding = createEncodingHarness();
  encoding.updateResolvedEncoding("scp-1", "auto", "gb18030");

  let probeStdout = "";
  const client = {
    __netcattyFileProtocol: "scp",
    __netcattyScpBackend: {
      list: async () => {
        throw new Error("should reuse probe listing");
      },
    },
    __netcattyScpTrackedExec: async () => ({ code: 0, stdout: probeStdout, stderr: "" }),
  };

  const api = createFileOpsApi({
    sftpClients: new Map([["scp-1", client]]),
    path: require("node:path"),
    ...encoding,
    detectEncodingFromList,
  });

  // ASCII-only probe must NOT demote sticky gb18030
  probeStdout = `f|-rw-r--r--|12|1700000000|${Buffer.from("readme.txt", "ascii").toString("base64")}|root\n`;
  await api.listSftp(null, { sftpId: "scp-1", path: "/ascii", encoding: "auto" });
  assert.equal(encoding.sftpEncodingState.get("scp-1")?.resolved, "gb18030");

  // 2-byte-only UTF-8 / GB18030 collision (毛.txt = c3 ab 2e 74 78 74) must NOT demote sticky gb18030
  probeStdout = `f|-rw-r--r--|12|1700000000|${AMBIGUOUS_2BYTE_GB18030_NAME.toString("base64")}|root\n`;
  const gbEntries = await api.listSftp(null, { sftpId: "scp-1", path: "/gb-subdir", encoding: "auto" });
  assert.equal(encoding.sftpEncodingState.get("scp-1")?.resolved, "gb18030");
  assert.equal(gbEntries.length, 1);
  let hasIconvLite = false;
  try {
    require.resolve("iconv-lite");
    hasIconvLite = true;
  } catch {
    hasIconvLite = false;
  }
  if (hasIconvLite) {
    assert.deepEqual(gbEntries.map((e) => e.name), ["毛.txt"]);
  }

  // Valid 3-byte UTF-8 Chinese probe MUST demote sticky gb18030 to utf-8
  probeStdout = [
    `d|drwxr-xr-x|4096|1700000000|${UTF8_DB_PHOTO_TOOL.toString("base64")}|root`,
    `d|drwxr-xr-x|4096|1700000000|${UTF8_DATA_MAKE_TOOL.toString("base64")}|root`,
  ].join("\n");
  const utf8Entries = await api.listSftp(null, {
    sftpId: "scp-1",
    path: "/geoway/release/gtdcy/tools",
    encoding: "auto",
  });
  assert.equal(encoding.sftpEncodingState.get("scp-1")?.resolved, "utf-8");
  assert.deepEqual(utf8Entries.map((e) => e.name), ["DB照片生成工具", "数据制作工具"]);

  // Invalid UTF-8 probe (even mixed with valid UTF-8 Chinese) promotes to gb18030
  probeStdout = [
    `d|drwxr-xr-x|4096|1700000000|${UTF8_DB_PHOTO_TOOL.toString("base64")}|root`,
    `f|-rw-r--r--|12|1700000000|${GB18030_CHINESE_NAME.toString("base64")}|root`,
  ].join("\n");
  await api.listSftp(null, { sftpId: "scp-1", path: "/legacy", encoding: "auto" });
  assert.equal(encoding.sftpEncodingState.get("scp-1")?.resolved, "gb18030");
});
