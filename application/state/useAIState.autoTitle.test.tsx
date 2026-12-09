import assert from 'node:assert/strict';
import test from 'node:test';
import React, { act } from 'react';
import { createRoot } from 'react-dom/client';
import { JSDOM } from 'jsdom';

import type { AISession, ProviderConfig } from '../../infrastructure/ai/types.ts';
import {
  STORAGE_KEY_AI_ACTIVE_PROVIDER,
  STORAGE_KEY_AI_AGENT_MODEL_MAP,
  STORAGE_KEY_AI_AGENT_PROVIDER_MAP,
  STORAGE_KEY_AI_AUTO_LLM_TITLE,
  STORAGE_KEY_AI_PROVIDERS,
  STORAGE_KEY_AI_TITLE_MODEL,
} from '../../infrastructure/config/storageKeys.ts';
import { useAIState, type UseAIStateOptions } from './useAIState.ts';
import { readTitleNamingPreference, saveTitleNamingPreference } from './titleNamingPreference.ts';
import { useAISessionsStore } from './aiSessionsStore.ts';
import {
  __resetIdbPersistenceForTests,
  markAiSessionsHydrationComplete,
  setLatestAISessionsSnapshot,
} from './aiStateSnapshots.ts';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

type Capture = {
  ai: ReturnType<typeof useAIState> | null;
  sessions: AISession[];
};

function Harness({
  capture,
  options,
}: {
  capture: Capture;
  options?: UseAIStateOptions;
}) {
  capture.ai = useAIState(options);
  capture.sessions = useAISessionsStore().sessions as AISession[];
  return null;
}

async function setupHook(options?: {
  sessions?: AISession[];
  providers?: ProviderConfig[];
  activeProviderId?: string;
  agentProviderMap?: Record<string, string>;
  agentModelMap?: Record<string, string>;
  autoLlmTitle?: boolean;
  titleModel?: { providerId: string; modelId: string } | null;
  generateSessionTitle?: UseAIStateOptions['generateSessionTitle'];
}) {
  const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost' });
  const prevDescriptors = new Map<string, PropertyDescriptor | undefined>();
  for (const [key, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['localStorage', dom.window.localStorage],
    ['CustomEvent', dom.window.CustomEvent],
    ['Event', dom.window.Event],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    prevDescriptors.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, value });
  }

  __resetIdbPersistenceForTests();
  markAiSessionsHydrationComplete();

  if (options?.providers) {
    dom.window.localStorage.setItem(STORAGE_KEY_AI_PROVIDERS, JSON.stringify(options.providers));
  }
  if (options?.activeProviderId) {
    dom.window.localStorage.setItem(STORAGE_KEY_AI_ACTIVE_PROVIDER, options.activeProviderId);
  }
  if (options?.agentProviderMap) {
    dom.window.localStorage.setItem(STORAGE_KEY_AI_AGENT_PROVIDER_MAP, JSON.stringify(options.agentProviderMap));
  }
  if (options?.agentModelMap) {
    dom.window.localStorage.setItem(STORAGE_KEY_AI_AGENT_MODEL_MAP, JSON.stringify(options.agentModelMap));
  }
  if (options?.autoLlmTitle !== undefined) {
    dom.window.localStorage.setItem(STORAGE_KEY_AI_AUTO_LLM_TITLE, String(options.autoLlmTitle));
  }
  if (options?.titleModel) {
    dom.window.localStorage.setItem(STORAGE_KEY_AI_TITLE_MODEL, JSON.stringify(options.titleModel));
  }

  const initialSessions = options?.sessions ?? [];
  setLatestAISessionsSnapshot(initialSessions);
  dom.window.localStorage.setItem('netcatty_ai_sessions_v1', JSON.stringify(initialSessions));

  const container = dom.window.document.createElement('div');
  dom.window.document.body.appendChild(container);
  const root = createRoot(container);
  const capture: Capture = { ai: null, sessions: [] };

  await act(async () => {
    root.render(
      React.createElement(Harness, {
        capture,
        options: { generateSessionTitle: options?.generateSessionTitle },
      }),
    );
  });

  return {
    capture,
    cleanup: async () => {
      await act(async () => root.unmount());
      container.remove();
      dom.window.close();
      __resetIdbPersistenceForTests();
      for (const [key, desc] of prevDescriptors) {
        if (desc) Object.defineProperty(globalThis, key, desc);
        else delete (globalThis as Record<string, unknown>)[key];
      }
    },
  };
}

const providerA: ProviderConfig = {
  id: 'p-catty',
  providerId: 'openai',
  name: 'Main OpenAI',
  enabled: true,
  defaultModel: 'gpt-5.4',
};

const providerB: ProviderConfig = {
  id: 'p-title',
  providerId: 'openai',
  name: 'Cheap Title',
  enabled: true,
  defaultModel: 'gpt-4o-mini',
};

const untitledSession = (id = 's-1'): AISession => ({
  id,
  title: 'New Chat',
  agentId: 'catty',
  scope: { type: 'terminal', targetId: 'term-1' },
  messages: [{ id: 'm-1', role: 'user', content: 'Check slow SSH handshake on prod', timestamp: 1 }],
  createdAt: 1,
  updatedAt: 1,
});

test('autoTitleSession preserves a user rename that happens while LLM title generation is pending', async () => {
  const pending = deferred<string>();
  let capturedSignal: AbortSignal | undefined;
  const { capture, cleanup } = await setupHook({
    sessions: [untitledSession()],
    providers: [providerA],
    activeProviderId: providerA.id,
    generateSessionTitle: async (_source, opts) => {
      capturedSignal = opts.signal;
      return pending.promise;
    },
  });

  try {
    let titleTask!: Promise<void>;
    await act(async () => {
      titleTask = capture.ai!.autoTitleSession('s-1', 'Check slow SSH handshake on prod');
    });
    // Deterministic fallback landed immediately.
    assert.equal(capture.sessions[0].title, 'Check slow SSH handshake on prod');
    assert.equal(capturedSignal?.aborted, false);

    // User renames the session (e.g. after closing & reopening the side panel).
    await act(async () => {
      capture.ai!.updateSessionTitle('s-1', 'Prod SSH Debug');
    });
    assert.equal(capturedSignal?.aborted, true, 'manual rename aborts pending LLM call');
    assert.equal(capture.sessions[0].title, 'Prod SSH Debug');

    // Even if the LLM promise resolves with a generated title afterwards, it
    // must not overwrite the user's title.
    await act(async () => {
      pending.resolve('Slow SSH Handshake');
      await titleTask;
    });
    assert.equal(capture.sessions[0].title, 'Prod SSH Debug');
  } finally {
    await cleanup();
  }
});

test('autoTitleSession promotes the LLM title when unrenamed and passes Catty or explicit titleModel config', async () => {
  const seenConfigs: Array<ProviderConfig | null | undefined> = [];
  const pending = deferred<string>();
  const { capture, cleanup } = await setupHook({
    sessions: [untitledSession('s-catty'), untitledSession('s-explicit')],
    providers: [providerB, providerA],
    activeProviderId: providerB.id,
    agentProviderMap: { catty: providerA.id },
    agentModelMap: { catty: 'gpt-5.4-turbo' },
    generateSessionTitle: async (_source, opts) => {
      seenConfigs.push(opts.config);
      return pending.promise;
    },
  });

  try {
    let task!: Promise<void>;
    await act(async () => {
      task = capture.ai!.autoTitleSession('s-catty', 'Check slow SSH handshake on prod');
    });
    assert.equal(seenConfigs[0]?.id, providerA.id);
    assert.equal(seenConfigs[0]?.defaultModel, 'gpt-5.4-turbo');

    await act(async () => {
      pending.resolve('SSH Handshake Audit');
      await task;
    });
    assert.equal(capture.sessions.find((s) => s.id === 's-catty')?.title, 'SSH Handshake Audit');

    // Explicit titleModel overrides Catty model.
    await act(async () => {
      capture.ai!.setTitleModel({ providerId: providerB.id, modelId: 'gpt-4o-mini' });
    });
    await act(async () => {
      await capture.ai!.autoTitleSession('s-explicit', 'Inspect nginx error logs');
    });
    assert.equal(seenConfigs[1]?.id, providerB.id);
    assert.equal(seenConfigs[1]?.defaultModel, 'gpt-4o-mini');
    assert.equal(capture.sessions.find((s) => s.id === 's-explicit')?.title, 'SSH Handshake Audit');
  } finally {
    await cleanup();
  }
});

test('autoTitleSession aborts and ignores deleted sessions, deduplicates concurrent calls, and skips titled chats', async () => {
  const pending = deferred<string>();
  let calls = 0;
  let signalRef: AbortSignal | undefined;
  const { capture, cleanup } = await setupHook({
    sessions: [
      untitledSession('s-del'),
      untitledSession('s-dup'),
      { ...untitledSession('s-titled'), title: 'Already named' },
    ],
    providers: [providerA],
    activeProviderId: providerA.id,
    generateSessionTitle: async (_source, opts) => {
      calls += 1;
      signalRef = opts.signal;
      return pending.promise;
    },
  });

  try {
    // Titled chat skips both fallback and LLM.
    await act(async () => {
      await capture.ai!.autoTitleSession('s-titled', 'New prompt text');
    });
    assert.equal(calls, 0);
    assert.equal(capture.sessions.find((s) => s.id === 's-titled')?.title, 'Already named');

    // Deleting a session aborts in-flight generation and never resurrects it.
    let delTask!: Promise<void>;
    await act(async () => {
      delTask = capture.ai!.autoTitleSession('s-del', 'Delete me mid-flight');
    });
    assert.equal(calls, 1);
    await act(async () => {
      capture.ai!.deleteSession('s-del');
    });
    assert.equal(signalRef?.aborted, true);
    await act(async () => {
      pending.resolve('Ghost title');
      await delTask;
    });
    assert.equal(capture.sessions.some((s) => s.id === 's-del'), false);

    // Duplicate concurrent call for the same session only invokes LLM once.
    const pendingDup = deferred<string>();
    const dupHarness = await setupHook({
      sessions: [untitledSession('s-dup2')],
      providers: [providerA],
      activeProviderId: providerA.id,
      generateSessionTitle: async () => {
        calls += 1;
        return pendingDup.promise;
      },
    });
    try {
      let t1!: Promise<void>;
      let t2!: Promise<void>;
      await act(async () => {
        t1 = dupHarness.capture.ai!.autoTitleSession('s-dup2', 'First call');
        t2 = dupHarness.capture.ai!.autoTitleSession('s-dup2', 'Second call');
      });
      assert.equal(calls, 2);
      await act(async () => {
        pendingDup.resolve('Single Title');
        await Promise.all([t1, t2]);
      });
      assert.equal(dupHarness.capture.sessions.find((s) => s.id === 's-dup2')?.title, 'Single Title');
    } finally {
      await dupHarness.cleanup();
    }
  } finally {
    await cleanup();
  }
});

test('autoTitleSession respects autoLlmTitle=false and removeProvider clears dangling titleModel', async () => {
  let calls = 0;
  const { capture, cleanup } = await setupHook({
    sessions: [untitledSession('s-off')],
    providers: [providerA, providerB],
    activeProviderId: providerA.id,
    autoLlmTitle: false,
    titleModel: { providerId: providerB.id, modelId: 'gpt-4o-mini' },
    generateSessionTitle: async () => {
      calls += 1;
      return 'Should not run';
    },
  });

  try {
    await act(async () => {
      await capture.ai!.autoTitleSession('s-off', 'Fallback only please');
    });
    assert.equal(calls, 0);
    assert.equal(capture.sessions[0].title, 'Fallback only please');

    assert.deepEqual(capture.ai!.titleModel, { providerId: providerB.id, modelId: 'gpt-4o-mini' });
    await act(async () => {
      capture.ai!.removeProvider(providerB.id);
    });
    assert.equal(capture.ai!.titleModel, null);
  } finally {
    await cleanup();
  }
});

test('a queued regeneration preserves a title renamed before its request starts', async () => {
  const session = untitledSession();
  let calls = 0;
  const { capture, cleanup } = await setupHook({
    sessions: [session],
    providers: [providerA],
    activeProviderId: providerA.id,
    generateSessionTitle: async () => { calls += 1; return 'Generated'; },
  });
  try {
    await act(async () => { capture.ai!.updateSessionTitle(session.id, 'Manual'); });
    const result = await capture.ai!.regenerateSessionTitle(session.id, session.title);
    assert.deepEqual(result, { status: 'unchanged', title: 'Manual' });
    assert.equal(calls, 0);
    assert.equal(capture.sessions[0].title, 'Manual');
  } finally {
    await cleanup();
  }
});

test('manual rename uses history mode and applies its result with auto-title off', async () => {
  const session = { ...untitledSession(), title: 'Old title', agentId: 'opencode' as const };
  const { capture, cleanup } = await setupHook({
    sessions: [session],
    providers: [providerA, providerB],
    activeProviderId: providerA.id,
    autoLlmTitle: false,
    titleModel: { providerId: providerB.id, modelId: 'gpt-4o-mini' },
    generateSessionTitle: async (_source, opts) => {
      assert.equal(opts.mode, 'history');
      assert.equal(opts.config?.id, providerB.id);
      assert.equal(opts.namingPreference, 'Project name before issue');
      return 'New title';
    },
  });
  try {
    assert.equal(readTitleNamingPreference(), '');
    assert.equal(saveTitleNamingPreference('  Project name before issue  '), true);
    await act(async () => {
      assert.deepEqual(await capture.ai!.regenerateSessionTitle(session.id), {
        status: 'updated', title: 'New title',
      });
    });
    assert.equal(capture.sessions[0]?.title, 'New title');
    assert.equal(saveTitleNamingPreference('x'.repeat(900)), true);
    assert.equal(readTitleNamingPreference().length, 480);
    assert.equal(saveTitleNamingPreference(''), true);
    assert.equal(readTitleNamingPreference(), '');
  } finally {
    await cleanup();
  }
});

test('user titles stay protected even when named New Chat; AI regeneration requires exact approval', async () => {
  const session = untitledSession();
  let calls = 0;
  const { capture, cleanup } = await setupHook({
    sessions: [session], providers: [providerA], activeProviderId: providerA.id,
    generateSessionTitle: async () => { calls++; return 'AI replacement'; },
  });
  try {
    await act(async () => { capture.ai!.updateSessionTitle(session.id, 'New Chat'); });
    const titleStamp = capture.sessions[0].userTitleUpdatedAt!;
    assert.ok(titleStamp > 0);
    await act(async () => capture.ai!.autoTitleSession(session.id, 'Opening prompt'));
    assert.equal(capture.sessions[0].title, 'New Chat');
    assert.deepEqual(await capture.ai!.regenerateSessionTitle(session.id), { status: 'protected' });
    assert.equal(calls, 0);
    await act(async () => {
      assert.deepEqual(await capture.ai!.regenerateSessionTitle(session.id, 'New Chat', {
        title: 'New Chat', userTitleUpdatedAt: titleStamp,
      }), { status: 'updated', title: 'AI replacement' });
    });
    assert.ok(capture.sessions[0].userTitleUpdatedAt! > titleStamp);
    assert.deepEqual(await capture.ai!.regenerateSessionTitle(session.id), { status: 'protected' });
    assert.equal(calls, 1);
  } finally {
    await cleanup();
  }
});

test('manual regeneration does not claim success after a concurrent title change', async () => {
  const session = { ...untitledSession(), title: 'Old title' };
  const pending = deferred<string>();
  const { capture, cleanup } = await setupHook({
    sessions: [session], providers: [providerA], activeProviderId: providerA.id,
    generateSessionTitle: async () => pending.promise,
  });
  try {
    let result!: ReturnType<NonNullable<Capture['ai']>['regenerateSessionTitle']>;
    await act(async () => {
      result = capture.ai!.regenerateSessionTitle(session.id);
    });
    setLatestAISessionsSnapshot([{ ...session, title: 'Changed elsewhere' }]);
    await act(async () => {
      pending.resolve('AI title');
      assert.deepEqual(await result, { status: 'unchanged', title: 'Changed elsewhere' });
    });
  } finally {
    await cleanup();
  }
});

test('manual regeneration preserves batched streaming edits in this and other chats', async () => {
  const session = untitledSession('title-target');
  const other = untitledSession('other-chat');
  const pending = deferred<string>();
  const { capture, cleanup } = await setupHook({
    sessions: [session, other], providers: [providerA], activeProviderId: providerA.id,
    generateSessionTitle: async () => pending.promise,
  });
  try {
    const result = capture.ai!.regenerateSessionTitle(session.id);
    await act(async () => {
      capture.ai!.addMessageToSession(session.id, {
        id: 'stream', role: 'assistant', content: 'partial', timestamp: 2,
      });
      capture.ai!.updateMessageById(session.id, 'stream', message => ({ ...message, content: 'complete' }));
      capture.ai!.addMessageToSession(other.id, {
        id: 'other-stream', role: 'assistant', content: 'other reply', timestamp: 3,
      });
      pending.resolve('Generated title');
      assert.deepEqual(await result, { status: 'updated', title: 'Generated title' });
    });
    assert.equal(capture.sessions.find(s => s.id === session.id)?.messages.at(-1)?.content, 'complete');
    assert.equal(capture.sessions.find(s => s.id === other.id)?.messages.at(-1)?.content, 'other reply');
  } finally {
    await cleanup();
  }
});
