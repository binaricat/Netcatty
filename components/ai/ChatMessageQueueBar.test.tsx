import test from 'node:test';
import assert from 'node:assert/strict';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { TooltipProvider } from '../ui/tooltip';
import { ChatMessageQueueBar } from './ChatMessageQueueBar';
import ChatInput from './ChatInput';
import type { QueuedChatMessage } from '../../domain/aiMidTurnDelivery';

const identityT = (key: string) => key;

function makeItem(overrides: Partial<QueuedChatMessage> = {}): QueuedChatMessage {
  return {
    id: overrides.id ?? 'q-1',
    sessionId: overrides.sessionId ?? 's-1',
    text: overrides.text ?? '检查 nginx 日志',
    attachments: overrides.attachments ?? [],
    selectedUserSkillSlugs: overrides.selectedUserSkillSlugs ?? [],
    createdAt: overrides.createdAt ?? 1000,
    deliveryState: overrides.deliveryState ?? 'queued',
    ...(overrides.fallbackReason ? { fallbackReason: overrides.fallbackReason } : {}),
  };
}

test('队列条展示待插嘴、失败转排队条目以及重编辑、移除和清空操作', () => {
  const html = renderToStaticMarkup(
    <TooltipProvider>
      <ChatMessageQueueBar
        items={[
          makeItem({ id: 'q-1', text: '第一步插嘴', deliveryState: 'pending-steer' }),
          makeItem({ id: 'q-2', text: '失败转排队', deliveryState: 'steer-fallback', fallbackReason: 'not-steerable' }),
        ]}
        isStreaming={true}
        isPaused={false}
        onEditItem={() => {}}
        onRemoveItem={() => {}}
        onClearAll={() => {}}
        onSendNextNow={() => {}}
        t={identityT}
      />
    </TooltipProvider>,
  );

  assert.match(html, /data-testid="ai-chat-message-queue"/);
  assert.match(html, /第一步插嘴/);
  assert.match(html, /失败转排队/);
  assert.match(html, /ai\.midTurn\.badgePendingSteer/);
  assert.match(html, /ai\.midTurn\.badgeSteerFallback/);
  assert.match(html, /aria-label="ai\.midTurn\.queueEditItem"/);
  assert.match(html, /aria-label="ai\.midTurn\.queueRemoveItem"/);
  assert.match(html, /aria-label="ai\.midTurn\.queueClearAll"/);
  // 流式输出中不显示“立即发送”按钮
  assert.doesNotMatch(html, /aria-label="ai\.midTurn\.queueSendNext"/);
});

test('手动停止暂停队列时展示“立即发送”按钮', () => {
  const html = renderToStaticMarkup(
    <TooltipProvider>
      <ChatMessageQueueBar
        items={[makeItem({ id: 'q-1', text: '暂停后保留的消息' })]}
        isStreaming={false}
        isPaused={true}
        onEditItem={() => {}}
        onRemoveItem={() => {}}
        onClearAll={() => {}}
        onSendNextNow={() => {}}
        t={identityT}
      />
    </TooltipProvider>,
  );

  assert.match(html, /ai\.midTurn\.queueTitlePaused/);
  assert.match(html, /aria-label="ai\.midTurn\.queueSendNext"/);
});

test('ChatInput 按 Agent 能力渲染插嘴 checkbox 状态与流式提交按钮', () => {
  // 支持插嘴且勾选插嘴
  const steerHtml = renderToStaticMarkup(
    <TooltipProvider>
      <ChatInput
        value="新意图"
        onChange={() => {}}
        onSend={() => {}}
        isStreaming={true}
        canMidTurnSubmit={true}
        midTurnSupportsSteer={true}
        midTurnDeliveryMode="steer"
        onMidTurnDeliveryModeChange={() => {}}
      />
    </TooltipProvider>,
  );
  assert.match(steerHtml, /data-testid="ai-mid-turn-steer-checkbox"[^>]*checked=""/);
  assert.doesNotMatch(steerHtml, /data-testid="ai-mid-turn-steer-checkbox"[^>]*disabled=""/);
  assert.match(steerHtml, /aria-label="ai\.midTurn\.steerAction"/);

  // 不支持插嘴：checkbox 置灰禁用，流式期间仍允许排队提交
  const queueOnlyHtml = renderToStaticMarkup(
    <TooltipProvider>
      <ChatInput
        value="排队内容"
        onChange={() => {}}
        onSend={() => {}}
        isStreaming={true}
        canMidTurnSubmit={true}
        midTurnSupportsSteer={false}
        midTurnDeliveryMode="queue"
        onMidTurnDeliveryModeChange={() => {}}
      />
    </TooltipProvider>,
  );
  assert.match(queueOnlyHtml, /data-testid="ai-mid-turn-steer-checkbox"[^>]*disabled=""/);
  assert.doesNotMatch(queueOnlyHtml, /data-testid="ai-mid-turn-steer-checkbox"[^>]*checked=""/);
  assert.match(queueOnlyHtml, /aria-label="ai\.midTurn\.queueAction"/);
});
