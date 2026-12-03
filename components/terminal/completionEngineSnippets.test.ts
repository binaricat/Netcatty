import test from "node:test";
import assert from "node:assert/strict";

import { getCompletions } from "./autocomplete/completionEngine";
import { DEFAULT_AUTOCOMPLETE_SETTINGS } from "./autocomplete/useTerminalAutocomplete";
import { clearHistory, recordCommand } from "../../application/state/commandHistoryStore";
import { getPinyinCacheStatsForTests, resetPinyinCacheForTests } from "../../domain/searchMatcher";
import type { Snippet } from "../../domain/models";

const deploySnippet: Snippet = { id: "d", label: "deploy", command: "kubectl apply -f ." };

test("getCompletions includes snippet suggestions at the command position", async () => {
  const out = await getCompletions("dep", { snippets: [deploySnippet] });
  const snip = out.find((s) => s.source === "snippet");
  assert.ok(snip, "expected a snippet suggestion");
  assert.equal(snip?.displayText, "deploy");
});

test("getCompletions surfaces prefix-matching snippets while typing an argument (#3622)", async () => {
  const out = await getCompletions("git pull dep", { snippets: [deploySnippet] });
  const snip = out.find((s) => s.source === "snippet");
  assert.ok(snip, "expected a snippet suggestion while typing an argument");
  assert.equal(snip?.displayText, "deploy");
});

test("getCompletions does not surface snippets for mid-word argument matches", async () => {
  // Argument-position matching works on word boundaries only: "mai" sits
  // mid-word in "gmail" and must not surface the snippet.
  const substringSnippet: Snippet = { id: "gm", label: "gmail", command: "echo gmail" };
  const out = await getCompletions("git push mai", { snippets: [substringSnippet] });
  assert.equal(out.find((s) => s.source === "snippet"), undefined);
});

test("getCompletions does not surface snippets for single-character arguments", async () => {
  const out = await getCompletions("git pull d", { snippets: [deploySnippet] });
  assert.equal(out.find((s) => s.source === "snippet"), undefined);
});

test("getCompletions yields argument-position snippets to path completion", async () => {
  const out = await getCompletions("cat dep", { snippets: [deploySnippet] });
  assert.equal(out.find((s) => s.source === "snippet"), undefined);
});

test("getCompletions applies dynamic group targets to the current host", async () => {
  const groupedSnippet: Snippet = {
    ...deploySnippet,
    targetGroups: ["Production"],
  };

  const matching = await getCompletions("dep", {
    hostId: "host-prod",
    hostGroup: "Production/Web",
    snippets: [groupedSnippet],
  });
  const outside = await getCompletions("dep", {
    hostId: "host-dev",
    hostGroup: "Development",
    snippets: [groupedSnippet],
  });

  assert.ok(matching.some((suggestion) => suggestion.source === "snippet"));
  assert.equal(outside.some((suggestion) => suggestion.source === "snippet"), false);
});

test("getCompletions returns more than 8 snippet matches when default maxSuggestions allows it", async () => {
  const snippets: Snippet[] = Array.from({ length: 20 }, (_, i) => ({
    id: `s${i}`,
    label: `deploy-${String(i).padStart(2, "0")}`,
    command: `echo deploy-${i}`,
  }));

  assert.ok(
    DEFAULT_AUTOCOMPLETE_SETTINGS.maxSuggestions > 8,
    `expected raised default maxSuggestions (>8), got ${DEFAULT_AUTOCOMPLETE_SETTINGS.maxSuggestions}`,
  );

  const out = await getCompletions("dep", {
    snippets,
    maxResults: DEFAULT_AUTOCOMPLETE_SETTINGS.maxSuggestions,
  });
  const snippetMatches = out.filter((s) => s.source === "snippet");
  assert.ok(
    snippetMatches.length > 8,
    `expected more than 8 snippet matches for scrolling popup, got ${snippetMatches.length}`,
  );
  assert.equal(snippetMatches.length, 20);
});


test("argument completion skips ASCII transliteration in a large snippet library", async () => {
  const snippets: Snippet[] = Array.from({ length: 5000 }, (_, index) => ({
    id: `snippet-${index}`,
    label: `deploy-service-${index}`,
    command: `kubectl --namespace production rollout restart deployment service-${index}`,
  }));
  snippets.push({ id: "mail", label: "邮箱", command: "user@example.com" });
  resetPinyinCacheForTests();
  try {
    for (const input of ["git pull zz", "git pull zzq", "git pull zzqx"]) {
      assert.deepEqual(await getCompletions(input, { snippets, skipPathCompletion: true }), []);
    }
    assert.deepEqual(
      getPinyinCacheStatsForTests().keys,
      ["邮箱"],
      "ASCII command tokens cannot produce a new pinyin prefix and must not enter its cache",
    );
    const result = await getCompletions("git pull yx", { snippets, skipPathCompletion: true });
    assert.equal(result.find((suggestion) => suggestion.source === "snippet")?.snippet?.id, "mail");
  } finally {
    resetPinyinCacheForTests();
  }
});

test("ASCII argument completion retains compact query prefixes", async () => {
  const snippets: Snippet[] = [{ id: "compact", label: "production-foobar", command: "echo ready" }];
  const result = await getCompletions("git pull foo_bar", { snippets, skipPathCompletion: true });
  assert.equal(result.find((suggestion) => suggestion.source === "snippet")?.snippet?.id, "compact");
});

test("getCompletions excludes snippet suggestions when showSnippets is false or snippets are omitted", async () => {
  const chineseSnippet: Snippet = { id: "zh", label: "部署服务", command: "kubectl apply -f ." };
  const dockerSnippet: Snippet = { id: "doc", label: "docker-deploy", command: "docker compose up -d" };
  const library: Snippet[] = [deploySnippet, chineseSnippet, dockerSnippet];

  // Baseline: when enabled, English and pinyin queries both surface snippet matches.
  const enabledEn = await getCompletions("dep", { snippets: library, showSnippets: true });
  assert.ok(enabledEn.some((suggestion) => suggestion.source === "snippet"));
  const enabledPinyin = await getCompletions("bushu", { snippets: library, showSnippets: true });
  assert.ok(enabledPinyin.some((suggestion) => suggestion.source === "snippet" && suggestion.snippet?.id === "zh"));
  const enabledArg = await getCompletions("git pull dep", { snippets: library, showSnippets: true });
  assert.ok(enabledArg.some((suggestion) => suggestion.source === "snippet"));

  // Disabled via showSnippets: false — no snippet matches at command or argument positions,
  // including English and pinyin queries, even though the snippet library is present.
  for (const input of ["dep", "bushu", "git pull dep"]) {
    const disabled = await getCompletions(input, {
      snippets: library,
      showSnippets: false,
      skipPathCompletion: true,
    });
    assert.equal(
      disabled.some((suggestion) => suggestion.source === "snippet"),
      false,
      `expected no snippet suggestions for ${JSON.stringify(input)} when showSnippets is false`,
    );
  }

  // History suggestions still appear when snippets are hidden, while snippets are excluded.
  const hostId = "host-snippet-toggle-test";
  const previousLocalStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  const store = new Map<string, string>();
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      clear: () => store.clear(),
      getItem: (key: string) => (store.has(key) ? store.get(key)! : null),
      setItem: (key: string, value: string) => { store.set(key, String(value)); },
      removeItem: (key: string) => { store.delete(key); },
    },
  });
  try {
    clearHistory(hostId);
    recordCommand("docker ps -a", hostId, "linux");
    const dockerWithSnippets = await getCompletions("doc", {
      hostId,
      snippets: library,
      showSnippets: true,
      skipPathCompletion: true,
    });
    assert.equal(dockerWithSnippets[0]?.source, "snippet");
    assert.ok(
      dockerWithSnippets.some((suggestion) => suggestion.source === "history" && suggestion.text === "docker ps -a"),
    );

    const dockerWithoutSnippets = await getCompletions("doc", {
      hostId,
      snippets: library,
      showSnippets: false,
      skipPathCompletion: true,
    });
    assert.equal(dockerWithoutSnippets.some((suggestion) => suggestion.source === "snippet"), false);
    assert.equal(dockerWithoutSnippets[0]?.source, "history");
    assert.equal(dockerWithoutSnippets[0]?.text, "docker ps -a");
  } finally {
    clearHistory(hostId);
    if (previousLocalStorage) {
      Object.defineProperty(globalThis, "localStorage", previousLocalStorage);
    } else {
      delete (globalThis as Record<string, unknown>).localStorage;
    }
  }

  // Disabled by omitting snippets (how useTerminalAutocomplete gates the option).
  for (const snippets of [undefined, [] as Snippet[]]) {
    const omitted = await getCompletions("dep", { snippets, skipPathCompletion: true });
    assert.equal(omitted.some((suggestion) => suggestion.source === "snippet"), false);
  }
});
