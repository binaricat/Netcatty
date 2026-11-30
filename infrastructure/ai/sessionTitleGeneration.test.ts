import test from 'node:test';
import assert from 'node:assert/strict';

import {
  buildFallbackTitle,
  buildTitlePrompt,
  normalizeGeneratedTitle,
  generateSessionLlmTitle,
  SESSION_TITLE_MAX_CHARS,
  type SessionTitleSource,
} from './sessionTitleGeneration.ts';
import type { ProviderConfig } from './types.ts';

const config: ProviderConfig = {
  id: 'p-title',
  providerId: 'openai',
  name: 'Title',
  enabled: true,
  defaultModel: 'small-model',
};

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
