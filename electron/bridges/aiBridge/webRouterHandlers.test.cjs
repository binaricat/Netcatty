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
  });
  assert.deepEqual(result, { ok: true, results: [{ title: "A", url: "https://a.example", content: "a" }] });
  assert.equal(calls[0].cmd, "uvx");
  assert.deepEqual(calls[0].options.env, { PATH: "/bin" });
  assert.equal(calls[0].options.cwd, require("node:os").tmpdir());
  assert.ok(calls[0].options.timeout > 0);
});

test("runWebRouterSearch reports a missing uv and CLI failures", async () => {
  const missing = await runWebRouterSearch({
    query: "q", maxResults: 1, env: {},
    execFile: (_c, _a, _o, cb) => cb(Object.assign(new Error("spawn uvx ENOENT"), { code: "ENOENT" }), "", ""),
  });
  assert.equal(missing.ok, false);
  assert.match(missing.error, /needs uv/);
  const failed = await runWebRouterSearch({
    query: "q", maxResults: 1, env: {},
    execFile: (_c, _a, _o, cb) => cb(new Error("exit 1"), "", "all providers failed"),
  });
  assert.deepEqual(failed, { ok: false, error: "WebRouter search failed: all providers failed" });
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
  assert.deepEqual(await handler({ trusted: false }, { query: "q" }), { ok: false, error: "Unauthorized IPC sender" });
  assert.equal((await handler({ trusted: true }, { query: "   " })).ok, false);
  assert.equal((await handler({ trusted: true }, { query: "x".repeat(2001) })).ok, false);
  assert.equal(calls.length, 0);
  assert.deepEqual(await handler({ trusted: true }, { query: " q ", maxResults: 500 }), { ok: true, results: [] });
  assert.deepEqual(calls[0].options.env, { PATH: "/login/bin" });
  assert.equal(calls[0].args[calls[0].args.indexOf("-n") + 1], "20");
  assert.deepEqual(calls[0].args.slice(-2), ["--", "q"]);
});
