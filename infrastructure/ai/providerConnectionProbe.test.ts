import assert from "node:assert/strict";
import test from "node:test";
import {
  buildOllamaShowUrl,
  buildProviderProbeUrl,
  classifyProviderProbeResponse,
  extractModelsFromPayload,
  extractProbeErrorDetail,
  probeProviderConnection,
  resolveProviderProbeEndpoint,
  validateProviderProbeInputs,
} from "./providerConnectionProbe";

test("resolveProviderProbeEndpoint follows style conventions including Google /models", () => {
  assert.equal(resolveProviderProbeEndpoint("openai"), "/models");
  assert.equal(resolveProviderProbeEndpoint("anthropic"), "/v1/models");
  assert.equal(resolveProviderProbeEndpoint("google"), "/models");
  assert.equal(resolveProviderProbeEndpoint("openai", "/custom"), "/models");
  assert.equal(resolveProviderProbeEndpoint("google", "/custom/list"), "/models");
});

test("buildProviderProbeUrl joins base URL and endpoint without duplicate slashes", () => {
  assert.equal(
    buildProviderProbeUrl("https://api.deepseek.com/v1/", "/models"),
    "https://api.deepseek.com/v1/models",
  );
  assert.equal(
    buildProviderProbeUrl("https://api.anthropic.com", "/v1/models"),
    "https://api.anthropic.com/v1/models",
  );
});

test("buildProviderProbeUrl avoids double /v1 for AI SDK style Anthropic bases", () => {
  // Reporter case: Base URL already includes /v1 (chat works) but probe used to
  // request GET …/v1/v1/models.
  assert.equal(
    buildProviderProbeUrl("https://gateway.example/v1", "/v1/models"),
    "https://gateway.example/v1/models",
  );
  assert.equal(
    buildProviderProbeUrl("https://gateway.example/v1/", "/v1/models"),
    "https://gateway.example/v1/models",
  );
  assert.equal(
    buildProviderProbeUrl("https://gateway.example/", "/v1/models"),
    "https://gateway.example/v1/models",
  );
});

test("validateProviderProbeInputs requires base URL and API key except for ollama", () => {
  assert.deepEqual(
    validateProviderProbeInputs({ baseURL: "", apiKey: "sk", providerId: "openai" }),
    { ok: false, reason: "missing_base_url" },
  );
  assert.deepEqual(
    validateProviderProbeInputs({ baseURL: "https://api.openai.com/v1", apiKey: "", providerId: "openai" }),
    { ok: false, reason: "missing_api_key" },
  );
  assert.deepEqual(
    validateProviderProbeInputs({ baseURL: "http://localhost:11434/v1", apiKey: "", providerId: "ollama" }),
    { ok: true },
  );
});

test("classifyProviderProbeResponse marks auth, permission, server, and transport failures as error", () => {
  assert.equal(
    classifyProviderProbeResponse({ ok: false, status: 401, latencyMs: 120, error: "Unauthorized" }).health,
    "error",
  );
  assert.equal(
    classifyProviderProbeResponse({ ok: false, status: 403, latencyMs: 90 }).health,
    "error",
  );
  assert.equal(
    classifyProviderProbeResponse({ ok: false, status: 502, latencyMs: 200 }).health,
    "error",
  );
  assert.equal(
    classifyProviderProbeResponse({ ok: false, status: 0, latencyMs: 30, error: "Request timeout" }).health,
    "error",
  );
});

test("classifyProviderProbeResponse downgrades HTTP 404 models-list probe to warn", () => {
  const result = classifyProviderProbeResponse({
    ok: false,
    status: 404,
    latencyMs: 95,
    data: "404 page not found",
  });
  assert.equal(result.health, "warn");
  assert.equal(result.statusCode, 404);
  assert.equal(result.latencyMs, 95);
  assert.ok(result.error && result.error.includes("404"));
});

test("classifyProviderProbeResponse marks 2xx with models payload as ok", () => {
  const result = classifyProviderProbeResponse({
    ok: true,
    status: 200,
    latencyMs: 180,
    data: JSON.stringify({ data: [{ id: "deepseek-chat" }] }),
  });
  assert.equal(result.health, "ok");
  assert.equal(result.latencyMs, 180);
  assert.equal(result.statusCode, 200);
  assert.equal(result.modelCount, 1);
});

test("classifyProviderProbeResponse marks slow or empty success as warn", () => {
  assert.equal(
    classifyProviderProbeResponse({
      ok: true,
      status: 200,
      latencyMs: 4500,
      data: JSON.stringify({ data: [{ id: "m" }] }),
      slowThresholdMs: 3000,
    }).health,
    "warn",
  );
  assert.equal(
    classifyProviderProbeResponse({
      ok: true,
      status: 200,
      latencyMs: 100,
      data: JSON.stringify({ data: [] }),
    }).health,
    "warn",
  );
});

test("classifyProviderProbeResponse accepts Google ListModels name-only entries", () => {
  const result = classifyProviderProbeResponse({
    ok: true,
    status: 200,
    latencyMs: 220,
    data: JSON.stringify({ models: [{ name: "models/gemini-2.0-flash" }] }),
  });
  assert.equal(result.health, "ok");
  assert.equal(result.modelCount, 1);
});

test("probeProviderConnection orchestrates allowlist, headers, fetch, and classification", async () => {
  const calls: Array<{
    url: string;
    method?: string;
    headers?: Record<string, string>;
    skipTLSVerify?: boolean;
  }> = [];
  const allowlist: string[] = [];
  let clock = 1_000;
  const run = await probeProviderConnection({
    bridge: {
      aiAllowlistAddHost: async (baseURL) => {
        allowlist.push(baseURL);
        return { ok: true };
      },
      aiFetch: async (url, method, headers, _body, _providerId, _skipHostCheck, _followRedirects, skipTLSVerify) => {
        calls.push({ url, method, headers, skipTLSVerify });
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ data: [{ id: "deepseek-chat" }] }),
        };
      },
    },
    baseURL: "https://api.deepseek.com/v1/",
    apiKey: "sk-test",
    providerId: "openai",
    style: "openai",
    skipTLSVerify: true,
    now: () => {
      clock += 150;
      return clock;
    },
  });

  assert.deepEqual(allowlist, ["https://api.deepseek.com/v1/"]);
  assert.equal(calls.length, 1);
  assert.equal(calls[0]?.url, "https://api.deepseek.com/v1/models");
  assert.equal(calls[0]?.method, "GET");
  assert.equal(calls[0]?.skipTLSVerify, true);
  assert.deepEqual(calls[0]?.headers, { Authorization: "Bearer sk-test" });
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe success");
  assert.equal(run.classification.health, "ok");
  assert.equal(run.classification.latencyMs, 150);
  assert.equal(run.classification.modelCount, 1);
});

test("probeProviderConnection returns typed failures before fetch", async () => {
  assert.deepEqual(
    await probeProviderConnection({
      bridge: { aiFetch: async () => ({ ok: true, status: 200, data: "{}" }) },
      baseURL: "",
      apiKey: "sk",
      providerId: "openai",
      style: "openai",
    }),
    { ok: false, reason: "missing_base_url" },
  );
  assert.deepEqual(
    await probeProviderConnection({
      bridge: undefined,
      baseURL: "https://api.openai.com/v1",
      apiKey: "sk",
      providerId: "openai",
      style: "openai",
    }),
    { ok: false, reason: "unavailable" },
  );
});

test("probeProviderConnection does not double /v1 for Anthropic AI SDK style bases", async () => {
  const calls: Array<{ url: string; headers?: Record<string, string> }> = [];
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, _method, headers) => {
        calls.push({ url, headers });
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ data: [{ id: "claude-sonnet" }] }),
        };
      },
    },
    baseURL: "https://gateway.example/v1",
    apiKey: "sk-test",
    providerId: "custom",
    style: "anthropic",
  });
  assert.deepEqual(calls, [
    {
      url: "https://gateway.example/v1/models",
      headers: {
        "x-api-key": "sk-test",
        Authorization: "Bearer sk-test",
        "anthropic-version": "2023-06-01",
      },
    },
  ]);
  assert.equal(run.ok, true);
});

test("probeProviderConnection keeps official Anthropic free of Bearer while custom gateways get Bearer and 404 warns", async () => {
  const calls: Array<{ url: string; headers?: Record<string, string> }> = [];

  const official = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, _method, headers) => {
        calls.push({ url, headers });
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ data: [{ id: "claude-sonnet-4-5" }] }),
        };
      },
    },
    baseURL: "https://api.anthropic.com",
    apiKey: "sk-ant-test",
    providerId: "anthropic",
    style: "anthropic",
  });
  assert.equal(official.ok, true);
  assert.deepEqual(calls[0], {
    url: "https://api.anthropic.com/v1/models",
    headers: {
      "x-api-key": "sk-ant-test",
      "anthropic-version": "2023-06-01",
    },
  });

  const agentPlanOpenAI = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, _method, headers) => {
        calls.push({ url, headers });
        return { ok: false, status: 404, data: "404 page not found" };
      },
    },
    baseURL: "https://ark.cn-beijing.volces.com/api/plan/v3",
    apiKey: "ark-key",
    providerId: "custom",
    style: "openai",
  });
  assert.equal(agentPlanOpenAI.ok, true);
  if (!agentPlanOpenAI.ok) throw new Error("expected probe result");
  assert.equal(agentPlanOpenAI.classification.health, "warn");
  assert.equal(agentPlanOpenAI.classification.statusCode, 404);
  assert.deepEqual(calls[1], {
    url: "https://ark.cn-beijing.volces.com/api/plan/v3/models",
    headers: { Authorization: "Bearer ark-key" },
  });

  const agentPlanAnthropic = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, _method, headers) => {
        calls.push({ url, headers });
        return { ok: false, status: 404, data: "404 page not found" };
      },
    },
    baseURL: "https://ark.cn-beijing.volces.com/api/plan",
    apiKey: "ark-key",
    providerId: "custom",
    style: "anthropic",
  });
  assert.equal(agentPlanAnthropic.ok, true);
  if (!agentPlanAnthropic.ok) throw new Error("expected probe result");
  assert.equal(agentPlanAnthropic.classification.health, "warn");
  assert.equal(agentPlanAnthropic.classification.statusCode, 404);
  assert.deepEqual(calls[2], {
    url: "https://ark.cn-beijing.volces.com/api/plan/v1/models",
    headers: {
      "x-api-key": "ark-key",
      Authorization: "Bearer ark-key",
      "anthropic-version": "2023-06-01",
    },
  });
});

test("buildOllamaShowUrl normalizes /v1, /api, bare hosts, cloud, and proxied bases", () => {
  assert.equal(buildOllamaShowUrl("http://localhost:11434/v1"), "http://localhost:11434/api/show");
  assert.equal(buildOllamaShowUrl("http://localhost:11434/v1/"), "http://localhost:11434/api/show");
  assert.equal(buildOllamaShowUrl("http://localhost:11434"), "http://localhost:11434/api/show");
  assert.equal(buildOllamaShowUrl("http://localhost:11434/api"), "http://localhost:11434/api/show");
  assert.equal(buildOllamaShowUrl("https://ollama.com"), "https://ollama.com/api/show");
  assert.equal(buildOllamaShowUrl("https://ollama.com/v1"), "https://ollama.com/api/show");
  assert.equal(buildOllamaShowUrl("https://proxy.example/ollama/v1"), "https://proxy.example/ollama/api/show");
});

test("extractModelsFromPayload prefers id over display name and supports Google/Ollama name lists", () => {
  assert.deepEqual(
    extractModelsFromPayload(JSON.stringify({
      data: [
        { id: "openai/gpt-4o", name: "OpenAI: GPT-4o" },
        { id: "deepseek-chat" },
      ],
    })),
    ["openai/gpt-4o", "deepseek-chat"],
  );
  assert.deepEqual(
    extractModelsFromPayload(JSON.stringify({
      models: [{ name: "models/gemini-2.0-flash", displayName: "Gemini 2.0 Flash" }],
    })),
    ["models/gemini-2.0-flash"],
  );
  assert.equal(extractModelsFromPayload("not-json"), undefined);
  assert.equal(extractModelsFromPayload(JSON.stringify({ ok: true })), undefined);
});

test("extractProbeErrorDetail extracts clean provider messages, ignores HTML, and truncates long text", () => {
  assert.equal(
    extractProbeErrorDetail(
      JSON.stringify({ error: { message: "The model `gpt-bad` does not exist", code: "model_not_found" } }),
      404,
    ),
    "The model `gpt-bad` does not exist",
  );
  assert.equal(
    extractProbeErrorDetail(
      JSON.stringify({ type: "error", error: { type: "not_found_error", message: "model: claude-bad" } }),
      404,
    ),
    "model: claude-bad",
  );
  assert.equal(
    extractProbeErrorDetail(JSON.stringify({ error: "model 'llama99' not found" }), 404),
    "model 'llama99' not found",
  );
  assert.equal(
    extractProbeErrorDetail(JSON.stringify({ detail: "Invalid model id" }), 400),
    "Invalid model id",
  );
  assert.equal(
    extractProbeErrorDetail("<!DOCTYPE html><html><body>502 Bad Gateway</body></html>", 502),
    "HTTP 502",
  );
  const longMessage = "x".repeat(300);
  const truncated = extractProbeErrorDetail(JSON.stringify({ error: { message: longMessage } }), 400);
  assert.ok(truncated.length <= 160);
  assert.ok(truncated.endsWith("..."));
});

test("probeProviderConnection returns ok with 1 GET call when modelId is in /models catalog", async () => {
  const calls: Array<{ url: string; method?: string }> = [];
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method) => {
        calls.push({ url, method });
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ data: [{ id: "gpt-4o" }, { id: "gpt-4o-mini" }] }),
        };
      },
    },
    baseURL: "https://api.openai.com/v1",
    apiKey: "sk-test",
    providerId: "openai",
    style: "openai",
    modelId: "gpt-4o",
  });

  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0], { url: "https://api.openai.com/v1/models", method: "GET" });
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe result");
  assert.equal(run.classification.health, "ok");
  assert.equal(run.classification.modelCount, 2);
  assert.equal(run.classification.modelVerified, true);
});

test("probeProviderConnection fails when modelId is missing from /models and rejected by provider", async () => {
  const calls: Array<{ url: string; method?: string; headers?: Record<string, string>; body?: string }> = [];
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, headers, body) => {
        calls.push({ url, method, headers, body });
        if (method === "GET") {
          return {
            ok: true,
            status: 200,
            data: JSON.stringify({ data: [{ id: "gpt-4o" }] }),
          };
        }
        return {
          ok: false,
          status: 404,
          data: JSON.stringify({
            error: {
              message: "The model `gpt-4o-wrong` does not exist or you do not have access to it.",
              code: "model_not_found",
            },
          }),
        };
      },
    },
    baseURL: "https://api.openai.com/v1",
    apiKey: "sk-test",
    providerId: "openai",
    style: "openai",
    modelId: "gpt-4o-wrong",
  });

  assert.equal(calls.length, 2);
  assert.equal(calls[0]?.method, "GET");
  assert.equal(calls[1]?.url, "https://api.openai.com/v1/chat/completions");
  assert.equal(calls[1]?.method, "POST");
  assert.equal(calls[1]?.headers?.["Content-Type"], "application/json");
  assert.deepEqual(JSON.parse(calls[1]?.body ?? "{}"), {
    model: "gpt-4o-wrong",
    messages: [{ role: "user", content: "hi" }],
    max_tokens: 1,
  });
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe result");
  assert.equal(run.classification.health, "error");
  assert.equal(run.classification.statusCode, 404);
  assert.match(run.classification.error ?? "", /gpt-4o-wrong/);
});

test("probeProviderConnection succeeds when valid alias modelId is omitted from /models or /models returns 404", async () => {
  const aliasCalls: string[] = [];
  const aliasRun = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method) => {
        aliasCalls.push(`${method} ${url}`);
        if (method === "GET") {
          return { ok: true, status: 200, data: JSON.stringify({ data: [{ id: "gpt-4o" }] }) };
        }
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ choices: [{ message: { role: "assistant", content: "hi" } }] }),
        };
      },
    },
    baseURL: "https://proxy.example/v1",
    apiKey: "sk-proxy",
    providerId: "custom",
    style: "openai",
    modelId: "team-alias-gpt",
  });

  assert.deepEqual(aliasCalls, [
    "GET https://proxy.example/v1/models",
    "POST https://proxy.example/v1/chat/completions",
  ]);
  assert.equal(aliasRun.ok, true);
  if (!aliasRun.ok) throw new Error("expected probe result");
  assert.equal(aliasRun.classification.health, "ok");
  assert.equal(aliasRun.classification.modelVerified, true);

  // Gateway without /models route (404) upgrades to ok when configured model works.
  const noModelsCalls: string[] = [];
  const noModelsRun = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method) => {
        noModelsCalls.push(`${method} ${url}`);
        if (method === "GET") {
          return { ok: false, status: 404, data: "404 page not found" };
        }
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ choices: [{ message: { role: "assistant", content: "ok" } }] }),
        };
      },
    },
    baseURL: "https://ark.cn-beijing.volces.com/api/plan/v3",
    apiKey: "ark-key",
    providerId: "custom",
    style: "openai",
    modelId: "doubao-pro",
  });

  assert.deepEqual(noModelsCalls, [
    "GET https://ark.cn-beijing.volces.com/api/plan/v3/models",
    "POST https://ark.cn-beijing.volces.com/api/plan/v3/chat/completions",
  ]);
  assert.equal(noModelsRun.ok, true);
  if (!noModelsRun.ok) throw new Error("expected probe result");
  assert.equal(noModelsRun.classification.health, "ok");
  assert.equal(noModelsRun.classification.modelVerified, true);
});

test("probeProviderConnection retries OpenAI chat probe with max_completion_tokens when max_tokens is rejected", async () => {
  const bodies: Array<Record<string, unknown>> = [];
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async (_url, method, _headers, body) => {
        if (method === "GET") {
          return { ok: true, status: 200, data: JSON.stringify({ data: [{ id: "gpt-4o" }] }) };
        }
        const parsed = JSON.parse(body ?? "{}") as Record<string, unknown>;
        bodies.push(parsed);
        if ("max_tokens" in parsed) {
          return {
            ok: false,
            status: 400,
            data: JSON.stringify({
              error: {
                message: "Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.",
                type: "invalid_request_error",
              },
            }),
          };
        }
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ choices: [{ message: { role: "assistant", content: "" } }] }),
        };
      },
    },
    baseURL: "https://api.openai.com/v1",
    apiKey: "sk-test",
    providerId: "openai",
    style: "openai",
    modelId: "o3-mini",
  });

  assert.equal(bodies.length, 2);
  assert.equal(bodies[0]?.max_tokens, 1);
  assert.equal(bodies[1]?.max_completion_tokens, 16);
  assert.equal("max_tokens" in (bodies[1] ?? {}), false);
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe result");
  assert.equal(run.classification.health, "ok");
  assert.equal(run.classification.modelVerified, true);
});

test("probeProviderConnection probes OpenAI /responses when openaiApi is responses and accepts error: null", async () => {
  const calls: Array<{ url: string; method?: string; body?: string }> = [];
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, _headers, body) => {
        calls.push({ url, method, body });
        if (method === "GET") {
          return { ok: false, status: 404, data: "Not Found" };
        }
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ id: "resp_1", status: "completed", error: null }),
        };
      },
    },
    baseURL: "https://relay.example/v1",
    apiKey: "sk-test",
    providerId: "custom",
    style: "openai",
    openaiApi: "responses",
    modelId: "gpt-5",
  });

  assert.equal(calls.length, 2);
  assert.equal(calls[1]?.url, "https://relay.example/v1/responses");
  assert.deepEqual(JSON.parse(calls[1]?.body ?? "{}"), {
    model: "gpt-5",
    input: "hi",
    max_output_tokens: 16,
  });
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe result");
  assert.equal(run.classification.health, "ok");
  assert.equal(run.classification.modelVerified, true);
});

test("probeProviderConnection normalizes Google models/<id> in catalog and uses GET /models/{id} for Step 2", async () => {
  const hitCalls: string[] = [];
  const hit = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method) => {
        hitCalls.push(`${method} ${url}`);
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ models: [{ name: "models/gemini-2.0-flash" }] }),
        };
      },
    },
    baseURL: "https://generativelanguage.googleapis.com/v1beta",
    apiKey: "AIza-test",
    providerId: "google",
    style: "google",
    modelId: "gemini-2.0-flash",
  });
  assert.deepEqual(hitCalls, ["GET https://generativelanguage.googleapis.com/v1beta/models"]);
  assert.equal(hit.ok, true);
  if (!hit.ok) throw new Error("expected probe result");
  assert.equal(hit.classification.health, "ok");

  const missCalls: Array<{ url: string; method?: string; headers?: Record<string, string> }> = [];
  const miss = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, headers) => {
        missCalls.push({ url, method, headers });
        if (url.endsWith("/models")) {
          return {
            ok: true,
            status: 200,
            data: JSON.stringify({ models: [{ name: "models/gemini-2.0-flash" }] }),
          };
        }
        return {
          ok: false,
          status: 404,
          data: JSON.stringify({
            error: {
              code: 404,
              message: "models/gemini-does-not-exist is not found for API version v1beta.",
              status: "NOT_FOUND",
            },
          }),
        };
      },
    },
    baseURL: "https://generativelanguage.googleapis.com/v1beta",
    apiKey: "AIza-test",
    providerId: "google",
    style: "google",
    modelId: "models/gemini-does-not-exist",
  });
  assert.equal(missCalls.length, 2);
  assert.deepEqual(missCalls[1], {
    url: "https://generativelanguage.googleapis.com/v1beta/models/gemini-does-not-exist",
    method: "GET",
    headers: { "x-goog-api-key": "AIza-test" },
  });
  assert.equal(miss.ok, true);
  if (!miss.ok) throw new Error("expected probe result");
  assert.equal(miss.classification.health, "error");
  assert.match(miss.classification.error ?? "", /gemini-does-not-exist/);
});

test("probeProviderConnection verifies Ollama models via zero-token POST /api/show for /v1 and bare host", async () => {
  const v1Calls: Array<{ url: string; method?: string; body?: string }> = [];
  const validAlias = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, _headers, body) => {
        v1Calls.push({ url, method, body });
        if (method === "GET") {
          return { ok: true, status: 200, data: JSON.stringify({ data: [{ id: "llama3.2:latest" }] }) };
        }
        return { ok: true, status: 200, data: JSON.stringify({ modelfile: "FROM llama3.2" }) };
      },
    },
    baseURL: "http://localhost:11434/v1",
    apiKey: "",
    providerId: "ollama",
    style: "openai",
    modelId: "llama3.2",
  });
  assert.deepEqual(v1Calls, [
    { url: "http://localhost:11434/v1/models", method: "GET", body: undefined },
    { url: "http://localhost:11434/api/show", method: "POST", body: JSON.stringify({ name: "llama3.2" }) },
  ]);
  assert.equal(validAlias.ok, true);
  if (!validAlias.ok) throw new Error("expected probe result");
  assert.equal(validAlias.classification.health, "ok");
  assert.equal(validAlias.classification.modelVerified, true);

  const bareCalls: Array<{ url: string; method?: string; body?: string }> = [];
  const missingModel = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, _headers, body) => {
        bareCalls.push({ url, method, body });
        if (method === "GET") {
          return { ok: false, status: 404, data: "404 page not found" };
        }
        return {
          ok: false,
          status: 404,
          data: JSON.stringify({ error: "model 'llama99' not found" }),
        };
      },
    },
    baseURL: "http://localhost:11434",
    apiKey: "",
    providerId: "ollama",
    style: "openai",
    modelId: "llama99",
  });
  assert.deepEqual(bareCalls, [
    { url: "http://localhost:11434/models", method: "GET", body: undefined },
    { url: "http://localhost:11434/api/show", method: "POST", body: JSON.stringify({ name: "llama99" }) },
  ]);
  assert.equal(missingModel.ok, true);
  if (!missingModel.ok) throw new Error("expected probe result");
  assert.equal(missingModel.classification.health, "error");
  assert.equal(missingModel.classification.error, "model 'llama99' not found");

  // Proxy that only exposes /v1/* without Ollama's native /api/show route falls back to /chat/completions.
  const proxyCalls: string[] = [];
  const proxyOk = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method) => {
        proxyCalls.push(`${method} ${url}`);
        if (url.endsWith("/models")) {
          return { ok: true, status: 200, data: JSON.stringify({ data: [] }) };
        }
        if (url.endsWith("/api/show")) {
          return { ok: false, status: 404, data: "404 page not found" };
        }
        return { ok: true, status: 200, data: JSON.stringify({ choices: [{ message: { content: "hi" } }] }) };
      },
    },
    baseURL: "https://proxy.example/ollama/v1",
    apiKey: "tok",
    providerId: "ollama",
    style: "openai",
    modelId: "llama3.2",
  });
  assert.deepEqual(proxyCalls, [
    "GET https://proxy.example/ollama/v1/models",
    "POST https://proxy.example/ollama/api/show",
    "POST https://proxy.example/ollama/v1/chat/completions",
  ]);
  assert.equal(proxyOk.ok, true);
  if (!proxyOk.ok) throw new Error("expected probe result");
  assert.equal(proxyOk.classification.health, "ok");
});

test("probeProviderConnection probes Anthropic /messages with proper URL normalization and headers", async () => {
  const officialCalls: Array<{ url: string; method?: string; headers?: Record<string, string>; body?: string }> = [];
  const officialErr = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, headers, body) => {
        officialCalls.push({ url, method, headers, body });
        if (method === "GET") {
          return { ok: true, status: 200, data: JSON.stringify({ data: [{ id: "claude-sonnet-4-5" }] }) };
        }
        return {
          ok: false,
          status: 404,
          data: JSON.stringify({ type: "error", error: { type: "not_found_error", message: "model: claude-bad" } }),
        };
      },
    },
    baseURL: "https://api.anthropic.com",
    apiKey: "sk-ant-test",
    providerId: "anthropic",
    style: "anthropic",
    modelId: "claude-bad",
  });
  assert.equal(officialCalls.length, 2);
  assert.deepEqual(officialCalls[1], {
    url: "https://api.anthropic.com/v1/messages",
    method: "POST",
    headers: {
      "x-api-key": "sk-ant-test",
      "anthropic-version": "2023-06-01",
      "Content-Type": "application/json",
    },
    body: JSON.stringify({
      model: "claude-bad",
      max_tokens: 1,
      messages: [{ role: "user", content: "hi" }],
    }),
  });
  assert.equal(officialErr.ok, true);
  if (!officialErr.ok) throw new Error("expected probe result");
  assert.equal(officialErr.classification.health, "error");
  assert.equal(officialErr.classification.error, "model: claude-bad");

  // Custom non-/v1 prefix stays .../anthropic/messages (matching @ai-sdk/anthropic)
  const customCalls: Array<{ url: string; headers?: Record<string, string> }> = [];
  const customOk = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, headers) => {
        customCalls.push({ url, headers });
        if (method === "GET") return { ok: false, status: 404, data: "404" };
        return { ok: true, status: 200, data: JSON.stringify({ id: "msg_1", content: [] }) };
      },
    },
    baseURL: "https://proxy.example/anthropic",
    apiKey: "sk-custom",
    providerId: "custom",
    style: "anthropic",
    modelId: "claude-sonnet-4-5",
  });
  assert.equal(customCalls[1]?.url, "https://proxy.example/anthropic/messages");
  assert.equal(customCalls[1]?.headers?.["x-api-key"], "sk-custom");
  assert.equal(customCalls[1]?.headers?.Authorization, "Bearer sk-custom");
  assert.equal(customCalls[1]?.headers?.["anthropic-version"], "2023-06-01");
  assert.equal(customOk.ok, true);
  if (!customOk.ok) throw new Error("expected probe result");
  assert.equal(customOk.classification.health, "ok");
});

test("probeProviderConnection fails fast on Step 1 auth/server/network errors without running Step 2", async () => {
  for (const failure of [
    { ok: false, status: 401, data: JSON.stringify({ error: { message: "Incorrect API key" } }) },
    { ok: false, status: 403, data: JSON.stringify({ error: { message: "Forbidden" } }) },
    { ok: false, status: 500, data: "Internal Server Error" },
    { ok: false, status: 0, data: "", error: "ECONNREFUSED" },
  ]) {
    let callCount = 0;
    const run = await probeProviderConnection({
      bridge: {
        aiFetch: async () => {
          callCount += 1;
          return failure;
        },
      },
      baseURL: "https://api.openai.com/v1",
      apiKey: "sk-bad",
      providerId: "openai",
      style: "openai",
      modelId: "gpt-4o",
    });

    assert.equal(callCount, 1);
    assert.equal(run.ok, true);
    if (!run.ok) throw new Error("expected probe result");
    assert.equal(run.classification.health, "error");
    assert.equal(run.classification.statusCode, failure.status);
  }
});

test("probeProviderConnection catches HTTP 200 HTML pages and embedded JSON error envelopes on Step 2", async () => {
  const htmlRun = await probeProviderConnection({
    bridge: {
      aiFetch: async (_url, method) => {
        if (method === "GET") return { ok: false, status: 404, data: "Not Found" };
        return { ok: true, status: 200, data: "<!DOCTYPE html><html><body>Login required</body></html>" };
      },
    },
    baseURL: "https://portal.example/v1",
    apiKey: "sk-test",
    providerId: "custom",
    style: "openai",
    modelId: "gpt-4o",
  });
  assert.equal(htmlRun.ok, true);
  if (!htmlRun.ok) throw new Error("expected probe result");
  assert.equal(htmlRun.classification.health, "error");

  const jsonErrRun = await probeProviderConnection({
    bridge: {
      aiFetch: async (_url, method) => {
        if (method === "GET") return { ok: true, status: 200, data: JSON.stringify({ data: [] }) };
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ error: { message: "No available channel for model bad-model" } }),
        };
      },
    },
    baseURL: "https://relay.example/v1",
    apiKey: "sk-test",
    providerId: "custom",
    style: "openai",
    modelId: "bad-model",
  });
  assert.equal(jsonErrRun.ok, true);
  if (!jsonErrRun.ok) throw new Error("expected probe result");
  assert.equal(jsonErrRun.classification.health, "error");
  assert.equal(jsonErrRun.classification.error, "No available channel for model bad-model");
});

test("probeProviderConnection routes fixed-protocol OpenCode Go Step 2 probes with session header", async () => {
  const calls: Array<{ url: string; method?: string; headers?: Record<string, string> }> = [];
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async (url, method, headers) => {
        calls.push({ url, method, headers });
        if (method === "GET") {
          return { ok: false, status: 404, data: "Not found" };
        }
        return { ok: true, status: 200, data: JSON.stringify({ id: "msg_1", content: [] }) };
      },
    },
    baseURL: "https://opencode.ai/inference/go/openai/v1",
    apiKey: "oc-key",
    providerId: "opencode-go",
    style: "openai",
    modelId: "claude-haiku-5-5",
  });

  assert.equal(calls.length, 2);
  assert.equal(calls[1]?.url, "https://opencode.ai/inference/go/anthropic/v1/messages");
  assert.equal(calls[1]?.headers?.["x-opencode-session"], "netcatty-connection-probe");
  assert.equal(calls[1]?.headers?.["User-Agent"], "Netcatty-AI/1.0");
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe result");
  assert.equal(run.classification.health, "ok");
});

test("probeProviderConnection preserves existing catalog-only behavior when modelId is blank", async () => {
  let callCount = 0;
  const run = await probeProviderConnection({
    bridge: {
      aiFetch: async () => {
        callCount += 1;
        return { ok: false, status: 404, data: "404 page not found" };
      },
    },
    baseURL: "https://gateway.example/v1",
    apiKey: "sk-test",
    providerId: "custom",
    style: "openai",
    modelId: "   ",
  });
  assert.equal(callCount, 1);
  assert.equal(run.ok, true);
  if (!run.ok) throw new Error("expected probe result");
  assert.equal(run.classification.health, "warn");
});

