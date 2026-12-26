import React, { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { History, Plus, Search, Sparkles, Undo2, Wrench, X } from 'lucide-react';
import type { AIPermissionMode, AISession, ChatMessage, DiscoveredAgent, ExternalAgentConfig, AgentModelPreset, ProviderConfig, UploadedFile } from '../infrastructure/ai/types';
import type {
  PluginAISidebarPrompt,
  PluginAISidebarTurnContext,
} from '../infrastructure/ai/pluginAiSidebarTypes';
import type { Host, VaultNote } from '../types';
import type { UserSkillOption } from './ai/userSkillsState';
import type { AIQuickMessage } from '../infrastructure/ai/quickMessages';
import { Button } from './ui/button';
import { Tooltip, TooltipContent, TooltipTrigger } from './ui/tooltip';
import AgentSelector from './ai/AgentSelector';
import ChatInput from './ai/ChatInput';
import ChatMessageList from './ai/ChatMessageList';
import { ChatSearchBar } from './ai/ChatSearchBar';
import ConversationExport from './ai/ConversationExport';
import { useChatDialogueSearch } from '../application/state/useChatDialogueSearch';
import { SessionHistoryDrawer, formatRelativeTime } from './AIChatSessionHistoryDrawer';
import { cn } from '../lib/utils';
import { TERMINAL_SIDE_PANEL_INNER_HEADER_CLASS } from './terminalLayer/terminalSidePanelChrome';
import {
  getAIPanelDiagnosticHiddenParts,
  getAIPanelProfilerProps,
  isAIPanelDiagnosticPartHidden,
} from './ai/aiPanelDiagnostics';

type Translate = (key: string) => string;
type ExportFormat = 'md' | 'json' | 'txt';
type TerminalSessionSummary = {
  sessionId: string;
  hostname: string;
  label: string;
  connected: boolean;
  protocol?: string;
};

interface AIChatPanelContentProps {
  t: Translate;
  currentAgentId: string;
  externalAgents: ExternalAgentConfig[];
  discoveredAgents: DiscoveredAgent[];
  isDiscovering: boolean;
  handleAgentChange: (agentId: string) => void;
  handleEnableDiscoveredAgent: (agent: DiscoveredAgent) => void;
  rediscover: () => void;
  handleOpenSettings: () => void;
  activeSession: AISession | null;
  handleExport: (format: ExportFormat) => void;
  showHistory: boolean;
  setShowHistory: Dispatch<SetStateAction<boolean>>;
  handleNewChat: () => void;
  historySessions: AISession[];
  activeSessionId: string | null;
  handleSelectSession: (sessionId: string) => void;
  handleDeleteSession: (event: React.MouseEvent, sessionId: string) => void;
  /** Fork the conversation up to a completed assistant response into a new session. */
  onForkFromMessage?: (messageId: string) => void;
  messages: ChatMessage[];
  isStreaming: boolean;
  activeCompaction?: import('../application/state/useAgentCompactionUi').ActiveCompactionUi | null;
  contextUsage?: import('../application/state/useAgentCompactionUi').AgentContextUsage | null;
  inputValue: string;
  inputValueRevision?: number;
  setInputValue: (value: string) => void;
  handleSend: (textOverride?: string) => void;
  onSendWithGrokMode?: (text: string) => void;
  handleSendQuickPrompt?: (promptText: string) => void;
  handleCompact: () => void;
  /** Rename a chat by id (history drawer edit affordance). Panel action, never agent content. */
  onRenameSession?: (sessionId: string, title: string) => void;
  /** `/rename <title>` for the current chat. Panel action, never agent content. */
  onRenameActiveChat?: (title: string) => void;
  /** `/chats`: list the chats visible to this panel. Panel action, never agent content. */
  onListChats?: () => void;
  /** `/rebind <n>`: rebind a dangling chat to this panel's scope. Panel action, never agent content. */
  onRebindChat?: (arg: string) => void;
  /** `/chats` listing output, rendered as a system-style note above the composer. */
  panelCommandNote?: string | null;
  onDismissPanelCommandNote?: () => void;
  /** Manual durability escape hatch: export/import the whole session store. */
  onExportSessions?: () => void;
  onImportSessions?: (mode?: import('../application/state/aiSessionsBackup').AiSessionsImportMode) => void;
  /** Global session manager slot rendered by the drawer's "all chats" tab (#4098). */
  globalManagerNode?: React.ReactNode;
  /** Undo last turn is offered at a safe boundary (never mid-tool / mid-compaction). */
  canUndoLastTurn?: boolean;
  handleUndoLastTurn?: () => void;
  canCompact?: boolean;
  handleSteer: () => void;
  handleStop: () => void;
  canSteer: boolean;
  isSteering: boolean;
  steerWarning?: string;
  lockTurnConfiguration: boolean;
  canSendCurrentAgent: boolean;
  providerDisplayName?: string;
  modelDisplayName?: string;
  modelCatalogWarning?: string;
  /** Whether the composer warning banner itself was dismissed (picker still sees raw warning). */
  modelCatalogWarningDismissed?: boolean;
  /** Live SDK model catalog is loading (no built-in presets to show yet). */
  modelCatalogLoading?: boolean;
  /** Provenance of the active model list, rendered as the picker status chip. */
  modelCatalogSource?: 'live' | 'last-known-good' | 'presets';
  /** ISO timestamp of the successful fetch backing `modelCatalogSource`. */
  modelCatalogFetchedAt?: string;
  /** Retry a failed SDK model catalog load from the warning banner. */
  handleModelCatalogRetry?: () => void;
  /** Dismiss the warning banner for this agent config until a clean catalog re-arms it. */
  handleModelCatalogDismiss?: () => void;
  handleModelPickerOpen?: () => void;
  agentModelPresets: AgentModelPreset[];
  /** Suppress the composer picker's "use custom model" action (locked model). */
  allowCustomModelEntry?: boolean;
  selectedAgentModel: string;
  handleAgentModelSelect: (modelId: string) => void;
  cattyConfiguredProviders: ProviderConfig[];
  effectiveActiveProvider?: ProviderConfig;
  effectiveActiveModelId?: string;
  handleAgentProviderModelSelect: (providerId: string, modelId: string, contextWindow?: number) => void;
  handleModelContextWindow?: (providerId: string, modelId: string, contextWindow: number) => void;
  selectedCattyThinking?: string;
  handleCattyThinkingSelect?: (level: string) => void;
  files: UploadedFile[];
  addFiles: (inputFiles: File[]) => Promise<void>;
  removeFile: (fileId: string) => void;
  terminalSessions: TerminalSessionSummary[];
  selectedUserSkills: UserSkillOption[];
  userSkillOptions: UserSkillOption[];
  quickMessages: AIQuickMessage[];
  addSelectedUserSkill: (slug: string) => void;
  removeSelectedUserSkill: (slug: string) => void;
  globalPermissionMode: AIPermissionMode;
  setGlobalPermissionMode?: (mode: AIPermissionMode) => void;
  notes?: VaultNote[];
  hosts?: Host[];
  /** Mention Note: attach a Vault → Notes entry as inline context. */
  onMentionNote?: (note: VaultNote) => void;
  onOpenVaultNote?: (noteId: string) => void;
  onOpenVaultHost?: (hostId: string) => void;
  onOpenVaultSection?: (section: 'notes' | 'hosts') => void;
  /** Hidden retained panels keep the composer warm without the message tree. */
  parked?: boolean;
  /** Disable header transitions while send preflight is in flight. */
  sending?: boolean;
  /** Contextual plugin view metadata & registered tools injected into Catty Agent. */
  pluginContext?: PluginAISidebarTurnContext | null;
  pluginSuggestedPrompts?: readonly PluginAISidebarPrompt[];
  onClosePanel?: () => void;
  borderlessChrome?: boolean;
}

export const AIChatPanelContent: React.FC<AIChatPanelContentProps> = ({
  t,
  currentAgentId,
  externalAgents,
  discoveredAgents,
  isDiscovering,
  handleAgentChange,
  handleEnableDiscoveredAgent,
  rediscover,
  handleOpenSettings,
  activeSession,
  handleExport,
  showHistory,
  setShowHistory,
  handleNewChat,
  historySessions,
  activeSessionId,
  handleSelectSession,
  handleDeleteSession,
  onForkFromMessage,
  messages,
  isStreaming,
  activeCompaction = null,
  contextUsage = null,
  inputValue,
  inputValueRevision,
  setInputValue,
  handleSend,
  handleSendQuickPrompt,
  onSendWithGrokMode,
  handleCompact,
  onRenameSession,
  onRenameActiveChat,
  onListChats,
  onRebindChat,
  panelCommandNote,
  onDismissPanelCommandNote,
  onExportSessions,
  onImportSessions,
  globalManagerNode,
  canUndoLastTurn = false,
  handleUndoLastTurn,
  canCompact = false,
  handleSteer,
  handleStop,
  handleModelCatalogRetry,
  handleModelCatalogDismiss,
  handleModelPickerOpen,
  canSteer,
  isSteering,
  steerWarning,
  lockTurnConfiguration,
  canSendCurrentAgent,
  providerDisplayName,
  modelDisplayName,
  modelCatalogWarning,
  modelCatalogWarningDismissed = false,
  modelCatalogLoading = false,
  modelCatalogSource,
  modelCatalogFetchedAt,
  agentModelPresets,
  allowCustomModelEntry = true,
  selectedAgentModel,
  handleAgentModelSelect,
  cattyConfiguredProviders,
  effectiveActiveProvider,
  effectiveActiveModelId,
  handleAgentProviderModelSelect,
  handleModelContextWindow,
  selectedCattyThinking,
  handleCattyThinkingSelect,
  files,
  addFiles,
  removeFile,
  terminalSessions,
  selectedUserSkills,
  userSkillOptions,
  quickMessages,
  addSelectedUserSkill,
  removeSelectedUserSkill,
  globalPermissionMode,
  setGlobalPermissionMode,
  notes = [],
  hosts = [],
  onMentionNote,
  onOpenVaultNote,
  onOpenVaultHost,
  onOpenVaultSection,
  parked = false,
  sending = false,
  pluginContext = null,
  pluginSuggestedPrompts,
  onClosePanel,
  borderlessChrome = false,
}) => {
  const [showPluginTools, setShowPluginTools] = useState(false);
  const panelContainerRef = useRef<HTMLDivElement>(null);
  const preSearchFocusRef = useRef<HTMLElement | null>(null);
  const wasSearchOpenRef = useRef(false);
  const chatSearch = useChatDialogueSearch({
    messages,
    activeSessionId,
    parked,
    showHistory,
  });

  // Capture the focused in-panel element before search opens, and restore it
  // (or fall back to the composer / panel container) when search closes so
  // typing and subsequent Ctrl/Cmd+F shortcuts continue to work.
  useEffect(() => {
    const wasOpen = wasSearchOpenRef.current;
    wasSearchOpenRef.current = chatSearch.isOpen;
    if (!wasOpen && chatSearch.isOpen) {
      const panelEl = panelContainerRef.current;
      const activeEl = typeof document !== 'undefined' ? document.activeElement : null;
      if (
        panelEl
        && activeEl instanceof HTMLElement
        && panelEl.contains(activeEl)
        && !activeEl.hasAttribute('data-chat-search-input')
      ) {
        preSearchFocusRef.current = activeEl;
      }
    } else if (wasOpen && !chatSearch.isOpen && !parked) {
      const panelEl = panelContainerRef.current;
      const previousEl = preSearchFocusRef.current;
      preSearchFocusRef.current = null;
      if (previousEl && previousEl.isConnected && panelEl?.contains(previousEl)) {
        previousEl.focus({ preventScroll: true });
      } else {
        const composerEl = panelEl?.querySelector<HTMLElement>('textarea');
        (composerEl ?? panelEl)?.focus({ preventScroll: true });
      }
    }
  }, [chatSearch.isOpen, parked]);

  const handlePanelKeyDown = useCallback((e: React.KeyboardEvent<HTMLDivElement>) => {
    if (!chatSearch.isOpen) {
      const panelEl = panelContainerRef.current;
      const activeEl = typeof document !== 'undefined' ? document.activeElement : null;
      if (panelEl && activeEl instanceof HTMLElement && panelEl.contains(activeEl)) {
        preSearchFocusRef.current = activeEl;
      }
    }
    chatSearch.handlePanelKeyDown(e);
  }, [chatSearch]);

  const handleContinue = React.useCallback(() => handleSend(t('ai.chat.continue')), [handleSend, t]);
  const mentionHosts = React.useMemo(
    () => terminalSessions.map((session) => ({
      sessionId: session.sessionId,
      hostname: session.hostname,
      label: session.label,
      connected: session.connected,
      protocol: session.protocol,
    })),
    [terminalSessions],
  );
  const providerSwitcher = React.useMemo(
    () => (
      currentAgentId === 'catty' && cattyConfiguredProviders.length > 0
        ? {
            providers: cattyConfiguredProviders,
            selectedProviderId: effectiveActiveProvider?.id,
            selectedModelId: effectiveActiveModelId || undefined,
            onSelect: handleAgentProviderModelSelect,
            onContextWindow: handleModelContextWindow,
          }
        : undefined
    ),
    [
      cattyConfiguredProviders,
      currentAgentId,
      effectiveActiveModelId,
      effectiveActiveProvider?.id,
      handleAgentProviderModelSelect,
      handleModelContextWindow,
    ],
  );
  const hiddenParts = getAIPanelDiagnosticHiddenParts();
  const hideHeader = isAIPanelDiagnosticPartHidden('header', hiddenParts);
  const hideHistory = isAIPanelDiagnosticPartHidden('history', hiddenParts);
  const hideMessages = isAIPanelDiagnosticPartHidden('messages', hiddenParts);
  const hideRecent = isAIPanelDiagnosticPartHidden('recent', hiddenParts);
  const hideInput = isAIPanelDiagnosticPartHidden('input', hiddenParts);

  return (
    <div
      ref={panelContainerRef}
      tabIndex={-1}
      className="flex flex-col h-full bg-background focus:outline-none"
      data-section="ai-chat-panel"
      onKeyDown={handlePanelKeyDown}
    >
      {/* ── Header ── */}
      {!hideHeader && (
        <React.Profiler {...getAIPanelProfilerProps('AIChatPanel.Header')}>
          <div className={cn(
            TERMINAL_SIDE_PANEL_INNER_HEADER_CLASS,
            borderlessChrome
              ? 'px-2.5 flex items-center justify-between'
              : 'px-2 flex items-center justify-between border-b border-border/50',
          )}>
            <AgentSelector
              currentAgentId={currentAgentId}
              externalAgents={externalAgents}
              discoveredAgents={discoveredAgents}
              isDiscovering={isDiscovering}
              parked={parked}
              disabled={sending}
              onSelectAgent={handleAgentChange}
              onEnableDiscoveredAgent={handleEnableDiscoveredAgent}
              onRediscover={rediscover}
              onManageAgents={handleOpenSettings}
            />
            <div className="flex items-center gap-0.5">
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    className={cn(
                      'h-6 w-6 rounded-md hover:bg-white/[0.05] hover:text-foreground',
                      chatSearch.isOpen ? 'bg-primary/15 text-primary' : 'text-muted-foreground/62',
                    )}
                    aria-label={t('ai.chat.searchInChat')}
                    disabled={sending || showHistory || messages.length === 0}
                    onClick={chatSearch.toggleSearch}
                  >
                    <Search size={12} />
                  </Button>
                </TooltipTrigger>
                <TooltipContent>{t('ai.chat.searchInChat')}</TooltipContent>
              </Tooltip>
              {handleUndoLastTurn && (
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6 rounded-md text-muted-foreground/62 hover:bg-white/[0.05] hover:text-foreground"
                      aria-label={t('ai.chat.undoLastTurn')}
                      disabled={sending || isStreaming || !canUndoLastTurn}
                      onClick={handleUndoLastTurn}
                    >
                      <Undo2 size={12} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent>{t('ai.chat.undoLastTurn')}</TooltipContent>
                </Tooltip>
              )}
              <ConversationExport
                session={activeSession}
                onExport={handleExport}
                className="h-6 w-6 rounded-md text-muted-foreground/62 hover:bg-white/[0.05] hover:text-foreground [&_svg]:size-3"
              />
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6 rounded-md text-muted-foreground/62 hover:bg-white/[0.05] hover:text-foreground"
                    disabled={sending}
                    onClick={() => setShowHistory(!showHistory)}
                  >
                    <History size={12} />
                  </Button>
                </TooltipTrigger>
                <TooltipContent>{t('ai.chat.sessionHistory')}</TooltipContent>
              </Tooltip>
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6 rounded-md text-primary/82 hover:bg-primary/[0.10] hover:text-primary"
                    disabled={sending}
                    onClick={handleNewChat}
                  >
                    <Plus size={13} />
                  </Button>
                </TooltipTrigger>
                <TooltipContent>{t('ai.chat.newChat')}</TooltipContent>
              </Tooltip>
              {onClosePanel && (
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6 rounded-md text-muted-foreground/62 hover:bg-white/[0.05] hover:text-foreground"
                      aria-label={t('common.close')}
                      onClick={onClosePanel}
                    >
                      <X size={13} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent>{t('common.close')}</TooltipContent>
                </Tooltip>
              )}
            </div>
          </div>
        </React.Profiler>
      )}

      {/* ── Borderless Plugin Context Strip ── */}
      {!parked && pluginContext && !showHistory && (
        <div
          data-section="plugin-ai-context-strip"
          className="shrink-0 px-3 pt-2 pb-1"
        >
          <div className="rounded-xl bg-muted/30 dark:bg-white/[0.035] px-2.5 py-2">
            <div className="flex items-center justify-between gap-2 min-w-0">
              <div className="flex items-center gap-1.5 min-w-0">
                <Sparkles size={12} className="shrink-0 text-primary/80" />
                <span className="truncate text-[12px] font-medium text-foreground/90">
                  {pluginContext.title || pluginContext.pluginName}
                </span>
              </div>
              {pluginContext.tools.length > 0 && (
                <button
                  type="button"
                  onClick={() => setShowPluginTools((prev) => !prev)}
                  className={cn(
                    'inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] font-medium transition-colors cursor-pointer',
                    showPluginTools
                      ? 'bg-primary/15 text-primary'
                      : 'bg-background/60 text-muted-foreground hover:bg-background hover:text-foreground',
                  )}
                >
                  <Wrench size={10} />
                  <span>{pluginContext.tools.length} tools</span>
                </button>
              )}
            </div>
            {pluginContext.subtitle && (
              <p className="mt-0.5 truncate text-[11px] text-muted-foreground/75">
                {pluginContext.subtitle}
              </p>
            )}
            {showPluginTools && pluginContext.tools.length > 0 && (
              <div className="mt-2 flex flex-wrap gap-1 pt-1.5 border-t border-border/20">
                {pluginContext.tools.map((tool) => (
                  <span
                    key={tool.qualifiedName}
                    title={tool.description}
                    className="inline-flex items-center gap-1 rounded-md bg-background/65 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground"
                  >
                    <span>{tool.name}</span>
                  </span>
                ))}
              </div>
            )}
          </div>
        </div>
      )}

      {/* ── Main content ── */}
      {!parked && showHistory && !hideHistory ? (
        <React.Profiler {...getAIPanelProfilerProps('AIChatPanel.History')}>
          <SessionHistoryDrawer
            sessions={historySessions}
            activeSessionId={activeSessionId}
            onSelect={sending ? () => undefined : handleSelectSession}
            onDelete={handleDeleteSession}
            onRename={onRenameSession}
            onExportSessions={onExportSessions}
            onImportSessions={onImportSessions}
            globalManager={globalManagerNode}
            onClose={() => setShowHistory(false)}
          />
        </React.Profiler>
      ) : (
        <>
          {/* In-chat dialogue search bar (Ctrl+F / Cmd+F) */}
          {!parked && !hideMessages && (
            <ChatSearchBar
              isOpen={chatSearch.isOpen}
              focusToken={chatSearch.focusToken}
              query={chatSearch.query}
              caseSensitive={chatSearch.caseSensitive}
              activeIndex={chatSearch.activeIndex}
              totalMatches={chatSearch.totalMatches}
              truncated={chatSearch.truncated}
              onQueryChange={chatSearch.setQuery}
              onToggleCaseSensitive={chatSearch.toggleCaseSensitive}
              onNext={chatSearch.goToNext}
              onPrevious={chatSearch.goToPrevious}
              onClose={chatSearch.closeSearch}
              t={t}
            />
          )}

          {/* Chat messages */}
          {!parked && !hideMessages && (
            <React.Profiler {...getAIPanelProfilerProps('AIChatPanel.Messages')}>
              <ChatMessageList
                messages={messages}
                isStreaming={isStreaming}
                onContinue={handleContinue}
                activeSessionId={activeSessionId}
                activeCompaction={activeCompaction}
                contextCompaction={activeSession?.contextCompaction}
                onForkFromMessage={onForkFromMessage}
                notes={notes}
                hosts={hosts}
                onOpenVaultNote={onOpenVaultNote}
                onOpenVaultHost={onOpenVaultHost}
                onOpenVaultSection={onOpenVaultSection}
                searchState={chatSearch.messageSearchState}
              />
            </React.Profiler>
          )}

          {/* Borderless Plugin Starter Prompt Chips (when chat is empty) */}
          {!parked && messages.length === 0 && pluginSuggestedPrompts && pluginSuggestedPrompts.length > 0 && (
            <div
              data-section="plugin-ai-suggested-prompts"
              className="shrink-0 px-3 pb-2"
            >
              <div className="flex flex-wrap gap-1.5">
                {pluginSuggestedPrompts.map((item, idx) => (
                  <button
                    key={`${item.label}-${idx}`}
                    type="button"
                    disabled={sending || isStreaming || !canSendCurrentAgent}
                    onClick={() => handleSend(item.prompt)}
                    className="rounded-lg bg-muted/35 dark:bg-white/[0.045] hover:bg-muted/65 dark:hover:bg-white/[0.09] px-2.5 py-1.5 text-left text-[11.5px] leading-snug text-foreground/80 hover:text-foreground transition-colors cursor-pointer disabled:pointer-events-none disabled:opacity-45"
                  >
                    {item.label}
                  </button>
                ))}
              </div>
            </div>
          )}

          {/* Recent sessions (Zed-style, shown when no messages) */}
          {!parked && messages.length === 0 && historySessions.length > 0 && !hideRecent && (
            <React.Profiler {...getAIPanelProfilerProps('AIChatPanel.Recent')}>
              <div className="shrink-0 px-4 pb-1">
                <div className="flex items-baseline justify-between mb-2">
                  <span className="text-[11px] text-muted-foreground/30 tracking-wide">{t('ai.chat.recent')}</span>
                  <button
                    onClick={() => setShowHistory(true)}
                    className="text-[11px] text-muted-foreground/30 hover:text-muted-foreground/50 transition-colors cursor-pointer"
                  >
                    {t('ai.chat.viewAll')}
                  </button>
                </div>
                {historySessions.slice(0, 3).map((session) => (
                  <button
                    key={session.id}
                    disabled={sending}
                    onClick={() => handleSelectSession(session.id)}
                    className="w-full flex items-baseline justify-between py-1.5 text-left hover:text-foreground transition-colors cursor-pointer disabled:pointer-events-none disabled:opacity-50"
                  >
                    <span className="text-[13px] text-foreground/60 truncate pr-4">
                      {session.title || t('ai.chat.untitled')}
                    </span>
                    <span className="text-[11px] text-muted-foreground/25 shrink-0">
                      {formatRelativeTime(new Date(session.updatedAt), t)}
                    </span>
                  </button>
                ))}
              </div>
            </React.Profiler>
          )}

          {/* Input area */}
          {!hideInput && (
            <React.Profiler {...getAIPanelProfilerProps('AIChatPanel.Input')}>
              <div>
                {panelCommandNote ? (
                  <div role="status" className="mx-3 mb-1.5 rounded-md border border-border/50 bg-muted/30 px-2.5 py-1.5 text-[11px] leading-4 text-muted-foreground">
                    <span className="block max-h-48 overflow-y-auto whitespace-pre-wrap break-words">{panelCommandNote}</span>
                    {onDismissPanelCommandNote && (
                      <button
                        type="button"
                        aria-label={t('common.close')}
                        onClick={onDismissPanelCommandNote}
                        className="mt-1 text-[11px] text-muted-foreground/60 underline-offset-2 transition-colors hover:text-foreground hover:underline cursor-pointer"
                      >
                        {t('common.close')}
                      </button>
                    )}
                  </div>
                ) : null}
                {steerWarning ? (
                  <div role="status" className="mx-3 mb-1.5 rounded-md border border-amber-500/25 bg-amber-500/10 px-2.5 py-1.5 text-[11px] leading-4 text-amber-600 dark:text-amber-400">
                    {steerWarning}
                  </div>
                ) : modelCatalogWarning && !modelCatalogWarningDismissed ? (
                  <div role="status" className="mx-3 mb-1.5 flex items-center gap-2 rounded-md border border-amber-500/25 bg-amber-500/10 px-2.5 py-1.5 text-[11px] leading-4 text-amber-600 dark:text-amber-400">
                    <span className="min-w-0 flex-1">{modelCatalogWarning}</span>
                    {handleModelCatalogRetry && (
                      <button
                        onClick={handleModelCatalogRetry}
                        className="shrink-0 rounded px-1.5 py-0.5 text-[11px] font-medium text-amber-600 underline-offset-2 transition-colors hover:bg-amber-500/10 hover:text-amber-500 hover:underline cursor-pointer dark:text-amber-400 dark:hover:text-amber-300"
                      >
                        {t('ai.chat.modelCatalogRetry')}
                      </button>
                    )}
                    {handleModelCatalogDismiss && (
                      <button
                        type="button"
                        aria-label={t('common.close')}
                        title={t('common.close')}
                        onClick={handleModelCatalogDismiss}
                        className="shrink-0 rounded p-0.5 text-amber-600/70 transition-colors hover:bg-amber-500/10 hover:text-amber-600 cursor-pointer dark:text-amber-400/70 dark:hover:text-amber-300"
                      >
                        <X className="h-3.5 w-3.5" aria-hidden="true" />
                      </button>
                    )}
                  </div>
                ) : modelCatalogLoading ? (
                  <div role="status" className="mx-3 mb-1.5 rounded-md bg-muted/40 px-2.5 py-1.5 text-[11px] leading-4 text-muted-foreground/70">
                    {t('ai.chat.loadingModels')}
                  </div>
                ) : null}
                <ChatInput
                  parked={parked}
                  value={inputValue}
                  valueRevision={inputValueRevision}
                  onChange={setInputValue}
                  onSend={handleSend}
                  onSendQuickPrompt={handleSendQuickPrompt}
                  onSendWithGrokMode={onSendWithGrokMode}
                  onCompact={handleCompact}
                  onRenameSession={onRenameActiveChat}
                  onListChats={onListChats}
                  onRebindChat={onRebindChat}
                  canCompact={canCompact}
                  onSteer={handleSteer}
                  onStop={handleStop}
                  isStreaming={isStreaming}
                  canSteer={canSteer}
                  isSteering={isSteering}
                  lockTurnConfiguration={lockTurnConfiguration}
                  disabled={!canSendCurrentAgent}
                  providerName={providerDisplayName}
                  modelName={modelDisplayName}
                  agentName={currentAgentId === 'catty' ? 'Catty Agent' : externalAgents.find(a => a.id === currentAgentId)?.name}
                  modelPresets={agentModelPresets}
                  modelCatalogLoading={modelCatalogLoading}
                  modelCatalogSource={modelCatalogSource}
                  modelCatalogFetchedAt={modelCatalogFetchedAt}
                  modelCatalogWarning={modelCatalogWarning}
                  onRefreshModelCatalog={handleModelCatalogRetry}
                  onModelPickerOpen={handleModelPickerOpen}
                  allowCustomModelEntry={allowCustomModelEntry}
                  selectedModelId={selectedAgentModel}
                  onModelSelect={handleAgentModelSelect}
                  providerSwitcher={providerSwitcher}
                  pickerScope={currentAgentId}
                  thinkingLevel={currentAgentId === 'catty' ? selectedCattyThinking : undefined}
                  onThinkingLevelChange={currentAgentId === 'catty' ? handleCattyThinkingSelect : undefined}
                  files={files}
                  onAddFiles={addFiles}
                  onRemoveFile={removeFile}
                  hosts={mentionHosts}
                  notes={notes}
                  onMentionNote={onMentionNote}
                  selectedUserSkills={selectedUserSkills}
                  userSkills={userSkillOptions}
                  quickMessages={quickMessages}
                  onAddUserSkill={addSelectedUserSkill}
                  onRemoveUserSkill={removeSelectedUserSkill}
                  permissionMode={globalPermissionMode}
                  onPermissionModeChange={setGlobalPermissionMode}
                  contextUsage={contextUsage}
                />
              </div>
            </React.Profiler>
          )}
        </>
      )}

    </div>
  );
};
