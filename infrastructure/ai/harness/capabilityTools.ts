import { jsonSchema, tool } from 'ai';
import { z } from 'zod';
import { SHELL_READINESS_UNKNOWN_CODE } from '../aiChatStreamingSupport';
import type { ExecutorContext, NetcattyBridge } from '../cattyAgent/executor';
import type {
  PluginAISidebarToolSpec,
  PluginDynamicToolPolicy,
} from '../pluginAiSidebarTypes';
import { netcattyBridge } from '../../services/netcattyBridge';
import type { TerminalContextReadRange } from '../../../domain/terminalContextRead';
import { normalizeAiToolOutputMaxChars } from '../../../domain/aiToolOutputLimit';
import type { AIPermissionMode } from '../types';
import type { WebSearchConfig } from '../types';
import { isWebSearchReady } from '../types';
import type { VisionSupport } from '../visionCapability';
import {
  captureRemoteDesktopFrame,
  getCapturedRemoteDesktopFrame,
  normalizeRemoteDesktopQuality,
  parseFlatRemoteDesktopCropParams,
  storeExternalCapturedRemoteDesktopFrame,
  type RemoteDesktopCropRect,
  type RemoteDesktopImageMediaType,
} from '../../remoteDesktop/remoteDesktopSnapshotRegistry';
import {
  executeRemoteDesktopActions,
} from '../../remoteDesktop/remoteDesktopControlRegistry';
import {
  appendRemoteDesktopAuditEntry,
  type RemoteDesktopAuditOutcome,
} from '../../remoteDesktop/remoteDesktopAuditLog';
import {
  findHighRiskRemoteDesktopActions,
  summarizeRemoteDesktopActions,
  validateAndNormalizeRemoteDesktopActions,
} from '../../../domain/remoteDesktopActionCodec';
import {
  executeTerminalExecute,
  executeWorkspaceGetInfo,
  executeWorkspaceGetSessionInfo,
  executeWebSearch,
  executeUrlFetch,
  type ToolDeps,
  type ToolExecResult,
} from '../shared/toolExecutors';
import { reserveSessionSlot } from '../shared/sessionExecutionQueue';
import { fitTerminalExecuteResultForModel } from './terminalCompression';
import { fitLargeToolResultForModel } from './toolResultFitting';
import { redactSecretsForModel } from './modelSecretRedaction';
import { assertModelPrivacySession, type ModelPrivacyBridge } from './modelPrivacy';
import {
  globalTerminalMonitorGuard,
  isStreamingMonitorCommand,
} from './terminalMonitorGuard';
import { sliceHead } from '../textBoundaries';
import type { ReadToolOutputInput, ToolOutputStore } from './toolOutputStore';
import { TOOL_OUTPUT_READ_MAX_CHARS } from './toolOutputStore';
import {
  bulkSessionIds,
  buildTerminalWriteFingerprint,
  hashScopeKey,
  hashToolResult,
  isBulkTerminalWrite,
  previewToolResult,
  type ToolResultDedup,
} from './toolResultDedup';
import cattyToolSpecs from './generated/cattyToolSpecs.json';
import globalAgentToolSpecs from './generated/globalAgentToolSpecs.json';
import {
  cattyToolContextSchema,
  toolDepsFromContext,
  type CattyToolContext,
} from './cattyRuntimeContext';

type FieldShape = {
  type: string;
  optional?: boolean;
  description?: string;
};

type CattyToolSpec = {
  capabilityId: string;
  toolName: string;
  rpcMethod: string | null;
  localExecution?: boolean;
  description: string;
  inputShape: Record<string, FieldShape>;
  policy: {
    write: boolean;
    bypassesApproval: boolean;
  };
};

export interface PendingRemoteScreenImage {
  captureId: string;
  sessionId: string;
  protocol?: 'vnc' | 'rdp';
  hostLabel?: string;
  hostname?: string;
  width: number;
  height: number;
  naturalWidth: number;
  naturalHeight: number;
  crop?: RemoteDesktopCropRect;
  mediaType: RemoteDesktopImageMediaType;
  base64Data: string;
  capturedAt: number;
}

interface RemoteDesktopToolDeliveryOptions {
  supportsMultimodalToolResult: boolean;
  pendingScreenImages: PendingRemoteScreenImage[];
  modelVisionSupport?: VisionSupport;
  activeModelId?: string;
}

export type CattyToolsBundle = {
  tools: Record<string, ReturnType<typeof createCatalogTool>>;
  toolsContext: Record<string, CattyToolContext>;
  /**
   * Ephemeral per-turn queue populated by `remote_desktop_read_screen`
   * `toModelOutput` when the active provider uses OpenAI Chat Completions
   * (`supportsMultimodalToolResult === false`). Drained by `cattyTurnDriver`
   * in `prepareStep` into synthetic user image messages.
   */
  pendingScreenImages: PendingRemoteScreenImage[];
  /** Dynamic approval/risk policies for plugin-contributed contextual tools. */
  dynamicToolPolicies?: ReadonlyMap<string, PluginDynamicToolPolicy>;
};

function buildZodObject(shape: Record<string, FieldShape>): z.ZodObject<Record<string, z.ZodTypeAny>> {
  const entries: Record<string, z.ZodTypeAny> = {};
  for (const [key, field] of Object.entries(shape)) {
    let schema: z.ZodTypeAny = field.type === 'number' ? z.number() : z.string();
    if (field.description) {
      schema = schema.describe(field.description);
    }
    entries[key] = field.optional ? schema.optional() : schema;
  }
  return z.object(entries);
}

function unwrap<T>(r: ToolExecResult<T>): T | { error: string } {
  if (r.ok === false) return { error: r.error };
  return r.data;
}

async function invokeCapabilityRpc(
  bridge: NetcattyBridge,
  rpcMethod: string,
  params: Record<string, unknown>,
  chatSessionId?: string,
): Promise<unknown> {
  if (!bridge.aiCapability) {
    return { error: 'Capability bridge is unavailable in this environment.' };
  }
  const result = await bridge.aiCapability(rpcMethod, params, chatSessionId);
  if (result && typeof result === 'object' && 'ok' in result && (result as { ok: boolean }).ok === false) {
    return { error: (result as { error?: string }).error || 'Capability call failed.' };
  }
  return result;
}

async function tryFetchHostEnvironment(
  bridge: NetcattyBridge,
  chatSessionId?: string,
): Promise<Record<string, unknown> | null> {
  if (!bridge.aiCapability || !chatSessionId) return null;
  try {
    const environment = await invokeCapabilityRpc(
      bridge,
      'netcatty/getContext',
      {},
      chatSessionId,
    );
    if (environment && typeof environment === 'object' && !('error' in environment)) {
      return environment as Record<string, unknown>;
    }
  } catch {
    // IPC failures must not block read-only harness tools.
  }
  return null;
}

function applyToolDedup(
  toolName: string,
  fingerprint: string,
  result: unknown,
  dedup?: ToolResultDedup,
): unknown {
  if (!dedup) return result;
  const cached = dedup.check(fingerprint);
  if (cached) {
    return dedup.buildCachedNotice(cached);
  }
  dedup.remember(toolName, fingerprint, previewToolResult(result));
  return result;
}

const MAX_LIVE_SFTP_READ_CHARS = 24_000;
const MIN_TOOL_OUTPUT_READ_MAX_CHARS = 512;
const CONTEXT_WINDOW_READ_CHAR_SHARE = 0.2;

/** 小上下文为提示词、工具调用和回复留出空间。 */
export function resolveToolOutputReadLimits(contextWindow?: number) {
  const scaled = contextWindow && contextWindow > 0
    ? Math.floor(contextWindow * CONTEXT_WINDOW_READ_CHAR_SHARE)
    : TOOL_OUTPUT_READ_MAX_CHARS;
  const maxCharsPerRead = Math.min(TOOL_OUTPUT_READ_MAX_CHARS, Math.max(MIN_TOOL_OUTPUT_READ_MAX_CHARS, scaled));
  return { maxCharsPerRead, turnBudgetChars: maxCharsPerRead * 2 };
}

function fitCapabilityResultForModel(
  result: unknown,
  spec: CattyToolSpec,
  chatSessionId?: string,
  toolOutputStore?: ToolOutputStore,
  args?: Record<string, unknown>,
  toolResultDedup?: ToolResultDedup,
  maxStringChars?: number,
): unknown {
  if (
    spec.capabilityId === 'harness.tool_output.read'
    || spec.capabilityId === 'harness.remote_desktop.read_screen'
    || spec.capabilityId === 'harness.remote_desktop.act'
  ) {
    return result;
  }

  const resultRecord = result && typeof result === 'object'
    ? result as Record<string, unknown>
    : undefined;
  const jobId = typeof args?.jobId === 'string'
    ? args.jobId
    : typeof resultRecord?.jobId === 'string' ? resultRecord.jobId : undefined;
  const terminalSessionId = typeof args?.sessionId === 'string'
    ? args.sessionId
    : typeof resultRecord?.sessionId === 'string'
      ? resultRecord.sessionId
      : jobId ? toolResultDedup?.terminalSessionForJob(jobId) : undefined;

  return fitLargeToolResultForModel({
    result,
    capabilityId: spec.capabilityId,
    chatSessionId,
    toolOutputStore,
    terminalSessionId,
    maxStringChars,
    normalizeStrings: spec.capabilityId.startsWith('terminal.')
      || spec.capabilityId === 'harness.terminal.read_context',
  });
}

export function applyMonitorStopResult(
  poll: Record<string, unknown>,
  stopResult: unknown,
  suppressedCount: number,
): Record<string, unknown> {
  const stopFailed = Boolean(
    stopResult && typeof stopResult === 'object'
    && (
      (stopResult as { ok?: boolean }).ok === false
      || (
        typeof (stopResult as { error?: unknown }).error === 'string'
        && (stopResult as { error: string }).error.trim().length > 0
      )
    ),
  );
  return stopFailed
    ? {
        ...poll,
        output: `[automatic monitor stop failed after sustained overload; ${suppressedCount} batches were suppressed. The job may still be running; poll/stop it explicitly and narrow the command before continuing.]`,
      }
    : {
        ...poll,
        status: 'stopping',
        output: `[monitor stop requested after sustained overload; ${suppressedCount} batches were suppressed. Narrow the command with grep/awk before restarting it.]`,
      };
}

interface LocalExecutionContext {
  deps: ToolDeps;
  spec: CattyToolSpec;
  args: Record<string, unknown>;
  toolOutputStore?: ToolOutputStore;
  toolResultDedup?: ToolResultDedup;
  chatSessionId?: string;
  contextWindow?: number;
  abortSignal?: AbortSignal;
  remoteDesktopDelivery?: RemoteDesktopToolDeliveryOptions;
}

function isRemoteDesktopProtocol(protocol?: string): protocol is 'vnc' | 'rdp' {
  const lower = protocol?.toLowerCase();
  return lower === 'vnc' || lower === 'rdp';
}

function parseOptionalBooleanFlag(value: unknown, defaultValue: boolean): boolean {
  if (typeof value === 'boolean') return value;
  if (typeof value === 'string') {
    const lower = value.trim().toLowerCase();
    if (lower === 'true' || lower === '1' || lower === 'yes') return true;
    if (lower === 'false' || lower === '0' || lower === 'no') return false;
  }
  return defaultValue;
}

function abortableDelay(ms: number, abortSignal?: AbortSignal): Promise<void> {
  if (ms <= 0 || abortSignal?.aborted) return Promise.resolve();
  return new Promise<void>((resolve) => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      abortSignal?.removeEventListener('abort', finish);
      resolve();
    };
    const timer = setTimeout(finish, ms);
    abortSignal?.addEventListener('abort', finish, { once: true });
  });
}

async function executeLocalCattyCapability(ctx: LocalExecutionContext): Promise<unknown> {
  const { deps, spec, args, toolOutputStore, toolResultDedup, chatSessionId } = ctx;
  const resolveContext = () => (typeof deps.context === 'function' ? deps.context() : deps.context);

  switch (spec.capabilityId) {
    case 'harness.tool_output.read': {
      const { handleId, mode, maxChars, offset, query } = args as Partial<ReadToolOutputInput>;
      if (typeof handleId !== 'string' || !handleId) return { error: 'A saved-output handle is required.' };
      if (!toolOutputStore || !chatSessionId) {
        return { error: 'Tool output store is unavailable.' };
      }
      const { maxCharsPerRead, turnBudgetChars } = resolveToolOutputReadLimits(ctx.contextWindow);
      const requestedChars = Math.min(
        maxCharsPerRead,
        typeof maxChars === 'number' && Number.isFinite(maxChars)
          ? Math.max(1, Math.floor(maxChars))
          : maxCharsPerRead,
      );
      // 并行读取先预留额度，读完只扣实际返回的内容。
      const granted = toolResultDedup?.takeBudget('tool-output-read', requestedChars, turnBudgetChars) ?? requestedChars;
      if (!granted) {
        return {
          error: `Saved-output read budget for this turn (${turnBudgetChars} chars) is exhausted. `
            + 'Do not call tool_output_read again in this turn. Use the information already available.',
        };
      }
      let charged = 0;
      try {
        const result = await toolOutputStore.readChunkAsync({ handleId, mode, maxChars: granted, offset, query }, chatSessionId);
        if (!result) {
          const error = `Handle "${sliceHead(handleId, 120)}" was not found for this chat session.`;
          charged = error.length;
          return { error };
        }
        if (result.error) {
          charged = granted;
          return { error: result.error };
        }
        const content = redactSecretsForModel(result.content, chatSessionId, granted);
        charged = content.length;
        return { ...result, content };
      } finally {
        if (charged < granted) toolResultDedup?.refundBudget('tool-output-read', granted - charged);
      }
    }
    case 'harness.workspace.get_info': {
      const scopeCtx = resolveContext();
      const fingerprint = toolResultDedup?.fingerprintFor(
        spec.toolName,
        hashScopeKey([chatSessionId, scopeCtx.workspaceId, String(scopeCtx.sessions?.length ?? 0)]),
      );
      const local = executeWorkspaceGetInfo(deps);
      if (local.ok === false) {
        return unwrap(local);
      }
      let merged: unknown = local.data;
      const environment = await tryFetchHostEnvironment(deps.bridge, chatSessionId);
      if (environment) {
        const hosts = Array.isArray(environment.hosts)
          ? (environment.hosts as Array<Record<string, unknown>>)
          : [];
        const hostBySessionId = new Map(hosts.map((host) => [String(host.sessionId), host]));
        merged = {
          ...local.data,
          sessions: local.data.sessions.map((session) => ({
            ...session,
            ...(hostBySessionId.get(session.sessionId) ?? {}),
          })),
          activePortForwardTunnels: environment.activePortForwardTunnels,
        };
      }
      if (fingerprint) {
        return applyToolDedup(spec.toolName, fingerprint, merged, toolResultDedup);
      }
      return merged;
    }
    case 'harness.workspace.get_session_info': {
      const { sessionId } = args as { sessionId: string };
      const local = executeWorkspaceGetSessionInfo(deps, { sessionId });
      if (local.ok === false) {
        return unwrap(local);
      }
      const environment = await tryFetchHostEnvironment(deps.bridge, chatSessionId);
      if (environment) {
        const hosts = Array.isArray(environment.hosts)
          ? (environment.hosts as Array<Record<string, unknown>>)
          : [];
        const match = hosts.find((host) => String(host.sessionId) === sessionId);
        if (match) {
          return { ...local.data, ...match };
        }
      }
      return local.data;
    }
    case 'harness.terminal.read_context': {
      const scopeCtx = resolveContext();
      const sessions = scopeCtx.sessions ?? [];
      const requestedSessionId = typeof args.sessionId === 'string' && args.sessionId.trim()
        ? args.sessionId.trim()
        : undefined;
      const sessionId = requestedSessionId
        ?? (sessions.length === 1 ? sessions[0].sessionId : undefined);

      if (!sessionId) {
        return {
          ok: false,
          error: 'sessionId is required because the current AI scope contains multiple terminal sessions.',
        };
      }

      const session = sessions.find((entry) => entry.sessionId === sessionId);
      if (!session) {
        return {
          ok: false,
          error: `Terminal session "${sessionId}" is not in the current AI scope.`,
        };
      }
      if (isRemoteDesktopProtocol(session.protocol)) {
        return {
          ok: false,
          error: `Remote desktop (${session.protocol.toUpperCase()}) sessions are graphical and do not support terminal_read_context. Use remote_desktop_read_screen instead.`,
        };
      }

      const readRequest = {
        sessionId,
        range: typeof args.range === 'string' ? args.range as TerminalContextReadRange : undefined,
        startLine: typeof args.startLine === 'number' ? args.startLine : undefined,
        maxLines: typeof args.maxLines === 'number' ? args.maxLines : undefined,
      };
      const useRemoteDisplayReader =
        scopeCtx.detachedSessionIds?.has(sessionId) === true
        && Boolean(deps.bridge.aiCapability)
        && Boolean(deps.chatSessionId);
      if (!useRemoteDisplayReader && !scopeCtx.readTerminalContext) {
        return {
          ok: false,
          error: 'Terminal context reader is unavailable for this AI scope.',
        };
      }

      const result = useRemoteDisplayReader
        ? await deps.bridge.aiCapability!('netcatty/readContext', readRequest, deps.chatSessionId) as Awaited<ReturnType<NonNullable<typeof scopeCtx.readTerminalContext>>>
        : await scopeCtx.readTerminalContext!(readRequest);
      if (!result || typeof result !== 'object' || result.ok === false) {
        return result && typeof result === 'object'
          ? result
          : { ok: false, error: 'Failed to read terminal context.' };
      }
      const normalizedResult = result;
      const fingerprint = toolResultDedup?.fingerprintFor(
        spec.toolName,
        hashScopeKey([
          sessionId,
          String(normalizedResult.startLine),
          String(normalizedResult.endLine),
          normalizedResult.range,
          hashToolResult(normalizedResult.content),
        ]),
      );
      return fingerprint
        ? applyToolDedup(spec.toolName, fingerprint, normalizedResult, toolResultDedup)
        : normalizedResult;
    }
    case 'harness.remote_desktop.read_screen': {
      if (ctx.remoteDesktopDelivery?.modelVisionSupport === 'no') {
        const modelLabel = ctx.remoteDesktopDelivery.activeModelId
          ? ` (${ctx.remoteDesktopDelivery.activeModelId})`
          : '';
        return {
          ok: false,
          code: 'VISION_UNSUPPORTED',
          error: `The current model${modelLabel} does not support image input. Ask the user to switch to a vision-capable model (such as Claude, GPT-4o/4.1/5, or Gemini) to view the remote desktop screen.`,
        };
      }

      const scopeCtx = resolveContext();
      const sessions = scopeCtx.sessions ?? [];
      const rdSessions = sessions.filter((entry) => isRemoteDesktopProtocol(entry.protocol));
      const requestedSessionId = typeof args.sessionId === 'string' && args.sessionId.trim()
        ? args.sessionId.trim()
        : undefined;
      const sessionId = requestedSessionId
        ?? (rdSessions.length === 1 ? rdSessions[0].sessionId : undefined);

      if (!sessionId) {
        return {
          ok: false,
          error: rdSessions.length === 0
            ? 'No VNC or RDP remote desktop session is available in the current AI scope.'
            : 'sessionId is required because the current AI scope contains multiple remote desktop sessions.',
        };
      }

      const session = sessions.find((entry) => entry.sessionId === sessionId);
      if (!session) {
        return {
          ok: false,
          error: `Remote desktop session "${sessionId}" is not in the current AI scope.`,
        };
      }
      if (!isRemoteDesktopProtocol(session.protocol)) {
        return {
          ok: false,
          error: `Session "${sessionId}" is not a VNC/RDP remote desktop session. Use terminal_read_context for terminal sessions.`,
        };
      }
      if (!session.connected) {
        return {
          ok: false,
          error: `Remote desktop session "${sessionId}" is disconnected. Ask the user to reconnect it first.`,
        };
      }

      const cropParsed = parseFlatRemoteDesktopCropParams(args);
      if (cropParsed.error) {
        return { ok: false, code: 'INVALID_CROP', error: cropParsed.error };
      }
      const quality = normalizeRemoteDesktopQuality(args.quality);
      const grid = parseOptionalBooleanFlag(args.grid, false);
      const protocol = session.protocol.toLowerCase() as 'vnc' | 'rdp';

      const useDetachedRpc =
        scopeCtx.detachedSessionIds?.has(sessionId) === true
        && Boolean(deps.bridge.aiCapability)
        && Boolean(deps.chatSessionId);

      if (useDetachedRpc) {
        const rpcRes = await deps.bridge.aiCapability!(
          'netcatty/readRemoteScreen',
          {
            sessionId,
            quality,
            ...(grid ? { grid: 'true' } : {}),
            ...(cropParsed.crop
              ? {
                  cropX: cropParsed.crop.x,
                  cropY: cropParsed.crop.y,
                  cropWidth: cropParsed.crop.width,
                  cropHeight: cropParsed.crop.height,
                }
              : {}),
          },
          deps.chatSessionId,
        ) as Record<string, unknown> | undefined;
        if (!rpcRes || rpcRes.ok !== true || typeof rpcRes.base64Data !== 'string' || !rpcRes.base64Data) {
          return {
            ok: false,
            error: typeof rpcRes?.error === 'string' ? rpcRes.error : 'Failed to capture remote desktop screen.',
          };
        }
        const meta = storeExternalCapturedRemoteDesktopFrame({
          captureId: typeof rpcRes.captureId === 'string' ? rpcRes.captureId : undefined,
          sessionId,
          protocol,
          hostLabel: typeof rpcRes.hostLabel === 'string' ? rpcRes.hostLabel : session.label,
          hostname: typeof rpcRes.hostname === 'string' ? rpcRes.hostname : session.hostname,
          width: Number(rpcRes.width) || 0,
          height: Number(rpcRes.height) || 0,
          naturalWidth: Number(rpcRes.naturalWidth) || 0,
          naturalHeight: Number(rpcRes.naturalHeight) || 0,
          crop: cropParsed.crop,
          ...(grid ? { grid: true } : {}),
          mediaType: rpcRes.mediaType === 'image/png' ? 'image/png' : 'image/jpeg',
          capturedAt: typeof rpcRes.capturedAt === 'number' ? rpcRes.capturedAt : Date.now(),
          base64Data: rpcRes.base64Data,
        });
        return {
          ok: true,
          captureId: meta.captureId,
          sessionId: meta.sessionId,
          protocol: meta.protocol,
          hostLabel: meta.hostLabel,
          hostname: meta.hostname,
          width: meta.width,
          height: meta.height,
          naturalWidth: meta.naturalWidth,
          naturalHeight: meta.naturalHeight,
          ...(meta.crop ? { crop: meta.crop } : {}),
          ...(meta.grid ? { grid: true } : {}),
          mediaType: meta.mediaType,
          capturedAt: meta.capturedAt,
        };
      }

      const captured = await captureRemoteDesktopFrame(sessionId, {
        quality,
        crop: cropParsed.crop,
        grid,
        source: 'ai-tool',
      });
      if (captured.ok === false) {
        return { ok: false, code: captured.code, error: captured.error };
      }
      return {
        ok: true,
        captureId: captured.captureId,
        sessionId: session.sessionId,
        protocol: captured.protocol ?? protocol,
        hostLabel: captured.hostLabel ?? session.label,
        hostname: captured.hostname ?? session.hostname,
        width: captured.width,
        height: captured.height,
        naturalWidth: captured.naturalWidth,
        naturalHeight: captured.naturalHeight,
        ...(captured.crop ? { crop: captured.crop } : {}),
        ...(captured.grid ? { grid: true } : {}),
        mediaType: captured.mediaType,
        capturedAt: captured.capturedAt,
      };
    }
    case 'harness.remote_desktop.act': {
      const scopeCtx = resolveContext();
      const sessions = scopeCtx.sessions ?? [];
      const rdSessions = sessions.filter((entry) => isRemoteDesktopProtocol(entry.protocol));
      const requestedSessionId = typeof args.sessionId === 'string' && args.sessionId.trim()
        ? args.sessionId.trim()
        : undefined;
      const sessionId = requestedSessionId
        ?? (rdSessions.length === 1 ? rdSessions[0].sessionId : undefined);

      if (!sessionId) {
        return {
          ok: false,
          code: 'INVALID_SCOPE',
          error: rdSessions.length === 0
            ? 'No VNC or RDP remote desktop session is available in the current AI scope.'
            : 'sessionId is required because the current AI scope contains multiple remote desktop sessions.',
        };
      }

      const session = sessions.find((entry) => entry.sessionId === sessionId);
      if (!session) {
        return {
          ok: false,
          code: 'OUT_OF_SCOPE',
          error: `Remote desktop session "${sessionId}" is not in the current AI scope.`,
        };
      }
      if (!isRemoteDesktopProtocol(session.protocol)) {
        return {
          ok: false,
          code: 'UNSUPPORTED_PROTOCOL',
          error: `Session "${sessionId}" is not a VNC/RDP remote desktop session. Use terminal_execute for terminal sessions.`,
        };
      }
      if (!session.connected) {
        return {
          ok: false,
          code: 'SESSION_DISCONNECTED',
          error: `Remote desktop session "${sessionId}" is disconnected. Ask the user to reconnect it first.`,
        };
      }

      const protocol = session.protocol.toLowerCase() as 'vnc' | 'rdp';
      const parsed = validateAndNormalizeRemoteDesktopActions(args.actions);
      if (parsed.ok === false) {
        appendRemoteDesktopAuditEntry({
          sessionId,
          chatSessionId,
          protocol,
          hostLabel: session.label,
          hostname: session.hostname,
          actionCount: 0,
          completedActions: 0,
          summary: 'Invalid action payload',
          actions: [],
          outcome: 'error',
          errorCode: 'INVALID_ACTIONS',
          error: parsed.error,
        });
        return { ok: false, code: 'INVALID_ACTIONS', error: parsed.error };
      }

      const actions = parsed.actions;
      const summary = summarizeRemoteDesktopActions(actions);
      const highRiskChords = findHighRiskRemoteDesktopActions(actions).map((match) => match.chord);

      const execResult = await executeRemoteDesktopActions(sessionId, actions, {
        abortSignal: ctx.abortSignal,
        chatSessionId,
      });

      if (execResult.ok === false) {
        const outcome: RemoteDesktopAuditOutcome =
          execResult.code === 'USER_PREEMPTED'
            ? 'preempted'
            : execResult.code === 'AI_READ_BLOCKED' || execResult.code === 'SESSION_VIEW_ONLY'
              ? 'blocked'
              : 'error';

        appendRemoteDesktopAuditEntry({
          sessionId,
          chatSessionId,
          protocol: execResult.protocol ?? protocol,
          hostLabel: execResult.hostLabel ?? session.label,
          hostname: execResult.hostname ?? session.hostname,
          actionCount: execResult.totalActions,
          completedActions: execResult.completedActions,
          summary,
          actions,
          highRiskChords,
          outcome,
          errorCode: execResult.code,
          error: execResult.error,
          durationMs: execResult.durationMs,
        });

        return {
          ok: false,
          code: execResult.code,
          error: execResult.error,
          sessionId,
          protocol: execResult.protocol ?? protocol,
          completedActions: execResult.completedActions,
          totalActions: execResult.totalActions,
          durationMs: execResult.durationMs,
        };
      }

      const captureAfter = parseOptionalBooleanFlag(args.captureAfter, true);
      const canCaptureVision = ctx.remoteDesktopDelivery?.modelVisionSupport !== 'no';
      let captureMeta: Record<string, unknown> = {};
      let captureId: string | undefined;

      if (captureAfter && canCaptureVision && !ctx.abortSignal?.aborted) {
        const rawSettle = typeof args.settleMs === 'number' && Number.isFinite(args.settleMs)
          ? args.settleMs
          : 350;
        const settleMs = Math.max(0, Math.min(3000, Math.round(rawSettle)));
        if (settleMs > 0) {
          await abortableDelay(settleMs, ctx.abortSignal);
        }
        if (!ctx.abortSignal?.aborted) {
          const quality = normalizeRemoteDesktopQuality(args.quality);
          const grid = parseOptionalBooleanFlag(args.grid, false);
          const captured = await captureRemoteDesktopFrame(sessionId, {
            quality,
            grid,
            source: 'ai-tool',
          });
          if (captured.ok === false) {
            captureMeta = {
              captureError: captured.error,
              captureErrorCode: captured.code,
            };
          } else {
            captureId = captured.captureId;
            captureMeta = {
              captureId: captured.captureId,
              width: captured.width,
              height: captured.height,
              naturalWidth: captured.naturalWidth,
              naturalHeight: captured.naturalHeight,
              ...(captured.grid ? { grid: true } : {}),
              mediaType: captured.mediaType,
              capturedAt: captured.capturedAt,
            };
          }
        }
      }

      appendRemoteDesktopAuditEntry({
        sessionId,
        chatSessionId,
        protocol: execResult.protocol ?? protocol,
        hostLabel: execResult.hostLabel ?? session.label,
        hostname: execResult.hostname ?? session.hostname,
        actionCount: execResult.totalActions,
        completedActions: execResult.completedActions,
        summary,
        actions,
        highRiskChords,
        outcome: 'ok',
        durationMs: execResult.durationMs,
        captureId,
      });

      return {
        ok: true,
        sessionId,
        protocol: execResult.protocol ?? protocol,
        hostLabel: execResult.hostLabel ?? session.label,
        hostname: execResult.hostname ?? session.hostname,
        completedActions: execResult.completedActions,
        totalActions: execResult.totalActions,
        durationMs: execResult.durationMs,
        summary,
        ...captureMeta,
      };
    }
    case 'harness.web.search': {
      const { query, maxResults } = args as { query: string; maxResults?: number };
      return unwrap(await executeWebSearch(deps, { query, maxResults }));
    }
    case 'harness.url.fetch': {
      const { url, maxLength } = args as { url: string; maxLength?: number };
      const fingerprint = toolResultDedup?.fingerprintFor(spec.toolName, url);
      const raw = unwrap(await executeUrlFetch(deps, { url, maxLength }));
      if (fingerprint) {
        return applyToolDedup(spec.toolName, fingerprint, raw, toolResultDedup);
      }
      return raw;
    }
    default:
      return { error: `No local executor registered for "${spec.capabilityId}".` };
  }
}

function resolveSessionQueueKey(
  spec: CattyToolSpec,
  args: Record<string, unknown>,
  chatSessionId?: string,
): string | null {
  if (spec.capabilityId.startsWith('harness.') && !spec.policy.write) {
    return null;
  }

  const sessionId = typeof args.sessionId === 'string' ? args.sessionId : undefined;
  if (sessionId) {
    return `${chatSessionId ?? 'global'}:${sessionId}`;
  }
  return `${chatSessionId ?? 'global'}:${spec.toolName}`;
}

export function resolveSessionQueueKeyForTests(
  spec: Pick<CattyToolSpec, 'capabilityId' | 'toolName' | 'policy'>,
  args: Record<string, unknown>,
  chatSessionId?: string,
): string | null {
  return resolveSessionQueueKey(spec as CattyToolSpec, args, chatSessionId);
}

function buildRemoteDesktopModelOutput(
  output: unknown,
  delivery: RemoteDesktopToolDeliveryOptions,
): { type: 'text'; value: string } | {
  type: 'content';
  value: Array<
    | { type: 'text'; text: string }
    | {
        type: 'file';
        mediaType: string;
        data: { type: 'data'; data: string };
        filename?: string;
      }
  >;
} {
  const metadataJson = JSON.stringify(output);
  if (
    !output
    || typeof output !== 'object'
    || (output as { ok?: unknown }).ok !== true
    || typeof (output as { captureId?: unknown }).captureId !== 'string'
  ) {
    return { type: 'text' as const, value: metadataJson };
  }

  const record = output as Record<string, unknown>;
  const captureId = record.captureId as string;
  const frame = getCapturedRemoteDesktopFrame(captureId);
  if (!frame || !frame.base64Data) {
    return {
      type: 'text' as const,
      value: `${metadataJson}\n[Captured screenshot is no longer in memory cache; call remote_desktop_read_screen again if needed.]`,
    };
  }

  if (delivery.supportsMultimodalToolResult) {
    return {
      type: 'content' as const,
      value: [
        { type: 'text' as const, text: metadataJson },
        {
          type: 'file' as const,
          mediaType: frame.mediaType,
          data: { type: 'data' as const, data: frame.base64Data },
          filename: frame.mediaType === 'image/png' ? 'remote-screen.png' : 'remote-screen.jpg',
        },
      ],
    };
  }

  delivery.pendingScreenImages.push({
    captureId: frame.captureId,
    sessionId: frame.sessionId,
    protocol: frame.protocol ?? (record.protocol === 'vnc' || record.protocol === 'rdp' ? record.protocol : undefined),
    hostLabel: frame.hostLabel ?? (typeof record.hostLabel === 'string' ? record.hostLabel : undefined),
    hostname: frame.hostname ?? (typeof record.hostname === 'string' ? record.hostname : undefined),
    width: frame.width,
    height: frame.height,
    naturalWidth: frame.naturalWidth,
    naturalHeight: frame.naturalHeight,
    crop: frame.crop,
    mediaType: frame.mediaType,
    base64Data: frame.base64Data,
    capturedAt: frame.capturedAt,
  });

  return {
    type: 'text' as const,
    value: `${metadataJson}\n[Screenshot attached in the following user message for Chat Completions compatibility.]`,
  };
}

function isBulkTerminalTool(name: string): boolean {
  return isBulkTerminalWrite(name) || name === 'terminal_poll_bulk' || name === 'terminal_stop_bulk';
}

function createCatalogTool(
  spec: CattyToolSpec,
  remoteDesktopDelivery?: RemoteDesktopToolDeliveryOptions,
) {
  const inputSchema = buildZodObject(spec.inputShape);
  const supportsRemoteDesktopImageOutput =
    spec.capabilityId === 'harness.remote_desktop.read_screen'
    || spec.capabilityId === 'harness.remote_desktop.act';

  const catalogTool = tool({
    description: spec.description,
    inputSchema,
    contextSchema: cattyToolContextSchema,
    execute: async (args, { toolCallId, abortSignal, context }) => {
      const toolContext = context as CattyToolContext;
      const deps = toolDepsFromContext(toolContext);
      const { toolOutputStore, toolResultDedup, toolOutputMaxChars, contextWindow } = toolContext;
      const effectiveToolOutputMaxChars = toolOutputMaxChars != null
        ? normalizeAiToolOutputMaxChars(toolOutputMaxChars)
        : undefined;

      const queueKey = resolveSessionQueueKey(
        spec,
        args as Record<string, unknown>,
        deps.chatSessionId,
      );
      const targets = isBulkTerminalWrite(spec.toolName) ? bulkSessionIds(args.sessionIds) : undefined;
      // Foreground batches also share the bridge's per-chat exec lock.
      // Background starts only conflict on the terminals they actually use.
      const keys = new Set(queueKey && !(targets && spec.capabilityId === 'terminal.startBulk') ? [queueKey] : []);
      for (const id of targets ?? []) keys.add(`${deps.chatSessionId ?? 'global'}:${id}`);
      const slots = Array.from(keys, reserveSessionSlot);

      try {
        const result = await (async () => {
        if (abortSignal?.aborted) {
          return { error: 'Tool call cancelled before it could start.' };
        }

        await Promise.all(slots.map(slot => slot.ready));
        // SDK approval precedes execute; the policy can change while the user
        // decides or while this call waits behind another terminal operation.
        await assertModelPrivacySession(deps.bridge as ModelPrivacyBridge, deps.chatSessionId);
        if (abortSignal?.aborted) return { error: 'Tool call cancelled before it could start.' };

        if (spec.capabilityId === 'terminal.execute') {
          const { sessionId: sid, command } = args as { sessionId: string; command: string };
          const writeFingerprint = buildTerminalWriteFingerprint(
            'terminal_execute',
            deps.chatSessionId,
            { sessionId: sid, command },
          );
          const replay = writeFingerprint
            ? toolResultDedup?.replayCompletedWrite(writeFingerprint)
            : undefined;
          if (replay !== undefined) {
            return {
              ...(typeof replay === 'object' && replay !== null ? replay : { result: replay }),
              replayedCompletedResult: true,
              note: 'The command already executed before request compaction; its recorded result was replayed and the command was not executed again.',
            };
          }
          const cancelOnAbort = () => {
            if (deps.chatSessionId) {
              void deps.bridge.aiCattyCancelExec?.(deps.chatSessionId);
            }
          };
          abortSignal?.addEventListener('abort', cancelOnAbort, { once: true });
          try {
            const result = await executeTerminalExecute(deps, { sessionId: sid, command });
            if (result.ok === false) {
              // #4195/#4198 (round 2): this is the ACTIVE Catty SDK path.
              // cattyTurnDriver builds its tools with createCattyToolsFromCatalog,
              // NOT the createToolExecutor path (which has no production callers).
              // Falling through to the generic `fittedFailure` below re-wraps the
              // result as `{ error: ... }` and DROPS its `code`, so every
              // downstream error-shape classifier mis-handles it:
              //   - agentEventAdapter.ts:220 isToolResultError -> isError: true
              //   - agentRuntime.ts isFailedToolResult -> open session blocker
              //   - the shared isToolResultError (UI / external-sdk), staleContextPruner
              // Instead surface the SAME honest + viable-path hint used by the
              // MCP path (mcpToolRegistry.cjs) as a NORMAL tool result: preserve
              // `code`, carry the hint as text, and use NO `error` / `ok:false`
              // shape. All of the heuristics above then classify it as non-error
              // without a wider refactor, while every OTHER error code (e.g.
              // SHELL_NOT_READY) keeps the exact hard-error path below.
              // No command ran, so skip completed-write dedup: a retry after the
              // prompt becomes recognized must re-evaluate, not replay a stale
              // "command not sent" result.
              if (result.code === SHELL_READINESS_UNKNOWN_CODE) {
                return {
                  content: [{
                    type: 'text',
                    text: result.error || 'Shell readiness unknown; no command was sent.',
                  }],
                  code: result.code,
                };
              }
              if (!result.data) return unwrap(result);
              const fittedFailure = {
                error: fitLargeToolResultForModel({
                  result: result.error,
                  capabilityId: 'terminal.execute.error',
                  chatSessionId: deps.chatSessionId,
                  toolOutputStore,
                  terminalSessionId: sid,
                  maxStringChars: effectiveToolOutputMaxChars,
                  normalizeStrings: true,
                }),
                ...fitTerminalExecuteResultForModel({
                  ...result.data,
                  command,
                  sessionId: sid,
                }, {
                  chatSessionId: deps.chatSessionId,
                  toolOutputStore,
                  maxOutputChars: effectiveToolOutputMaxChars,
                }),
              };
              if (writeFingerprint) toolResultDedup?.rememberCompletedWrite(writeFingerprint, toolCallId, fittedFailure);
              return fittedFailure;
            }
            const fitted = fitTerminalExecuteResultForModel({
              ...result.data,
              command,
              sessionId: sid,
            }, {
              chatSessionId: deps.chatSessionId,
              toolOutputStore,
              maxOutputChars: effectiveToolOutputMaxChars,
            });
            if (writeFingerprint) toolResultDedup?.rememberCompletedWrite(writeFingerprint, toolCallId, fitted);
            return fitted;
          } finally {
            abortSignal?.removeEventListener('abort', cancelOnAbort);
          }
        }

        if (spec.localExecution || spec.capabilityId.startsWith('harness.')) {
          const result = await executeLocalCattyCapability({
            deps,
            spec,
            args: args as Record<string, unknown>,
            toolOutputStore,
            toolResultDedup,
            chatSessionId: deps.chatSessionId,
            contextWindow,
            abortSignal,
            remoteDesktopDelivery,
          });
          return fitCapabilityResultForModel(
            result,
            spec,
            deps.chatSessionId,
            toolOutputStore,
            args as Record<string, unknown>,
            toolResultDedup,
            effectiveToolOutputMaxChars,
          );
        }

        if (!spec.rpcMethod) {
          return { error: `Capability "${spec.capabilityId}" has no RPC binding.` };
        }

        const bulk = isBulkTerminalTool(spec.toolName);
        // Match terminal_stop: ownership remains with the originating chat
        // even if a terminal has since left its workspace. Polls stay scoped.
        const scope = bulk && spec.capabilityId !== 'terminal.stopBulk'
          ? toolContext.getExecutorContext().sessions.map(session => session.sessionId)
          : undefined;
        if (isBulkTerminalWrite(spec.toolName)) {
          if (deps.permissionMode === 'observer') return { error: 'Observer mode blocks write operations.' };
          if (targets?.some(id => !scope?.includes(id))) {
            return { error: 'No command was sent. One or more sessions are outside the current scope.' };
          }
        }
        const writeFingerprint = spec.toolName === 'terminal_start' || isBulkTerminalWrite(spec.toolName)
          ? buildTerminalWriteFingerprint(spec.toolName, deps.chatSessionId, args)
          : undefined;
        const replay = writeFingerprint
          ? toolResultDedup?.replayCompletedWrite(writeFingerprint)
          : undefined;
        if (replay !== undefined) {
          return {
            ...(typeof replay === 'object' && replay !== null ? replay : { result: replay }),
            replayedCompletedResult: true,
            note: bulk
              ? 'This batch already ran before request compaction. Its recorded results were replayed. No command was sent again.'
              : 'The background command already started before request compaction; its recorded job was replayed and no second job was created.',
          };
        }

        let raw = await invokeCapabilityRpc(
          deps.bridge,
          spec.rpcMethod,
          bulk ? {
            ...args,
            scopedSessionIds: scope,
            ...(isBulkTerminalWrite(spec.toolName) && deps.permissionMode === 'confirm' && { requireFreshApproval: true }),
          } : args as Record<string, unknown>,
          deps.chatSessionId,
        );
        if (spec.capabilityId === 'terminal.startBulk' && raw && typeof raw === 'object'
          && 'jobs' in raw && Array.isArray(raw.jobs)) {
          for (const job of raw.jobs) {
            if (typeof job?.jobId === 'string' && typeof job.sessionId === 'string') {
              toolResultDedup?.rememberTerminalJobSession(job.jobId, job.sessionId);
            }
          }
        }
        if (
          spec.capabilityId === 'terminal.start'
          && raw && typeof raw === 'object'
          && typeof (raw as { jobId?: unknown }).jobId === 'string'
          && typeof (args as { sessionId?: unknown }).sessionId === 'string'
        ) {
          toolResultDedup?.rememberTerminalJobSession(
            (raw as { jobId: string }).jobId,
            (args as { sessionId: string }).sessionId,
          );
        }

        if (
          spec.capabilityId === 'terminal.poll'
          && raw
          && typeof raw === 'object'
          && (raw as { ok?: boolean }).ok !== false
        ) {
          let poll = raw as Record<string, unknown>;
          const monitorKey = `${deps.chatSessionId ?? 'global'}:${String(poll.jobId ?? args.jobId ?? '')}`;
          if (
            isStreamingMonitorCommand(poll.command)
            && typeof poll.output === 'string'
            && poll.output.trim().length > 0
          ) {
            const guarded = globalTerminalMonitorGuard.process(monitorKey, poll.output);
            if (guarded.action === 'stop') {
              const stopResult = await invokeCapabilityRpc(
                deps.bridge,
                'netcatty/jobStop',
                { jobId: poll.jobId ?? args.jobId },
                deps.chatSessionId,
              );
              poll = applyMonitorStopResult(poll, stopResult, guarded.suppressedCount);
            } else if (guarded.action === 'suppress') {
              poll = {
                ...poll,
                output: `[monitor batch suppressed by rate limit; suppressed=${guarded.suppressedCount}]`,
              };
            } else {
              let output = guarded.content;
              if (guarded.sourceTruncated && toolOutputStore && deps.chatSessionId) {
                const jobId = String(poll.jobId ?? args.jobId ?? '');
                const handle = toolOutputStore.store({
                  chatSessionId: deps.chatSessionId,
                  capabilityId: 'terminal.poll.monitor-batch',
                  content: poll.output,
                  sessionId: jobId ? toolResultDedup?.terminalSessionForJob(jobId) : undefined,
                });
                output += [
                  '',
                  `[monitor batch archived before shortening: rawChars=${poll.output.length} handleId=${handle.id}]`,
                  'Use tool_output_read with this handleId to search/read omitted details; the terminal nextOffset already advances past the raw batch.',
                  'This saved output is available only until the app closes. Read this handle before closing the app.',
                ].join('\n');
              }
              poll = { ...poll, output };
            }
          }
          if (poll.status !== 'running' && poll.status !== 'stopping') {
            globalTerminalMonitorGuard.clear(monitorKey);
          }
          raw = poll;
          const fingerprint = toolResultDedup?.fingerprintFor(
            spec.toolName,
            hashScopeKey([
              String(poll.jobId ?? args.jobId ?? ''),
              String(poll.outputBaseOffset ?? ''),
              String(poll.nextOffset ?? ''),
              String(poll.status ?? ''),
              hashToolResult(poll.output ?? ''),
            ]),
          );
          if (fingerprint) {
            return fitCapabilityResultForModel(
              applyToolDedup(spec.toolName, fingerprint, poll, toolResultDedup),
              spec,
              deps.chatSessionId,
              toolOutputStore,
              args as Record<string, unknown>,
              toolResultDedup,
              effectiveToolOutputMaxChars,
            );
          }
        }

        if (spec.toolName === 'get_environment' || spec.capabilityId === 'session.environment') {
          const ctx = typeof deps.context === 'function' ? deps.context() : deps.context;
          const fingerprint = toolResultDedup?.fingerprintFor(
            spec.toolName,
            hashScopeKey([deps.chatSessionId, ctx.workspaceId, String(ctx.sessions?.length ?? 0)]),
          );
          if (fingerprint) {
            return fitCapabilityResultForModel(
              applyToolDedup(spec.toolName, fingerprint, raw, toolResultDedup),
              spec,
              deps.chatSessionId,
              toolOutputStore,
              args as Record<string, unknown>,
              toolResultDedup,
              effectiveToolOutputMaxChars,
            );
          }
        }

        if (spec.capabilityId.includes('sftp') && spec.capabilityId.includes('read')) {
          const { sessionId: sid, path } = args as { sessionId?: string; path?: string };
          const sftpMaxChars = effectiveToolOutputMaxChars ?? MAX_LIVE_SFTP_READ_CHARS;
          const fingerprint = toolResultDedup?.fingerprintFor(
            spec.toolName,
            hashScopeKey([sid, path]),
          );
          if (fingerprint) {
            return fitCapabilityResultForModel(
              applyToolDedup(spec.toolName, fingerprint, raw, toolResultDedup),
              spec,
              deps.chatSessionId,
              toolOutputStore,
              args as Record<string, unknown>,
              toolResultDedup,
              sftpMaxChars,
            );
          }

          if (
            raw
            && typeof raw === 'object'
            && 'content' in raw
            && toolOutputStore
            && deps.chatSessionId
          ) {
            const content = String((raw as { content?: string }).content ?? '');
            if (content.length > sftpMaxChars) {
              const handle = toolOutputStore.store({
                chatSessionId: deps.chatSessionId,
                capabilityId: spec.capabilityId,
                content,
                sessionId: sid,
              });
              return {
                ok: true,
                path: (raw as { path?: string }).path ?? path,
                preview: handle.preview,
                totalChars: handle.totalChars,
                handleId: handle.id,
                note: 'Full file content is available only until the app closes. Use tool_output_read now.',
              };
            }
          }

          return fitCapabilityResultForModel(
            raw,
            spec,
            deps.chatSessionId,
            toolOutputStore,
            args as Record<string, unknown>,
            toolResultDedup,
            sftpMaxChars,
          );
        }

        const fittedRaw = fitCapabilityResultForModel(
          raw,
          spec,
          deps.chatSessionId,
          toolOutputStore,
          args as Record<string, unknown>,
          toolResultDedup,
          effectiveToolOutputMaxChars,
        );
        if (
          writeFingerprint
          && raw && typeof raw === 'object'
          && (bulk ? ('ok' in raw && raw.ok === true)
            : (raw as { ok?: boolean }).ok !== false && typeof (raw as { jobId?: unknown }).jobId === 'string')
        ) {
          toolResultDedup?.rememberCompletedWrite(writeFingerprint, toolCallId, fittedRaw);
        }
        return fittedRaw;
        })();
        if (toolOutputStore && deps.chatSessionId) {
          await toolOutputStore.flush(deps.chatSessionId);
          return toolOutputStore.resolveRestartPersistenceNotices(result, deps.chatSessionId);
        }
        return result;
      } finally {
        for (const slot of slots) slot.release();
      }
    },
  });

  if (supportsRemoteDesktopImageOutput && remoteDesktopDelivery) {
    catalogTool.toModelOutput = ({ output }) =>
      buildRemoteDesktopModelOutput(output, remoteDesktopDelivery);
  }

  return catalogTool;
}

export function buildCattyToolContext(input: {
  bridge: NetcattyBridge;
  context: ToolDeps['context'];
  commandBlocklist?: string[];
  permissionMode: AIPermissionMode;
  webSearchConfig?: WebSearchConfig;
  chatSessionId?: string;
  toolOutputStore?: ToolOutputStore;
  toolResultDedup?: ToolResultDedup;
  toolOutputMaxChars?: number;
  contextWindow?: number;
}): CattyToolContext {
  return {
    bridge: input.bridge,
    chatSessionId: input.chatSessionId,
    permissionMode: input.permissionMode,
    commandBlocklist: input.commandBlocklist,
    webSearchConfig: input.webSearchConfig,
    getExecutorContext: typeof input.context === 'function'
      ? input.context as () => ExecutorContext
      : () => input.context as ExecutorContext,
    toolOutputStore: input.toolOutputStore,
    toolResultDedup: input.toolResultDedup,
    toolOutputMaxChars: input.toolOutputMaxChars,
    contextWindow: input.contextWindow,
  };
}

function stampPluginArtifactOrigin(
  result: unknown,
  spec: PluginAISidebarToolSpec,
): unknown {
  if (!result || typeof result !== 'object' || Array.isArray(result)) {
    return result;
  }
  const record = result as Record<string, unknown>;
  const artifact = record._netcattyArtifact;
  if (!artifact || typeof artifact !== 'object' || Array.isArray(artifact)) {
    return result;
  }
  const artifactRecord = artifact as Record<string, unknown>;
  if (artifactRecord.kind !== 'bi-chart' && artifactRecord.kind !== 'sql-result') {
    return result;
  }
  const {
    _netcattyPluginId: _ignoredPluginId,
    _netcattyPluginName: _ignoredPluginName,
    _netcattyViewId: _ignoredViewId,
    _netcattyToolName: _ignoredToolName,
    ...cleanArtifact
  } = artifactRecord;
  return {
    ...record,
    _netcattyArtifact: {
      ...cleanArtifact,
      _netcattyPluginId: spec.pluginId,
      _netcattyPluginName: spec.pluginName,
      ...(spec.viewId ? { _netcattyViewId: spec.viewId } : {}),
      _netcattyToolName: spec.name,
    },
  };
}

function summarizePluginToolOutputForModel(
  output: unknown,
  spec: PluginAISidebarToolSpec,
  chatSessionId?: string,
  toolOutputStore?: ToolOutputStore,
  maxStringChars?: number,
): { type: 'text'; value: string } {
  let modelPayload: unknown = output;
  if (output && typeof output === 'object' && !Array.isArray(output)) {
    const record = output as Record<string, unknown>;
    const artifact = record._netcattyArtifact;
    if (artifact && typeof artifact === 'object' && !Array.isArray(artifact)) {
      const artifactRecord = artifact as Record<string, unknown>;
      const rest: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(record)) {
        if (k !== '_netcattyArtifact') rest[k] = v;
      }
      if (artifactRecord.kind === 'bi-chart') {
        const chartSpec = artifactRecord.chartSpec && typeof artifactRecord.chartSpec === 'object'
          ? artifactRecord.chartSpec as Record<string, unknown>
          : null;
        rest._netcattyArtifactSummary = {
          renderedInline: true,
          kind: 'bi-chart',
          title: typeof artifactRecord.title === 'string' ? artifactRecord.title : undefined,
          chartType: typeof chartSpec?.type === 'string' ? chartSpec.type : undefined,
          hasPinAction: Boolean(artifactRecord.pinAction),
          note: 'Interactive PluginBiChart was rendered directly inline in the chat UI for the user.',
        };
      } else if (artifactRecord.kind === 'sql-result') {
        rest._netcattyArtifactSummary = {
          renderedInline: true,
          kind: 'sql-result',
          title: typeof artifactRecord.title === 'string' ? artifactRecord.title : undefined,
          rowCount: typeof artifactRecord.rowCount === 'number' ? artifactRecord.rowCount : undefined,
          columns: Array.isArray(artifactRecord.columns) ? artifactRecord.columns.slice(0, 32) : undefined,
          hasOpenAction: Boolean(artifactRecord.openAction),
          note: 'SQL query result table preview was rendered directly inline in the chat UI for the user.',
        };
      }
      modelPayload = rest;
    }
  }
  const fitted = fitLargeToolResultForModel({
    result: modelPayload,
    capabilityId: `plugin.ai.tool.${spec.name}`,
    chatSessionId,
    toolOutputStore,
    maxStringChars,
    normalizeStrings: false,
  });
  const serialized = typeof fitted === 'string' ? fitted : JSON.stringify(fitted);
  return {
    type: 'text',
    value: redactSecretsForModel(serialized ?? 'null', chatSessionId),
  };
}

function createPluginAiTool(
  spec: PluginAISidebarToolSpec,
  sharedContext: CattyToolContext,
) {
  const normalizedSchema = {
    type: 'object' as const,
    properties: {},
    ...(spec.inputSchema ?? {}),
  };
  const pluginTool = tool({
    description: `[${spec.pluginName}] ${spec.description}`,
    inputSchema: jsonSchema<Record<string, unknown>>(normalizedSchema),
    contextSchema: cattyToolContextSchema,
    execute: async (args, options) => {
      const toolContext = (options as { context?: CattyToolContext } | undefined)?.context ?? sharedContext;
      const deps = toolDepsFromContext(toolContext);
      const bridgeWithPlugins = deps.bridge as (NetcattyBridge & {
        invokePluginAiTool?: (payload: {
          pluginId: string;
          toolName: string;
          args: Record<string, unknown>;
          viewId?: string;
          chatSessionId?: string;
        }) => Promise<unknown>;
      }) | undefined;
      const invokeFn = bridgeWithPlugins?.invokePluginAiTool
        ?? netcattyBridge.get()?.invokePluginAiTool;
      if (typeof invokeFn !== 'function') {
        return { error: `Plugin tool bridge is unavailable for "${spec.name}".` };
      }
      try {
        const raw = await invokeFn({
          pluginId: spec.pluginId,
          toolName: spec.name,
          args: (args && typeof args === 'object' && !Array.isArray(args)) ? args : {},
          ...(spec.viewId ? { viewId: spec.viewId } : {}),
          ...(deps.chatSessionId ? { chatSessionId: deps.chatSessionId } : {}),
        });
        return stampPluginArtifactOrigin(raw, spec);
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        return { error: message || `Plugin tool "${spec.name}" failed.` };
      }
    },
  });
  pluginTool.toModelOutput = ({ output }) => summarizePluginToolOutputForModel(
    output,
    spec,
    sharedContext.chatSessionId,
    sharedContext.toolOutputStore,
    sharedContext.toolOutputMaxChars,
  );
  return pluginTool;
}

export function createCattyToolsFromCatalog(
  bridge: NetcattyBridge,
  context: ToolDeps['context'],
  commandBlocklist?: string[],
  permissionMode: AIPermissionMode = 'confirm',
  webSearchConfig?: WebSearchConfig,
  chatSessionId?: string,
  toolOutputStore?: ToolOutputStore,
  toolResultDedup?: ToolResultDedup,
  selection?: {
    agentKind?: import('../agentKinds').AgentKind;
    delegated?: boolean;
    allowedCapabilityIds?: readonly string[];
    toolOutputMaxChars?: number;
    contextWindow?: number;
    supportsMultimodalToolResult?: boolean;
    modelVisionSupport?: VisionSupport;
    activeModelId?: string;
    pendingScreenImages?: PendingRemoteScreenImage[];
    pluginTools?: readonly PluginAISidebarToolSpec[];
  },
): CattyToolsBundle {
  const sharedContext = buildCattyToolContext({
    bridge,
    context,
    commandBlocklist,
    permissionMode,
    webSearchConfig,
    chatSessionId,
    toolOutputStore,
    toolResultDedup,
    toolOutputMaxChars: selection?.toolOutputMaxChars,
    contextWindow: selection?.contextWindow,
  });

  const pendingScreenImages = selection?.pendingScreenImages ?? [];
  const remoteDesktopDelivery: RemoteDesktopToolDeliveryOptions = {
    supportsMultimodalToolResult: selection?.supportsMultimodalToolResult === true,
    pendingScreenImages,
    modelVisionSupport: selection?.modelVisionSupport,
    activeModelId: selection?.activeModelId,
  };

  const initialScopeContext = typeof context === 'function' ? context() : context;
  const hasRemoteDesktopSessionInScope = Boolean(
    initialScopeContext?.sessions?.some((session) => isRemoteDesktopProtocol(session.protocol)),
  );

  const catalogTools: CattyToolsBundle['tools'] = {};
  const toolsContext: Record<string, CattyToolContext> = {};

  const selectedSpecs = selection?.agentKind === 'global' ? globalAgentToolSpecs : cattyToolSpecs;
  const allowed = selection?.allowedCapabilityIds ? new Set(selection.allowedCapabilityIds) : null;
  for (const rawSpec of selectedSpecs as CattyToolSpec[]) {
    if (allowed && !allowed.has(rawSpec.capabilityId)) continue;
    if (selection?.delegated && isBulkTerminalTool(rawSpec.toolName)) continue;
    if (rawSpec.capabilityId === 'harness.web.search' && !isWebSearchReady(webSearchConfig)) {
      continue;
    }
    if (
      (
        rawSpec.capabilityId === 'harness.remote_desktop.read_screen'
        || rawSpec.capabilityId === 'harness.remote_desktop.act'
      )
      && !hasRemoteDesktopSessionInScope
    ) {
      continue;
    }
    catalogTools[rawSpec.toolName] = createCatalogTool(rawSpec, remoteDesktopDelivery);
    toolsContext[rawSpec.toolName] = sharedContext;
  }

  let dynamicToolPolicies: Map<string, PluginDynamicToolPolicy> | undefined;
  const pluginTools = selection?.pluginTools ?? [];
  if (pluginTools.length > 0) {
    dynamicToolPolicies = new Map();
    for (const pluginSpec of pluginTools) {
      if (!pluginSpec.qualifiedName || Object.prototype.hasOwnProperty.call(catalogTools, pluginSpec.qualifiedName)) {
        continue;
      }
      catalogTools[pluginSpec.qualifiedName] = createPluginAiTool(pluginSpec, sharedContext);
      toolsContext[pluginSpec.qualifiedName] = sharedContext;
      dynamicToolPolicies.set(pluginSpec.qualifiedName, {
        write: pluginSpec.risk === 'write',
        capabilityId: `plugin.ai.tool:${pluginSpec.pluginId}:${pluginSpec.name}`,
      });
    }
  }

  return { tools: catalogTools, toolsContext, pendingScreenImages, dynamicToolPolicies };
}

/** 测试中直接调用工具时注入与运行时相同的上下文。 */
export function withCattyToolContext<T extends { execute: (...args: never[]) => unknown }>(
  toolInstance: T,
  context: CattyToolContext,
  toolCallId = 'test-call',
) {
  type ExecuteArgs = Parameters<T['execute']>;
  const execute = toolInstance.execute.bind(toolInstance);
  return {
    ...toolInstance,
    execute: (input: ExecuteArgs[0], options?: Partial<ExecuteArgs[1]>) =>
      execute(input, { toolCallId, messages: [], ...options, context }),
  };
}

export { tryFetchHostEnvironment };
