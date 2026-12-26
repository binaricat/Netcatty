import test from 'node:test';
import assert from 'node:assert/strict';
import { ToolOutputStore } from '../toolOutputStore';
import {
  applyConsumedSteerInjections,
  buildCattySteerModelMessages,
  mergeCattyTurnSkillsContexts,
  resolveCattySteerModelMessages,
  type ConsumedCattySteerInjection,
} from './cattyTurnDriver';

test('为纯文本步骤间插嘴构造标准用户消息', () => {
  const store = new ToolOutputStore();
  const messages = buildCattySteerModelMessages(
    [
      {
        userMessageId: 'u-1',
        userText: '先别重启服务，改为只看日志',
        prompt: '先别重启服务，改为只看日志',
      },
    ],
    'session-1',
    store,
  );

  assert.deepEqual(messages, [
    {
      role: 'user',
      content: '先别重启服务，改为只看日志',
    },
  ]);
});

test('为携带图片与文件附件的步骤间插嘴构造多模态用户消息', () => {
  const store = new ToolOutputStore();
  const messages = buildCattySteerModelMessages(
    [
      {
        userMessageId: 'u-2',
        userText: '看这两张图',
        prompt: '看这两张图',
        modelAttachments: [
          {
            base64Data: 'aW1hZ2U=',
            mediaType: 'image/png',
            filename: 'shot.png',
          },
          {
            base64Data: 'cGRm',
            mediaType: 'application/pdf',
            filename: 'doc.pdf',
          },
        ],
      },
    ],
    'session-1',
    store,
  );

  assert.deepEqual(messages, [
    {
      role: 'user',
      content: [
        { type: 'text', text: '看这两张图' },
        { type: 'file', data: 'aW1hZ2U=', mediaType: 'image/png' },
        { type: 'file', data: 'cGRm', mediaType: 'application/pdf', filename: 'doc.pdf' },
      ],
    },
  ]);
});

test('步骤间插嘴展开新选中的用户技能上下文，并跳过已注入过的重复上下文', async () => {
  const store = new ToolOutputStore();
  const injectedSkillsContexts = new Set<string>(['<skill name="already-loaded">keep</skill>']);
  const mockBridge = {
    aiUserSkillsBuildContext: async (_prompt: string, slugs?: string[]) => {
      if (slugs?.includes('deploy')) {
        return { ok: true, context: '<skill name="deploy">Run canary checks first.</skill>' };
      }
      if (slugs?.includes('already-loaded')) {
        return { ok: true, context: '<skill name="already-loaded">keep</skill>' };
      }
      return { ok: true, context: '' };
    },
  };

  const messages = await resolveCattySteerModelMessages(
    [
      {
        userMessageId: 'u-3',
        userText: '顺便部署到预发环境',
        prompt: '顺便部署到预发环境',
        selectedUserSkillSlugs: ['deploy'],
      },
      {
        userMessageId: 'u-4',
        userText: '再检查一次',
        prompt: '再检查一次',
        selectedUserSkillSlugs: ['already-loaded'],
      },
    ],
    {
      sessionId: 'session-1',
      toolOutputStore: store,
      bridge: mockBridge as never,
      injectedSkillsContexts,
    },
  );

  assert.deepEqual(messages, [
    {
      role: 'user',
      content: '<skill name="deploy">Run canary checks first.</skill>\n\n顺便部署到预发环境',
    },
    {
      role: 'user',
      content: '再检查一次',
    },
  ]);
});

test('跨多个工具步骤原位保留已消费的步骤间插嘴消息，防止后续 step 丢失插嘴指令', () => {
  const u0 = { role: 'user' as const, content: '排查 nginx 502' };
  const a0 = { role: 'assistant' as const, content: '先看状态' };
  const t0 = { role: 'tool' as const, content: [] };
  const s1 = { role: 'user' as const, content: '改为只看 error.log，不要重启' };
  const a1 = { role: 'assistant' as const, content: '好的，改为查看 error.log' };
  const t1 = { role: 'tool' as const, content: [] };
  const s2 = { role: 'user' as const, content: '顺便过滤最近 10 分钟' };
  const a2 = { role: 'assistant' as const, content: '继续过滤最近 10 分钟' };
  const t2 = { role: 'tool' as const, content: [] };

  const consumed: ConsumedCattySteerInjection[] = [];

  // Step 1 消费 s1（原始 SDK 消息长度为 3）
  consumed.push({ insertAtRawIndex: 3, modelMessages: [s1] });
  const step1Messages = applyConsumedSteerInjections([u0, a0, t0], consumed);
  assert.deepEqual(step1Messages, [u0, a0, t0, s1]);

  // Step 2 时 SDK 传回的是不含 s1 的 5 条原始消息，应原位还原 s1 并追加本步新消费的 s2
  consumed.push({ insertAtRawIndex: 5, modelMessages: [s2] });
  const step2Messages = applyConsumedSteerInjections([u0, a0, t0, a1, t1], consumed);
  assert.deepEqual(step2Messages, [u0, a0, t0, s1, a1, t1, s2]);

  // Step 3 无新插嘴，依然按原始时间顺序保留 s1 与 s2
  const step3Messages = applyConsumedSteerInjections([u0, a0, t0, a1, t1, a2, t2], consumed);
  assert.deepEqual(step3Messages, [u0, a0, t0, s1, a1, t1, s2, a2, t2]);
});

test('Catty 413/签名重试时合并保留初始与步骤间插嘴新展开的用户技能上下文', async () => {
  const store = new ToolOutputStore();
  const initialSkills = '<skill name="base">Base rule</skill>';
  const injectedSkillsContexts = new Set<string>([initialSkills]);
  const extraSteerSkillsContexts: string[] = [];
  const mockBridge = {
    aiUserSkillsBuildContext: async (_prompt: string, slugs?: string[]) => {
      if (slugs?.includes('canary')) {
        return { ok: true, context: '<skill name="canary">Canary first</skill>' };
      }
      return { ok: true, context: '' };
    },
  };

  await resolveCattySteerModelMessages(
    [
      {
        userMessageId: 'u-retry-1',
        userText: '走灰度发布',
        prompt: '走灰度发布',
        selectedUserSkillSlugs: ['canary'],
      },
    ],
    {
      sessionId: 'session-retry',
      toolOutputStore: store,
      bridge: mockBridge as never,
      injectedSkillsContexts,
      onNewSkillsContext: (ctx) => extraSteerSkillsContexts.push(ctx),
    },
  );

  assert.equal(
    mergeCattyTurnSkillsContexts(initialSkills, [...extraSteerSkillsContexts, initialSkills]),
    '<skill name="base">Base rule</skill>\n\n<skill name="canary">Canary first</skill>',
  );
});
