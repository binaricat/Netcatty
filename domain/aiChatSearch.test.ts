import assert from 'node:assert/strict';
import test from 'node:test';
import {
  findChatDialogueMatches,
  normalizeMarkdownForSearch,
  resolveActiveChatSearchIndex,
  stepChatSearchIndex,
} from './aiChatSearch';
import type { ChatMessage } from '../infrastructure/ai/types';

test('distinct unmatched backtick lengths remain literal and do not mask later code', () => {
  const input = Array.from({ length: 1000 }, (_, i) => 'a' + '`'.repeat(i + 2)).join(' ');
  assert.equal(normalizeMarkdownForSearch(input + ' then `__x__`'), input + ' then __x__');
});

function makeMsg(overrides: Partial<ChatMessage> & Pick<ChatMessage, 'id' | 'role' | 'content'>): ChatMessage {
  return {
    timestamp: 1_000,
    ...overrides,
  };
}

test('findChatDialogueMatches searches only user and assistant dialogue text', () => {
  const messages: ChatMessage[] = [
    makeMsg({
      id: 'u1',
      role: 'user',
      content: 'Check nginx error on prod',
      attachments: [
        {
          base64Data: '',
          mediaType: 'text/plain',
          filename: 'nginx-attachment.log',
          previewText: 'nginx error inside attachment',
        },
      ],
    }),
    makeMsg({
      id: 'a1',
      role: 'assistant',
      content: 'Found nginx config mismatch in nginx.conf.',
      thinking: 'Let me inspect nginx thinking trace',
      toolCalls: [{ id: 'tc1', name: 'terminal_execute', arguments: { command: 'nginx -t' } }],
      agentActivities: [{ id: 'act1', label: 'Web search: nginx 502', status: 'completed' }],
    }),
    makeMsg({
      id: 't1',
      role: 'tool',
      content: 'nginx: configuration file test failed',
      toolResults: [{ toolCallId: 'tc1', content: 'nginx error in tool output' }],
    }),
    makeMsg({
      id: 's1',
      role: 'system',
      content: 'System notice mentioning nginx',
    }),
  ];

  const result = findChatDialogueMatches(messages, 'nginx');
  assert.equal(result.truncated, false);
  assert.deepEqual(
    result.matches.map((m) => [m.messageId, m.role, m.occurrenceInMessage]),
    [
      ['u1', 'user', 0],
      ['a1', 'assistant', 0],
      ['a1', 'assistant', 1],
    ],
  );
  assert.equal(result.matchCountByMessageId.get('u1'), 1);
  assert.equal(result.matchCountByMessageId.get('a1'), 2);
  assert.equal(result.matchCountByMessageId.get('t1'), undefined);
  assert.equal(result.matchCountByMessageId.get('s1'), undefined);
});

test('findChatDialogueMatches respects caseSensitive option and ignores whitespace-only queries', () => {
  const messages: ChatMessage[] = [
    makeMsg({ id: 'u1', role: 'user', content: 'Nginx and NGINX and nginx' }),
  ];

  assert.equal(findChatDialogueMatches(messages, '').matches.length, 0);
  assert.equal(findChatDialogueMatches(messages, '   ').matches.length, 0);

  const insensitive = findChatDialogueMatches(messages, 'NGINX', { caseSensitive: false });
  assert.equal(insensitive.matches.length, 3);

  const sensitive = findChatDialogueMatches(messages, 'NGINX', { caseSensitive: true });
  assert.equal(sensitive.matches.length, 1);
  assert.equal(sensitive.matches[0].start, 10);
});

test('findChatDialogueMatches caps excessive results and flags truncated', () => {
  const messages: ChatMessage[] = [
    makeMsg({ id: 'a1', role: 'assistant', content: 'a'.repeat(50) }),
  ];
  const result = findChatDialogueMatches(messages, 'a', { maxMatches: 10 });
  assert.equal(result.matches.length, 10);
  assert.equal(result.truncated, true);
});

test('stepChatSearchIndex wraps forward and backward cleanly', () => {
  assert.equal(stepChatSearchIndex(-1, 0, 'next'), -1);
  assert.equal(stepChatSearchIndex(-1, 3, 'next'), 0);
  assert.equal(stepChatSearchIndex(-1, 3, 'prev'), 2);
  assert.equal(stepChatSearchIndex(0, 3, 'next'), 1);
  assert.equal(stepChatSearchIndex(2, 3, 'next'), 0);
  assert.equal(stepChatSearchIndex(0, 3, 'prev'), 2);
});

test('resolveActiveChatSearchIndex preserves the focused match across list updates', () => {
  const initial = findChatDialogueMatches(
    [
      makeMsg({ id: 'u1', role: 'user', content: 'alpha' }),
      makeMsg({ id: 'a1', role: 'assistant', content: 'alpha and alpha' }),
    ],
    'alpha',
  ).matches;

  // User focused the second occurrence in a1 (index 2).
  const focused = initial[2];
  // A new message prepends or appends; the same (messageId, occurrenceInMessage) stays selected.
  const updated = findChatDialogueMatches(
    [
      makeMsg({ id: 'u0', role: 'user', content: 'alpha earlier' }),
      makeMsg({ id: 'u1', role: 'user', content: 'alpha' }),
      makeMsg({ id: 'a1', role: 'assistant', content: 'alpha and alpha' }),
    ],
    'alpha',
  ).matches;

  assert.equal(resolveActiveChatSearchIndex(2, focused, updated), 3);
  assert.equal(resolveActiveChatSearchIndex(0, focused, []), -1);
});

test('findChatDialogueMatches normalizes assistant Markdown so counts match visible text', () => {
  const messages: ChatMessage[] = [
    makeMsg({
      id: 'a1',
      role: 'assistant',
      content: 'See [nginx](https://nginx.org) and **nginx** config in `nginx.conf`.',
    }),
  ];

  // Link URL `https://nginx.org` must not create a phantom extra match.
  const nginxMatches = findChatDialogueMatches(messages, 'nginx');
  assert.equal(nginxMatches.matches.length, 3);

  // Query spanning inline bold formatting matches visible text.
  const phraseMatches = findChatDialogueMatches(messages, 'nginx config');
  assert.equal(phraseMatches.matches.length, 1);
});

test('findChatDialogueMatches handles pathological unclosed brackets in linear time', () => {
  const pathological = '['.repeat(32_000) + ' needle';
  const start = performance.now();
  const result = findChatDialogueMatches(
    [makeMsg({ id: 'a1', role: 'assistant', content: pathological })],
    'needle',
  );
  const elapsedMs = performance.now() - start;
  assert.equal(result.matches.length, 1);
  assert.ok(elapsedMs < 250, `Expected linear-time normalization (<250ms), got ${elapsedMs.toFixed(1)}ms`);
});

test('findChatDialogueMatches preserves inline and fenced code literals during Markdown normalization', () => {
  const messages: ChatMessage[] = [
    makeMsg({
      id: 'a1',
      role: 'assistant',
      content: [
        'Override `__init__` or see [`__init__`](https://docs.python.org) and `[a](b)`.',
        '```python',
        'class App:',
        '    # keep comment and **kwargs verbatim',
        '    def __init__(self, **kwargs):',
        '        pass',
        '```',
      ].join('\n'),
    }),
  ];

  assert.equal(findChatDialogueMatches(messages, '__init__').matches.length, 3);
  assert.equal(findChatDialogueMatches(messages, '**kwargs').matches.length, 2);
  assert.equal(findChatDialogueMatches(messages, '[a](b)').matches.length, 1);
  assert.equal(findChatDialogueMatches(messages, '# keep comment').matches.length, 1);
});

test('findChatDialogueMatches handles repeated unterminated link destinations in linear time', () => {
  const pathological = '[x]('.repeat(16_000) + ' needle';
  const start = performance.now();
  const result = findChatDialogueMatches(
    [makeMsg({ id: 'a1', role: 'assistant', content: pathological })],
    'needle',
  );
  const elapsedMs = performance.now() - start;
  assert.equal(result.matches.length, 1);
  assert.ok(elapsedMs < 250, `Expected linear-time normalization (<250ms), got ${elapsedMs.toFixed(1)}ms`);
});

test('findChatDialogueMatches handles repeated empty-label link openers in linear time', () => {
  const pathological = '[]('.repeat(16_000) + ') needle';
  const start = performance.now();
  const result = findChatDialogueMatches(
    [makeMsg({ id: 'a1', role: 'assistant', content: pathological })],
    'needle',
  );
  const elapsedMs = performance.now() - start;
  assert.equal(result.matches.length, 1);
  assert.ok(elapsedMs < 250, `Expected linear-time normalization (<250ms), got ${elapsedMs.toFixed(1)}ms`);
});
