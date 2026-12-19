"use strict";

/**
 * SDK driver registry. Mirrors craft backend/factory.ts DRIVER_REGISTRY.
 * Each driver exposes a uniform runTurn(ctx) that builds its SDK options from
 * the neutral context and streams events through ctx.emitter.
 *
 * ctx shape (built by sdkStreamHandlers.cjs):
 *   { prompt, attachments, cwd, model, env, binPath, injectedMcpServers, emitter,
 *     signal, resumeSessionId, apiKey, baseUrl }
 */
const getClaude = () => require("./claudeDriver.cjs");
const getCodex = () => require("./codexDriver.cjs");
const getCopilot = () => require("./copilotDriver.cjs");
const getCursor = () => require("./cursorDriver.cjs");
const getCursorCli = () => require("./cursorCliDriver.cjs");
const getCodebuddy = () => require("./codebuddyDriver.cjs");
const getOpencode = () => require("./opencodeDriver.cjs");
const getGrok = () => require("./grokDriver.cjs");
const getGrokAcp = () => require("./grokAcpDriver.cjs");
const getMimo = () => require("./mimoDriver.cjs");
const getAgyAcp = () => require("./agyAcpDriver.cjs");
const getCodebuddySessionManager = () => require("./codebuddySessionManager.cjs").codebuddySessionManager;

function hasCodebuddyQueryOnlyOptions(options) {
  return Boolean(
    options.maxBudgetUsd ||
    options.sandbox?.enabled === true ||
    options.fallbackModel ||
    options.enableFileCheckpointing === true ||
    options.outputFormat,
  );
}

const DRIVER_REGISTRY = {
  claude: {
    async runTurn(ctx) {
      const claude = getClaude();
      const options = claude.buildClaudeQueryOptions({
        cwd: ctx.cwd,
        model: ctx.model,
        env: ctx.env,
        pathToClaudeCodeExecutable: ctx.binPath,
        abortController: ctx.abortController,
        injectedMcpServers: ctx.injectedMcpServers,
        settings: ctx.claudeSettings,
        resume: ctx.resumeSessionId,
        toolIntegrationMode: ctx.toolIntegrationMode,
        delegatedAgent: ctx.delegatedAgent === true,
      });
      return claude.runClaudeTurn({ prompt: ctx.prompt, attachments: ctx.attachments, options, emitter: ctx.emitter,
        assertSessionValid: ctx.assertSessionValid, delegatedAgent: ctx.delegatedAgent === true });
    },
    async listModels(ctx) {
      return getClaude().listClaudeModels({
        pathToClaudeCodeExecutable: ctx.binPath,
        env: ctx.env,
        abortController: ctx.abortController,
        signal: ctx.signal,
      });
    },
  },
  codex: {
    async runTurn(ctx) {
      const codex = getCodex();
      const constructorOptions = codex.buildCodexConstructorOptions({
        codexPath: ctx.binPath,
        env: ctx.env,
        apiKey: ctx.apiKey,
        baseUrl: ctx.baseUrl,
        injectedMcpServers: ctx.injectedMcpServers,
      });
      const threadOptions = codex.buildCodexThreadOptions({ cwd: ctx.cwd, model: ctx.model });
      return codex.runCodexTurn({
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        attachments: ctx.attachments,
        constructorOptions,
        threadOptions,
        resumeThreadId: ctx.resumeSessionId,
        emitter: ctx.emitter,
        signal: ctx.signal,
      });
    },
    // codex-sdk exposes no model catalog. sdkStreamHandlers falls back to the
    // App Server runtime's live `model/list` when this returns empty (#3496);
    // curated presets remain the last resort in the renderer.
    async listModels() { return []; },
  },
  copilot: {
    async runTurn(ctx) {
      const copilot = getCopilot();
      const clientOptions = copilot.buildCopilotClientOptions({ cliPath: ctx.binPath });
      const sessionOptions = copilot.buildCopilotSessionOptions({
        model: ctx.model,
        injectedMcpServers: ctx.injectedMcpServers,
        toolIntegrationMode: ctx.toolIntegrationMode,
      });
      return copilot.runCopilotTurn({
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        attachments: ctx.attachments,
        clientOptions,
        sessionOptions,
        resumeSessionId: ctx.resumeSessionId,
        toolIntegrationMode: ctx.toolIntegrationMode,
        runtimeEnv: ctx.env,
        emitter: ctx.emitter,
        signal: ctx.signal,
      });
    },
    async listModels(ctx) {
      return getCopilot().listCopilotModels({
        cliPath: ctx.binPath,
        runtimeEnv: ctx.env,
        abortController: ctx.abortController,
        signal: ctx.signal,
      });
    },
  },
  cursor: {
    async runTurn(ctx) {
      const authMode = ctx.cursorAuthMode === "cli-login" ? "cli-login" : "api-key";
      if (authMode === "cli-login") {
        return getCursorCli().runCursorCliTurn({
          prompt: ctx.prompt,
          assertSessionValid: ctx.assertSessionValid,
          binPath: ctx.cursorCliBinPath || ctx.binPath,
          cwd: ctx.cwd,
          chatSessionId: ctx.chatSessionId,
          getTempDir: ctx.getTempDir,
          model: ctx.model,
          env: ctx.env,
          permissionMode: ctx.permissionMode,
          resumeSessionId: ctx.resumeSessionId,
          injectedMcpServers: ctx.injectedMcpServers,
          emitter: ctx.emitter,
          signal: ctx.signal,
        });
      }
      const cursor = getCursor();
      const agentOptions = cursor.buildCursorAgentOptions({
        apiKey: ctx.apiKey,
        env: ctx.env,
        model: ctx.model,
        cwd: ctx.cwd,
        injectedMcpServers: ctx.injectedMcpServers,
      });
      return cursor.runCursorTurn({
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        attachments: ctx.attachments,
        agentOptions,
        runtimeEnv: ctx.env,
        resumeSessionId: ctx.resumeSessionId,
        emitter: ctx.emitter,
        signal: ctx.signal,
      });
    },
    async listModels(ctx) {
      if (ctx.cursorAuthMode === "cli-login") {
        return getCursorCli().listCursorCliModels({
          binPath: ctx.cursorCliBinPath || ctx.binPath,
          env: ctx.env,
          abortController: ctx.abortController,
          signal: ctx.signal,
        });
      }
      return getCursor().listCursorModels({
        env: ctx.env,
        abortController: ctx.abortController,
        signal: ctx.signal,
      });
    },
  },
  codebuddy: {
    async runTurn(ctx) {
      const codebuddy = getCodebuddy();
      const codebuddySessionManager = getCodebuddySessionManager();
      const requestUserForm = ctx.allowNativeUserQuestions === true ? ctx.requestUserForm : undefined;
      // Build the permission handler: when the CLI hits a security restriction,
      // auto-confirm (auto mode) or prompt the user (confirm mode) instead of
      // throwing an error.
      const canUseTool = codebuddy.buildCodebuddyCanUseTool({
        permissionMode: ctx.permissionMode,
        chatSessionId: ctx.chatSessionId,
        requestApproval: ctx.requestApprovalFromRenderer,
        requestUserForm,
        signal: ctx.signal || ctx.abortController?.signal,
      });
      // Build the elicitation handler: forwards create/complete events to the
      // renderer and waits for the user's decision via the session manager's
      // pending-response map (resolved by the elicitation-response IPC).
      // chatSessionId lets closeForChat cancel pendings when the chat closes.
      const elicitation = codebuddy.buildCodebuddyElicitation(
        ctx.emitter,
        codebuddySessionManager.elicitationPending,
        { chatSessionId: ctx.chatSessionId },
      );
      const options = codebuddy.buildCodebuddyQueryOptions({
        cwd: ctx.cwd,
        model: ctx.model,
        env: ctx.env,
        injectedMcpServers: ctx.injectedMcpServers,
        abortController: ctx.abortController,
        resume: ctx.resumeSessionId,
        pathToCodebuddyCode: ctx.binPath,
        toolIntegrationMode: ctx.toolIntegrationMode,
        // SDK 0.3.258 options
        systemPrompt: ctx.systemPrompt,
        effort: ctx.effort,
        maxTurns: ctx.maxTurns,
        maxBudgetUsd: ctx.maxBudgetUsd,
        fallbackModel: ctx.fallbackModel,
        sandbox: ctx.sandbox,
        agents: ctx.agents,
        outputFormat: ctx.outputFormat,
        enableFileCheckpointing: ctx.enableFileCheckpointing,
        traceId: ctx.traceId,
        parentSpanId: ctx.parentSpanId,
        persistSession: ctx.persistSession,
        hooks: codebuddy.buildCodebuddyHooks(ctx.emitter, {
          toolIntegrationMode: ctx.toolIntegrationMode,
          additionalHooks: ctx.hooks,
          allowedCliCommandPrefix: ctx.skillsCliCommandPrefix,
        }),
        elicitation,
        canUseTool,
        allowNativeUserQuestions: typeof requestUserForm === "function",
      });

      const sessionKey = [
        String(ctx.chatSessionId || ""),
        "codebuddy",
        String(ctx.binPath || ""),
        "sdk",
      ].join("\u0000");

      // Try V2 Session API first (persistent multi-turn), falling back to
      // query() only for fields that SessionOptions does not support.
      const hasQueryOnlyOptions = hasCodebuddyQueryOnlyOptions(options);

      if (!hasQueryOnlyOptions) {
        const sessionOptions = {
          cwd: options.cwd,
          model: options.model,
          env: options.env,
          pathToCodebuddyCode: options.pathToCodebuddyCode,
          mcpServers: options.mcpServers,
          strictMcpConfig: options.strictMcpConfig,
          permissionMode: options.permissionMode,
          extraArgs: options.extraArgs,
          systemPrompt: options.systemPrompt,
          hooks: options.hooks,
          elicitation: options.elicitation,
          canUseTool: options.canUseTool,
          includePartialMessages: true,
          tools: options.tools,
          disallowedTools: options.disallowedTools,
          settingSources: options.settingSources,
          maxTurns: options.maxTurns,
          agents: options.agents,
          thinking: options.thinking,
          effort: options.effort,
          // SessionOptions gained persistSession in SDK 0.3.258; without this the
          // V2 path would silently drop the setting (query() already forwards it).
          persistSession: options.persistSession,
        };
        const v2Result = await codebuddySessionManager.runTurn({
          sessionKey,
          prompt: ctx.prompt,
          assertSessionValid: ctx.assertSessionValid,
          attachments: ctx.attachments,
          options,
          emitter: ctx.emitter,
          sessionOptions,
          resumeSessionId: ctx.resumeSessionId,
        });
        if (v2Result) return v2Result;
      } else {
        // Do not leave a warm V2 process with stale context while query() is
        // resuming and advancing the same persisted conversation.
        codebuddySessionManager.closeSession(sessionKey);
      }

      // Fallback: legacy query() per-turn (supports all Options fields).
      return codebuddy.runCodebuddyTurn({
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        attachments: ctx.attachments,
        options,
        emitter: ctx.emitter,
      });
    },
    async steerTurn(ctx) {
      const sessionKey = [
        String(ctx.chatSessionId || ""),
        "codebuddy",
        String(ctx.binPath || ""),
        "sdk",
      ].join("\u0000");
      return getCodebuddySessionManager().steer({
        sessionKey,
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        attachments: ctx.attachments,
      });
    },
    async listModels(ctx) {
      return getCodebuddy().listCodebuddyModels({
        pathToCodebuddyCode: ctx.binPath,
        env: ctx.env,
        abortController: ctx.abortController,
        signal: ctx.signal,
      });
    },
  },
  opencode: {
    async runTurn(ctx) {
      return getOpencode().runOpenCodeTurn({
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        systemPrompt: ctx.systemPrompt,
        attachments: ctx.attachments,
        cwd: ctx.cwd,
        model: ctx.model,
        env: ctx.env,
        binPath: ctx.binPath,
        injectedMcpServers: ctx.injectedMcpServers,
        toolIntegrationMode: ctx.toolIntegrationMode,
        requestUserForm: ctx.allowNativeUserQuestions === true ? ctx.requestUserForm : undefined,
        skillsPathAllowlist: ctx.skillsPathAllowlist,
        resumeSessionId: ctx.resumeSessionId,
        emitter: ctx.emitter,
        abortController: ctx.abortController,
      });
    },
    async listModels(ctx) {
      return getOpencode().listOpenCodeModels({
        env: ctx.env,
        binPath: ctx.binPath,
        abortController: ctx.abortController,
        signal: ctx.abortController?.signal || ctx.signal,
      });
    },
  },
  grok: {
    async runTurn(ctx) {
      // Default: ACP (`grok agent stdio`) with session-level mcpServers.
      // Explicit fallback: NETCATTY_GROK_RUNTIME=streaming-json or ctx.grokRuntime.
      const runtime = String(
        ctx.grokRuntime
        || ctx.env?.NETCATTY_GROK_RUNTIME
        || process.env.NETCATTY_GROK_RUNTIME
        || "acp",
      ).toLowerCase();
      if (runtime === "streaming-json" || runtime === "cli" || runtime === "headless") {
        if (ctx.chooseGrokMode) throw new Error("Grok session modes require the ACP runtime.");
        // Headless cannot know if -r restored history before the prompt is sent.
        // Prefer native -r without seed (common success path). Stale-id fallback
        // is handled on ACP (default runtime) via historySeed + session/new.
        return getGrok().runGrokTurn({
          prompt: ctx.prompt,
          assertSessionValid: ctx.assertSessionValid,
          binPath: ctx.binPath,
          cwd: ctx.cwd,
          model: ctx.model,
          env: ctx.env,
          permissionMode: ctx.permissionMode,
          toolIntegrationMode: ctx.toolIntegrationMode,
          resumeSessionId: ctx.resumeSessionId,
          injectedMcpServers: ctx.injectedMcpServers,
          emitter: ctx.emitter,
          signal: ctx.signal || ctx.abortController?.signal,
        });
      }
      return getGrokAcp().runGrokAcpTurn({
        chooseGrokMode: ctx.chooseGrokMode,
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        systemPrompt: ctx.systemPrompt,
        binPath: ctx.binPath,
        cwd: ctx.cwd,
        model: ctx.model,
        env: ctx.env,
        permissionMode: ctx.permissionMode,
        toolIntegrationMode: ctx.toolIntegrationMode,
        resumeSessionId: ctx.resumeSessionId,
        historySeed: ctx.historySeed,
        requestUserForm: ctx.requestUserForm,
        injectedMcpServers: ctx.injectedMcpServers,
        chatSessionId: ctx.chatSessionId,
        requestApprovalFromRenderer: ctx.delegatedAgent ? undefined : ctx.requestApprovalFromRenderer,
        emitter: ctx.emitter,
        signal: ctx.signal || ctx.abortController?.signal,
      });
    },
    async listModels(ctx) {
      const grok = getGrok();
      const grokAcp = getGrokAcp();
      // Run both probes together and union the results. ACP's
      // `_meta.modelState` reflects the negotiated agent session and can
      // advertise a subset of the account's models (observed: only
      // grok-4.6/4.5, missing the 4.7 family), while `grok models` lists the
      // full account set; treating a non-empty ACP catalog as complete made
      // the picker silently drop models one source knows about. ACP entries
      // win for shared ids because they carry live vendor `_meta` (reasoning
      // efforts, description) -- see mergeGrokCatalogModels.
      const parentSignal = ctx.signal || ctx.abortController?.signal;
      const probeController = new AbortController();
      const signal = parentSignal
        ? AbortSignal.any([parentSignal, probeController.signal])
        : probeController.signal;
      let acpCatalog = { currentModelId: null, models: [] };
      let fallbackCatalog = { currentModelId: null, models: [] };
      let timer;
      try {
        await Promise.race([
          Promise.all([
            grokAcp.listGrokAcpModels({
              binPath: ctx.binPath,
              env: ctx.env,
              signal,
            }).then((catalog) => { acpCatalog = catalog; }),
            grok.listGrokModels({
              binPath: ctx.binPath,
              env: ctx.env,
              signal,
            }).then((catalog) => { fallbackCatalog = catalog; }),
          ]),
          new Promise((resolve) => {
            // Settle before the outer IPC timeout so one stalled probe cannot
            // discard the other catalog. Existing driver abort paths reap
            // unfinished children independently of returning these results.
            const deadlineTs = ctx.catalogDeadlineTs ?? Date.now() + 9_000;
            timer = setTimeout(() => {
              probeController.abort();
              resolve();
            }, Math.max(0, deadlineTs - Date.now()));
          }),
        ]);
      } finally {
        clearTimeout(timer);
      }
      const currentModelId = acpCatalog.currentModelId || fallbackCatalog.currentModelId;
      const merged = grok.mergeGrokCatalogModels(acpCatalog.models, fallbackCatalog.models);
      const models = merged.length > 0
        ? merged
        : (currentModelId
          ? [grok.applyGrokReasoningFallback({ id: currentModelId, name: currentModelId })]
          : []);
      return {
        currentModelId: grok.resolveGrokCatalogCurrentModelId(models, currentModelId),
        models,
      };
    },
  },
  agy: {
    async runTurn(ctx) {
      return getAgyAcp().runAgyAcpTurn({
        prompt: ctx.prompt,
        attachments: ctx.attachments,
        cwd: ctx.cwd,
        model: ctx.model,
        env: ctx.env,
        binPath: ctx.binPath,
        permissionMode: ctx.permissionMode,
        chatSessionId: ctx.chatSessionId,
        requestApprovalFromRenderer: ctx.requestApprovalFromRenderer,
        clearPendingApprovals: ctx.clearPendingApprovals,
        historySeed: ctx.historySeed,
        resumeSessionId: ctx.resumeSessionId,
        injectedMcpServers: ctx.injectedMcpServers,
        emitter: ctx.emitter,
        signal: ctx.signal,
        assertSessionValid: ctx.assertSessionValid,
      });
    },
    async listModels(ctx) {
      return getAgyAcp().listAgyAcpModels({
        binPath: ctx.binPath,
        env: ctx.env,
        cwd: ctx.cwd,
        signal: ctx.abortController?.signal || ctx.signal,
      });
    },
  },
  // MiMo Code is an OpenCode fork, so this mirrors the opencode entry above.
  // The driver runs `mimo serve` itself instead of `@mimo-ai/sdk`'s
  // createOpencode(), which cannot parse MiMo's readiness banner; see
  // mimoDriver.cjs for the details.
  mimo: {
    async runTurn(ctx) {
      return getMimo().runMimoTurn({
        prompt: ctx.prompt,
        assertSessionValid: ctx.assertSessionValid,
        systemPrompt: ctx.systemPrompt,
        attachments: ctx.attachments,
        cwd: ctx.cwd,
        model: ctx.model,
        env: ctx.env,
        binPath: ctx.binPath,
        injectedMcpServers: ctx.injectedMcpServers,
        toolIntegrationMode: ctx.toolIntegrationMode,
        skillsPathAllowlist: ctx.skillsPathAllowlist,
        permissionMode: ctx.permissionMode,
        chatSessionId: ctx.chatSessionId,
        requestApprovalFromRenderer: ctx.requestApprovalFromRenderer,
        clearPendingApprovals: ctx.clearPendingApprovals,
        resumeSessionId: ctx.resumeSessionId,
        emitter: ctx.emitter,
        abortController: ctx.abortController,
      });
    },
    async listModels(ctx) {
      return getMimo().listMimoModels({
        env: ctx.env,
        binPath: ctx.binPath,
        cwd: ctx.cwd,
        abortController: ctx.abortController,
        signal: ctx.abortController?.signal || ctx.signal,
        // Shared outer catalog deadline (see MODEL_LIST_DEADLINE_HEADROOM_MS
        // in sdkStreamHandlers.cjs): readiness + providers cannot exceed it.
        deadlineTs: ctx.catalogDeadlineTs,
      });
    },
  },
};
function getDriver(backend) {
  const driver = DRIVER_REGISTRY[backend];
  if (!driver) throw new Error(`No SDK driver registered for backend: ${backend}`);
  return driver;
}

function listBackends() {
  return Object.keys(DRIVER_REGISTRY);
}

module.exports = {
  DRIVER_REGISTRY,
  getDriver,
  listBackends,
  hasCodebuddyQueryOnlyOptions,
};
