import assert from 'node:assert/strict';
import test from 'node:test';
import {
  buildHandoffVaultNote,
  buildLocalHandoffSummary,
  formatHandoffDraftPrompt,
  generateSessionHandoffSummary,
  HANDOFF_VAULT_NOTE_TAG,
} from './sessionHandoff';
import { getHandoffSlashCommandArg, getSystemSlashCommand } from './quickMessages';
import type { AISession, ProviderConfig } from './types';

function makeSession(overrides: Partial<AISession> = {}): AISession {
  return {
    id: 'ai_source_1',
    title: 'Investigate WebDAV sync stall',
    agentId: 'codex',
    scope: { type: 'workspace', targetId: 'ws-1', hostIds: ['host-a', 'host-b'] },
    messages: [
      {
        id: 'm1',
        role: 'user',
        content: 'Please diagnose why WebDAV sync stalls on large vaults.',
        timestamp: 1_000,
      },
      {
        id: 'm2',
        role: 'assistant',
        content: 'Checked WebDAV logs and confirmed Range probe avoids full readback.',
        toolCalls: [
          { id: 'tc1', name: 'terminal_execute', arguments: { command: 'tail -n 50 /var/log/webdav.log' } },
        ],
        timestamp: 2_000,
      },
      {
        id: 'm3',
        role: 'user',
        content: 'Next please verify incremental shard uploads.',
        timestamp: 3_000,
      },
    ],
    createdAt: 1_000,
    updatedAt: 3_000,
    ...overrides,
  };
}

test('buildLocalHandoffSummary extracts goal, recent requests, findings, and tools deterministically', () => {
  const summary = buildLocalHandoffSummary(makeSession());
  assert.match(summary, /### Goal/);
  assert.match(summary, /WebDAV sync stalls/);
  assert.match(summary, /### Recent User Requests/);
  assert.match(summary, /incremental shard uploads/);
  assert.match(summary, /### Latest Findings & Progress/);
  assert.match(summary, /Range probe avoids full readback/);
  assert.match(summary, /### Key Tools \/ Commands/);
  assert.match(summary, /tail -n 50 \/var\/log\/webdav\.log/);
});

test('buildLocalHandoffSummary and LLM transcript redact tool secrets and mark denied/failed tools', async () => {
  const secretToken = 'sk-proj-1234567890abcdef1234567890abcdef';
  const session = makeSession({
    messages: [
      {
        id: 'm1',
        role: 'user',
        content: 'Check API endpoint and clean up logs.',
        timestamp: 1_000,
      },
      {
        id: 'm2',
        role: 'assistant',
        content: 'Attempted API check and cleanup.',
        toolCalls: [
          {
            id: 'tc-secret',
            name: 'terminal_execute',
            arguments: { command: `curl -H "Authorization: Bearer ${secretToken}" https://api.example.com` },
          },
          {
            id: 'tc-denied',
            name: 'terminal_execute',
            arguments: { command: 'rm -rf /tmp/old-logs' },
          },
        ],
        toolResults: [
          { toolCallId: 'tc-secret', content: '200 OK', isError: false },
          { toolCallId: 'tc-denied', content: 'Command denied by user in Confirm mode', isError: true },
        ],
        timestamp: 2_000,
      },
    ],
  });

  const localSummary = buildLocalHandoffSummary(session);
  assert.doesNotMatch(localSummary, new RegExp(secretToken));
  assert.match(localSummary, /\[denied\] `rm -rf \/tmp\/old-logs`/);

  const config: ProviderConfig = {
    id: 'p1',
    providerId: 'openai',
    name: 'OpenAI',
    apiKey: 'sk-test',
    defaultModel: 'gpt-4o-mini',
    enabled: true,
  };
  let capturedPrompt = '';
  await generateSessionHandoffSummary(session, {
    config,
    createModelImpl: () => ({} as never),
    generateTextImpl: (async (args: { prompt?: string }) => {
      capturedPrompt = args.prompt ?? '';
      return { text: '### Goal\nChecked API.' };
    }) as never,
    privacyBridge: undefined,
  });
  assert.doesNotMatch(capturedPrompt, new RegExp(secretToken));
  assert.match(capturedPrompt, /\[denied\] `rm -rf \/tmp\/old-logs`/);
});

test('generateSessionHandoffSummary falls back to local extraction when no provider is configured', async () => {
  const result = await generateSessionHandoffSummary(makeSession(), { config: null });
  assert.equal(result.source, 'local');
  assert.match(result.content, /### Goal/);
});

test('generateSessionHandoffSummary uses LLM when configured and falls back cleanly on error', async () => {
  const config: ProviderConfig = {
    id: 'p1',
    providerId: 'openai',
    name: 'OpenAI',
    apiKey: 'sk-test',
    defaultModel: 'gpt-5.1',
    enabled: true,
  };

  let capturedSystem = '';
  let capturedRequestContext: { chatSessionId?: string } | undefined;
  let capturedProviderOptions: Record<string, unknown> | undefined;
  const llmResult = await generateSessionHandoffSummary(makeSession(), {
    config,
    language: 'zh-CN',
    createModelImpl: ((_cfg: ProviderConfig, ctx?: { chatSessionId?: string }) => {
      capturedRequestContext = ctx;
      return {} as never;
    }) as never,
    generateTextImpl: (async (args: { system?: string; providerOptions?: Record<string, unknown> }) => {
      capturedSystem = args.system ?? '';
      capturedProviderOptions = args.providerOptions;
      return { text: '### Goal\nDiagnose WebDAV sync.' };
    }) as never,
    privacyBridge: undefined,
  });
  assert.equal(llmResult.source, 'llm');
  assert.match(llmResult.content, /Diagnose WebDAV sync/);
  assert.match(capturedSystem, /Simplified Chinese/);
  assert.equal(capturedRequestContext?.chatSessionId, 'ai_source_1');
  const openaiOpts = capturedProviderOptions?.openai as { reasoningEffort?: string } | undefined;
  assert.notEqual(openaiOpts?.reasoningEffort, 'gpt-5.1');

  const fallbackResult = await generateSessionHandoffSummary(makeSession(), {
    config,
    createModelImpl: () => ({} as never),
    generateTextImpl: (async () => {
      throw new Error('network error');
    }) as never,
    privacyBridge: undefined,
  });
  assert.equal(fallbackResult.source, 'local');
  assert.match(fallbackResult.content, /### Goal/);
});

test('generateSessionHandoffSummary rethrows AbortError when signal is aborted', async () => {
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(
    generateSessionHandoffSummary(makeSession(), {
      config: null,
      signal: controller.signal,
    }),
    (error: unknown) => error instanceof Error && error.name === 'AbortError',
  );
});

test('formatHandoffDraftPrompt and buildHandoffVaultNote preserve session and note linkage', () => {
  const session = makeSession();
  const note = buildHandoffVaultNote({
    session,
    summary: '### Goal\nShip sharded sync',
    now: 1_700_000_000_000,
    generateId: () => 'note_123',
  });
  assert.equal(note.id, 'note_123');
  assert.equal(note.title, 'Handoff: Investigate WebDAV sync stall');
  assert.deepEqual(note.tags, [HANDOFF_VAULT_NOTE_TAG]);
  assert.deepEqual(note.linkedHostIds, ['host-a', 'host-b']);
  assert.match(note.content, /ai_source_1/);

  const updated = buildHandoffVaultNote({
    session,
    summary: '### Goal\nUpdated summary',
    existingNote: { ...note, tags: ['ops', HANDOFF_VAULT_NOTE_TAG] },
    now: 1_700_000_005_000,
  });
  assert.equal(updated.id, 'note_123');
  assert.equal(updated.createdAt, 1_700_000_000_000);
  assert.equal(updated.updatedAt, 1_700_000_005_000);
  assert.deepEqual(updated.tags, ['ops', HANDOFF_VAULT_NOTE_TAG]);

  const draftText = formatHandoffDraftPrompt({
    sourceSessionTitle: session.title,
    sourceSessionId: session.id,
    summary: '### Goal\nShip sharded sync',
    noteTitle: note.title,
  });
  assert.match(draftText, /\[Session Handoff Summary\]/);
  assert.match(draftText, /Investigate WebDAV sync stall/);
  assert.match(draftText, /Handoff: Investigate WebDAV sync stall/);
});

test('handoff slash command parser recognizes /handoff and /handoff save', () => {
  assert.equal(getSystemSlashCommand('/handoff'), 'handoff');
  assert.equal(getSystemSlashCommand('/handoff save'), 'handoff');
  assert.equal(getHandoffSlashCommandArg('/handoff'), '');
  assert.equal(getHandoffSlashCommandArg('/handoff save'), 'save');
});
