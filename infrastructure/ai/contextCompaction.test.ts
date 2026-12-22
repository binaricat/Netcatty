import test from "node:test";
import assert from "node:assert/strict";
import type { ModelMessage } from "ai";

import {
  buildCompactedMessages,
  estimateModelMessagesTokens,
  estimateUnknownTokens,
  findAdaptiveChatMessageCompactionSplitIndex,
  findAdaptiveCompactionSplitIndex,
  findSafeChatMessageCompactionSplitIndex,
  findSafeCompactionSplitIndex,
  formatMessagesForCompaction,
  prepareContextCompaction,
  resolveContextWindow,
  shouldCompactContext,
} from "./contextCompaction.ts";

test("shouldCompactContext waits until the prompt approaches the context window", () => {
  assert.equal(shouldCompactContext({ promptTokens: 70, contextWindow: 100, thresholdRatio: 0.85 }), false);
  assert.equal(shouldCompactContext({ promptTokens: 85, contextWindow: 100, thresholdRatio: 0.85 }), true);
});

test("shouldCompactContext uses dynamic threshold when ratio omitted", () => {
  assert.equal(shouldCompactContext({ promptTokens: 70, contextWindow: 100 }), true);
});

test("findSafeCompactionSplitIndex keeps recent messages intact", () => {
  const messages: ModelMessage[] = [
    { role: "user", content: "old 1" },
    { role: "assistant", content: "old 2" },
    { role: "user", content: "recent 1" },
    { role: "assistant", content: "recent 2" },
  ];

  assert.equal(findSafeCompactionSplitIndex(messages, 2), 2);
});

test("findSafeCompactionSplitIndex avoids orphaning a tool result", () => {
  const messages: ModelMessage[] = [
    { role: "user", content: "old" },
    {
      role: "assistant",
      content: [
        {
          type: "tool-call",
          toolCallId: "call-1",
          toolName: "run_command",
          input: { command: "pwd" },
        },
      ],
    },
    {
      role: "tool",
      content: [
        {
          type: "tool-result",
          toolCallId: "call-1",
          toolName: "run_command",
          output: { type: "text", value: "/tmp" },
        },
      ],
    },
    { role: "user", content: "recent" },
    { role: "assistant", content: "answer" },
  ];

  assert.equal(findSafeCompactionSplitIndex(messages, 3), 1);
});

test("findSafeChatMessageCompactionSplitIndex does not cut tool call/result pairs", () => {
  const messages = [
    { role: "user" },
    { role: "assistant", toolCalls: [{ id: "c1" }] },
    { role: "tool" },
    { role: "user" },
    { role: "assistant" },
    { role: "user" },
    { role: "assistant" },
    { role: "user" },
    { role: "assistant" },
    { role: "user" },
    { role: "assistant" },
    { role: "user" },
    { role: "assistant", toolCalls: [{ id: "c2" }] },
    { role: "tool" },
  ];
  // protect last 3 would land inside the final tool pair; pull boundary before assistant toolCalls
  assert.equal(findSafeChatMessageCompactionSplitIndex(messages, 3), 11);
  assert.equal(findSafeChatMessageCompactionSplitIndex(messages.slice(0, 8), 10), 0);
});

test("buildCompactedMessages places the summary before recent messages", () => {
  const recentMessages: ModelMessage[] = [
    { role: "user", content: "what next?" },
  ];

  const compacted = buildCompactedMessages({
    summary: "Earlier work is summarized here.",
    recentMessages,
  });

  assert.deepEqual(compacted, [
    {
      role: "user",
      content: "[Previous conversation summary]\n\nEarlier work is summarized here.\n\n[Continue with the recent messages below.]",
    },
    {
      role: "assistant",
      content: "I understand the previous conversation summary and will continue from the recent messages.",
    },
    { role: "user", content: "what next?" },
  ]);
});

test("prepareContextCompaction summarizes old messages and returns compacted context", async () => {
  const messages: ModelMessage[] = [
    { role: "user", content: "old ".repeat(40) },
    { role: "assistant", content: "older ".repeat(40) },
    { role: "user", content: "recent question" },
    { role: "assistant", content: "recent answer" },
  ];

  const result = await prepareContextCompaction({
    messages,
    contextWindow: 100,
    protectRecentMessages: 2,
    summarize: async (messagesToSummarize) => {
      assert.deepEqual(messagesToSummarize, messages.slice(0, 2));
      return "Summary of old messages.";
    },
  });

  assert.equal(result.didCompact, true);
  assert.equal(result.summary, "Summary of old messages.");
  assert.deepEqual(result.messages.slice(-2), messages.slice(-2));
});

test("prepareContextCompaction includes reserved request tokens in the compaction check", async () => {
  const messages: ModelMessage[] = [
    { role: "user", content: "short prompt" },
    { role: "assistant", content: "short answer" },
    { role: "user", content: "recent question" },
  ];

  const result = await prepareContextCompaction({
    messages,
    contextWindow: 40,
    reservedTokens: estimateUnknownTokens("large system prompt ".repeat(20)),
    protectRecentMessages: 1,
    summarize: async (messagesToSummarize) => {
      assert.deepEqual(messagesToSummarize, messages.slice(0, 2));
      return "System prompt forced compaction.";
    },
  });

  assert.equal(result.didCompact, true);
  assert.equal(result.summary, "System prompt forced compaction.");
});

test("prepareContextCompaction summarizes older tool results instead of dropping them first", async () => {
  const messages: ModelMessage[] = [
    { role: "user", content: "check disk usage" },
    {
      role: "assistant",
      content: [
        {
          type: "tool-call",
          toolCallId: "call-1",
          toolName: "run_command",
          input: { command: "df -h" },
        },
      ],
    },
    {
      role: "tool",
      content: [
        {
          type: "tool-result",
          toolCallId: "call-1",
          toolName: "run_command",
          output: { type: "text", value: "/dev/disk1 81% full" },
        },
      ],
    },
    { role: "assistant", content: "Disk is 81% full." },
    { role: "user", content: "old follow-up ".repeat(80) },
    { role: "assistant", content: "old answer ".repeat(80) },
    { role: "user", content: "recent question" },
    { role: "assistant", content: "recent answer" },
  ];

  const result = await prepareContextCompaction({
    messages,
    contextWindow: 120,
    protectRecentMessages: 2,
    summarize: async (messagesToSummarize) => {
      assert.match(formatMessagesForCompaction(messagesToSummarize), /81% full/);
      return "Earlier disk check showed /dev/disk1 was 81% full.";
    },
  });

  assert.equal(result.didCompact, true);
  assert.match(result.messages[0]?.content as string, /81% full/);
});

test("formatMessagesForCompaction redacts image and file payloads", () => {
  const imagePayload = "iVBORw0KGgo".repeat(200);
  const filePayload = "JVBERi0xLjQK".repeat(200);
  const formatted = formatMessagesForCompaction([
    {
      role: "user",
      content: [
        { type: "text", text: "Please inspect these attachments." },
        {
          type: "image",
          image: imagePayload,
          mediaType: "image/png",
        },
        {
          type: "file",
          data: filePayload,
          filename: "report.pdf",
          mediaType: "application/pdf",
        },
      ],
    },
  ]);

  assert.match(formatted, /Please inspect these attachments/);
  assert.match(formatted, /redacted image payload/);
  assert.match(formatted, /mediaType=image\/png/);
  assert.match(formatted, /redacted file payload/);
  assert.match(formatted, /filename=report\.pdf/);
  assert.doesNotMatch(formatted, new RegExp(imagePayload.slice(0, 40)));
  assert.doesNotMatch(formatted, new RegExp(filePayload.slice(0, 40)));
});

test("formatMessagesForCompaction keeps non-attachment data fields", () => {
  const formatted = formatMessagesForCompaction([
    {
      role: "tool",
      content: [
        {
          type: "tool-result",
          toolCallId: "call-1",
          toolName: "read_json",
          output: {
            type: "json",
            value: {
              data: {
                host: "prod-1",
                status: "healthy",
              },
            },
          },
        },
      ],
    },
  ]);

  assert.match(formatted, /prod-1/);
  assert.match(formatted, /healthy/);
  assert.doesNotMatch(formatted, /redacted data payload/);
});

test("formatMessagesForCompaction omits encrypted provider continuation metadata", () => {
  const ciphertext = "gAAAA".repeat(20_000);
  const formatted = formatMessagesForCompaction([
    {
      role: "assistant",
      content: [
        {
          type: "reasoning",
          text: "Checked the deployment state.",
          providerOptions: {
            openai: {
              itemId: "rs_secret",
              reasoningEncryptedContent: ciphertext,
            },
          },
        },
        {
          type: "tool-call",
          toolCallId: "call-1",
          toolName: "run_command",
          input: { command: "docker service ls" },
        },
      ],
    },
  ]);

  assert.match(formatted, /Checked the deployment state/);
  assert.match(formatted, /docker service ls/);
  assert.doesNotMatch(formatted, /reasoningEncryptedContent/);
  assert.doesNotMatch(formatted, /rs_secret/);
  assert.doesNotMatch(formatted, new RegExp(ciphertext.slice(0, 40)));
  assert.ok(formatted.length < 2_000);
});

test("estimateModelMessagesTokens counts multimodal and tool content", () => {
  const tokens = estimateModelMessagesTokens([
    { role: "user", content: [{ type: "text", text: "hello world" }] },
    {
      role: "tool",
      content: [
        {
          type: "tool-result",
          toolCallId: "call-1",
          toolName: "run_command",
          output: { type: "text", value: "result text" },
        },
      ],
    },
  ]);

  assert.ok(tokens >= 5);
});

test("resolveContextWindow prefers manual override, then fetched model metadata, then default", () => {
  assert.equal(
    resolveContextWindow({
      provider: {
        contextWindow: 262144,
        modelContextWindows: { "qwen/test": 131072 },
      },
      modelId: "qwen/test",
      defaultContextWindow: 128000,
    }),
    262144,
  );

  assert.equal(
    resolveContextWindow({
      provider: {
        modelContextWindows: { "qwen/test": 131072 },
      },
      modelId: "qwen/test",
      defaultContextWindow: 128000,
    }),
    131072,
  );

  assert.equal(
    resolveContextWindow({
      provider: {},
      modelId: "unknown",
      defaultContextWindow: 128000,
    }),
    128000,
  );
});

test("prepareContextCompaction dynamically reduces protectRecent on small windows when messages.length <= 10 (#4832)", async () => {
  const originalTask = "帮我写一篇完整的分布式缓存系统架构设计文档，包含 5 个核心章节。";
  const longChapter = "分布式缓存集群架构设计包含一致性哈希分片、主从复制与故障自动转移。".repeat(120);
  const messages: ModelMessage[] = [
    { role: "user", content: originalTask },
    { role: "assistant", content: longChapter },
    { role: "user", content: "继续" },
    { role: "assistant", content: longChapter },
    { role: "user", content: "继续" },
  ];
  assert.ok(messages.length <= 10);

  let summarizedMessages: ModelMessage[] = [];
  const result = await prepareContextCompaction({
    messages,
    contextWindow: 10_000,
    reservedTokens: 2_350,
    providerId: "openai",
    summarize: async (oldMessages) => {
      summarizedMessages = oldMessages;
      return `Summary preserving task: ${originalTask}`;
    },
  });

  assert.equal(result.didCompact, true);
  assert.equal(result.compactedCount, 4);
  assert.equal(result.retainedTailCount, 1);
  assert.equal(summarizedMessages.length, 4);
  assert.equal(summarizedMessages[0]?.content, originalTask);
  assert.deepEqual(result.messages.at(-1), { role: "user", content: "继续" });
  assert.match(String(result.messages[0]?.content), /分布式缓存系统架构设计文档/);
});

test("findAdaptiveCompactionSplitIndex never splits tool call/result pairs when shrinking protectRecent", () => {
  const messages: ModelMessage[] = [
    { role: "user", content: "inspect prod-1" },
    {
      role: "assistant",
      content: [{ type: "tool-call", toolCallId: "c1", toolName: "terminal_execute", input: { command: "df -h" } }],
    },
    {
      role: "tool",
      content: [{ type: "tool-result", toolCallId: "c1", toolName: "terminal_execute", output: { type: "text", value: "disk ".repeat(2000) } }],
    },
  ];
  const splitAt = findAdaptiveCompactionSplitIndex({
    messages,
    contextWindow: 10_000,
    reservedTokens: 2_000,
  });
  assert.equal(splitAt, 1);
});

test("findAdaptiveChatMessageCompactionSplitIndex compacts short chats under default protectRecent", () => {
  const fourMessages = [
    { role: "user" },
    { role: "assistant" },
    { role: "user" },
    { role: "assistant" },
  ];
  assert.equal(findAdaptiveChatMessageCompactionSplitIndex(fourMessages, 10, 0), 2);
  assert.equal(findAdaptiveChatMessageCompactionSplitIndex(fourMessages.slice(0, 2), 10, 0), 2);
  assert.equal(findAdaptiveChatMessageCompactionSplitIndex([{ role: "user" }], 10, 0), 0);
  assert.equal(findAdaptiveChatMessageCompactionSplitIndex(fourMessages.slice(0, 3), 10, 2), 0);
});

test("已有摘要且十条尾部消息仍超预算时，压缩范围要覆盖新的完整轮次", async () => {
  const messages = buildCompactedMessages({
    summary: "保留任务和第一章",
    recentMessages: Array.from({ length: 10 }, (_, i): ModelMessage => i % 2 === 0
      ? { role: "assistant", content: "新章节".repeat(1000) }
      : { role: "user", content: "继续" }),
  });
  const result = await prepareContextCompaction({
    messages,
    contextWindow: 10_000,
    reservedTokens: 2_350,
    summarize: async head => {
      assert.deepEqual(head, messages.slice(0, -1));
      return "保留任务和已经完成的六章";
    },
  });
  assert.equal(result.compactedCount, messages.length - 1);
  assert.deepEqual(result.messages.at(-1), messages.at(-1));
});

test("只有历史摘要和本轮请求时，避免重复压缩旧摘要或截断本轮", async () => {
  const messages = buildCompactedMessages({
    summary: "旧摘要".repeat(2000),
    recentMessages: [{ role: "user", content: "继续" }],
  });
  const result = await prepareContextCompaction({
    messages,
    contextWindow: 10_000,
    reservedTokens: 2_350,
    summarize: async () => assert.fail("旧摘要不能单独再次压缩"),
  });
  assert.equal(result.didCompact, false);
  assert.deepEqual(result.messages, messages);
});
