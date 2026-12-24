import test from 'node:test';
import assert from 'node:assert/strict';
import { ToolOutputStore } from '../toolOutputStore';
import { buildCattySteerModelMessages, resolveCattySteerModelMessages } from './cattyTurnDriver';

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
