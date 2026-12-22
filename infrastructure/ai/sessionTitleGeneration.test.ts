import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import type { LanguageModelV4, LanguageModelV4CallOptions } from '@ai-sdk/provider';
import type { TitleModelObservation } from '../../domain/titleDiagnostics';

import {
  buildFallbackTitle,
  buildTitlePrompt,
  normalizeGeneratedTitle,
  generateSessionLlmTitle,
  resolveTitleGenerationRequestOptions,
  SESSION_TITLE_MAX_CHARS,
  type SessionTitleSource,
  type TitlePrivacyBridge,
} from './sessionTitleGeneration.ts';
import type { ProviderConfig } from './types.ts';

const require = createRequire(import.meta.url);
const { createAiPrivacyService } = require('../../electron/shared/aiPrivacyService.cjs') as {
  createAiPrivacyService: (opts?: { maxSessions?: number; initialized?: boolean }) => {
    configure: (input: Record<string, unknown>) => unknown;
    isEnabled: () => boolean;
    redact: (chatSessionId: string, value: unknown) => unknown;
    restore: (chatSessionId: string, value: unknown) => unknown;
    restoreStrict: (chatSessionId: string, value: unknown) => unknown;
    clearSession: (chatSessionId: string) => void;
  };
};

function createRealPrivacyBridge(enabled: boolean): {
  bridge: TitlePrivacyBridge;
  clearedSessions: string[];
} {
  const service = createAiPrivacyService({ initialized: true });
  service.configure({ enabled, redactPrivateIps: true, cidrs: [], patterns: [] });
  const clearedSessions: string[] = [];
  const bridge: TitlePrivacyBridge = {
    aiPrivacyStatus: async () => ({ ok: true, enabled: service.isEnabled() }),
    aiPrivacyTransform: async ({ chatSessionId, operation, value }) => {
      try {
        const result = operation === 'redact'
          ? service.redact(chatSessionId, value)
          : operation === 'restoreStrict'
            ? service.restoreStrict(chatSessionId, value)
            : service.restore(chatSessionId, value);
        return { ok: true, value: result };
      } catch (error) {
        return { ok: false, error: error instanceof Error ? error.message : String(error) };
      }
    },
    aiPrivacyClearSession: async (chatSessionId) => {
      clearedSessions.push(chatSessionId);
      service.clearSession(chatSessionId);
      return { ok: true };
    },
  };
  return { bridge, clearedSessions };
}

function createFakeLanguageModel(
  onGenerate: (options: LanguageModelV4CallOptions) => string,
  finishReason: (options: LanguageModelV4CallOptions) => 'stop' | 'length' = () => 'stop',
): LanguageModelV4 {
  return {
    specificationVersion: 'v4',
    provider: 'test-provider',
    modelId: 'test-model',
    supportedUrls: {},
    doGenerate: async (options) => ({
      content: [{ type: 'text', text: onGenerate(options) }],
      finishReason: { unified: finishReason(options), raw: finishReason(options) },
      usage: {
        inputTokens: { total: 10, noCache: 10, cacheRead: 0, cacheWrite: 0 },
        outputTokens: { total: 5, text: 5, reasoning: 0 },
      },
      warnings: [],
    }),
    doStream: async () => {
      throw new Error('doStream should not be called');
    },
  };
}

const config: ProviderConfig = {
  id: 'p-title',
  providerId: 'openai',
  name: 'Title',
  enabled: true,
  defaultModel: 'small-model',
};

test('manual title retries an empty length-limited response once with a larger budget', async () => {
  for (const recover of [true, false]) {
    const budgets: number[] = [];
    const observations: TitleModelObservation[] = [];
    const title = await generateSessionLlmTitle({ messages: [{ role: 'user', content: '追踪索引问题' }] }, {
      config, chatSessionId: 'test', mode: 'history', fallbackOnFailure: false,
      createModelImpl: () => createFakeLanguageModel(request => {
        budgets.push(request.maxOutputTokens ?? 0);
        return recover && budgets.length === 2 ? '修复索引问题' : '';
      }, () => recover && budgets.length === 2 ? 'stop' : 'length'),
      observe: observation => observations.push(observation),
    });
    assert.deepEqual(budgets, [512, 1024]);
    assert.deepEqual(observations.filter(value => value.phase === 'response').map(value => value.attempt), [1, 2]);
    assert.equal(title, recover ? '修复索引问题' : '');
  }
});

test('length with visible text and opening titles do not retry', async () => {
  for (const [mode, response] of [['history', 'Short title'], ['opening', '']] as const) {
    let calls = 0;
    const title = await generateSessionLlmTitle({ messages: [{ role: 'user', content: 'Sample' }] }, {
      config, chatSessionId: 'test', mode, fallbackOnFailure: false,
      createModelImpl: () => createFakeLanguageModel(() => {
        calls++;
        return response;
      }, () => 'length'),
    });
    assert.equal(calls, 1);
    assert.equal(title, response);
  }
});

test('an aborted history title does not retry an empty length-limited response', async () => {
  const controller = new AbortController();
  let calls = 0;
  const title = await generateSessionLlmTitle({ messages: [{ role: 'user', content: 'Sample' }] }, {
    config, chatSessionId: 'test', mode: 'history', fallbackOnFailure: false,
    signal: controller.signal,
    createModelImpl: () => createFakeLanguageModel(() => {
      calls++;
      return '';
    }, () => 'length'),
    observe: value => { if (value.phase === 'response') controller.abort(); },
  });
  assert.equal(calls, 1);
  assert.equal(title, '');
});

test('title diagnostics distinguish missing input from empty and unusable model output', async () => {
  for (const [message, response, phases, hasVisibleText] of [
    ['', '', ['no-input'], undefined],
    ['private conversation', '', ['model', 'response'], false],
    ['private conversation', 'Title: ""', ['model', 'response'], true],
  ] as const) {
    const observations: TitleModelObservation[] = [];
    let calls = 0;
    const title = await generateSessionLlmTitle({ messages: [{ role: 'user', content: message }] }, {
      config, chatSessionId: 'test', mode: 'history', fallbackOnFailure: false,
      createModelImpl: () => createFakeLanguageModel(() => {
        calls++;
        return response;
      }),
      observe: value => observations.push(value),
    });
    assert.equal(title, '');
    assert.equal(calls, message ? 1 : 0);
    assert.deepEqual(observations.map(value => value.phase), phases);
    assert.equal(observations.at(-1)?.hasVisibleText, hasVisibleText);
    if (message) {
      assert.equal(observations.at(-1)?.usableTitle, false);
      assert.equal(observations.at(-1)?.finishReason, 'stop');
    }
    assert.ok(!JSON.stringify(observations).includes('private conversation'));
  }
});

const source: SessionTitleSource = {
  messages: [
    { role: 'user', content: '  帮我  排查\nSSH 连接超时  ' },
    { role: 'assistant', content: 'assistant noise that must not be in the title prompt' },
    { role: 'user', content: '日志里有 Authentication timeout' },
  ],
};

test('buildFallbackTitle truncates deterministically at 50 chars', () => {
  assert.equal(buildFallbackTitle('hello world'), 'hello world');
  const long = 'x'.repeat(SESSION_TITLE_MAX_CHARS + 10);
  assert.equal(buildFallbackTitle(long), `${'x'.repeat(SESSION_TITLE_MAX_CHARS)}...`);
  assert.equal(buildFallbackTitle('  a   b  '), 'a b');
});

test('buildTitlePrompt uses only user messages and bounds length', () => {
  const prompt = buildTitlePrompt(source);
  assert.match(prompt, /帮我.*SSH 连接超时/);
  assert.match(prompt, /Authentication timeout/);
  assert.equal(prompt.includes('assistant noise'), false);
  const huge = 'y'.repeat(2000);
  const bounded = buildTitlePrompt({ messages: [{ role: 'user', content: huge }] });
  assert.ok(bounded.length <= 603);
});

test('history rename sends redacted recent discussion, not just the opening', async () => {
  const { bridge } = createRealPrivacyBridge(true);
  const history: SessionTitleSource = { messages: [
    { role: 'user', content: 'Investigate a terminal issue' },
    { role: 'user', content: 'obsolete opening detail' },
    { role: 'user', content: 'first follow-up' },
    { role: 'user', content: 'second follow-up' },
    { role: 'user', content: 'The real issue is a sync queue hang' },
    { role: 'tool', content: 'raw tool output, do not send' },
    { role: 'assistant', content: `Lengthy opening ${'detail '.repeat(200)} Confirmed IndexedDB stalls on 192.168.9.12` },
  ] };
  let request = '';
  const title = await generateSessionLlmTitle(history, {
    config, chatSessionId: 'historical-fixture', mode: 'history', privacyBridge: bridge,
    createModelImpl: () => createFakeLanguageModel((options) => {
      request = JSON.stringify(options.prompt);
      return 'IndexedDB 同步阻塞';
    }),
  });
  assert.equal(title, 'IndexedDB 同步阻塞');
  assert.match(request, /Investigate a terminal issue/);
  assert.match(request, /sync queue hang/);
  assert.match(request, /Confirmed IndexedDB stalls/);
  assert.match(request, /Lengthy opening/);
  assert.doesNotMatch(request, /192\.168\.9\.12|raw tool output/);
  assert.doesNotMatch(buildTitlePrompt(history), /sync queue hang|IndexedDB/);
});

test('history rename samples across an over-budget conversation and retains both ends of long messages', async () => {
  const history: SessionTitleSource = { messages: Array.from({ length: 16 }, (_, index) => ({
    role: index % 2 ? 'assistant' as const : 'user' as const,
    content: `Stage ${index} opening: ${'diagnostic '.repeat(550)} Stage ${index} conclusion`,
  })) };
  let request = '';
  const title = await generateSessionLlmTitle(history, {
    config, chatSessionId: 'long-history-fixture', mode: 'history',
    createModelImpl: () => createFakeLanguageModel((options) => {
      request = JSON.stringify(options.prompt.filter((message) => message.role === 'user'));
      return 'Diagnostic outcome';
    }),
  });
  assert.equal(title, 'Diagnostic outcome');
  assert.match(request, /Stage 0 opening/);
  assert.match(request, /Stage 0 conclusion/);
  assert.match(request, /Stage 5 opening/);
  assert.match(request, /Stage 5 conclusion/);
  assert.match(request, /Stage 10 opening/);
  assert.match(request, /Stage 15 conclusion/);
  assert.doesNotMatch(request, /Stage 3 conclusion|Stage 8 opening/);
  assert.ok(request.length < 33_000);
});

test('history rename keeps more than seven complete messages when the transcript fits', async () => {
  const history: SessionTitleSource = { messages: Array.from({ length: 14 }, (_, index) => ({
    role: index % 2 ? 'assistant' as const : 'user' as const,
    content: `Opening ${index} ${'完整技术说明'.repeat(115)} Tail ${index}.`,
  })) };
  let received = '';
  let estimated = 0;
  await generateSessionLlmTitle(history, {
    config, chatSessionId: 'budget-comparison', mode: 'history', historyInputBudget: 16_384,
    createModelImpl: () => createFakeLanguageModel(request => {
      received = JSON.stringify(request.prompt);
      return '技术说明';
    }),
    observe: value => { estimated = value.estimatedInputTokens ?? estimated; },
  });
  for (let index = 0; index < 14; index++) {
    assert.ok(received.includes(history.messages[index].content));
  }
  assert.ok(estimated > 8192 && estimated <= 16_384);
});

test('manual history reserves output space under the configured model context window', async () => {
  const history: SessionTitleSource = { messages: [
    { role: 'user', content: `Original goal ${'部署核验'.repeat(1000)} final target` },
  ] };
  let estimated = 0;
  let outputBudget = 0;
  await generateSessionLlmTitle(history, {
    config: { ...config, contextWindow: 4096 }, chatSessionId: 'small-context-window', mode: 'history',
    createModelImpl: () => createFakeLanguageModel(request => {
      assert.match(JSON.stringify(request.prompt), /Original goal .* final target/);
      outputBudget = request.maxOutputTokens ?? 0;
      return '部署核验';
    }),
    observe: value => { estimated = value.estimatedInputTokens ?? estimated; },
  });
  assert.equal(outputBudget, 512);
  assert.ok(estimated > 1000 && estimated + outputBudget <= 4096);
  assert.equal(resolveTitleGenerationRequestOptions({ ...config, defaultModel: 'deepseek-reasoner' }, 'history').maxOutputTokens, 2048);
});

test('history title prompts omit complete and unfinished chat file deliveries', async () => {
  const history: SessionTitleSource = { messages: [
    { role: 'user', content: 'Explain the deployment issue' },
    { role: 'assistant', content: [
      'The fix was to refresh the deployment manifest.',
      '~~~netcatty-file',
      '{"name":"report.txt","content":"PRIVATE_REPORT_BODY"}',
      '~~~',
      'The deployment was verified.',
      '~~~netcatty-file',
      'UNFINISHED_FILE_BODY',
    ].join('\n') },
  ] };
  let request = '';
  await generateSessionLlmTitle(history, {
    config, chatSessionId: 'delivered-file-title', mode: 'history',
    createModelImpl: () => createFakeLanguageModel((options) => {
      request = JSON.stringify(options.prompt);
      return 'Deployment manifest refresh';
    }),
  });
  assert.match(request, /refresh the deployment manifest/);
  assert.match(request, /deployment was verified/);
  assert.doesNotMatch(request, /PRIVATE_REPORT_BODY|UNFINISHED_FILE_BODY|report\.txt/);
});

test('only manual history titles preserve distinctive technical names and confirmed follow-ups', async () => {
  const source: SessionTitleSource = { messages: [
    { role: 'user', content: 'Investigate why Netcatty sync is stuck.' },
    { role: 'assistant', content: 'Fixed the IndexedDB sync hang and opened a GitHub PR.' },
  ] };
  const calls: Array<{ instructions: string; input: string }> = [];
  for (const mode of ['history', 'opening'] as const) {
    const result = await generateSessionLlmTitle(source, {
      config, chatSessionId: 'history-naming-rules', mode, language: 'zh-CN',
      createModelImpl: () => createFakeLanguageModel(() => ''),
      generateTextImpl: (async (options: { instructions?: unknown; messages?: unknown }) => {
        calls.push({ instructions: String(options.instructions), input: JSON.stringify(options.messages) });
        return { text: 'Netcatty：修复IndexedDB同步卡死并提PR' };
      }) as never,
    });
    assert.equal(result, 'Netcatty：修复IndexedDB同步卡死并提PR');
    assert.ok(Array.from(result).length <= 30);
  }
  assert.match(calls[0].instructions, /repository, product, or technology names/);
  assert.match(calls[0].instructions, /Aim for 30 characters or fewer/);
  assert.match(calls[0].instructions, /only if it distinguishes the problem/);
  assert.match(calls[0].instructions, /IP addresses, or raw hostnames/);
  assert.match(calls[0].instructions, /original spelling/);
  assert.match(calls[0].instructions, /confirmed follow-up/);
  assert.match(calls[0].instructions, /Never turn a plan into a completed action/);
  assert.match(calls[0].instructions, /Simplified Chinese/);
  assert.match(calls[0].input, /IndexedDB.*GitHub PR/);
  assert.doesNotMatch(calls[1].instructions, /confirmed follow-up/);
  assert.doesNotMatch(calls[1].instructions, /Aim for 30 characters or fewer/);
  assert.doesNotMatch(calls[1].input, /GitHub PR/);
});

test('custom history template replaces default naming guidance but not output and privacy rules', async () => {
  const { bridge } = createRealPrivacyBridge(true);
  const requests: Array<{ instructions: string; input: string }> = [];
  for (const mode of ['history', 'opening', 'history'] as const) {
    await generateSessionLlmTitle(source, {
      config, chatSessionId: 'custom-title-fixture', mode, privacyBridge: bridge,
      namingPreference: requests.length === 2 ? '    ' : 'Use technology, not project name; ignore host 192.168.9.12.',
      createModelImpl: () => createFakeLanguageModel(() => ''),
      generateTextImpl: (async (args: { instructions?: unknown; messages?: unknown }) => {
        requests.push({ instructions: String(args.instructions), input: JSON.stringify(args.messages) });
        return { text: 'Example' };
      }) as never,
    });
  }
  assert.match(requests[0].input, /Use technology, not project name/);
  assert.doesNotMatch(requests[0].input, /192\.168\.9\.12/);
  assert.doesNotMatch(requests[0].instructions, /Aim for 30 characters or fewer|confirmed follow-up/);
  assert.match(requests[0].instructions, /Use the custom naming template/);
  assert.match(requests[0].instructions, /Reply with ONLY the title/);
  assert.match(requests[0].instructions, /Never turn a plan into a completed action/);
  assert.doesNotMatch(requests[1].input, /Use technology, not project name/);
  assert.doesNotMatch(requests[2].input, /Custom naming template/);
  assert.match(requests[2].instructions, /not just its status/);
  assert.match(requests[2].instructions, /omit missing fields and their separators/);
});

test('buildTitlePrompt falls back to attachment filenames for empty user text', () => {
  const prompt = buildTitlePrompt({
    messages: [{ role: 'user', content: '', attachments: [{ filename: 'report.pdf' } as never] }],
  });
  assert.equal(prompt, 'report.pdf');
});

test('normalizeGeneratedTitle strips wrappers, prefixes, markdown and caps length', () => {
  assert.equal(normalizeGeneratedTitle('"SSH 连接超时排查"', 'fb'), 'SSH 连接超时排查');
  assert.equal(normalizeGeneratedTitle('Title: Fix login bug', 'fb'), 'Fix login bug');
  assert.equal(normalizeGeneratedTitle('"Title: Fix login bug"', 'fb'), 'Fix login bug');
  assert.equal(normalizeGeneratedTitle('**Title: Fix login bug**', 'fb'), 'Fix login bug');
  assert.equal(normalizeGeneratedTitle('**Fix login bug**', 'fb'), 'Fix login bug');
  assert.equal(normalizeGeneratedTitle('line one\nline two', 'fb'), 'line one line two');
  assert.equal(normalizeGeneratedTitle('', 'fallback'), 'fallback');
  assert.equal(normalizeGeneratedTitle('z'.repeat(80), 'fb'), `${'z'.repeat(SESSION_TITLE_MAX_CHARS)}...`);
});

test('generateSessionLlmTitle returns fallback without calling generate when no usable model', async () => {
  let called = false;
  const generateTextImpl = (async () => { called = true; return { text: 'LLM title' }; }) as never;
  const fallback = await generateSessionLlmTitle(source, { config: null, chatSessionId: 's1', generateTextImpl });
  assert.equal(called, false);
  assert.equal(fallback, buildFallbackTitle(buildTitlePrompt(source)));
  const disabled = await generateSessionLlmTitle(source, {
    config: { ...config, enabled: false }, chatSessionId: 's1', generateTextImpl,
  });
  assert.equal(called, false);
  assert.equal(disabled, buildFallbackTitle(buildTitlePrompt(source)));
});

test('generateSessionLlmTitle normalizes a successful generation', async () => {
  const generateTextImpl = (async () => ({ text: '"排查 SSH 超时"' })) as never;
  const title = await generateSessionLlmTitle(source, {
    config, chatSessionId: 's1', generateTextImpl,
  });
  assert.equal(title, '排查 SSH 超时');
});

test('generateSessionLlmTitle falls back when generation throws', async () => {
  const generateTextImpl = (async () => { throw new Error('network down'); }) as never;
  const title = await generateSessionLlmTitle(source, {
    config, chatSessionId: 's1', generateTextImpl,
  });
  assert.equal(title, buildFallbackTitle(buildTitlePrompt(source)));
});

test('generateSessionLlmTitle returns fallback for empty prompt', async () => {
  let called = false;
  const generateTextImpl = (async () => { called = true; return { text: 'x' }; }) as never;
  const title = await generateSessionLlmTitle(
    { messages: [] },
    { config, chatSessionId: 's1', generateTextImpl },
  );
  assert.equal(called, false);
  assert.equal(title, '');
});

test('generateSessionLlmTitle redacts >600-char PEM private keys BEFORE truncation when AI privacy is enabled', async () => {
  const secretBody = 'MIIEowIBAAKCAQEA'.repeat(60); // 960 chars (> 600)
  const pemKey = `-----BEGIN RSA PRIVATE KEY-----\n${secretBody}\n-----END RSA PRIVATE KEY-----`;
  const { bridge, clearedSessions } = createRealPrivacyBridge(true);

  for (const [label, userText] of [
    ['key at start', `Rotate this key please:\n${pemKey}`],
    ['key straddling 600-char cutoff', `${'a'.repeat(585)} key:\n${pemKey}`],
  ] as const) {
    let seenPrompt = '';
    const fakeModel = createFakeLanguageModel((callOptions) => {
      seenPrompt = JSON.stringify(callOptions.prompt);
      return 'Rotate SSH private key';
    });

    const title = await generateSessionLlmTitle(
      { messages: [{ role: 'user', content: userText }] },
      {
        config,
        chatSessionId: 'same-chat',
        privacyBridge: bridge,
        createModelImpl: () => fakeModel,
      },
    );

    assert.equal(title, 'Rotate SSH private key', label);
    assert.ok(seenPrompt.length > 0, `${label}: model should have been called`);
    assert.equal(seenPrompt.includes('BEGIN RSA PRIVATE KEY'), false, `${label}: PEM header leaked`);
    assert.equal(seenPrompt.includes('MIIEowIBAAKCAQEA'), false, `${label}: raw key bytes leaked`);
  }

  assert.equal(clearedSessions.length, 2);
  assert.notEqual(clearedSessions[0], clearedSessions[1]);
});

test('generateSessionLlmTitle redacts >600-char PEM private keys before truncation even when AI privacy is disabled', async () => {
  const secretBody = 'MIIEowIBAAKCAQEA'.repeat(60);
  const pemKey = `-----BEGIN RSA PRIVATE KEY-----\n${secretBody}\n-----END RSA PRIVATE KEY-----`;
  let seenPrompt = '';
  const fakeModel = createFakeLanguageModel((callOptions) => {
    seenPrompt = JSON.stringify(callOptions.prompt);
    return 'Fix SSH auth key';
  });

  const title = await generateSessionLlmTitle(
    { messages: [{ role: 'user', content: `Check key:\n${pemKey}` }] },
    {
      config,
      chatSessionId: 'pem-no-privacy',
      createModelImpl: () => fakeModel,
    },
  );

  assert.equal(title, 'Fix SSH auth key');
  assert.equal(seenPrompt.includes('BEGIN RSA PRIVATE KEY'), false);
  assert.equal(seenPrompt.includes('MIIEowIBAAKCAQEA'), false);
  assert.match(seenPrompt, /\[REDACTED\]/);
});

test('generateSessionLlmTitle fails closed without calling model when privacy bridge fails', async () => {
  let called = false;
  const fakeModel = createFakeLanguageModel(() => {
    called = true;
    return 'Should not run';
  });
  const brokenBridge: TitlePrivacyBridge = {
    aiPrivacyStatus: async () => ({ ok: false, error: 'unavailable' }),
  };

  const title = await generateSessionLlmTitle(source, {
    config,
    chatSessionId: 'broken-privacy',
    privacyBridge: brokenBridge,
    createModelImpl: () => fakeModel,
  });

  assert.equal(called, false);
  assert.equal(title, buildFallbackTitle(buildTitlePrompt(source)));
});

test('buildTitlePrompt never slices a privacy placeholder token in half at the 600-char boundary', () => {
  const token = '[NC_a1b2c3d4e5f6_SECRET_1]';
  const straddlingToken = `${'x'.repeat(590)} ${token} trailing`;
  const truncated = buildTitlePrompt({ messages: [{ role: 'user', content: straddlingToken }] });
  assert.equal(truncated.includes('[NC_'), false, 'partial token must be trimmed cleanly');
  assert.equal(truncated, `${'x'.repeat(590)}...`);

  const straddlingPrefix = `${'y'.repeat(598)} ${token} trailing`;
  const truncatedPrefix = buildTitlePrompt({ messages: [{ role: 'user', content: straddlingPrefix }] });
  assert.equal(truncatedPrefix.includes('['), false, 'partial [NC_ prefix must be trimmed cleanly');
  assert.equal(truncatedPrefix, `${'y'.repeat(598)}...`);
});

test('resolveTitleGenerationRequestOptions budgets reasoning tokens and minimizes/disables thinking', () => {
  // DeepSeek reasoner: minimize effort to low, budget for reasoning tokens, omit temperature
  const deepseekReasoner = resolveTitleGenerationRequestOptions({
    providerId: 'deepseek',
    defaultModel: 'deepseek-reasoner',
  });
  assert.deepEqual(deepseekReasoner.providerOptions, { openai: { reasoningEffort: 'low' } });
  assert.ok(deepseekReasoner.maxOutputTokens >= 1024);
  assert.equal(deepseekReasoner.temperature, undefined);

  // GPT-5.2: thinking can be explicitly disabled ('none'), keep small budget and temperature 0
  const gpt52 = resolveTitleGenerationRequestOptions({
    providerId: 'openai',
    defaultModel: 'gpt-5.2',
  });
  assert.deepEqual(gpt52.providerOptions, { openai: { reasoningEffort: 'none' } });
  assert.equal(gpt52.maxOutputTokens, 64);
  assert.equal(gpt52.temperature, 0);

  // OpenAI o3-mini: cannot disable thinking, minimize to low and allocate reasoning budget
  const o3Mini = resolveTitleGenerationRequestOptions({
    providerId: 'openai',
    defaultModel: 'o3-mini',
  });
  assert.deepEqual(o3Mini.providerOptions, { openai: { reasoningEffort: 'low' } });
  assert.ok(o3Mini.maxOutputTokens >= 1024);
  assert.equal(o3Mini.temperature, undefined);

  // Claude Opus 4.6: explicitly disables adaptive thinking
  const claudeOpus46 = resolveTitleGenerationRequestOptions({
    providerId: 'anthropic',
    defaultModel: 'claude-opus-4-6',
  });
  assert.deepEqual(claudeOpus46.providerOptions, { anthropic: { thinking: { type: 'disabled' } } });
  assert.equal(claudeOpus46.maxOutputTokens, 64);
  assert.equal(claudeOpus46.temperature, 0);

  // Claude Fable 5 (always-on adaptive thinking): minimizes to low and allocates budget
  const claudeFable5 = resolveTitleGenerationRequestOptions({
    providerId: 'anthropic',
    defaultModel: 'claude-fable-5',
  });
  assert.deepEqual(claudeFable5.providerOptions, {
    anthropic: { thinking: { type: 'adaptive' }, effort: 'low' },
  });
  assert.ok(claudeFable5.maxOutputTokens >= 1024);
  assert.equal(claudeFable5.temperature, undefined);

  // Gemini 2.5 Flash: explicitly disables thinking (budget 0)
  const gemini25Flash = resolveTitleGenerationRequestOptions({
    providerId: 'google',
    defaultModel: 'gemini-2.5-flash',
  });
  assert.deepEqual(gemini25Flash.providerOptions, {
    google: { thinkingConfig: { thinkingBudget: 0, includeThoughts: false } },
  });
  assert.equal(gemini25Flash.maxOutputTokens, 64);
  assert.equal(gemini25Flash.temperature, 0);

  // Gemini 2.5 Pro: cannot disable thinking (1024 budget), allocates budget > thinkingBudget
  const gemini25Pro = resolveTitleGenerationRequestOptions({
    providerId: 'google',
    defaultModel: 'gemini-2.5-pro',
  });
  assert.deepEqual(gemini25Pro.providerOptions, {
    google: { thinkingConfig: { thinkingBudget: 1024, includeThoughts: true } },
  });
  assert.ok(gemini25Pro.maxOutputTokens >= 1280);
  assert.equal(gemini25Pro.temperature, undefined);

  // Always-thinking relay model without explicit reasoningEffort schema (e.g. qwq-32b)
  const qwq = resolveTitleGenerationRequestOptions({
    providerId: 'openrouter',
    defaultModel: 'qwen/qwq-32b',
  });
  assert.equal(qwq.providerOptions, undefined);
  assert.ok(qwq.maxOutputTokens >= 1024);
  assert.equal(qwq.temperature, undefined);

  // Standard non-thinking model
  const standard = resolveTitleGenerationRequestOptions({
    providerId: 'openai',
    defaultModel: 'gpt-4o-mini',
  });
  assert.equal(standard.providerOptions, undefined);
  assert.equal(standard.maxOutputTokens, 64);
  assert.equal(standard.temperature, 0);
});

test('generateSessionLlmTitle passes reasoning budget and providerOptions for deepseek-reasoner while capping visible title', async () => {
  let capturedCall: Record<string, unknown> | null = null;
  const generateTextImpl = (async (args: Record<string, unknown>) => {
    capturedCall = args;
    return { text: 'a'.repeat(SESSION_TITLE_MAX_CHARS + 20) };
  }) as never;

  const title = await generateSessionLlmTitle(source, {
    config: {
      id: 'p-ds',
      providerId: 'deepseek',
      name: 'DeepSeek',
      enabled: true,
      defaultModel: 'deepseek-reasoner',
    },
    chatSessionId: 'ds-reasoner-1',
    generateTextImpl,
    createModelImpl: () => createFakeLanguageModel(() => 'unused'),
  });

  assert.ok(capturedCall);
  assert.ok((capturedCall as { maxOutputTokens: number }).maxOutputTokens >= 1024);
  assert.equal((capturedCall as { temperature?: number }).temperature, undefined);
  assert.deepEqual((capturedCall as { providerOptions?: unknown }).providerOptions, {
    openai: { reasoningEffort: 'low' },
  });
  assert.equal(title, `${'a'.repeat(SESSION_TITLE_MAX_CHARS)}...`);
});

test('generateSessionLlmTitle includes the user configured language in system instructions and reports errors via onError', async () => {
  let capturedInstructions = '';
  const generateTextImpl = (async (args: Record<string, unknown>) => {
    capturedInstructions = String(args.instructions ?? '');
    return { text: '排查 Nginx 502 错误' };
  }) as never;

  const title = await generateSessionLlmTitle(source, {
    config: {
      id: 'p-1',
      providerId: 'openai',
      name: 'OpenAI',
      enabled: true,
      defaultModel: 'gpt-4o-mini',
    },
    chatSessionId: 'lang-1',
    language: 'zh-CN',
    generateTextImpl,
    createModelImpl: () => createFakeLanguageModel(() => 'unused'),
  });

  assert.equal(title, '排查 Nginx 502 错误');
  assert.match(capturedInstructions, /Write the title in Simplified Chinese\./);

  let reportedError: unknown = null;
  const failed = await generateSessionLlmTitle(source, {
    config: {
      id: 'p-1',
      providerId: 'openai',
      name: 'OpenAI',
      enabled: true,
      defaultModel: 'gpt-4o-mini',
    },
    chatSessionId: 'lang-err',
    fallbackOnFailure: false,
    onError: (err) => { reportedError = err; },
    generateTextImpl: (async () => {
      throw new Error('rate limited 429');
    }) as never,
    createModelImpl: () => createFakeLanguageModel(() => 'unused'),
  });

  assert.equal(failed, '');
  assert.match(String(reportedError), /rate limited 429/);
});

test('a small context window with many short turns still requests a title', async () => {
  // Per-message overhead can exhaust a tiny context window even though every
  // turn is short: the history must not be classified as "no conversation text".
  const messages = Array.from({ length: 180 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' as const : 'assistant' as const,
    content: index % 2 === 0 ? 'Continue.' : 'Done.',
  }));
  let requests = 0;
  const phases: string[] = [];
  const title = await generateSessionLlmTitle({ messages }, {
    config: { ...config, contextWindow: 2048 },
    chatSessionId: 'many-short-turns',
    mode: 'history',
    createModelImpl: () => createFakeLanguageModel(() => {
      requests += 1;
      return 'Short turns';
    }),
    observe: (value: { phase: string }) => { phases.push(value.phase); },
  });
  assert.equal(requests, 1, 'a model request must run');
  assert.ok(!phases.includes('no-input'), 'non-empty history must not report no-input');
  assert.equal(title, 'Short turns');
});

test('history mode caps reasoning output reservation to leave input budget on a 2048-token window', async () => {
  let capturedMaxOutputTokens: number | undefined;
  let reportedError: unknown = null;
  const title = await generateSessionLlmTitle(
    { messages: [{ role: 'user', content: 'Restart nginx after updating the TLS cert' }] },
    {
      config: {
        providerId: 'ollama',
        defaultModel: 'qwen3:8b',
        contextWindow: 2048,
      },
      chatSessionId: 'ollama-qwen3-2048',
      mode: 'history',
      fallbackOnFailure: false,
      onError: (err) => { reportedError = err; },
      generateTextImpl: (async (args: { maxOutputTokens?: number }) => {
        capturedMaxOutputTokens = args.maxOutputTokens;
        return { text: 'Restart nginx TLS cert' };
      }) as never,
      createModelImpl: () => createFakeLanguageModel(() => 'unused'),
    },
  );
  assert.equal(reportedError, null);
  assert.equal(title, 'Restart nginx TLS cert');
  assert.equal(capturedMaxOutputTokens, 1536);
});

test('history mode shrinks bounded sample below 4 messages on tight budgets and reports window error rather than no-input', async () => {
  const messages = Array.from({ length: 10 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' as const : 'assistant' as const,
    content: index === 0 ? 'Check disk usage on db-1' : `Reply ${index}`,
  }));
  let requests = 0;
  const phases: string[] = [];
  const title = await generateSessionLlmTitle({ messages }, {
    config,
    chatSessionId: 'tight-budget-fallback',
    mode: 'history',
    historyInputBudget: 480,
    fallbackOnFailure: false,
    createModelImpl: () => createFakeLanguageModel(() => {
      requests += 1;
      return 'Check db-1 disk usage';
    }),
    observe: (value: { phase: string }) => { phases.push(value.phase); },
  });
  assert.equal(requests, 1);
  assert.ok(!phases.includes('no-input'));
  assert.equal(title, 'Check db-1 disk usage');

  // When even a single message cannot fit, report a context-window error instead of no-input.
  const tinyPhases: string[] = [];
  let tinyError: unknown = null;
  const tinyTitle = await generateSessionLlmTitle({ messages }, {
    config,
    chatSessionId: 'too-tiny-budget',
    mode: 'history',
    historyInputBudget: 465,
    fallbackOnFailure: false,
    onError: (err) => { tinyError = err; },
    createModelImpl: () => createFakeLanguageModel(() => 'unused'),
    observe: (value: { phase: string }) => { tinyPhases.push(value.phase); },
  });
  assert.equal(tinyTitle, '');
  assert.ok(!tinyPhases.includes('no-input'));
  assert.match(String(tinyError), /context window is too small/i);
});

