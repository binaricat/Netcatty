import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applySessionTitleIfCurrent,
  buildFallbackTitle,
  canAutoTitleSession,
  resolveCattyEffectiveModel,
  resolveEffectiveTitleModelConfig,
  SESSION_TITLE_MAX_CHARS,
  SESSION_TITLE_PLACEHOLDER,
} from './aiSessionTitle.ts';
import type { AISession, ProviderConfig } from '../infrastructure/ai/types.ts';

const makeProvider = (overrides: Partial<ProviderConfig> = {}): ProviderConfig => ({
  id: 'p-1',
  providerId: 'openai',
  name: 'OpenAI',
  enabled: true,
  defaultModel: 'gpt-4o',
  ...overrides,
});

const makeSession = (overrides: Partial<AISession> = {}): AISession => ({
  id: 's-1',
  title: SESSION_TITLE_PLACEHOLDER,
  agentId: 'catty',
  scope: { type: 'global' },
  messages: [],
  createdAt: 1,
  updatedAt: 1,
  ...overrides,
});

test('buildFallbackTitle normalizes whitespace and truncates cleanly', () => {
  assert.equal(buildFallbackTitle('  check\n\tdisk  usage '), 'check disk usage');
  assert.equal(
    buildFallbackTitle('a'.repeat(SESSION_TITLE_MAX_CHARS + 5)),
    `${'a'.repeat(SESSION_TITLE_MAX_CHARS)}...`,
  );
  // Surrogate pair boundary: 50 emoji should not split mid-surrogate.
  const emoji = '🚀'.repeat(SESSION_TITLE_MAX_CHARS + 2);
  assert.equal(buildFallbackTitle(emoji), `${'🚀'.repeat(SESSION_TITLE_MAX_CHARS)}...`);
});

test('canAutoTitleSession accepts empty or placeholder titles only', () => {
  assert.equal(canAutoTitleSession(undefined), false);
  assert.equal(canAutoTitleSession(makeSession({ title: '' })), true);
  assert.equal(canAutoTitleSession(makeSession({ title: SESSION_TITLE_PLACEHOLDER })), true);
  assert.equal(canAutoTitleSession(makeSession({ title: 'Existing title' })), false);
});

test('applySessionTitleIfCurrent updates atomically only when expected title matches', () => {
  const initial = [makeSession({ id: 's-1', title: SESSION_TITLE_PLACEHOLDER, updatedAt: 10 })];

  // Phase 1: placeholder -> fallback.
  const phase1 = applySessionTitleIfCurrent(initial, 's-1', 'Check nginx logs', undefined, 20);
  assert.equal(phase1.updated, true);
  assert.equal(phase1.sessions[0].title, 'Check nginx logs');
  assert.equal(phase1.sessions[0].updatedAt, 20);

  // User renamed before Phase 2 settles -> Phase 2 must NOT overwrite.
  const renamed = [{ ...phase1.sessions[0], title: 'Prod nginx audit', updatedAt: 30 }];
  const rejected = applySessionTitleIfCurrent(renamed, 's-1', 'Nginx Log Check', 'Check nginx logs', 40);
  assert.equal(rejected.updated, false);
  assert.equal(rejected.sessions, renamed);
  assert.equal(rejected.sessions[0].title, 'Prod nginx audit');

  // Matching expected title -> Phase 2 succeeds.
  const promoted = applySessionTitleIfCurrent(phase1.sessions, 's-1', 'Nginx Log Check', 'Check nginx logs', 40);
  assert.equal(promoted.updated, true);
  assert.equal(promoted.sessions[0].title, 'Nginx Log Check');
  assert.equal(promoted.sessions[0].updatedAt, 40);

  // Identical nextTitle is a no-op (does not bump updatedAt).
  const noop = applySessionTitleIfCurrent(phase1.sessions, 's-1', 'Check nginx logs', 'Check nginx logs', 50);
  assert.equal(noop.updated, false);
  assert.equal(noop.sessions[0].updatedAt, 20);
});

test('resolveCattyEffectiveModel and resolveEffectiveTitleModelConfig match Catty inheritance', () => {
  const cheap = makeProvider({ id: 'p-cheap', name: 'DeepSeek', defaultModel: 'deepseek-chat' });
  const main = makeProvider({ id: 'p-main', name: 'Anthropic', providerId: 'anthropic', defaultModel: 'claude-sonnet' });
  const disabled = makeProvider({ id: 'p-off', name: 'Disabled', enabled: false, defaultModel: 'm-off' });
  const providers = [cheap, main, disabled];

  const catty = resolveCattyEffectiveModel({
    providers,
    activeProviderId: 'p-cheap',
    activeModelId: 'deepseek-chat',
    agentProviderMap: { catty: 'p-main' },
    agentModelMap: { catty: 'claude-opus' },
  });
  assert.equal(catty.provider?.id, 'p-main');
  assert.equal(catty.modelId, 'claude-opus');

  // titleModel === null inherits Catty's effective provider/model, NOT providers[0].
  const inherited = resolveEffectiveTitleModelConfig({
    titleModel: null,
    providers,
    activeProviderId: 'p-cheap',
    activeModelId: 'deepseek-chat',
    agentProviderMap: { catty: 'p-main' },
    agentModelMap: { catty: 'claude-opus' },
  });
  assert.equal(inherited?.id, 'p-main');
  assert.equal(inherited?.defaultModel, 'claude-opus');

  // Explicit titleModel overrides Catty.
  const explicit = resolveEffectiveTitleModelConfig({
    titleModel: { providerId: 'p-cheap', modelId: 'deepseek-chat' },
    providers,
    activeProviderId: 'p-main',
    activeModelId: 'claude-opus',
    agentProviderMap: {},
    agentModelMap: {},
  });
  assert.equal(explicit?.id, 'p-cheap');
  assert.equal(explicit?.defaultModel, 'deepseek-chat');

  // Incomplete or disabled explicit config never mixes provider/model or falls back silently.
  assert.equal(
    resolveEffectiveTitleModelConfig({
      titleModel: { providerId: 'p-cheap', modelId: '' },
      providers,
      activeProviderId: 'p-main',
      activeModelId: 'claude-opus',
      agentProviderMap: {},
      agentModelMap: {},
    }),
    null,
  );
  assert.equal(
    resolveEffectiveTitleModelConfig({
      titleModel: { providerId: 'p-off', modelId: 'm-off' },
      providers,
      activeProviderId: 'p-main',
      activeModelId: 'claude-opus',
      agentProviderMap: {},
      agentModelMap: {},
    }),
    null,
  );
});
