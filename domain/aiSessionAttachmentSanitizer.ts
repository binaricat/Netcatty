import type { AISession, ChatMessage, ChatMessageAttachment } from '../infrastructure/ai/types';

/** Maximum size for an AI chat attachment read into renderer memory (20 MiB). */
export const MAX_AI_CHAT_ATTACHMENT_BYTES = 20 * 1024 * 1024;

const MAX_DATA_URL_HEADER_SCAN = 256;

/**
 * Estimate decoded byte length of a base64 string or data URL in O(1) time
 * without allocating a copy of potentially huge strings.
 */
export function estimateEncodedAttachmentBytes(value: string): number {
  const totalLen = value.length;
  if (totalLen === 0) return 0;

  let payloadStart = 0;
  let isBase64 = true;

  if (value.startsWith('data:')) {
    const headerSlice = value.slice(0, Math.min(totalLen, MAX_DATA_URL_HEADER_SCAN));
    const commaIdx = headerSlice.indexOf(',');
    if (commaIdx !== -1) {
      payloadStart = commaIdx + 1;
      isBase64 = headerSlice.slice(0, commaIdx).toLowerCase().endsWith(';base64');
    }
  }

  const payloadLen = totalLen - payloadStart;
  if (payloadLen <= 0) return 0;
  if (!isBase64) return payloadLen;

  let padding = 0;
  if (payloadLen >= 2 && value.charCodeAt(totalLen - 1) === 61 && value.charCodeAt(totalLen - 2) === 61) {
    padding = 2;
  } else if (payloadLen >= 1 && value.charCodeAt(totalLen - 1) === 61) {
    padding = 1;
  }

  return Math.max(0, Math.floor((payloadLen * 3) / 4) - padding);
}

interface LegacyAttachmentRecord extends ChatMessageAttachment {
  dataUrl?: string;
}

function sanitizeAttachmentList(
  attachments: ChatMessageAttachment[] | undefined,
  maxBytes: number,
): { attachments: ChatMessageAttachment[] | undefined; strippedCount: number } {
  if (!Array.isArray(attachments) || attachments.length === 0) {
    return { attachments, strippedCount: 0 };
  }

  let strippedCount = 0;
  let nextAttachments: ChatMessageAttachment[] | null = null;

  for (let i = 0; i < attachments.length; i += 1) {
    const attachment = attachments[i] as LegacyAttachmentRecord | null | undefined;
    if (!attachment || typeof attachment !== 'object') continue;

    const base64Bytes =
      typeof attachment.base64Data === 'string'
        ? estimateEncodedAttachmentBytes(attachment.base64Data)
        : 0;
    const dataUrlBytes =
      typeof attachment.dataUrl === 'string'
        ? estimateEncodedAttachmentBytes(attachment.dataUrl)
        : 0;
    const previewOversized =
      typeof attachment.previewText === 'string' && attachment.previewText.length > maxBytes;

    if (base64Bytes <= maxBytes && dataUrlBytes <= maxBytes && !previewOversized) {
      continue;
    }

    if (!nextAttachments) {
      nextAttachments = attachments.slice();
    }

    const sanitized: LegacyAttachmentRecord = {
      ...attachment,
      base64Data: '',
      contentUnavailable: true,
    };
    if ('dataUrl' in sanitized) {
      delete sanitized.dataUrl;
    }
    if (previewOversized) {
      delete sanitized.previewText;
    }

    nextAttachments[i] = sanitized;
    strippedCount += 1;
  }

  return {
    attachments: nextAttachments ?? attachments,
    strippedCount,
  };
}

export interface SanitizeSessionAttachmentsResult {
  session: AISession;
  changed: boolean;
  strippedAttachmentCount: number;
}

/**
 * Strip oversized inline attachment payloads (> maxBytes) from a readable
 * legacy AI session while preserving message text, smaller attachments, and
 * attachment metadata (filename, mediaType, etc.).
 */
export function sanitizeOversizedSessionAttachments(
  session: AISession,
  maxBytes: number = MAX_AI_CHAT_ATTACHMENT_BYTES,
): SanitizeSessionAttachmentsResult {
  if (!session || !Array.isArray(session.messages) || session.messages.length === 0) {
    return { session, changed: false, strippedAttachmentCount: 0 };
  }

  let strippedAttachmentCount = 0;
  let nextMessages: ChatMessage[] | null = null;

  for (let i = 0; i < session.messages.length; i += 1) {
    const message = session.messages[i];
    if (!message || typeof message !== 'object') continue;

    const attachmentsResult = sanitizeAttachmentList(message.attachments, maxBytes);
    const imagesResult = sanitizeAttachmentList(message.images, maxBytes);
    const messageStripped = attachmentsResult.strippedCount + imagesResult.strippedCount;

    if (messageStripped === 0) continue;

    if (!nextMessages) {
      nextMessages = session.messages.slice();
    }

    const updatedMessage: ChatMessage = {
      ...message,
      ...(attachmentsResult.strippedCount > 0 ? { attachments: attachmentsResult.attachments } : {}),
      ...(imagesResult.strippedCount > 0 ? { images: imagesResult.attachments } : {}),
    };
    nextMessages[i] = updatedMessage;
    strippedAttachmentCount += messageStripped;
  }

  if (!nextMessages) {
    return { session, changed: false, strippedAttachmentCount: 0 };
  }

  return {
    session: {
      ...session,
      messages: nextMessages,
    },
    changed: true,
    strippedAttachmentCount,
  };
}
