/**
 * ChatMessageList - Renders the list of chat messages
 *
 * Claude-Code-style: user messages in bordered bubbles (right-aligned),
 * assistant responses as plain text (left-aligned, no border/bg).
 * No avatars. Thinking blocks are collapsible.
 */

import { AlertCircle, BookOpen, FileText, GitFork, RotateCcw, SquareTerminal, X, ZoomIn, ZoomOut } from 'lucide-react';
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import type { AISessionContextCompaction, ChatMessage, ToolCall as AgentToolCall } from '../../infrastructure/ai/types';
import { getForkableMessageIds } from '../../domain/aiSessionFork';
import { Dialog, DialogContent, DialogTitle } from '../ui/dialog';
import { Button } from '../ui/button';
import {
  Conversation,
  ConversationContent,
  ConversationScrollButton,
} from '../ai-elements/conversation';
import { useStickToBottomContext } from 'use-stick-to-bottom';
import { ChatFileReply } from './ChatFileReply';
import { Message, MessageContent } from '../ai-elements/messageShell';
import { warmAiMarkdownRenderer } from './aiMarkdownWarmup';
import { ToolCall } from '../ai-elements/tool-call';
import ThinkingBlock from './ThinkingBlock';
import AgentActivityGroup from './AgentActivityGroup';
import ToolCallGroup from './ToolCallGroup';
import { CodexUserInputCard } from './CodexUserInputCard';
import { CodebuddyElicitationCard } from './CodebuddyElicitationCard';
import {
  VaultArtifactNavigationProvider,
  type VaultArtifactNavSection,
} from './toolArtifacts/VaultArtifactNavigationContext';
import { parseRemoteDesktopToolArtifact } from './toolArtifacts/remoteDesktopToolArtifact';
import { RemoteDesktopArtifactToolResult } from './toolArtifacts/RemoteDesktopArtifactToolResult';
import { parseTerminalToolArtifact } from './toolArtifacts/terminalToolArtifact';
import { TerminalArtifactToolResult } from './toolArtifacts/TerminalArtifactToolResult';
import {
  inferArtifactToolNameFromCliArgs,
  normalizeArtifactToolName,
} from './toolArtifacts/toolArtifactNames';
import { parseVaultToolArtifact } from './toolArtifacts/vaultToolArtifact';
import { VaultArtifactToolResult } from './toolArtifacts/VaultArtifactToolResult';
import { parsePluginToolArtifact } from './toolArtifacts/pluginToolArtifact';
import { PluginArtifactToolResult } from './toolArtifacts/PluginArtifactToolResult';
import type { Host, Snippet, VaultNote } from '../../types';
import {
  onApprovalRequest,
  onApprovalCleared,
  replayPendingApprovals,
  resolveApproval,
  type ApprovalRequest,
} from '../../infrastructure/ai/shared/approvalGate';
import {
  onCodexAppServerInteraction,
  onCodexAppServerInteractionCleared,
  replayPendingCodexAppServerInteractions,
  respondCodexUserInput,
  type CodexAppServerInteraction,
} from '../../infrastructure/ai/shared/codexAppServerInteractions';
import {
  onCodebuddyElicitation,
  onCodebuddyElicitationCleared,
  replayPendingCodebuddyElicitations,
  respondCodebuddyElicitation,
  type CodebuddyElicitation,
  type CodebuddyElicitationAction,
} from '../../infrastructure/ai/shared/codebuddyElicitations';
import {
  buildGrantsFromApproval,
  isFreshApprovalOnlyCapability,
  resolveCapabilityId,
} from '../../infrastructure/ai/harness/permissionGrants';
import {
  formatCompactionUiText,
  resolveCompactionStatusText,
  type ActiveCompactionUi,
} from '../../application/state/useAgentCompactionUi';
import {
  getAIPanelDiagnosticHiddenParts,
  getAIPanelProfilerProps,
  isAIPanelDiagnosticPartHidden,
} from './aiPanelDiagnostics';
import {
  buildChatJumpEntries,
  chatMessageDomId,
  resolveTailCountForJumpTarget,
} from '../../domain/chatJumpNav';
import type { ChatSearchMatch } from '../../domain/aiChatSearch';
import {
  applyChatSearchHighlights,
  clearChatSearchHighlights,
  scrollToChatSearchTarget,
} from './chatSearchHighlight';
import ChatJumpNav from './ChatJumpNav';

export interface ChatMessageSearchState {
  query: string;
  caseSensitive: boolean;
  activeMatch: ChatSearchMatch | null;
  scrollToken: number;
}

const ConversationSearchViewportBridge: React.FC<{
  scrollElRef: React.MutableRefObject<HTMLElement | null>;
}> = ({ scrollElRef }) => {
  const { scrollRef } = useStickToBottomContext();
  useEffect(() => {
    const el = scrollRef.current;
    scrollElRef.current = el;
    return () => {
      if (scrollElRef.current === el) {
        scrollElRef.current = null;
      }
    };
  });
  return null;
};

interface ChatMessageListProps {
  messages: ChatMessage[];
  isStreaming?: boolean;
  onContinue?: () => void;
  /** Active chat session ID — used to filter standalone MCP approval blocks */
  activeSessionId?: string | null;
  activeCompaction?: ActiveCompactionUi | null;
  /** Stored compaction summary for the viewed session — fork boundaries must not fall inside its coverage. */
  contextCompaction?: AISessionContextCompaction | null;
  /** Present when the panel supports forking a conversation from a completed assistant response. */
  onForkFromMessage?: (messageId: string) => void;
  notes?: VaultNote[];
  hosts?: Host[];
  snippets?: Snippet[];
  onOpenVaultNote?: (noteId: string) => void;
  onOpenVaultHost?: (hostId: string) => void;
  onOpenVaultSnippet?: (snippetId: string) => void;
  onOpenVaultSection?: (section: VaultArtifactNavSection) => void;
  searchState?: ChatMessageSearchState | null;
}

interface VaultArtifactNavigationCallbackOptions {
  onOpenVaultNote?: (noteId: string) => void;
  onOpenVaultHost?: (hostId: string) => void;
  onOpenVaultSnippet?: (snippetId: string) => void;
  onOpenVaultSection?: (section: VaultArtifactNavSection) => void;
}

export function shouldProvideVaultArtifactNavigation({
  onOpenVaultNote,
  onOpenVaultHost,
  onOpenVaultSnippet,
  onOpenVaultSection,
}: VaultArtifactNavigationCallbackOptions): boolean {
  return Boolean(onOpenVaultNote || onOpenVaultHost || onOpenVaultSnippet || onOpenVaultSection);
}

export function shouldRenderAssistantAsPlainText(options: {
  hideMarkdown: boolean;
}): boolean {
  // Streaming stays on Streamdown with isAnimating so incomplete markdown
  // updates live. Only diagnostic hideMarkdown forces plain text.
  return options.hideMarkdown;
}

const ASSISTANT_PLAIN_TEXT_CLASS = 'whitespace-pre-wrap break-words text-[13px] leading-[1.45]';

export interface CodexApprovalRenderEntry {
  approvalId: string;
  request: ApprovalRequest;
}

export function buildCodexApprovalRenderPlan(
  pendingApprovals: ReadonlyMap<string, ApprovalRequest>,
  renderedPendingToolCallIds: ReadonlySet<string>,
  activeSessionId?: string | null,
): {
  byItemId: Map<string, CodexApprovalRenderEntry[]>;
  standalone: CodexApprovalRenderEntry[];
} {
  const byItemId = new Map<string, CodexApprovalRenderEntry[]>();
  const standalone: CodexApprovalRenderEntry[] = [];
  for (const [approvalId, request] of pendingApprovals) {
    if (request.source !== 'codex-app-server') continue;
    if (activeSessionId && request.chatSessionId !== activeSessionId) continue;
    const entry = { approvalId, request };
    if (request.itemId && renderedPendingToolCallIds.has(request.itemId)) {
      const entries = byItemId.get(request.itemId) ?? [];
      entries.push(entry);
      byItemId.set(request.itemId, entries);
    } else {
      standalone.push(entry);
    }
  }
  return { byItemId, standalone };
}

const MESSAGE_RENDER_BATCH = 50;
const MESSAGE_RENDER_STEP = 50;

const EMPTY_FORKABLE_SET: ReadonlySet<string> = new Set();

export function pruneResolvedApprovals(
  previous: ReadonlyMap<string, boolean>,
  messages: readonly ChatMessage[],
): Map<string, boolean> {
  const visibleToolCallIds = new Set<string>();
  for (const message of messages) {
    for (const toolCall of message.toolCalls ?? []) visibleToolCallIds.add(toolCall.id);
  }
  const next = new Map<string, boolean>();
  for (const [toolCallId, approved] of previous) {
    if (visibleToolCallIds.has(toolCallId)) next.set(toolCallId, approved);
  }
  return next;
}

const ChatMessageList: React.FC<ChatMessageListProps> = ({
  messages,
  isStreaming,
  onContinue,
  activeSessionId,
  activeCompaction = null,
  contextCompaction,
  onForkFromMessage,
  notes = [],
  hosts = [],
  snippets = [],
  onOpenVaultNote,
  onOpenVaultHost,
  onOpenVaultSnippet,
  onOpenVaultSection,
  searchState = null,
}) => {
  // Track pending approvals from the approval gate
  const [pendingApprovals, setPendingApprovals] = useState<Map<string, ApprovalRequest>>(new Map());
  const [resolvedApprovals, setResolvedApprovals] = useState<Map<string, boolean>>(new Map());
  const [pendingCodexInteractions, setPendingCodexInteractions] = useState<Map<string, CodexAppServerInteraction>>(new Map());
  const [pendingCodebuddyElicitations, setPendingCodebuddyElicitations] = useState<Map<string, CodebuddyElicitation>>(new Map());

  useEffect(() => {
    setResolvedApprovals((previous) => pruneResolvedApprovals(previous, messages));
  }, [activeSessionId, messages]);

  // Subscribe to approval gate events (SDK + MCP tool calls)
  useEffect(() => {
    const handler = (request: ApprovalRequest) => {
      setPendingApprovals(prev => new Map(prev).set(request.toolCallId, request));
    };
    const unsub = onApprovalRequest(handler);
    // Replay any approvals that fired while this component was unmounted
    replayPendingApprovals(handler);
    return unsub;
  }, []);

  // Subscribe to approval cleared/removed events (fired on session stop or timeout)
  useEffect(() => {
    return onApprovalCleared((clearedIds) => {
      setPendingApprovals(prev => {
        const m = new Map(prev);
        for (const id of clearedIds) m.delete(id);
        return m;
      });
    });
  }, []);

  useEffect(() => {
    const handler = (interaction: CodexAppServerInteraction) => {
      setPendingCodexInteractions((current) => new Map(current).set(interaction.interactionId, interaction));
    };
    const unsubscribe = onCodexAppServerInteraction(handler);
    replayPendingCodexAppServerInteractions(handler);
    return unsubscribe;
  }, []);

  useEffect(() => onCodexAppServerInteractionCleared((interactionIds) => {
    setPendingCodexInteractions((current) => {
      const next = new Map(current);
      for (const interactionId of interactionIds) next.delete(interactionId);
      return next;
    });
  }), []);

  useEffect(() => {
    const handler = (elicitation: CodebuddyElicitation) => {
      setPendingCodebuddyElicitations((current) =>
        new Map(current).set(elicitation.elicitationId, elicitation));
    };
    const unsubscribe = onCodebuddyElicitation(handler);
    replayPendingCodebuddyElicitations(handler);
    return unsubscribe;
  }, []);

  useEffect(() => onCodebuddyElicitationCleared((elicitationIds) => {
    setPendingCodebuddyElicitations((current) => {
      const next = new Map(current);
      for (const elicitationId of elicitationIds) next.delete(elicitationId);
      return next;
    });
  }), []);

  const handleApproveOnce = useCallback((toolCallId: string) => {
    const request = pendingApprovals.get(toolCallId);
    resolveApproval(toolCallId, request?.source === 'codex-app-server'
      ? { approved: true, scope: 'once' }
      : true);
    setPendingApprovals(prev => { const m = new Map(prev); m.delete(toolCallId); return m; });
    setResolvedApprovals(prev => new Map(prev).set(request?.itemId ?? toolCallId, true));
  }, [pendingApprovals]);

  const handleAlwaysAllow = useCallback((toolCallId: string, request: ApprovalRequest) => {
    if (request.source === 'codex-app-server') {
      resolveApproval(toolCallId, { approved: true, scope: 'session' });
      setPendingApprovals(prev => { const m = new Map(prev); m.delete(toolCallId); return m; });
      setResolvedApprovals(prev => new Map(prev).set(request.itemId ?? toolCallId, true));
      return;
    }
    const capabilityId = request.capabilityId ?? resolveCapabilityId(request.toolName);
    if (isFreshApprovalOnlyCapability(capabilityId)) {
      resolveApproval(toolCallId, true);
      setPendingApprovals(prev => { const m = new Map(prev); m.delete(toolCallId); return m; });
      setResolvedApprovals(prev => new Map(prev).set(toolCallId, true));
      return;
    }
    const persistGrants = buildGrantsFromApproval(capabilityId, request.args, request.chatSessionId);
    resolveApproval(toolCallId, { approved: true, persistGrants });
    setPendingApprovals(prev => { const m = new Map(prev); m.delete(toolCallId); return m; });
    setResolvedApprovals(prev => new Map(prev).set(toolCallId, true));
  }, []);

  const handleReject = useCallback((toolCallId: string) => {
    const request = pendingApprovals.get(toolCallId);
    resolveApproval(toolCallId, false);
    setPendingApprovals(prev => { const m = new Map(prev); m.delete(toolCallId); return m; });
    setResolvedApprovals(prev => new Map(prev).set(request?.itemId ?? toolCallId, false));
  }, [pendingApprovals]);

  const handleCodexUserInput = useCallback((
    interactionId: string,
    answers: Record<string, { answers: string[] }>,
  ) => {
    void respondCodexUserInput(interactionId, answers).catch((error) => {
      console.error('[Codex App Server] Failed to answer request_user_input:', error);
    });
  }, []);
  const handleCodebuddyElicitation = useCallback((
    elicitationId: string,
    action: CodebuddyElicitationAction,
    content?: Record<string, unknown>,
  ) => respondCodebuddyElicitation(elicitationId, action, content), []);
  const [preview, setPreview] = useState<{ src: string; name: string } | null>(null);
  const [zoom, setZoom] = useState(100);
  const [dragged, setDragged] = useState(false);
  const imgRef = useRef<HTMLImageElement>(null);
  const dragPos = useRef({ x: 0, y: 0 });
  const dragStart = useRef<{ startX: number; startY: number; origX: number; origY: number } | null>(null);

  const applyTransform = useCallback((z: number, x: number, y: number, animate: boolean) => {
    if (!imgRef.current) return;
    imgRef.current.style.transition = animate ? 'transform 0.25s ease' : 'none';
    imgRef.current.style.transform = `scale(${z / 100}) translate(${x / (z / 100)}px, ${y / (z / 100)}px)`;
  }, []);

  const zoomRef = useRef(100);
  const setZoomAndRef = useCallback((fn: (z: number) => number) => {
    setZoom(z => { const nz = fn(z); zoomRef.current = nz; return nz; });
  }, []);
  const zoomIn = useCallback(() => setZoomAndRef(z => { const nz = Math.min(z + 25, 200); applyTransform(nz, dragPos.current.x, dragPos.current.y, true); return nz; }), [applyTransform, setZoomAndRef]);
  const zoomOut = useCallback(() => setZoomAndRef(z => { const nz = Math.max(z - 25, 25); applyTransform(nz, dragPos.current.x, dragPos.current.y, true); return nz; }), [applyTransform, setZoomAndRef]);

  const onWheel = useCallback((e: React.WheelEvent) => {
    e.preventDefault();
    const delta = e.deltaY > 0 ? -10 : 10;
    setZoomAndRef(z => {
      const nz = Math.max(25, Math.min(200, z + delta));
      applyTransform(nz, dragPos.current.x, dragPos.current.y, false);
      return nz;
    });
  }, [applyTransform, setZoomAndRef]);
  const openPreview = useCallback((src: string, name: string) => {
    setZoom(100); zoomRef.current = 100;
    setDragged(false);
    dragPos.current = { x: 0, y: 0 };
    setPreview({ src, name });
  }, []);

  const resetPreview = useCallback(() => {
    setZoom(100); zoomRef.current = 100;
    setDragged(false);
    dragPos.current = { x: 0, y: 0 };
    applyTransform(100, 0, 0, true);
  }, [applyTransform]);

  const onPointerDown = useCallback((e: React.PointerEvent) => {
    e.preventDefault();
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    dragStart.current = { startX: e.clientX, startY: e.clientY, origX: dragPos.current.x, origY: dragPos.current.y };
  }, []);

  const onPointerMove = useCallback((e: React.PointerEvent) => {
    if (!dragStart.current) return;
    if ((e.buttons & 1) === 0) { dragStart.current = null; return; }
    const x = dragStart.current.origX + (e.clientX - dragStart.current.startX);
    const y = dragStart.current.origY + (e.clientY - dragStart.current.startY);
    dragPos.current = { x, y };
    applyTransform(zoomRef.current, x, y, false);
  }, [applyTransform]);

  const endDrag = useCallback(() => {
    if (dragStart.current && (dragPos.current.x !== 0 || dragPos.current.y !== 0)) {
      setDragged(true);
    }
    dragStart.current = null;
  }, []);
  const { t } = useI18n();
  const hiddenParts = getAIPanelDiagnosticHiddenParts();
  const hideAttachments = isAIPanelDiagnosticPartHidden('attachments', hiddenParts);
  const hideMarkdown = isAIPanelDiagnosticPartHidden('markdown', hiddenParts);
  const hideToolCalls = isAIPanelDiagnosticPartHidden('toolcalls', hiddenParts);
  const [renderedTailCount, setRenderedTailCount] = useState(MESSAGE_RENDER_BATCH);
  const [activeJumpMessageId, setActiveJumpMessageId] = useState<string | null>(null);
  const [pendingJumpMessageId, setPendingJumpMessageId] = useState<string | null>(null);

  useEffect(() => {
    setRenderedTailCount(MESSAGE_RENDER_BATCH);
    setActiveJumpMessageId(null);
    setPendingJumpMessageId(null);
  }, [activeSessionId]);

  const hasAssistantMarkdown = useMemo(
    () => messages.some((message) => message.role === 'assistant' && Boolean(message.content)),
    [messages],
  );

  // Warm Streamdown immediately once assistant markdown is on screen so opening
  // any chat renders formatted markdown right away instead of sitting as raw text.
  useEffect(() => {
    if (!hasAssistantMarkdown) return;
    void warmAiMarkdownRenderer();
  }, [hasAssistantMarkdown]);

  const visibleMessages = useMemo(
    () => messages.filter((message) => message.role !== 'system'),
    [messages],
  );

  const compactionBoundary = useMemo(() => {
    if (!contextCompaction?.summary) return null;
    const count = Math.trunc(contextCompaction.compactedMessageCount);
    if (!Number.isFinite(count) || count < 0) return null;
    for (let index = count; index < messages.length; index += 1) {
      const message = messages[index];
      if (message.role === 'user' || message.role === 'assistant') return message;
    }
    return null;
  }, [contextCompaction, messages]);

  // "Fork from here" targets: completed assistant responses whose whole
  // prefix is a safe fork boundary (fully resolved tool calls, stored
  // compaction summary still accurate). Hidden entirely while a turn streams.
  const forkableMessageIds = useMemo(() => {
    if (!onForkFromMessage || isStreaming) return EMPTY_FORKABLE_SET;
    return getForkableMessageIds({ messages, contextCompaction: contextCompaction ?? undefined });
  }, [onForkFromMessage, isStreaming, messages, contextCompaction]);

  // While a jump target is active, re-resolve the tail against the current list
  // so streaming appends cannot slide the window past the selected message.
  const baseEffectiveTailCount = activeJumpMessageId
    ? resolveTailCountForJumpTarget(visibleMessages, activeJumpMessageId, renderedTailCount)
    : renderedTailCount;
  const searchTargetMessageId = searchState?.activeMatch?.messageId ?? null;
  const effectiveTailCount = searchTargetMessageId
    ? resolveTailCountForJumpTarget(visibleMessages, searchTargetMessageId, baseEffectiveTailCount)
    : baseEffectiveTailCount;

  const hiddenMessageCount = Math.max(0, visibleMessages.length - effectiveTailCount);
  const displayedMessages = hiddenMessageCount > 0
    ? visibleMessages.slice(-effectiveTailCount)
    : visibleMessages;

  const jumpEntries = useMemo(
    () => buildChatJumpEntries(visibleMessages, {
      emptyLabel: t('ai.chat.jumpUntitled'),
    }),
    [t, visibleMessages],
  );

  const handleJumpToMessage = useCallback((messageId: string) => {
    setActiveJumpMessageId(messageId);
    // Persist the expanded window so releasing the pin (or a spurious isAtBottom
    // flip) cannot unmount the jump target. Load-earlier progress is preserved
    // because we never reset renderedTailCount on pin release.
    setRenderedTailCount((count) =>
      resolveTailCountForJumpTarget(visibleMessages, messageId, count));
    setPendingJumpMessageId(messageId);
  }, [visibleMessages]);

  const handleReleaseJumpPin = useCallback(() => {
    setActiveJumpMessageId(null);
    setPendingJumpMessageId(null);
  }, []);

  const messageListRootRef = useRef<HTMLDivElement>(null);
  const registeredSearchRootRef = useRef<HTMLElement | null>(null);
  const conversationScrollElRef = useRef<HTMLElement | null>(null);
  const lastSearchScrollTokenRef = useRef<number>(-1);

  useEffect(() => {
    if (!searchTargetMessageId) return;
    setRenderedTailCount((count) =>
      resolveTailCountForJumpTarget(visibleMessages, searchTargetMessageId, count));
  }, [searchTargetMessageId, visibleMessages]);

  useEffect(() => {
    const rootEl = messageListRootRef.current;
    if (!searchState || !searchState.query.trim()) {
      const ownedRoot = rootEl ?? registeredSearchRootRef.current;
      if (ownedRoot) {
        clearChatSearchHighlights(ownedRoot);
        registeredSearchRootRef.current = null;
      }
      lastSearchScrollTokenRef.current = -1;
      return;
    }
    if (rootEl) {
      registeredSearchRootRef.current = rootEl;
    }

    const activeMatch = searchState.activeMatch;
    const applyAndOptionallyScroll = (allowScroll: boolean) => {
      const activeRange = applyChatSearchHighlights(rootEl, {
        query: searchState.query,
        caseSensitive: searchState.caseSensitive,
        activeMatch,
      });

      if (allowScroll && activeMatch && searchState.scrollToken !== lastSearchScrollTokenRef.current) {
        const messageEl = document.getElementById(chatMessageDomId(activeMatch.messageId));
        if (messageEl) {
          scrollToChatSearchTarget(conversationScrollElRef.current, messageEl, activeRange);
          // Only consume the scroll token once a real DOM range exists AND the
          // message is no longer showing LazyMessageResponse's provisional
          // plaintext fallback (where raw Markdown links can produce temporary
          // mis-indexed ranges). When Markdown finishes rendering, the
          // MutationObserver revalidates and scrolls to the real match.
          const isProvisionalFallback = Boolean(
            messageEl.querySelector('[data-chat-markdown-fallback="true"]'),
          );
          if (activeRange && !isProvisionalFallback) {
            lastSearchScrollTokenRef.current = searchState.scrollToken;
          }
        }
      }
    };

    applyAndOptionallyScroll(true);

    // Reapply ranges when lazy Markdown / syntax highlighting replaces text nodes asynchronously.
    if (!rootEl || typeof MutationObserver === 'undefined') return;
    let rafId: number | null = null;
    const observer = new MutationObserver(() => {
      if (rafId !== null) return;
      rafId = requestAnimationFrame(() => {
        rafId = null;
        applyAndOptionallyScroll(true);
      });
    });
    observer.observe(rootEl, { childList: true, subtree: true, characterData: true });
    return () => {
      observer.disconnect();
      if (rafId !== null) cancelAnimationFrame(rafId);
    };
  }, [displayedMessages, searchState]);

  useEffect(() => {
    return () => {
      const ownedRoot = registeredSearchRootRef.current;
      if (ownedRoot) {
        clearChatSearchHighlights(ownedRoot);
        registeredSearchRootRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!pendingJumpMessageId) return;
    const target = document.getElementById(chatMessageDomId(pendingJumpMessageId));
    if (!target) return;
    target.scrollIntoView({ behavior: 'smooth', block: 'start' });
    setPendingJumpMessageId(null);
  }, [displayedMessages, pendingJumpMessageId]);

  const resolvedToolCallIds = new Set(
    displayedMessages
      .filter((m) => m.role === 'tool')
      .flatMap((m) => m.toolResults?.map((tr) => tr.toolCallId) ?? []),
  );
  const renderedPendingToolCallIds = new Set(
    displayedMessages
      .filter((message) => message.role === 'assistant')
      .flatMap((message) => (message.toolCalls ?? [])
        .filter((toolCall) => !resolvedToolCallIds.has(toolCall.id))
        .map((toolCall) => toolCall.id)),
  );
  const {
    byItemId: codexApprovalsByItemId,
    standalone: standaloneCodexApprovals,
  } = buildCodexApprovalRenderPlan(
    pendingApprovals,
    renderedPendingToolCallIds,
    activeSessionId,
  );

  // Build maps from toolCallId → toolName / toolArgs for display
  const toolCallNames = new Map<string, string>();
  const toolCallArgs = new Map<string, Record<string, unknown>>();
  for (const m of displayedMessages) {
    if (m.role === 'assistant' && m.toolCalls) {
      for (const tc of m.toolCalls) {
        toolCallNames.set(tc.id, tc.name);
        if (tc.arguments) toolCallArgs.set(tc.id, tc.arguments);
      }
    }
  }

  if (visibleMessages.length === 0 && !isStreaming) {
    return (
      <div className="flex-1 flex items-center justify-center px-6">
        <p className="text-[13px] text-muted-foreground/40 text-center">
          {t('ai.chat.emptyHint')}
        </p>
      </div>
    );
  }

  const lastAssistantMessage = displayedMessages.findLast(m => m.role === 'assistant');
  const compaction = activeCompaction?.sessionId === activeSessionId ? activeCompaction : null;
  const completed = compaction?.phase === 'completed';
  const showDividerAtEnd = !compactionBoundary || (completed && !displayedMessages.includes(compactionBoundary));
  const divider = (contextCompaction?.summary || completed) && (
    <div
      key="compaction-boundary"
      role={completed ? 'status' : 'separator'}
      aria-label={completed ? undefined : t('ai.chat.contextCompacted')}
      data-compaction-boundary={contextCompaction?.summary ? 'true' : undefined}
      data-compaction-status={completed ? 'completed' : undefined}
      className="flex items-center gap-2 py-1.5 text-[11px] text-muted-foreground/75 select-none"
    >
      <div className="h-px flex-1 bg-border/50" />
      <span>{completed ? formatCompactionUiText(compaction, t) : t('ai.chat.contextCompacted')}</span>
      <div className="h-px flex-1 bg-border/50" />
    </div>
  );

  const renderPendingToolCallCards = (
    toolCall: AgentToolCall,
    options: { historical: boolean; isToolRunning?: boolean },
  ): React.ReactElement[] => {
    const codexApprovals = codexApprovalsByItemId.get(toolCall.id) ?? [];
    if (codexApprovals.length > 0) {
      return codexApprovals.map(({ approvalId, request }) => (
        <div key={approvalId} className="px-2 py-1.5">
          <ToolCall
            name={toolCall.name}
            args={request.args}
            isInterrupted={false}
            approvalStatus="pending"
            approvalId={approvalId}
            onApproveOnce={() => handleApproveOnce(approvalId)}
            onAlwaysAllow={request.allowSession === false
              ? undefined
              : () => handleAlwaysAllow(approvalId, request)}
            alwaysAllowLabel={request.allowSession === false
              ? undefined
              : t('ai.codex.appServer.approval.allowSession')}
            onReject={() => handleReject(approvalId)}
          />
        </div>
      ));
    }

    const pendingRequest = pendingApprovals.get(toolCall.id);
    const isPending = Boolean(pendingRequest);
    const resolved = resolvedApprovals.get(toolCall.id);
    const approvalStatus = isPending
      ? "pending" as const
      : resolved === true
        ? "approved" as const
        : resolved === false
          ? "denied" as const
          : undefined;
    const effectiveCapabilityId = pendingRequest?.capabilityId ?? resolveCapabilityId(toolCall.name);
    const allowAlways = pendingRequest?.allowSession !== false && !isFreshApprovalOnlyCapability(effectiveCapabilityId);
    return [(
      <div key={toolCall.id} className="px-2 py-1.5">
        <ToolCall
          name={toolCall.name}
          args={toolCall.arguments}
          isInterrupted={options.historical ? !isPending : undefined}
          isLoading={options.historical ? undefined : Boolean(options.isToolRunning && !isPending)}
          approvalStatus={approvalStatus}
          approvalId={isPending ? toolCall.id : undefined}
          onApproveOnce={() => handleApproveOnce(toolCall.id)}
          onAlwaysAllow={allowAlways ? () => handleAlwaysAllow(toolCall.id, pendingRequest ?? {
            toolCallId: toolCall.id,
            toolName: toolCall.name,
            args: toolCall.arguments ?? {},
            chatSessionId: activeSessionId ?? undefined,
          }) : undefined}
          onReject={() => handleReject(toolCall.id)}
        />
      </div>
    )];
  };

  const conversation = (
    <>
    <div ref={messageListRootRef} className="flex-1 min-h-0 flex flex-col">
    <Conversation className="flex-1">
      <ConversationSearchViewportBridge scrollElRef={conversationScrollElRef} />
      <ConversationContent className="gap-1.5 px-4 py-2">
        {hiddenMessageCount > 0 && (
          <button
            type="button"
            onClick={() => setRenderedTailCount((count) =>
              Math.max(count, effectiveTailCount) + MESSAGE_RENDER_STEP)}
            className="w-full py-2 text-center text-[12px] text-muted-foreground/50 hover:text-muted-foreground transition-colors cursor-pointer"
          >
            {t('ai.chat.loadEarlierMessages').replace('{n}', String(hiddenMessageCount))}
          </button>
        )}
        {displayedMessages.flatMap((message, idx) => {
          if (message.role === 'tool') {
            // Group consecutive tool messages into a collapsible section
            // Skip if this is NOT the first in a consecutive run
            const prevIsTool = idx > 0 && displayedMessages[idx - 1].role === "tool";
            if (prevIsTool || hideToolCalls) return null;

            // Collect this run of consecutive tool messages
            let end = idx + 1;
            while (end < displayedMessages.length && displayedMessages[end].role === "tool") end++;
            const group = displayedMessages.slice(idx, end);
            const toolResults = group.flatMap((toolMsg) =>
              (toolMsg.toolResults ?? []).map((tr) => {
                const args = toolCallArgs.get(tr.toolCallId);
                const resultToolName = typeof tr.toolName === 'string' ? tr.toolName : undefined;
                const pairedToolName = toolCallNames.get(tr.toolCallId);
                const artifactToolName =
                  inferArtifactToolNameFromCliArgs(args)
                  ?? normalizeArtifactToolName(resultToolName)
                  ?? normalizeArtifactToolName(pairedToolName);
                return {
                  toolCallId: tr.toolCallId,
                  name: pairedToolName || resultToolName || tr.toolCallId,
                  artifactToolName,
                  args,
                  content: tr.content,
                  isError: tr.isError,
                };
              }),
            );
            const groupTotal = toolResults.length;

            // Expanded while the agent is still working (no assistant response follows)
            const hasAssistantAfter = end < displayedMessages.length
              && displayedMessages[end].role === "assistant";

            const renderToolResultItem = (item: typeof toolResults[number]) => {
              const pluginArtifact = parsePluginToolArtifact(item.name, item.content, item.isError);
              if (pluginArtifact) {
                return (
                  <PluginArtifactToolResult
                    key={item.toolCallId}
                    artifact={pluginArtifact}
                  />
                );
              }
              const artifactToolName = item.artifactToolName ?? item.name;
              const remoteDesktopArtifact = parseRemoteDesktopToolArtifact(
                artifactToolName,
                item.content,
                item.args,
                item.isError,
              );
              if (remoteDesktopArtifact) {
                return (
                  <RemoteDesktopArtifactToolResult
                    key={item.toolCallId}
                    artifact={remoteDesktopArtifact}
                    toolName={artifactToolName}
                    args={item.args}
                    result={item.content}
                    isError={item.isError}
                    onOpenImagePreview={openPreview}
                  />
                );
              }
              const terminalArtifact = parseTerminalToolArtifact(artifactToolName, item.content);
              if (terminalArtifact) {
                return (
                  <TerminalArtifactToolResult
                    key={item.toolCallId}
                    artifact={terminalArtifact}
                    toolName={artifactToolName}
                    args={item.args}
                    result={item.content}
                    isError={item.isError}
                  />
                );
              }
              const artifact = parseVaultToolArtifact(artifactToolName, item.content);
              if (artifact) {
                return (
                  <VaultArtifactToolResult
                    key={item.toolCallId}
                    artifact={artifact}
                    toolName={artifactToolName}
                    args={item.args}
                    result={item.content}
                    isError={item.isError}
                  />
                );
              }
              return (
                <React.Profiler key={item.toolCallId} {...getAIPanelProfilerProps("AIChatPanel.ToolCall.Result")}>
                  <div>
                    <ToolCall
                      name={item.name}
                      args={item.args}
                      result={item.content}
                      isError={item.isError}
                    />
                  </div>
                </React.Profiler>
              );
            };

            if (groupTotal === 1) {
              return (
                <div key={`tool-group-${message.id}`} className="py-0.5">
                  {renderToolResultItem(toolResults[0])}
                </div>
              );
            }

            const pluginArtifactItems = toolResults
              .map((item) => ({ item, artifact: parsePluginToolArtifact(item.name, item.content, item.isError) }))
              .filter((entry): entry is { item: typeof toolResults[number]; artifact: NonNullable<ReturnType<typeof parsePluginToolArtifact>> } => entry.artifact !== null);
            const nonPluginItems = toolResults.filter(
              (item) => parsePluginToolArtifact(item.name, item.content, item.isError) === null,
            );

            if (pluginArtifactItems.length > 0) {
              return (
                <div key={`tool-group-${message.id}`} className="space-y-2 py-0.5">
                  {nonPluginItems.length > 0 && (
                    <ToolCallGroup
                      count={nonPluginItems.length}
                      defaultExpanded={!hasAssistantAfter}
                    >
                      {nonPluginItems.map(renderToolResultItem)}
                    </ToolCallGroup>
                  )}
                  {pluginArtifactItems.map(({ item, artifact }) => (
                    <PluginArtifactToolResult key={item.toolCallId} artifact={artifact} />
                  ))}
                </div>
              );
            }

            return (
              <ToolCallGroup
                key={`tool-group-${message.id}`}
                count={groupTotal}
                defaultExpanded={!hasAssistantAfter}
              >
                {toolResults.map(renderToolResultItem)}
              </ToolCallGroup>
            );
          }

          const isUser = message.role === 'user';
          const isLastAssistant = message === lastAssistantMessage;
          const isThisStreaming = isStreaming && isLastAssistant;

          const row = (
            <Message
              key={message.id}
              id={chatMessageDomId(message.id)}
              from={message.role}
            >
              <MessageContent from={message.role}>
                {/* Thinking block */}
                {!isUser && message.thinking && (
                  <ThinkingBlock
                    content={message.thinking}
                    isStreaming={!!isThisStreaming && !message.content}
                    durationMs={message.thinkingDurationMs}
                  />
                )}

                {!isUser && (message.agentActivities?.length || message.usage) && (
                  <AgentActivityGroup
                    activities={message.agentActivities}
                    usage={message.usage}
                    isStreaming={!!isThisStreaming}
                    t={t}
                  />
                )}

                {/* User attachments (images, files) — fallback to legacy `images` field */}
                {isUser && !hideAttachments && (message.attachments ?? message.images)?.length && (
                  <div className="flex gap-1.5 flex-wrap mb-1">
                    {(message.attachments ?? message.images)!.map((att, i) => (
                      !att.vaultNoteId && (att.contentUnavailable || !att.base64Data) ? (
                        <div
                          key={att.filename ? `${att.filename}-${i}` : `att-${message.id}-${i}`}
                          className="inline-flex items-center gap-1.5 min-h-7 px-2 py-1 rounded-md bg-background/60 border border-primary/20 text-[11px] text-foreground/80"
                          title={t('ai.chat.attachmentContentUnavailable')}
                        >
                          {att.terminalSelection
                            ? <SquareTerminal size={12} className="text-foreground/60 shrink-0" />
                            : <FileText size={12} className="text-foreground/60 shrink-0" />}
                          <span className="truncate max-w-[150px]">{att.filename || (att.terminalSelection ? 'terminal selection' : 'file')}</span>
                          <span className="text-muted-foreground">{t('ai.chat.attachmentContentUnavailable')}</span>
                        </div>
                      ) : att.terminalSelection ? (
                        <div
                          key={att.filename ? `${att.filename}-${i}` : `att-${message.id}-${i}`}
                          className="inline-flex items-center gap-1.5 h-7 px-2 rounded-md bg-background/60 border border-primary/20 text-[11px] text-foreground/80"
                        >
                          <SquareTerminal size={12} className="text-foreground/60 shrink-0" />
                          <span className="truncate max-w-[150px]">{att.filename || 'terminal selection'}</span>
                        </div>
                      ) : att.vaultNoteId ? (
                        <div
                          key={att.filename ? `${att.filename}-${i}` : `att-${message.id}-${i}`}
                          className="inline-flex items-center gap-1.5 h-7 px-2 rounded-md bg-background/60 border border-primary/20 text-[11px] text-foreground/80"
                        >
                          <BookOpen size={12} className="text-foreground/60 shrink-0" />
                          <span className="truncate max-w-[150px]">{att.vaultNoteTitle || att.filename || 'note'}</span>
                        </div>
                      ) : att.mediaType.startsWith('image/') ? (
                        <img
                          key={att.filename ? `${att.filename}-${i}` : `att-${message.id}-${i}`}
                          src={`data:${att.mediaType};base64,${att.base64Data}`}
                          alt={att.filename || 'image'}
                          className="max-h-[120px] max-w-[200px] rounded-md object-contain border border-primary/20 cursor-pointer hover:opacity-80 transition-opacity"
                          onClick={() => openPreview(`data:${att.mediaType};base64,${att.base64Data}`, att.filename || 'image')}
                        />
                      ) : (
                        <div
                          key={att.filename ? `${att.filename}-${i}` : `att-${message.id}-${i}`}
                          className="inline-flex items-center gap-1.5 h-7 px-2 rounded-md bg-background/60 border border-primary/20 text-[11px] text-foreground/80"
                        >
                          <FileText size={12} className="text-foreground/60 shrink-0" />
                          <span className="truncate max-w-[120px]">{att.filename || 'file'}</span>
                        </div>
                      )
                    ))}
                  </div>
                )}

                {message.content && (
                  isUser
                    ? (
                        <div
                          className={ASSISTANT_PLAIN_TEXT_CLASS}
                          data-chat-search-body="true"
                          data-chat-search-message-id={message.id}
                        >
                          {message.content}
                        </div>
                      )
                    : shouldRenderAssistantAsPlainText({ hideMarkdown })
                      ? (
                          <div
                            className={ASSISTANT_PLAIN_TEXT_CLASS}
                            data-ai-content="plain"
                            data-chat-search-body="true"
                            data-chat-search-message-id={message.id}
                          >
                            {message.content}
                          </div>
                        )
                      : (
                          <React.Profiler {...getAIPanelProfilerProps('AIChatPanel.Markdown')}>
                            <div
                              data-ai-content="markdown"
                              data-chat-search-body="true"
                              data-chat-search-message-id={message.id}
                            >
                              <ChatFileReply content={message.content} isAnimating={!!isThisStreaming} />
                            </div>
                          </React.Profiler>
                        )
                )}

                {/* Pending tool calls from the *last* assistant message are rendered
                    after all tool-result messages (see below) for chronological order.
                    Unresolved tool calls from earlier or cancelled messages are shown
                    inline — as interrupted, or with approval controls if still pending. */}
{(() => {
                  if (hideToolCalls) return null;
                  if (message === lastAssistantMessage && message.executionStatus !== "cancelled") return null;
                  const unresolvedTcs = message.toolCalls?.filter((tc) => !resolvedToolCallIds.has(tc.id)) ?? [];
                  if (unresolvedTcs.length === 0) return null;
                  const approvalCardCount = unresolvedTcs.reduce(
                    (count, toolCall) => count + Math.max(1, codexApprovalsByItemId.get(toolCall.id)?.length ?? 0),
                    0,
                  );
                  return (
                    <ToolCallGroup count={approvalCardCount} defaultExpanded={false}>
                      {unresolvedTcs.flatMap((toolCall) => renderPendingToolCallCards(toolCall, {
                        historical: true,
                      }))}
                    </ToolCallGroup>
                  );
                })()}

                {/* Status text with shimmer */}
                {message.statusText && (
                  <div className="py-1">
                    <span className="thinking-shimmer text-xs">
                      {resolveCompactionStatusText(message.statusText, t)}
                    </span>
                  </div>
                )}

                {message.iterationLimit != null && (
                  <div role="status" className="rounded-md border border-border/60 bg-muted/30 px-3 py-2 text-sm">
                    <p>{t('ai.chat.iterationLimitReached', { limit: message.iterationLimit })}</p>
                    <button
                      type="button"
                      onClick={onContinue}
                      disabled={!!isStreaming || !onContinue}
                      className="mt-2 rounded-md border border-border px-2 py-1 text-xs font-medium hover:bg-muted disabled:opacity-50 disabled:cursor-not-allowed"
                    >{t('ai.chat.continue')}</button>
                  </div>
                )}

                {/* Error info */}
                {message.errorInfo && (
                  <div className="flex items-start gap-2 px-3 py-2 rounded-md bg-destructive/10 border border-destructive/20 text-sm">
                    <AlertCircle className="h-4 w-4 text-destructive shrink-0 mt-0.5" />
                    <div className="flex-1 min-w-0">
                      <p className="text-destructive font-medium whitespace-pre-wrap break-words [overflow-wrap:anywhere]">
                        {message.errorInfo.message}
                      </p>
                      {message.errorInfo.retryable && (
                        <p className="text-muted-foreground text-xs mt-1">{t('ai.chat.retryHint')}</p>
                      )}
                    </div>
                  </div>
                )}

                {/* Fork from here — copies the conversation up to this completed
                    response into a new session. Only on safe boundaries; hidden
                    while a turn streams (forkableMessageIds empty). */}
                {!isUser && onForkFromMessage && forkableMessageIds.has(message.id) && (
                  <div className="flex -mt-0.5 opacity-0 group-hover:opacity-100 focus-within:opacity-100">
                    <button
                      type="button"
                      onClick={() => onForkFromMessage(message.id)}
                      className="flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-muted-foreground/40 hover:text-foreground hover:bg-white/[0.05] transition-colors cursor-pointer"
                    >
                      <GitFork size={11} />
                      <span>{t('ai.chat.forkFromHere')}</span>
                    </button>
                  </div>
                )}
              </MessageContent>
            </Message>
          );
          return message === compactionBoundary ? [divider, row] : row;
        })}

        {/* Pending tool calls from the last assistant message — rendered here
            (after all tool-result messages) so they appear at the bottom. */}
{(() => {
          if (hideToolCalls) return null;
          const pendingTcs = lastAssistantMessage?.toolCalls?.filter((tc) =>
            !resolvedToolCallIds.has(tc.id) && lastAssistantMessage.executionStatus !== "cancelled",
          ) ?? [];
          if (pendingTcs.length === 0) return null;
          const isActive = lastAssistantMessage.executionStatus !== "error";
          const isToolRunning = !!(isStreaming && lastAssistantMessage.executionStatus === "running");
          const approvalCardCount = pendingTcs.reduce(
            (count, toolCall) => count + Math.max(1, codexApprovalsByItemId.get(toolCall.id)?.length ?? 0),
            0,
          );
          return (
            <ToolCallGroup count={approvalCardCount} defaultExpanded={isActive}>
              {pendingTcs.flatMap((toolCall) => renderPendingToolCallCards(toolCall, {
                historical: false,
                isToolRunning,
              }))}
            </ToolCallGroup>
          );
        })()}

        {/* Standalone MCP/SDK approval requests (not tied to SDK tool calls) */}
        {!hideToolCalls && Array.from(pendingApprovals.entries())
          .filter(([id, req]) => {
            if (!id.startsWith('mcp_approval_')) return false;
            if (req.interactionKind === 'plan-review') return false;
            // External MCP approvals render in ExternalMcpApprovalsHost so they
            // remain visible even when the Catty AI panel is closed.
            if (req.chatSessionId === '__external_mcp__') return false;
            return !activeSessionId || req.chatSessionId === activeSessionId;
          })
          .map(([id, req]) => {
            return (
              <React.Profiler key={id} {...getAIPanelProfilerProps('AIChatPanel.ToolCall.Approval')}>
                <div>
                  <ToolCall
                    name={req.toolName}
                    args={req.args}
                    approvalTarget={req.target}
                    isLoading={false}
                    isInterrupted={false}
                    approvalStatus={'pending'}
                    approvalId={id}
                    onApproveOnce={() => handleApproveOnce(id)}
                    onAlwaysAllow={
                      req.allowSession === false
                      || isFreshApprovalOnlyCapability(req.capabilityId ?? resolveCapabilityId(req.toolName))
                        ? undefined
                        : () => handleAlwaysAllow(id, req)
                    }
                    onReject={() => handleReject(id)}
                  />
                </div>
              </React.Profiler>
            );
          })}

        {Array.from(pendingApprovals.entries())
          .filter(([, request]) => request.interactionKind === 'plan-review'
            && activeSessionId && request.chatSessionId === activeSessionId)
          .map(([id, request]) => (
            <section key={id} aria-label={t('ai.planReview.title')} className="min-w-0 space-y-2 rounded-md border border-border bg-card p-3">
              <h3 className="text-xs font-semibold">{t('ai.planReview.title')}</h3>
              <div tabIndex={0} className="max-h-64 overflow-auto whitespace-pre-wrap break-words rounded-sm bg-muted/50 p-2 text-xs leading-relaxed focus-visible:outline focus-visible:outline-ring">
                {typeof request.args.plan === 'string' ? request.args.plan : null}
              </div>
              <div className="flex flex-wrap justify-end gap-2">
                <Button type="button" size="sm" variant="outline" onClick={() => handleReject(id)}>
                  {t('ai.planReview.keepPlanning')}
                </Button>
                <Button type="button" size="sm" onClick={() => handleApproveOnce(id)}>
                  {t('ai.planReview.approveAndImplement')}
                </Button>
              </div>
            </section>
          ))}

        {!hideToolCalls && standaloneCodexApprovals
          .map(({ approvalId, request }) => (
            <React.Profiler key={approvalId} {...getAIPanelProfilerProps('AIChatPanel.ToolCall.Approval')}>
              <div>
                <ToolCall
                  name={request.toolName}
                  args={request.args}
                  isLoading={false}
                  isInterrupted={false}
                  approvalStatus="pending"
                  approvalId={approvalId}
                  onApproveOnce={() => handleApproveOnce(approvalId)}
                  onAlwaysAllow={request.allowSession === false
                    ? undefined
                    : () => handleAlwaysAllow(approvalId, request)}
                  alwaysAllowLabel={request.allowSession === false
                    ? undefined
                    : t('ai.codex.appServer.approval.allowSession')}
                  onReject={() => handleReject(approvalId)}
                />
              </div>
            </React.Profiler>
          ))}

        {Array.from(pendingCodexInteractions.values())
          .filter((interaction): interaction is Extract<CodexAppServerInteraction, { kind: 'user-input' }> => interaction.kind === 'user-input')
          .filter((interaction) => !activeSessionId || interaction.chatSessionId === activeSessionId)
          .map((interaction) => (
            <CodexUserInputCard
              key={interaction.interactionId}
              interaction={interaction}
              onSubmit={(answers) => handleCodexUserInput(interaction.interactionId, answers)}
              onSkip={() => handleCodexUserInput(interaction.interactionId, {})}
            />
          ))}
        {(Array.from(pendingCodebuddyElicitations.values()) as CodebuddyElicitation[])
          .filter((elicitation) => elicitation.chatSessionId === activeSessionId
            || (!activeSessionId && !elicitation.request.source))
          .map((elicitation) => (
            <CodebuddyElicitationCard
              key={`${elicitation.elicitationId}:${elicitation.requestInstanceId ?? 0}`}
              elicitation={elicitation}
              onRespond={(action, content) =>
                handleCodebuddyElicitation(elicitation.elicitationId, action, content)}
            />
          ))}
        {showDividerAtEnd && divider}
        {compaction && !completed && (
          <div className="py-1" role="status" data-compaction-status="running">
            <span className="thinking-shimmer text-xs text-muted-foreground">
              {formatCompactionUiText(compaction, t)}
            </span>
          </div>
        )}

        {/* Streaming indicator — only when no content and no thinking yet */}
        {isStreaming && !lastAssistantMessage?.content && !lastAssistantMessage?.thinking && (
          <div className="flex items-center gap-1 py-2">
            <span className="w-1.5 h-1.5 rounded-full bg-muted-foreground/30 animate-bounce [animation-delay:0ms]" />
            <span className="w-1.5 h-1.5 rounded-full bg-muted-foreground/30 animate-bounce [animation-delay:150ms]" />
            <span className="w-1.5 h-1.5 rounded-full bg-muted-foreground/30 animate-bounce [animation-delay:300ms]" />
          </div>
        )}
      </ConversationContent>
      <ChatJumpNav
        entries={jumpEntries}
        activeMessageId={activeJumpMessageId}
        isStreaming={!!isStreaming}
        onSelect={handleJumpToMessage}
        onReleasePin={handleReleaseJumpPin}
      />
      <ConversationScrollButton onClick={handleReleaseJumpPin} />
    </Conversation>
    </div>

    {/* Image preview lightbox */}
    <Dialog open={!!preview} onOpenChange={(open) => { if (!open) setPreview(null); }}>
      <DialogContent
        hideCloseButton
        className="max-w-[min(90vw,800px)] max-h-[min(90vh,700px)] min-w-[280px] min-h-[200px] w-fit p-0 gap-0 focus:outline-none shadow-2xl"
      >
        {/* Title bar: filename | zoom controls | close — all in one flex row */}
        <div className="flex items-center h-10 px-3 border-b border-border/40 gap-2 shrink-0">
          <DialogTitle className="text-sm font-medium truncate flex-1">{preview?.name}</DialogTitle>
          <div className="flex items-center gap-1 shrink-0">
            <button
              onClick={resetPreview}
              disabled={zoom === 100 && !dragged}
              className="p-1 rounded hover:bg-muted disabled:opacity-30 transition-colors text-muted-foreground"
              aria-label={t('common.reset')}
            >
              <RotateCcw size={14} />
            </button>
            <div className="w-px h-3.5 bg-border/40 mx-0.5" />
            <button
              onClick={zoomOut}
              disabled={zoom <= 25}
              className="p-1 rounded hover:bg-muted disabled:opacity-30 transition-colors text-muted-foreground"
              aria-label={t('common.zoomOut')}
            >
              <ZoomOut size={14} />
            </button>
            <span className="text-xs text-muted-foreground tabular-nums w-9 text-center select-none">{zoom}%</span>
            <button
              onClick={zoomIn}
              disabled={zoom >= 200}
              className="p-1 rounded hover:bg-muted disabled:opacity-30 transition-colors text-muted-foreground"
              aria-label={t('common.zoomIn')}
            >
              <ZoomIn size={14} />
            </button>
          </div>
          <button
            onClick={() => setPreview(null)}
            className="p-1 rounded hover:bg-muted transition-colors text-muted-foreground shrink-0"
            aria-label={t('common.close')}
          >
            <X size={14} />
          </button>
        </div>
        {/* Image area with drag support */}
        {preview && (
          <div
            className="overflow-hidden flex items-center justify-center"
            style={{
              height: 'calc(min(90vh, 700px) - 40px)',
              cursor: 'grab',
              // Clamp aspect ratio: if image is extremely tall/wide, the container
              // constrains it; object-contain handles the rest.
              aspectRatio: 'auto',
            }}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={endDrag}
            onPointerCancel={endDrag}
            onWheel={onWheel}
            onLostPointerCapture={endDrag}
          >
            <img
              ref={imgRef}
              src={preview.src}
              alt={preview.name}
              draggable={false}
              className="select-none max-w-full max-h-full object-contain"
              style={{ transition: 'transform 0.25s ease' }}
            />
          </div>
        )}
      </DialogContent>
    </Dialog>
    </>
  );

  if (shouldProvideVaultArtifactNavigation({
    onOpenVaultNote,
    onOpenVaultHost,
    onOpenVaultSnippet,
    onOpenVaultSection,
  })) {
    return (
      <VaultArtifactNavigationProvider
        notes={notes}
        hosts={hosts}
        snippets={snippets}
        onOpenVaultNote={onOpenVaultNote}
        onOpenVaultHost={onOpenVaultHost}
        onOpenVaultSnippet={onOpenVaultSnippet}
        onOpenVaultSection={onOpenVaultSection}
      >
        {conversation}
      </VaultArtifactNavigationProvider>
    );
  }

  return conversation;
};

function areMessagesEqual(prev: ChatMessageListProps, next: ChatMessageListProps): boolean {
  if (prev.isStreaming !== next.isStreaming) return false;
  if (prev.onContinue !== next.onContinue) return false;
  if (prev.activeSessionId !== next.activeSessionId) return false;
  if (prev.activeCompaction !== next.activeCompaction) return false;
  if (prev.notes !== next.notes) return false;
  if (prev.hosts !== next.hosts) return false;
  if (prev.snippets !== next.snippets) return false;
  if (prev.onOpenVaultNote !== next.onOpenVaultNote) return false;
  if (prev.onOpenVaultHost !== next.onOpenVaultHost) return false;
  if (prev.onOpenVaultSnippet !== next.onOpenVaultSnippet) return false;
  if (prev.onOpenVaultSection !== next.onOpenVaultSection) return false;
  if (prev.onForkFromMessage !== next.onForkFromMessage) return false;
  if (prev.contextCompaction !== next.contextCompaction) return false;
  if (prev.searchState !== next.searchState) return false;
  if (prev.messages.length !== next.messages.length) return false;
  if (prev.messages === next.messages) return true;

  // Shallow-compare each message by reference
  for (let i = 0; i < prev.messages.length; i++) {
    if (prev.messages[i] !== next.messages[i]) {
      // For the last message during streaming, compare by content to avoid
      // re-renders when only the array reference changed but content is the same
      const p = prev.messages[i];
      const n = next.messages[i];
      if (
        p.id !== n.id ||
        p.content !== n.content ||
        p.thinking !== n.thinking ||
        p.role !== n.role ||
        p.statusText !== n.statusText ||
        p.executionStatus !== n.executionStatus ||
        p.errorInfo !== n.errorInfo ||
        p.iterationLimit !== n.iterationLimit ||
        p.toolCalls !== n.toolCalls ||
        p.toolResults !== n.toolResults ||
        p.agentActivities !== n.agentActivities ||
        p.usage !== n.usage
      ) {
        return false;
      }
    }
  }

  return true;
}

export default React.memo(ChatMessageList, areMessagesEqual);
