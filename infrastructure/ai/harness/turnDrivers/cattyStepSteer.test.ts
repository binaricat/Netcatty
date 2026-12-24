import test from 'node:test';
import assert from 'node:assert/strict';
import { ToolOutputStore } from '../toolOutputStore';
import { buildCattySteerModelMessages } from './cattyTurnDriver';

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
