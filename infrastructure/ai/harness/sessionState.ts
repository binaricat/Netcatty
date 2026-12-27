import { redactSecretsForModel } from './modelSecretRedaction';
import { sliceHead } from '../textBoundaries';

const MAX_DECISIONS = 15;
const MAX_BLOCKERS = 10;
const DEFAULT_MAX_SESSIONS = 64;

const CONTINUATION_LABELS = new Set(['继续', '繼續', 'continue', 'continuar', 'продолжить', 'متابعة']);
const CHINESE_CONTINUATION = /^(?:继续(?:写|输出|生成|下面|后面(?:的(?:内容)?)?)?|接着(?:来|写|说|输出)?|(?:继续|接着)?往下(?:写|说)?|(?:继续)?下一?(?:部分|章|节|步|段|个))(?:吧|啊|呀|哦|呢)?$/;
const ENGLISH_CONTINUATION = /^(?:continue|cont|go on|keep going|keep writing|go ahead|proceed|carry on|resume|more|next(?: part| section| chapter| step)?)$/;

/** 各语言的“继续”按钮及简短的续写请求沿用当前目标。 */
export function isTrivialContinuationPrompt(text: string | undefined): boolean {
  if (!text) return false;
  const trimmed = text.trim();
  if (!trimmed || trimmed.length > 48) return false;
  const normalized = trimmed
    .toLowerCase()
    .replace(/^[\s\p{P}~～]+|[\s\p{P}~～]+$/gu, '')
    .replace(/\s+/g, ' ');
  if (CONTINUATION_LABELS.has(normalized)) return true;
  const zh = normalized.replace(/^(?:(?:好的|好吧|好|行|嗯|可以|没问题|麻烦|请)[，,\s]*)+/, '');
  const en = normalized
    .replace(/^(?:(?:ok|okay|yes|yeah|yep|sure|great|thanks|thank you|please|pls)[,\s]+)+/, '')
    .replace(/[,\s]+(?:please|pls)$/, '');
  return CHINESE_CONTINUATION.test(zh) || ENGLISH_CONTINUATION.test(en);
}

export interface ActiveTerminalJobState {
  sessionId?: string;
  bulkId?: string;
  command?: string;
  status: string;
  nextOffset: number;
}

export interface TerminalReadCursorState {
  range: string;
  startLine?: number;
  endLine?: number;
}

export interface CattySessionState {
  version: 1;
  userGoal?: string;
  decisions: string[];
  activeHosts: Record<string, { hostname?: string; lastCommand?: string }>;
  activeJobs: Record<string, ActiveTerminalJobState>;
  terminalReadCursors: Record<string, TerminalReadCursorState>;
  editedFiles: string[];
  planItems: Array<{ text: string; completed: boolean }>;
  blockers: string[];
  updatedAt: number;
}

function emptyState(): CattySessionState {
  return {
    version: 1,
    decisions: [],
    activeHosts: {},
    activeJobs: {},
    terminalReadCursors: {},
    editedFiles: [],
    planItems: [],
    blockers: [],
    updatedAt: Date.now(),
  };
}

function pushUnique(list: string[], value: string, cap: number): string[] {
  const trimmed = value.trim();
  if (!trimmed || list.includes(trimmed)) return list;
  return [...list, trimmed].slice(-cap);
}

function parseResultObject(resultText: string): Record<string, unknown> | undefined {
  try {
    const parsed = JSON.parse(resultText);
    return parsed && typeof parsed === 'object' ? parsed as Record<string, unknown> : undefined;
  } catch {
    return undefined;
  }
}

function terminalJobDefinitelyGone(result: Record<string, unknown> | undefined, resultText: string): boolean {
  const status = typeof result?.status === 'string' ? result.status.toLowerCase() : '';
  if (['completed', 'failed', 'stopped', 'exited', 'cancelled', 'canceled', 'not_found'].includes(status)) return true;
  const error = typeof result?.error === 'string' ? result.error : resultText;
  return /\b(?:job|task)\b.{0,40}\b(?:not found|does not exist|no longer exists|already (?:finished|completed|exited|stopped))\b/i.test(error)
    || /\b(?:unknown|no such)\s+(?:job|task)\b/i.test(error);
}

export class SessionStateStore {
  private readonly bySession = new Map<string, CattySessionState>();
  private readonly maxSessions: number;

  constructor(maxSessions = DEFAULT_MAX_SESSIONS) {
    this.maxSessions = Math.max(1, Math.floor(maxSessions));
  }

  private setSessionState(chatSessionId: string, state: CattySessionState): void {
    this.bySession.delete(chatSessionId);
    this.bySession.set(chatSessionId, state);
    while (this.bySession.size > this.maxSessions) {
      const oldestKey = this.bySession.keys().next().value;
      if (oldestKey === undefined) break;
      this.bySession.delete(oldestKey);
    }
  }

  get(chatSessionId: string): CattySessionState {
    const existing = this.bySession.get(chatSessionId);
    if (!existing) return emptyState();
    this.bySession.delete(chatSessionId);
    this.bySession.set(chatSessionId, existing);
    return existing;
  }

  clear(chatSessionId: string): void {
    this.bySession.delete(chatSessionId);
  }

  mergeFromUserGoal(chatSessionId: string, goal: string | undefined): void {
    const trimmed = goal?.trim();
    if (!trimmed) return;
    if (isTrivialContinuationPrompt(trimmed)) return;
    const state = { ...this.get(chatSessionId) };
    state.userGoal = sliceHead(trimmed, 500);
    state.updatedAt = Date.now();
    this.setSessionState(chatSessionId, state);
  }

  mergeFromAssistantContent(chatSessionId: string, content: string): void {
    const decisionPatterns = [
      /\bdecided to\b[:\s]+(.{10,200})/i,
      /\bwill use\b[:\s]+(.{10,200})/i,
      /\bconstraint[:\s]+(.{10,200})/i,
    ];
    let state = this.get(chatSessionId);
    for (const pattern of decisionPatterns) {
      const match = content.match(pattern);
      if (match?.[1]) {
        state = {
          ...state,
          decisions: pushUnique(state.decisions, match[1].trim(), MAX_DECISIONS),
          updatedAt: Date.now(),
        };
      }
    }
    this.setSessionState(chatSessionId, state);
  }

  mergeFileChanges(chatSessionId: string, paths: string[]): void {
    const state = { ...this.get(chatSessionId) };
    state.editedFiles = paths.reduce(
      (files, path) => pushUnique(files, path, 50),
      state.editedFiles,
    );
    state.updatedAt = Date.now();
    this.setSessionState(chatSessionId, state);
  }

  mergePlan(chatSessionId: string, items: Array<{ text: string; completed: boolean }>): void {
    const state = { ...this.get(chatSessionId) };
    state.planItems = items.slice(-30).map(item => ({
      text: sliceHead(item.text, 300),
      completed: item.completed,
    }));
    state.updatedAt = Date.now();
    this.setSessionState(chatSessionId, state);
  }

  updateFromToolResult(
    chatSessionId: string,
    toolName: string,
    args: Record<string, unknown> | undefined,
    resultText: string,
    isError?: boolean,
  ): void {
    const state = { ...this.get(chatSessionId) };
    const name = toolName.toLowerCase();
    const result = parseResultObject(resultText);

    if (name === 'terminal_execute' || name === 'terminal.execute') {
      const sessionId = typeof args?.sessionId === 'string' ? args.sessionId : undefined;
      const command = typeof args?.command === 'string' ? args.command : undefined;
      if (sessionId) {
        state.activeHosts = {
          ...state.activeHosts,
          [sessionId]: {
            ...state.activeHosts[sessionId],
            lastCommand: command,
          },
        };
      }
    }

    const bulkStart = name === 'terminal_start_bulk' || name === 'terminal.startbulk';
    const bulkPoll = name === 'terminal_poll_bulk' || name === 'terminal.pollbulk';
    const bulkStop = name === 'terminal_stop_bulk' || name === 'terminal.stopbulk';
    if ((bulkStart || bulkPoll || bulkStop) && !isError && Array.isArray(result?.jobs)
      && !result.replayedCompletedResult) {
      const jobs = new Map(Object.entries(state.activeJobs));
      for (const job of result.jobs) {
        if (typeof job?.jobId !== 'string' || !job.jobId) continue;
        const previous = jobs.get(job.jobId);
        if (job.status === 'unavailable') {
          if (terminalJobDefinitelyGone(job, '')) jobs.delete(job.jobId);
          else if (previous) jobs.set(job.jobId, { ...previous, status: 'unverified' });
        } else if (job.status === 'running' || job.status === 'stopping') {
          jobs.set(job.jobId, {
            bulkId: typeof result.bulkId === 'string' ? result.bulkId : previous?.bulkId,
            sessionId: typeof job.sessionId === 'string' ? job.sessionId : previous?.sessionId,
            command: bulkStart && typeof args?.command === 'string' ? args.command : previous?.command,
            status: job.status,
            nextOffset: typeof job.nextOffset === 'number' ? job.nextOffset : previous?.nextOffset ?? 0,
          });
        } else if (terminalJobDefinitelyGone(job, '')) {
          jobs.delete(job.jobId);
        }
      }
      state.activeJobs = Object.fromEntries(jobs);
    }

    if (name === 'terminal_start' || name === 'terminal.start') {
      const jobId = typeof result?.jobId === 'string' ? result.jobId : undefined;
      if (jobId && !isError) {
        state.activeJobs = {
          ...state.activeJobs,
          [jobId]: {
            sessionId: typeof args?.sessionId === 'string' ? args.sessionId : undefined,
            command: typeof args?.command === 'string' ? args.command : undefined,
            status: typeof result?.status === 'string' ? result.status : 'running',
            nextOffset: typeof result?.nextOffset === 'number' ? result.nextOffset : 0,
          },
        };
      }
    }

    if (name === 'terminal_poll' || name === 'terminal.poll') {
      const jobId = typeof args?.jobId === 'string'
        ? args.jobId
        : typeof result?.jobId === 'string' ? result.jobId : undefined;
      if (jobId && !isError) {
        const status = typeof result?.status === 'string' ? result.status : 'running';
        if (status === 'running' || status === 'stopping') {
          state.activeJobs = {
            ...state.activeJobs,
            [jobId]: {
              ...state.activeJobs[jobId],
              status,
              nextOffset: typeof result?.nextOffset === 'number'
                ? result.nextOffset
                : state.activeJobs[jobId]?.nextOffset ?? 0,
            },
          };
        } else if (state.activeJobs[jobId]) {
          state.activeJobs = { ...state.activeJobs };
          delete state.activeJobs[jobId];
        }
      } else if (jobId && state.activeJobs[jobId]) {
        if (terminalJobDefinitelyGone(result, resultText)) {
          state.activeJobs = { ...state.activeJobs };
          delete state.activeJobs[jobId];
        } else {
          state.activeJobs = {
            ...state.activeJobs,
            [jobId]: { ...state.activeJobs[jobId], status: 'unverified' },
          };
        }
      }
    }

    if (name === 'terminal_stop' || name === 'terminal.stop') {
      const jobId = typeof args?.jobId === 'string' ? args.jobId : undefined;
      if (jobId && state.activeJobs[jobId]) {
        state.activeJobs = {
          ...state.activeJobs,
          [jobId]: { ...state.activeJobs[jobId], status: 'stopping' },
        };
      }
    }

    if (name === 'terminal_read_context' || name === 'terminal.read_context') {
      const sessionId = typeof args?.sessionId === 'string'
        ? args.sessionId
        : typeof result?.sessionId === 'string' ? result.sessionId : undefined;
      if (sessionId && !isError) {
        state.terminalReadCursors = {
          ...state.terminalReadCursors,
          [sessionId]: {
            range: typeof args?.range === 'string' ? args.range : 'viewport',
            startLine: typeof result?.startLine === 'number'
              ? result.startLine
              : typeof args?.startLine === 'number' ? args.startLine : undefined,
            endLine: typeof result?.endLine === 'number' ? result.endLine : undefined,
          },
        };
      }
    }

    if ((name === 'session_close' || name === 'session.close') && !isError) {
      const sessionId = typeof args?.sessionId === 'string' ? args.sessionId : undefined;
      if (sessionId) {
        state.activeHosts = { ...state.activeHosts };
        state.terminalReadCursors = { ...state.terminalReadCursors };
        delete state.activeHosts[sessionId];
        delete state.terminalReadCursors[sessionId];
        state.activeJobs = Object.fromEntries(
          Object.entries(state.activeJobs).filter(([, job]) => job.sessionId !== sessionId),
        );
      }
    }

    if (isError) {
      const preview = sliceHead(resultText, 160).replace(/\s+/g, ' ').trim();
      if (preview) {
        state.blockers = pushUnique(state.blockers, `${toolName}: ${preview}`, MAX_BLOCKERS);
      }
    }

    state.updatedAt = Date.now();
    this.setSessionState(chatSessionId, state);
  }

  toReinjectionText(chatSessionId: string, { includeUserGoal = true } = {}): string | undefined {
    const state = this.get(chatSessionId);
    const lines: string[] = [];
    if (includeUserGoal && state.userGoal) lines.push(`User goal: ${state.userGoal}`);
    if (state.decisions.length) {
      lines.push(`Decisions: ${state.decisions.slice(-5).join('; ')}`);
    }
    const hosts = Object.entries(state.activeHosts);
    if (hosts.length) {
      const hostSummary = hosts
        .slice(-5)
        .map(([id, host]) => `${id}${host.lastCommand ? ` (last: ${redactSecretsForModel(host.lastCommand, chatSessionId)})` : ''}`)
        .join(', ');
      lines.push(`Active hosts: ${hostSummary}`);
    }
    // A full batch can exceed the single-job summary limit. Retain the
    // batch handle and cursors without repeating the same command per host.
    const batches = new Map<string, Array<[string, number]>>();
    const jobs: Array<[string, ActiveTerminalJobState]> = [];
    for (const [jobId, job] of Object.entries(state.activeJobs)) {
      if (!job.bulkId) {
        jobs.push([jobId, job]);
        continue;
      }
      const offsets = batches.get(job.bulkId) ?? [];
      offsets.push([jobId, job.nextOffset]);
      batches.set(job.bulkId, offsets);
    }
    if (batches.size) lines.push('Verify remembered batches with terminal_poll_bulk. Do not restart their commands.');
    for (const [bulkId, offsets] of [...batches].slice(-5)) {
      lines.push(`bulkId=${bulkId} offsets=${JSON.stringify(Object.fromEntries(offsets))}`);
    }
    if (jobs.length) {
      const jobSummary = jobs.slice(-5).map(([jobId, job]) => (
        `${jobId} (status=${job.status}, offset=${job.nextOffset}${job.sessionId ? `, session=${job.sessionId}` : ''}${job.command ? `, command=${redactSecretsForModel(job.command, chatSessionId)}` : ''})`
      )).join('; ');
      lines.push(`Remembered terminal jobs (status is unverified after compaction): ${jobSummary}. Poll the existing job from its saved offset to verify current status; do not restart its command.`);
    }
    const cursors = Object.entries(state.terminalReadCursors);
    if (cursors.length) {
      lines.push(`Terminal read cursors: ${cursors.slice(-5).map(([id, cursor]) => `${id} (${cursor.range}, lines=${cursor.startLine ?? '?'}-${cursor.endLine ?? '?'})`).join(', ')}`);
    }
    if (state.editedFiles.length) {
      lines.push(`Edited files: ${state.editedFiles.slice(-20).join(', ')}`);
    }
    if (state.planItems.length) {
      lines.push(`Plan: ${state.planItems.map(item => `${item.completed ? '[done]' : '[todo]'} ${item.text}`).join('; ')}`);
    }
    if (state.blockers.length) {
      lines.push(`Open blockers: ${state.blockers.slice(-3).join('; ')}`);
    }
    if (lines.length === 0) return undefined;
    return lines.join('\n');
  }
}
