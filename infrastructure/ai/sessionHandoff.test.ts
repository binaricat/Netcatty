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
            id: 'target-a', name: 'terminal_execute', arguments: { sessionId: 'ssh-alpha', command: 'pwd' },
          },
          {
            id: 'target-b', name: 'terminal_execute', arguments: { sessionId: 'ssh-beta', command: 'pwd' },
          },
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
  assert.match(localSummary, /ssh-alpha.*pwd/);
  assert.match(localSummary, /ssh-beta.*pwd/);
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
  assert.match(capturedPrompt, /ssh-alpha.*pwd/);
  assert.match(capturedPrompt, /ssh-beta.*pwd/);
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

test('handoff metadata cannot put redacted title credentials back into a draft', () => {
  const draft = formatHandoffDraftPrompt({
    sourceSessionTitle: 'S3 password=exampleSessionSecret',
    noteTitle: 'API password=exampleNoteSecret',
    summary: 'Continue the investigation',
  });
  assert.doesNotMatch(draft, /exampleSessionSecret|exampleNoteSecret/);
  assert.match(draft, /Continue the investigation/);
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

test('handoff summaries include redacted terminal/note attachments and strip source archive handles', async () => {
  const session: AISession = {
    ...makeSession(),
    contextCompaction: {
      summary: 'Earlier output saved at handleId=tool-output-src-999; check tool-output-old-123.',
      compactedMessageCount: 1,
    },
    messages: [
      {
        id: 'm_att',
        role: 'user',
        content: 'Fix the attached error and check the note',
        timestamp: 1_000,
        attachments: [
          {
            base64Data: Buffer.from('ECONNRESET with Authorization: Bearer sk-secret-attach-1234567890').toString('base64'),
            mediaType: 'text/plain',
            filename: 'terminal-selection.txt',
            terminalSelection: true,
          },
          {
            base64Data: '',
            mediaType: 'text/markdown',
            filename: 'deploy-runbook.md',
            vaultNoteId: 'note-runbook-7',
            vaultNoteTitle: 'Deploy Runbook',
          },
        ],
      },
      {
        id: 'm_reply',
        role: 'assistant',
        content: 'Archived full output in handleId=tool-output-abc-42.',
        timestamp: 2_000,
      },
    ],
  };

  const localSummary = buildLocalHandoffSummary(session);
  assert.match(localSummary, /ECONNRESET/);
  assert.match(localSummary, /Deploy Runbook/);
  assert.match(localSummary, /note-runbook-7/);
  assert.doesNotMatch(localSummary, /sk-secret-attach-1234567890/);
  assert.doesNotMatch(localSummary, /tool-output-src-999/);
  assert.doesNotMatch(localSummary, /tool-output-old-123/);
  assert.doesNotMatch(localSummary, /tool-output-abc-42/);

  let capturedPrompt = '';
  const provider: ProviderConfig = {
    id: 'p1',
    providerId: 'openai',
    name: 'OpenAI',
    apiKey: 'test-key',
    defaultModel: 'gpt-4o-mini',
    enabled: true,
  };
  await generateSessionHandoffSummary(session, {
    config: provider,
    createModelImpl: () => ({} as never),
    generateTextImpl: (async (opts: { prompt?: string }) => {
      capturedPrompt = String(opts.prompt ?? '');
      return { text: '### Goal\nFixed' };
    }) as never,
  });

  assert.match(capturedPrompt, /ECONNRESET/);
  assert.match(capturedPrompt, /Deploy Runbook/);
  assert.doesNotMatch(capturedPrompt, /sk-secret-attach-1234567890/);
  assert.doesNotMatch(capturedPrompt, /tool-output-src-999/);
  assert.doesNotMatch(capturedPrompt, /tool-output-abc-42/);
});

test('buildLocalHandoffSummary prioritizes latest reply and tools when earlier sections exceed total budget', () => {
  const longText = (prefix: string, len: number) => `${prefix} ${'x'.repeat(len)}`;
  const session: AISession = {
    ...makeSession(),
    contextCompaction: {
      summary: longText('COMPACTED_HISTORY', 2_000),
      compactedMessageCount: 10,
    },
    messages: [
      { id: 'u0', role: 'user', content: longText('OPENING_GOAL', 600), timestamp: 1 },
      { id: 'u1', role: 'user', content: longText('FOLLOWUP_1', 400), timestamp: 2 },
      { id: 'u2', role: 'user', content: longText('FOLLOWUP_2', 400), timestamp: 3 },
      { id: 'u3', role: 'user', content: longText('FOLLOWUP_3', 400), timestamp: 4 },
      { id: 'u4', role: 'user', content: longText('FOLLOWUP_4', 400), timestamp: 5 },
      { id: 'u5', role: 'user', content: longText('FOLLOWUP_5', 400), timestamp: 6 },
      { id: 'a1', role: 'assistant', content: longText('OLDER_REPLY_1', 1_000), timestamp: 7 },
      { id: 'a2', role: 'assistant', content: longText('OLDER_REPLY_2', 1_000), timestamp: 8 },
      {
        id: 'a3',
        role: 'assistant',
        content: 'CURRENT_BLOCKER: TLS cert expired on edge-prod-02; renew before deploy.',
        timestamp: 9,
        toolCalls: [{ id: 'tc1', name: 'terminal_execute', arguments: { command: 'certbot renew --dry-run' } }],
      },
    ],
  };

  const summary = buildLocalHandoffSummary(session);
  assert.ok(summary.length <= 6_000);
  assert.match(summary, /CURRENT_BLOCKER: TLS cert expired on edge-prod-02/);
  assert.match(summary, /certbot renew --dry-run/);
  assert.match(summary, /### Key Tools \/ Commands/);
  assert.match(summary, /### Next Steps/);
});

test('handoff summaries include redacted persisted turn errorInfo even when message content is empty', async () => {
  const session: AISession = {
    ...makeSession(),
    messages: [
      { id: 'u1', role: 'user', content: 'Deploy the staging release', timestamp: 1_000 },
      {
        id: 'a1',
        role: 'assistant',
        content: '',
        timestamp: 2_000,
        errorInfo: {
          message: 'Upstream 502 while calling API with Authorization: Bearer sk-err-secret-9876543210',
        },
      },
    ],
  };

  const localSummary = buildLocalHandoffSummary(session);
  assert.match(localSummary, /\[Turn error:/);
  assert.match(localSummary, /Upstream 502/);
  assert.doesNotMatch(localSummary, /sk-err-secret-9876543210/);

  let capturedPrompt = '';
  const provider: ProviderConfig = {
    id: 'p1',
    providerId: 'openai',
    name: 'OpenAI',
    apiKey: 'test-key',
    defaultModel: 'gpt-4o-mini',
    enabled: true,
  };
  await generateSessionHandoffSummary(session, {
    config: provider,
    createModelImpl: () => ({} as never),
    generateTextImpl: (async (opts: { prompt?: string }) => {
      capturedPrompt = String(opts.prompt ?? '');
      return { text: '### Goal\nRecover deploy' };
    }) as never,
  });

  assert.match(capturedPrompt, /\[Turn error:/);
  assert.match(capturedPrompt, /Upstream 502/);
  assert.doesNotMatch(capturedPrompt, /sk-err-secret-9876543210/);
});
