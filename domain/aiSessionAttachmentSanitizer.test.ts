import assert from 'node:assert/strict';
import test from 'node:test';
import type { AISession } from '../infrastructure/ai/types';
import {
  estimateEncodedAttachmentBytes,
  MAX_AI_CHAT_ATTACHMENT_BYTES,
  sanitizeOversizedSessionAttachments,
} from './aiSessionAttachmentSanitizer';

function makeSession(messages: AISession['messages']): AISession {
  return {
    id: 'session-1',
    title: 'Test Session',
    agentId: 'catty',
    scope: { type: 'global' },
    messages,
    createdAt: 1,
    updatedAt: 1,
  };
}

test('estimateEncodedAttachmentBytes handles raw base64, padding, and data URLs accurately', () => {
  assert.equal(estimateEncodedAttachmentBytes(''), 0);
  // 1 byte -> 4 chars with ==
  assert.equal(estimateEncodedAttachmentBytes(Buffer.alloc(1).toString('base64')), 1);
  // 2 bytes -> 4 chars with =
  assert.equal(estimateEncodedAttachmentBytes(Buffer.alloc(2).toString('base64')), 2);
  // 3 bytes -> 4 chars with no padding
  assert.equal(estimateEncodedAttachmentBytes(Buffer.alloc(3).toString('base64')), 3);
  // Exact 20 MiB boundary
  const exact20MiBChars = Math.ceil(MAX_AI_CHAT_ATTACHMENT_BYTES / 3) * 4;
  // 20_971_520 % 3 === 2 -> ends with single '='
  const exact20MiBBase64 = 'A'.repeat(exact20MiBChars - 1) + '=';
  assert.equal(estimateEncodedAttachmentBytes(exact20MiBBase64), MAX_AI_CHAT_ATTACHMENT_BYTES);
  // 1 byte over 20 MiB (no padding)
  const over20MiBBase64 = 'A'.repeat(exact20MiBChars);
  assert.equal(estimateEncodedAttachmentBytes(over20MiBBase64), MAX_AI_CHAT_ATTACHMENT_BYTES + 1);
  // Base64 data URL
  assert.equal(
    estimateEncodedAttachmentBytes(`data:image/png;base64,${Buffer.alloc(12).toString('base64')}`),
    12,
  );
  // Non-base64 data URL
  assert.equal(estimateEncodedAttachmentBytes('data:text/plain,hello'), 5);
});

test('sanitizeOversizedSessionAttachments strips >maxBytes payloads while preserving metadata, message text, and smaller attachments', () => {
  const smallBase64 = Buffer.from('small-attachment').toString('base64');
  const oversizedBase64 = 'A'.repeat(400); // 300 decoded bytes > 200 byte test limit
  const oversizedDataUrl = `data:application/zip;base64,${'B'.repeat(400)}`;

  const session = makeSession([
    {
      id: 'm1',
      role: 'user',
      content: 'Please inspect these files',
      timestamp: 10,
      attachments: [
        {
          base64Data: smallBase64,
          mediaType: 'text/plain',
          filename: 'small.txt',
          previewText: 'hello',
          lineCount: 1,
        },
        {
          base64Data: oversizedBase64,
          dataUrl: oversizedDataUrl,
          mediaType: 'application/zip',
          filename: 'huge-dump.zip',
          filePath: '/tmp/huge-dump.zip',
        } as never,
      ],
      images: [
        {
          base64Data: oversizedBase64,
          mediaType: 'image/png',
          filename: 'huge-image.png',
        },
      ],
    },
    {
      id: 'm2',
      role: 'assistant',
      content: 'Sure!',
      timestamp: 20,
    },
  ]);

  const result = sanitizeOversizedSessionAttachments(session, 200);
  assert.equal(result.changed, true);
  assert.equal(result.strippedAttachmentCount, 2);
  assert.notEqual(result.session, session);

  // Message text and untouched assistant message preserved
  assert.equal(result.session.messages[0].content, 'Please inspect these files');
  assert.equal(result.session.messages[1], session.messages[1]);

  // Small attachment preserved intact
  const [smallAtt, hugeAtt] = result.session.messages[0].attachments!;
  assert.equal(smallAtt.base64Data, smallBase64);
  assert.equal(smallAtt.contentUnavailable, undefined);
  assert.equal(smallAtt.filename, 'small.txt');

  // Huge attachment stripped with metadata preserved
  assert.equal(hugeAtt.base64Data, '');
  assert.equal(hugeAtt.contentUnavailable, true);
  assert.equal(hugeAtt.filename, 'huge-dump.zip');
  assert.equal(hugeAtt.mediaType, 'application/zip');
  assert.equal(hugeAtt.filePath, '/tmp/huge-dump.zip');
  assert.equal('dataUrl' in hugeAtt, false);

  // Deprecated legacy `images` array also sanitized
  const [hugeImg] = result.session.messages[0].images!;
  assert.equal(hugeImg.base64Data, '');
  assert.equal(hugeImg.contentUnavailable, true);
  assert.equal(hugeImg.filename, 'huge-image.png');

  // Idempotent on second pass
  const second = sanitizeOversizedSessionAttachments(result.session, 200);
  assert.equal(second.changed, false);
  assert.equal(second.strippedAttachmentCount, 0);
  assert.equal(second.session, result.session);
});

test('sanitizeOversizedSessionAttachments returns original reference when all attachments are within limit', () => {
  const session = makeSession([
    {
      id: 'm1',
      role: 'user',
      content: 'normal chat',
      timestamp: 10,
      attachments: [
        {
          base64Data: Buffer.from('ok').toString('base64'),
          mediaType: 'text/plain',
          filename: 'note.txt',
        },
      ],
    },
  ]);

  const result = sanitizeOversizedSessionAttachments(session);
  assert.equal(result.changed, false);
  assert.equal(result.strippedAttachmentCount, 0);
  assert.equal(result.session, session);
});
