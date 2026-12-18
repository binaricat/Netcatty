const test = require("node:test");
const assert = require("node:assert/strict");
const {
  registerWebRouterHandlers,
  runWebRouterSearch,
  webRouterArgs,
  webRouterEnv,
  parseWebRouterOutput,
} = require("./webRouterHandlers.cjs");

function createIpc() {
  const handlers = new Map();
  return { handlers, handle: (channel, fn) => handlers.set(channel, fn) };
}

test("webRouterEnv passes no API keys to the WebRouter CLI", () => {
  const env = webRouterEnv({
    PATH: "/usr/bin",
    HOME: "/Users/u",
    HTTPS_PROXY: "https://proxy",
    OPENAI_API_KEY: "sk-test",
    TAVILY_API_KEY: "t",
    NIMBLE_API_KEY: "n",
  });
  assert.deepEqual(env, { PATH: "/usr/bin", HOME: "/Users/u", HTTPS_PROXY: "https://proxy" });
});

test("webRouterArgs pins the package, skips data APIs and ends options before the query", () => {
  const args = webRouterArgs("--help me", 3);
  assert.deepEqual(args.slice(0, 6), ["--python", ">=3.11", "--from", "webrouter>=0.19,<0.20", "webrouter", "search"]);
  assert.ok(args.includes("--no-data-apis"));
  assert.equal(args[args.indexOf("-n") + 1], "3");
  assert.deepEqual(args.slice(-2), ["--", "--help me"]);
});

test("parseWebRouterOutput keeps only http(s) links and prefers the description", () => {
  const stdout = JSON.stringify({
    results: [
      { title: "T", url: "https://example.com", description: "D", content: "C" },
      { title: "Relative", url: "/go/v1/x", description: "R" },
      { title: "No URL", description: "N" },
      { title: null, url: "https://example.org", description: "", content: "Body" },
    ],
  });
  assert.deepEqual(parseWebRouterOutput(stdout), [
    { title: "T", url: "https://example.com", content: "D" },
    { title: "", url: "https://example.org", content: "Body" },
  ]);
  assert.throws(() => parseWebRouterOutput(JSON.stringify({ error: "x" })), /Invalid WebRouter output/);
});

test("runWebRouterSearch runs uvx with the allowlisted env and maps results", async () => {
  const calls = [];
  const execFile = (cmd, args, options, cb) => {
    calls.push({ cmd, args, options });
    cb(null, JSON.stringify({ results: [{ title: "A", url: "https://a.example", description: "a" }] }), "");
  };
  const result = await runWebRouterSearch({
    query: "q",
    maxResults: 2,
    env: { PATH: "/bin", OPENAI_API_KEY: "sk-test" },
    execFile,
    getTempDir: () => "/netcatty-temp",
  });
  assert.deepEqual(result, { ok: true, results: [{ title: "A", url: "https://a.example", content: "a" }] });
  assert.equal(calls[0].cmd, "uvx");
  assert.deepEqual(calls[0].options.env, { PATH: "/bin" });
  assert.equal(calls[0].options.cwd, "/netcatty-temp");
  assert.ok(calls[0].options.timeout > 0);
});

test("runWebRouterSearch reports a missing uv and CLI failures", async () => {
  const missing = await runWebRouterSearch({
    query: "q", maxResults: 1, env: {},
    execFile: (_c, _a, _o, cb) => cb(Object.assign(new Error("spawn uvx ENOENT"), { code: "ENOENT" }), "", ""),
  });
  assert.equal(missing.ok, false);
  assert.match(missing.error, /needs uv/);
});

test("runWebRouterSearch never returns stderr, the error message or the query", async () => {
  const secretQuery = "private customer hostname db-7.internal";
  const run = (error, stdout = "", stderr = "") =>
    runWebRouterSearch({ query: secretQuery, maxResults: 1, env: {}, execFile: (_c, _a, _o, cb) => cb(error, stdout, stderr) });

  const failed = await run(new Error(`Command failed: uvx webrouter search -- ${secretQuery}`), "", `error: no results for ${secretQuery}`);
  assert.deepEqual(failed, { ok: false, error: "WebRouter search failed. Check that uv can download webrouter and that the network is reachable." });

  const timedOut = await run(Object.assign(new Error(`Command failed: ${secretQuery}`), { killed: true, signal: "SIGTERM" }));
  assert.deepEqual(timedOut, { ok: false, error: "WebRouter search timed out." });

  const invalid = await run(null, `not json ${secretQuery}`);
  assert.deepEqual(invalid, { ok: false, error: "WebRouter returned invalid output." });

  for (const result of [failed, timedOut, invalid]) assert.ok(!result.error.includes("db-7"));
});

function frameEvent(trusted, fromChildFrame = false) {
  const mainFrame = { name: "main" };
  return { trusted, sender: { mainFrame }, senderFrame: fromChildFrame ? { name: "child" } : mainFrame };
}

test("the IPC handler refuses a child frame of a trusted window", async () => {
  const ipcMain = createIpc();
  const calls = [];
  registerWebRouterHandlers({
    ipcMain,
    validateSender: (event) => event.trusted === true,
    getShellEnv: async () => ({ PATH: "/bin" }),
    execFile: (_c, _a, _o, cb) => {
      calls.push(1);
      cb(null, '{"results":[]}', "");
    },
  });
  const handler = ipcMain.handlers.get("netcatty:ai:webrouter:search");
  assert.deepEqual(await handler(frameEvent(true, true), { query: "q" }), { ok: false, error: "Unauthorized IPC sender" });
  assert.deepEqual(await handler({ trusted: true, sender: { mainFrame: {} } }, { query: "q" }), { ok: false, error: "Unauthorized IPC sender" });
  assert.equal(calls.length, 0);
  assert.deepEqual(await handler(frameEvent(true), { query: "q" }), { ok: true, results: [] });
});

test("the IPC handler checks the sender, validates input and uses the shell env", async () => {
  const ipcMain = createIpc();
  const calls = [];
  registerWebRouterHandlers({
    ipcMain,
    validateSender: (event) => event.trusted === true,
    getShellEnv: async () => ({ PATH: "/login/bin", ANTHROPIC_API_KEY: "x" }),
    execFile: (cmd, args, options, cb) => {
      calls.push({ args, options });
      cb(null, '{"results":[]}', "");
    },
  });
  const handler = ipcMain.handlers.get("netcatty:ai:webrouter:search");
  assert.deepEqual(await handler(frameEvent(false), { query: "q" }), { ok: false, error: "Unauthorized IPC sender" });
  assert.equal((await handler(frameEvent(true), { query: "   " })).ok, false);
  assert.equal((await handler(frameEvent(true), { query: "x".repeat(2001) })).ok, false);
  assert.equal(calls.length, 0);
  assert.deepEqual(await handler(frameEvent(true), { query: " q ", maxResults: 500 }), { ok: true, results: [] });
  assert.deepEqual(calls[0].options.env, { PATH: "/login/bin" });
  assert.equal(calls[0].args[calls[0].args.indexOf("-n") + 1], "20");
  assert.deepEqual(calls[0].args.slice(-2), ["--", "q"]);
});

test("runWebRouterSearch fails closed when Netcatty's temp directory is unavailable", async () => {
  let ran = false;
  const result = await runWebRouterSearch({
    query: "q", maxResults: 1, env: {},
    execFile: () => { ran = true; },
    getTempDir: () => { throw new Error("temp dir not owned by user /private/secret"); },
  });
  assert.equal(ran, false);
  assert.equal(result.ok, false);
  assert.doesNotMatch(result.error, /secret/);
});

test("webRouterEnv matches Windows variable names case-insensitively", () => {
  const env = webRouterEnv({
    SystemRoot: "C:\\Windows",
    Path: "C:\\Windows\\system32",
    LocalAppData: "C:\\Users\\u\\AppData\\Local",
    OpenAI_Api_Key: "sk-test",
  }, "win32");
  assert.deepEqual(env, {
    SYSTEMROOT: "C:\\Windows",
    PATH: "C:\\Windows\\system32",
    LOCALAPPDATA: "C:\\Users\\u\\AppData\\Local",
  });
});

test("webRouterEnv keeps the merged PATH from getShellEnv on Windows", () => {
  const env = webRouterEnv({ Path: "C:\\old", PATH: "C:\\merged", SystemRoot: "C:\\Windows" }, "win32");
  assert.equal(env.PATH, "C:\\merged");
  assert.equal(env.SYSTEMROOT, "C:\\Windows");
  assert.equal(Object.keys(env).filter((k) => k.toUpperCase() === "PATH").length, 1);
});
