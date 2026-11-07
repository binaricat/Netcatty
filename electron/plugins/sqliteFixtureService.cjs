"use strict";
const { DatabaseTcpService } = require("./databaseTcpService.cjs");
const { randomUUID } = require("node:crypto");
const { fork } = require("node:child_process");
const path = require("node:path");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");
const { createDefinitionValidator } = require("./contractValidator.cjs");
const { escapePermissionText } = require("./nativePermissionDecision.cjs");
const { FIXTURE_DIRECTORY, holdFileIdentity, closeFileIdentity, assertFileIdentity, assertRefreshIdentity } = require("./sqliteFileIdentity.cjs");
const { PORT_PROBE_FEATURE, PORT_PROBE_RESOURCE } = require("./databaseHostPortProbe.cjs");
const { TUNNEL_TEST_FEATURE } = require("./databaseTunnelTest.cjs");
const { LIVE_FEATURE, LIVE_RESOURCE } = require("./databaseHostLiveSshPg.cjs");
const { createWalSnapshot, removeWalSnapshot } = require("./sqliteWalSnapshot.cjs");
const WAL_REFRESH_FEATURE = "database.sqlite-wal-session-refresh.fixture.v1";
// Qualification marker only: E still controls WAL admission and invalidation.
const MALFORMED_FEATURE = "database.sqlite-malformed-reject.fixture.v1";
const WAL_CAPTURE_FEATURE = "database.sqlite-wal-capture.fixture.v1";
const WAL_CHECKPOINT_FEATURE = "database.sqlite-wal-checkpoint.fixture.v1";
const WAL_CONCURRENT_FEATURE = "database.sqlite-wal-concurrent.fixture.v1";
const WAL_FEATURE = "database.sqlite-wal-readonly.fixture.v1";
const SAVED_FEATURE = "database.saved-connections.v1";
const FD_FEATURE = "database.sqlite-fd-identity.fixture.v1";
const FILE_FEATURE = "database.sqlite-file-fixture.v1";
const FILE_RESOURCE = "sqlite:disposable-file";
const FEATURE = "database.sqlite-fixture.v1";
const RESOURCE = "sqlite:synthetic-notes";
const fail = (code, message) => new PluginRpcError(RPC_ERRORS[code], message);
const validators = new Map();
function validate(name, value) {
  if (name.endsWith("Request") && Buffer.byteLength(JSON.stringify(value) ?? "") > 16384) throw fail("invalidArgument", "Database request exceeds 16 KiB");
  if (name === "DatabaseQueryRequest" && typeof value?.sql === "string" && Buffer.byteLength(value.sql) > 8192) throw fail("invalidArgument", "Database SQL exceeds 8 KiB");
  if (!validators.has(name)) validators.set(name, createDefinitionValidator(name));
  if (!validators.get(name)(value)) throw fail("invalidArgument", "Database parameters violate the contract");
  if (Array.isArray(value)) return Object.freeze(value);
  return Object.freeze({ ...value, ...(value.parameters ? { parameters: Object.freeze([...value.parameters]) } : {}) });
}
class PluginSqliteFixtureService {
  constructor(options) {
    Object.assign(this, options); this.tcp = new DatabaseTcpService(); this.sessions = new Map(); this.pendingFiles = new Map(); this.closed = false; this.revisions = new Map();
    this.revocation = options.permissionEngine.onDidRevoke?.(({ pluginId }) => {
      this.revisions.set(pluginId, (this.revisions.get(pluginId) ?? 0) + 1);
      for (const s of this.sessions.values()) if (s.owner.pluginId === pluginId) this.closeSession(s);
      this.releasePendingFiles((owner) => owner.pluginId === pluginId);
      this.tcp.release(c => c.pluginId === pluginId); this.liveSshPg?.revoke(pluginId); this.tunnelTests?.revoke(pluginId); this.portProbes?.revoke(pluginId);
    });
    this.unlock = options.subscribeLock?.((locked) => { if (locked) this.closeAll(); });
  }
  async authenticate(context) {
    await context.assertActive();
    this.assertIdentity(context);
  }
  assertIdentity(context) {
    context.signal?.throwIfAborted();
    const active = this.database.getActivePlugin(context.pluginId);
    const retained = this.database.getRetainedPluginSource(context.pluginId);
    const current = this.runtimeSupervisor.getRuntimeIdentity(context.pluginId);
    if (!this.enabled || this.closed || this.isLocked?.() || !active?.enabled || !current
      || !context.sourceOwner || !context.sourceId || active.source?.id !== context.sourceId
      || retained?.id !== context.sourceId || this.database.privateOwner(context.pluginId) !== context.sourceOwner
      || this.database.publicPluginId(context.sourceOwner) !== context.pluginId
      || ["runtimeId", "pluginVersion", "securityPrincipal", "sourceOwner", "sourceId"].some((k) => current[k] !== context[k])) {
      throw fail("permissionDenied", "Database runtime or source binding is unavailable");
    }
    if (![...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes(FEATURE)) {
      throw fail("unsupported", "Database feature was not negotiated");
    }
  }
  get(handleId, context, revision, allowRefreshing = false) {
    const s = this.sessions.get(handleId);
    if (!s || ["pluginId", "runtimeId", "sourceOwner", "sourceId", "securityPrincipal"].some((k) => s.owner[k] !== context[k])) {
      throw fail("permissionDenied", "Unknown database session");
    }
    if (s.target && revision !== s.revision) throw fail("permissionDenied", "Stale database revision");
    if (s.refreshing && !allowRefreshing) throw fail("failedPrecondition", "A database refresh is active");
    return s;
  }
  async authorize(context, mode, resource = RESOURCE, tcpTarget = "") {
    await this.permissionEngine.authorize(context, { permission: `database.query.${mode}`, resources: [resource],
      validateBeforeGrant: () => this.assertIdentity(context), reason: resource === "database:tcp" ? `Read-only TCP database session ${tcpTarget}; credentials are not persisted` : resource === LIVE_RESOURCE ? "Authenticate pinned loopback SSH and run SELECT 1 on the PostgreSQL fixture only" : resource === PORT_PROBE_RESOURCE ? "Probe five common database TCP ports on the selected saved host directly from Netcatty; no SSH tunnel or database authentication" : resource === "database-tunnel:synthetic-loopback" ? "Test a recorded synthetic tunnel adapter; no SSH or PostgreSQL connection" : mode === "write" ? "Modify disposable synthetic notes after exact-statement review" : resource === FILE_RESOURCE ? "Read a host-selected disposable SQLite file" : "Read disposable synthetic notes", allowedScopes: ["once", "application"] });
    await this.authenticate(context);
  }
  register(registry) {
    const route = (operation, definition, handler) => registry.registerRequest(`database.${operation}`, async (params, context) => {
      const revision = this.revisions.get(context.pluginId) ?? 0;
      context.addAuthorizationGuard?.(() => {
        if ((this.revisions.get(context.pluginId) ?? 0) !== revision) throw fail("permissionDenied", "Database permission policy changed");
      });
      await this.authenticate(context); return handler.call(this, params, context);
    }, { validateParams: (p) => validate(definition, p), metadata: { capability: "database", public: true, mutating: true } });
    const liveRoute = (operation, definition, handler) => route(operation, definition, async function (params, context) {
      if (!this.liveSshPg || !this.hasLiveFeature(context)) throw fail("unsupported", "Live SSH PostgreSQL fixture is unavailable");
      return handler.call(this, params, context);
    });
    liveRoute("openHostLiveSshPgFixture", "DatabaseHostLiveSshPgOpenRequest", async function (request, context) {
      return validate("DatabaseHostLiveSshPgOpenResult", await this.liveSshPg.open(request, context, {
        authorize: async (scoped) => {
          await this.authorizeMetadata(scoped, "vault.metadata");
          await this.authorizeMetadata(scoped, "secrets");
          await this.authorize(scoped, "read", LIVE_RESOURCE);
        },
        assertActive: (scoped) => this.authenticate(scoped),
      }));
    });
    liveRoute("cancelHostLiveSshPgFixture", "DatabaseHostLiveSshPgCancelRequest", function (request, context) { return this.liveSshPg.cancel(request, context); });
    liveRoute("closeHostLiveSshPgSession", "DatabaseHostLiveSshPgCloseRequest", async function (request, context) {
      return validate("DatabaseHostLiveSshPgCloseResult", await this.liveSshPg.close(request, context));
    });
    const probeRoute = (operation, definition, handler) => route(operation, definition, async function (params, context) {
      if (!this.portProbes || !this.hasPortProbeFeature(context)) throw fail("unsupported", "Host port probing is unavailable");
      return handler.call(this, params, context);
    });
    probeRoute("probeHostDatabasePorts", "DatabaseHostPortProbeRequest", async function (request, context) {
      return validate("DatabaseHostPortProbeResult", await this.portProbes.probe(request, context, {
        authorize: async (scoped) => {
          await this.authorizeMetadata(scoped, "vault.metadata");
          await this.authorize(scoped, "read", PORT_PROBE_RESOURCE);
        },
        readHosts: (scoped) => this.readDatabaseHosts(scoped),
        assertActive: (scoped) => this.authenticate(scoped),
      }));
    });
    probeRoute("cancelHostDatabasePorts", "DatabaseHostPortProbeCancelRequest", function (request, context) {
      return this.portProbes.cancel(request, context);
    });
    const tunnelRoute = (operation, definition, handler) => route(operation, definition, async function (params, context) {
      if (!this.tunnelTests || !this.hasTunnelFeature(context)) throw fail("unsupported", "Synthetic tunnel testing is unavailable");
      return handler.call(this, params, context);
    });
    tunnelRoute("testTunnel", "DatabaseTunnelTestRequest", async function (request, context) {
      return validate("DatabaseTunnelTestResult", await this.tunnelTests.test(request, context, {
        authorize: async (scoped) => {
          await this.authorizeMetadata(scoped, "vault.metadata");
          await this.authorizeMetadata(scoped, "secrets");
          await this.authorize(scoped, "read", "database-tunnel:synthetic-loopback");
        },
        assertActive: (scoped) => this.authenticate(scoped),
      }));
    });
    tunnelRoute("cancelTunnelTest", "DatabaseTunnelCancelRequest", function (request, context) {
      return this.tunnelTests.cancel(request, context);
    });
    const tcpHooks = {
      authorize: (context, label) => this.authorize(context, "read", "database:tcp", label),
      authenticate: (context) => this.authenticate(context),
    };
    route("openTcp", "DatabaseTcpOpenRequest", async function (request, context) {
      if (![...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes("database.tcp.v1")) throw fail("unsupported", "Database TCP feature was not negotiated");
      return this.tcp.open(request, context, tcpHooks);
    });
    route("openFixture", "DatabaseEmptyRequest", async function (_, context) {
      await this.authorize(context, "read");
      return this.openSession(context);
    });
    route("openSqliteFile", "DatabaseEmptyRequest", async function (_, context) {
      const features = [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])];
      if (process.platform !== "linux" || !features.includes(FILE_FEATURE) || !this.dialog?.showOpenDialog) throw fail("unsupported", "SQLite file chooser is unavailable");
      const chooserOptions = { title: "Open disposable SQLite file (read-only)", defaultPath: FIXTURE_DIRECTORY,
        properties: ["openFile"], filters: [{ name: "Disposable SQLite", extensions: ["sqlite", "db"] }] };
      const parent = this.getInteractionWindow?.();
      const selection = await this.dialog.showOpenDialog(...(parent ? [parent, chooserOptions] : [chooserOptions]));
      await this.authenticate(context);
      if (selection.canceled) return null;
      let held;
      try {
        if (selection.filePaths?.length !== 1) throw new Error();
        held = holdFileIdentity(selection.filePaths[0], { allowWal: features.includes(WAL_FEATURE) });
      } catch { throw fail("permissionDenied", "Select a regular disposable SQLite fixture with a stable supported journal and no links"); }
      const untrack = this.trackPendingFile(held, context);
      try {
        // GTK resolves the chooser before Electron delivers the parent focus event.
        // Wait for that event; never focus the window or bypass the permission gate.
        if (parent && !parent.isFocused()) {
          await new Promise((resolve, reject) => {
            const done = (error) => {
              clearTimeout(timer); parent.removeListener("focus", focused); parent.removeListener("closed", closed);
              context.signal?.removeEventListener("abort", closed);
              if (error) reject(error); else resolve();
            };
            const focused = () => done();
            const closed = () => done(fail("permissionDenied", "SQLite chooser requires a focused app window; try again"));
            const timer = setTimeout(closed, 1000);
            parent.once("focus", focused); parent.once("closed", closed);
            context.signal?.addEventListener("abort", closed, { once: true });
            if (parent.isDestroyed() || context.signal?.aborted) closed();
            else if (parent.isFocused()) focused();
          });
        }
        await this.authorize(context, "read", FILE_RESOURCE);
        try { assertFileIdentity(held.target, held); }
        catch { throw fail("failedPrecondition", "SQLite target is stale or unavailable"); }
        return await this.openSession(context, held.target, held);
      } finally { untrack(); if (![...this.sessions.values()].some((s) => s.held === held)) closeFileIdentity(held); }
    });
    route("refreshSqliteFile", "DatabaseHandleRequest", async function ({ handleId, revision }, context) {
      const features = [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])];
      if (process.platform !== "linux" || ![FILE_FEATURE, FD_FEATURE, WAL_FEATURE, WAL_CONCURRENT_FEATURE,
        WAL_CHECKPOINT_FEATURE, WAL_CAPTURE_FEATURE, MALFORMED_FEATURE, WAL_REFRESH_FEATURE].every((f) => features.includes(f))) {
        throw fail("unsupported", "Explicit SQLite WAL refresh is unavailable");
      }
      const s = this.get(handleId, context, revision);
      if (!s.target?.sidecars) throw fail("unsupported", "Only open WAL fixture sessions can refresh");
      if (s.pending || s.reviewing) throw fail("failedPrecondition", "A database operation is already active");
      s.refreshing = true;
      const abort = () => this.closeSession(s, fail("cancelled", "SQLite refresh cancelled"));
      context.signal?.addEventListener("abort", abort, { once: true });
      let held; let untrack; let candidate;
      try {
        context.signal?.throwIfAborted();
        // Capture before the permission await; changes during review must reject.
        try {
          held = holdFileIdentity(s.target.path, { allowWal: true });
          s.refreshHeld = held;
          assertRefreshIdentity(s.held, held);
        } catch { throw fail("failedPrecondition", "SQLite refresh requires an unchanged main file and stable appended WAL"); }
        untrack = this.trackPendingFile(held, context);
        await this.authorize(context, "read", FILE_RESOURCE);
        this.get(handleId, context, revision, true);
        try { assertRefreshIdentity(s.held, held); }
        catch { throw fail("failedPrecondition", "SQLite source changed during refresh"); }
        const opened = await this.openSession(context, held.target, held, s);
        candidate = this.sessions.get(opened.handleId);
        await this.authenticate(context);
        this.get(handleId, context, revision, true);
        try { assertRefreshIdentity(s.held, held); this.checkTarget(candidate); }
        catch { throw fail("failedPrecondition", "SQLite source changed during refresh"); }
        // No await between the final checks and the atomic handle/revision swap.
        s.refreshCandidate = null; s.refreshHeld = null;
        this.closeSession(s);
        this.sessions.delete(candidate.handleId);
        candidate.handleId = handleId; this.sessions.set(handleId, candidate);
        return validate("DatabaseFileOpenResult", { ...opened, handleId });
      } catch (error) {
        if (candidate) this.closeSession(candidate);
        this.closeSession(s);
        throw error;
      } finally {
        context.signal?.removeEventListener("abort", abort);
        untrack?.();
        if (![...this.sessions.values()].some((entry) => entry.held === held)) closeFileIdentity(held);
      }
    });
    const savedRoute = (operation, definition, handler) => route(operation, definition, async function (params, context) {
      const features = [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])];
      if (!features.includes(SAVED_FEATURE) || !this.connectionStore) throw fail("unsupported", "Saved connections are unavailable");
      return handler.call(this, params, context);
    });
    savedRoute("listSavedConnections", "DatabaseEmptyRequest", async function (_, context) {
      await this.authorize(context, "read");
      return validate("DatabaseSavedConnectionList", this.connectionStore.list(context.sourceOwner));
    });
    savedRoute("listHostsForDatabase", "DatabaseEmptyRequest", async function (_, context) {
      return this.listDatabaseHosts(context);
    });
    savedRoute("saveConnection", "DatabaseSaveConnectionRequest", async function (request, context) {
      const s = this.get(request.handleId, context, request.revision);
      await this.authorize(context, "read", s.target ? FILE_RESOURCE : RESOURCE);
      await this.authorizeMetadata(context, "storage");
      let host;
      if (request.meta.hostId) {
        host = (await this.listDatabaseHosts(context)).find((h) => h.hostId === request.meta.hostId);
        if (!host) throw fail("failedPrecondition", "Selected host is no longer available");
      }
      if (request.secret) await this.authorizeMetadata(context, "secrets");
      await this.authenticate(context); this.get(s.handleId, context, s.revision); this.checkTarget(s);
      const id = randomUUID(); const key = `database-connection:${id}`;
      let secretRef;
      try {
        if (request.secret) {
          if (!this.secretStore) throw fail("unavailable", "Secure credential storage is unavailable");
          // Never resolve credentials here or return password bytes to the runtime.
          try { secretRef = this.secretStore.set(context.pluginId, key, request.secret.value).id; }
          catch { throw fail("unavailable", "Secure credential storage is unavailable"); }
        }
        const meta = validate("DatabaseSavedConnection", { id, name: request.meta.name, color: request.meta.color,
          engine: "sqlite", targetKind: s.target ? "file" : "memory", readOnly: Boolean(s.target),
          ...(host ? { hostId: host.hostId, hostLabel: host.label } : {}), ...(secretRef ? { secretRef } : {}) });
        this.connectionStore.add({ owner: context.sourceOwner, meta, ...(s.target ? { target: s.target } : {}) });
        return meta;
      } catch (error) { if (secretRef) this.secretStore.delete(context.pluginId, key); throw error; }
    });
    savedRoute("deleteConnection", "DatabaseConnectionIdRequest", async function ({ id }, context) {
      await this.authorizeMetadata(context, "storage");
      const entry = this.connectionStore.get(context.sourceOwner, id);
      if (entry.meta.secretRef) this.secretStore.delete(context.pluginId, `database-connection:${id}`);
      this.connectionStore.delete(context.sourceOwner, id); return null;
    });
    savedRoute("openSavedConnection", "DatabaseConnectionIdRequest", async function ({ id }, context) {
      const entry = this.connectionStore.get(context.sourceOwner, id);
      if (entry.target && (process.platform !== "linux" || ![...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes(FILE_FEATURE))) {
        throw fail("unsupported", "SQLite file fixture feature is unavailable");
      }
      let held; let untrack;
      try {
        if (entry.target) {
          try { held = holdFileIdentity(entry.target.path, { allowWal: [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes(WAL_FEATURE) }); untrack = this.trackPendingFile(held, context); assertFileIdentity(entry.target, held); }
          catch { throw fail("failedPrecondition", "Saved SQLite target changed; select and save it again"); }
        }
        await this.authorize(context, "read", entry.target ? FILE_RESOURCE : RESOURCE);
        // Deletion during a native permission prompt revokes this pending reopen.
        this.connectionStore.get(context.sourceOwner, id);
        if (entry.target) {
          try { assertFileIdentity(entry.target, held); }
          catch { throw fail("failedPrecondition", "Saved SQLite target changed; select and save it again"); }
        }
        return await this.openSession(context, held?.target, held);
      } finally { untrack?.(); if (![...this.sessions.values()].some((s) => s.held === held)) closeFileIdentity(held); }
    });
    route("readSchema", "DatabaseHandleRequest", async function ({ handleId, revision }, context) {
      if (this.tcp.sessions.has(handleId)) return this.tcp.schema(this.tcp.get(handleId, context), context, tcpHooks);
      const s = this.get(handleId, context, revision); await this.authorize(context, "read", s.target ? FILE_RESOURCE : RESOURCE);
      return this.run(s, "schema", {}, context);
    });
    route("query", "DatabaseQueryRequest", async function (request, context) {
      if (this.tcp.sessions.has(request.handleId)) return this.tcp.query(this.tcp.get(request.handleId, context), request, context, tcpHooks);
      const s = this.get(request.handleId, context, request.revision);
      if (s.target && request.mode === "write") throw fail("permissionDenied", "SQLite file targets are read-only");
      if (s.pending || s.reviewing) throw fail("failedPrecondition", "A database operation is already active");
      s.reviewing = true;
      try {
        await this.authorize(context, request.mode, s.target ? FILE_RESOURCE : RESOURCE);
        if (request.mode === "write") {
          if (!this.dialog?.showMessageBox) throw fail("permissionDenied", "A trusted write reviewer is unavailable");
          const decision = await this.dialog.showMessageBox({ type: "warning", title: "Review synthetic SQLite write", message: "Change disposable synthetic notes?",
            detail: `Plugin: ${escapePermissionText(context.pluginId)}\nTarget: ${RESOURCE}\nSQL:\n${escapePermissionText(request.sql, 8192)}\nParameters:\n${escapePermissionText(JSON.stringify(request.parameters), 65536)}\nThis changes only the in-memory fixture.`,
            buttons: ["Cancel", "Execute this statement"], defaultId: 0, cancelId: 0, noLink: true, signal: context.signal });
          if (decision.response !== 1) throw fail("permissionDenied", "Write was not approved");
        }
        await this.authenticate(context); this.get(s.handleId, context, s.revision);
        return await this.run(s, "query", request, context);
      } finally { s.reviewing = false; }
    });
    for (const operation of ["cancel", "close"]) route(operation, "DatabaseHandleRequest", async function ({ handleId, revision }, context) {
      if (this.tcp.sessions.has(handleId)) { this.tcp.close(this.tcp.get(handleId, context)); return null; }
      this.closeSession(this.get(handleId, context, revision, true), fail("cancelled", "Database session closed; reopen the target")); return null;
    });
  }
  async authorizeMetadata(context, permission) {
    await this.permissionEngine.authorize(context, { permission, resources: ["*"],
      validateBeforeGrant: () => this.assertIdentity(context), allowedScopes: ["once", "application"],
      reason: permission === "vault.metadata" ? "Share host labels and SSH context only; no database tunnel" : permission === "secrets" ? "Store a database credential using OS-backed encryption" : "Manage saved database connection metadata" });
    await this.authenticate(context);
  }
  hasLiveFeature(context) { return [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes(LIVE_FEATURE); }
  hasTunnelFeature(context) { return [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes(TUNNEL_TEST_FEATURE); }
  hasPortProbeFeature(context) { return [...(context.manifest.features?.required ?? []), ...(context.manifest.features?.optional ?? [])].includes(PORT_PROBE_FEATURE); }
  async listDatabaseHosts(context) {
    await this.authorizeMetadata(context, "vault.metadata");
    return this.readDatabaseHosts(context);
  }
  async readDatabaseHosts(context) {
    let response;
    try { response = await this.getDatabaseHosts?.(); } catch { throw fail("unavailable", "Host metadata is unavailable"); }
    await this.authenticate(context);
    if (!response?.ok || !Array.isArray(response.hosts) || response.hosts.length > 500) throw fail("unavailable", "Host metadata is unavailable");
    // Explicit allowlist: never pass the renderer object or credentials through.
    let hosts = response.hosts.filter((h) => !h.protocol || h.protocol === "ssh").map((h) => ({
      hostId: h.id, label: h.label || h.hostname, hostname: h.hostname, port: h.port ?? 22,
      username: h.username ?? "", capability: "metadata-only", tunnelAvailable: false,
    }));
    if (this.tunnelTests && this.hasTunnelFeature(context)) {
      const fixture = this.tunnelTests.metadata();
      hosts = [...hosts.filter((h) => h.hostId !== fixture.hostId).slice(0, 499), fixture];
    }
    if (this.liveSshPg && this.hasLiveFeature(context)) {
      const fixture = this.liveSshPg.metadata();
      hosts = [...hosts.filter((h) => h.hostId !== fixture.hostId).slice(0, 499), fixture];
    }
    if (this.portProbes && this.hasPortProbeFeature(context)) hosts = hosts.map((h) => this.portProbes.metadata(h));
    return validate("DatabaseHostList", hosts);
  }
  trackPendingFile(held, context) {
    this.pendingFiles.set(held, context);
    const abort = () => { closeFileIdentity(held); this.pendingFiles.delete(held); };
    context.signal?.addEventListener("abort", abort, { once: true });
    if (context.signal?.aborted) abort();
    return () => { context.signal?.removeEventListener("abort", abort); this.pendingFiles.delete(held); };
  }
  releasePendingFiles(predicate = () => true) {
    for (const [held, owner] of this.pendingFiles) if (predicate(owner)) {
      closeFileIdentity(held); this.pendingFiles.delete(held);
    }
  }
  async openSession(context, target, held, replacing) {
    if (this.sessions.size >= 8) throw fail("resourceExhausted", "Host database session budget reached");
    if ([...this.sessions.values()].filter((s) => s.owner.runtimeId === context.runtimeId).length >= 2) throw fail("resourceExhausted", "Two database sessions per runtime maximum");
    let snapshot;
    try { snapshot = target?.sidecars ? createWalSnapshot(held) : undefined; }
    catch { throw fail("failedPrecondition", "Stable committed WAL fixture required"); }
    let s;
    try { s = { handleId: randomUUID(), target, held, snapshot, revision: target ? randomUUID() : undefined, owner: context, pending: null, worker: fork(require.resolve("./sqliteFixtureWorker.cjs").replace(`app.asar${path.sep}`, `app.asar.unpacked${path.sep}`), [], { execArgv: ["--max-old-space-size=32"], env: { ELECTRON_RUN_AS_NODE: "1", NODE_NO_WARNINGS: "1" }, stdio: ["ignore", "ignore", "ignore", "ipc", ...(held ? [held.fd] : []), ...(snapshot ? [snapshot.fd, held.sidecars.wal.fd, held.sidecars.shm?.fd ?? "ignore"] : [])] }) };
    } catch (error) { removeWalSnapshot(snapshot); throw error; }
    let snapshotRemoved = false;
    const cleanupSnapshot = () => { if (!snapshotRemoved) { snapshotRemoved = true; removeWalSnapshot(snapshot); } };
    this.sessions.set(s.handleId, s);
    if (replacing) replacing.refreshCandidate = s;
    s.worker.on("error", () => this.closeSession(s, fail("unavailable", "SQLite worker unavailable")));
    s.worker.on("exit", () => { this.closeSession(s, fail("unavailable", "SQLite worker stopped")); cleanupSnapshot(); });
    s.worker.once("close", cleanupSnapshot);
    s.worker.on("message", (message) => {
      if (!s.pending || message.id !== s.pending.id) return;
      if (message.fatal) this.closeSession(s, fail("failedPrecondition", "SQLite target is stale or unavailable"));
      else if (message.error) s.pending.reject(fail("invalidArgument", message.error));
      else s.pending.resolve(message.result);
    });
    s.idle = setTimeout(() => this.closeSession(s), 10 * 60_000); s.idle.unref();
    try { await this.run(s, "schema", target ? { target, ...(snapshot ? { snapshotTarget: snapshot.target } : {}) } : {}, context); await this.authenticate(context); }
    catch (error) { this.closeSession(s); throw error; }
    return target
      ? validate("DatabaseFileOpenResult", { handleId: s.handleId, revision: s.revision, engine: "sqlite", label: "Disposable SQLite file (read-only)", fixture: true, readOnly: true })
      : { handleId: s.handleId, engine: "sqlite", label: "Disposable synthetic notes", fixture: true };
  }
  checkTarget(s) {
    if (!s.target) return;
    try { assertFileIdentity(s.target, s.held); if (s.snapshot) assertFileIdentity(s.snapshot.target, s.snapshot); }
    catch { const error = fail("failedPrecondition", "SQLite target is stale or unavailable"); this.closeSession(s, error); throw error; }
  }
  async run(s, operation, request, context) {
    this.get(s.handleId, context, s.revision);
    if (s.pending) throw fail("failedPrecondition", "A database operation is already active");
    this.checkTarget(s);
    const id = randomUUID(); let timer; let abort;
    try {
      const result = await new Promise((resolve, reject) => {
        s.pending = { id, resolve, reject };
        abort = () => this.closeSession(s, fail("cancelled", "Database operation cancelled; fixture discarded"));
        context.signal?.addEventListener("abort", abort, { once: true });
        timer = setTimeout(() => this.closeSession(s, fail("deadlineExceeded", "Database deadline exceeded; fixture discarded")), request.timeoutMs ?? 3000);
        if (context.signal?.aborted) abort(); else s.worker.send({ id, operation, request });
      });
      await this.authenticate(context); this.get(s.handleId, context, s.revision);
      this.checkTarget(s);
      return validate(operation === "schema" ? "DatabaseSchemaResult" : "DatabaseQueryResult", result);
    } finally { clearTimeout(timer); context.signal?.removeEventListener("abort", abort); s.pending = null; }
  }
  closeSession(s, error = fail("cancelled", "Database session closed")) {
    if (this.sessions.get(s.handleId) !== s) return;
    this.sessions.delete(s.handleId);
    if (s.refreshCandidate) this.closeSession(s.refreshCandidate, error);
    closeFileIdentity(s.refreshHeld);
    clearTimeout(s.idle); s.pending?.reject(error); s.worker.kill("SIGKILL"); closeFileIdentity(s.held);
  }
  closeAll() { this.tcp.release(); this.releasePendingFiles(); this.liveSshPg?.closeAll(); this.portProbes?.closeAll(); this.tunnelTests?.closeAll(); for (const s of this.sessions.values()) this.closeSession(s); }
  releaseRuntime(runtimeId) { this.tcp.release(c => c.runtimeId === runtimeId); this.releasePendingFiles((owner) => owner.runtimeId === runtimeId); this.liveSshPg?.releaseRuntime(runtimeId); this.portProbes?.releaseRuntime(runtimeId); this.tunnelTests?.releaseRuntime(runtimeId); for (const s of this.sessions.values()) if (s.owner.runtimeId === runtimeId) this.closeSession(s); }
  shutdown() { this.tcp.closed = true; this.liveSshPg?.shutdown(); this.portProbes?.shutdown(); this.tunnelTests?.shutdown(); this.closed = true; this.closeAll(); this.revocation?.dispose(); if (typeof this.unlock === "function") this.unlock(); else this.unlock?.dispose(); }
}
function sqliteFixtureAvailable() {
  try { const { DatabaseSync } = require("node:sqlite"); return typeof DatabaseSync.prototype.setAuthorizer === "function" && typeof DatabaseSync.prototype.enableDefensive === "function"; }
  catch { return false; }
}
module.exports = { PluginSqliteFixtureService, FEATURE, FILE_FEATURE, FD_FEATURE, WAL_FEATURE, WAL_CONCURRENT_FEATURE, WAL_CHECKPOINT_FEATURE, WAL_CAPTURE_FEATURE, MALFORMED_FEATURE, WAL_REFRESH_FEATURE, SAVED_FEATURE, RESOURCE, FILE_RESOURCE, sqliteFixtureAvailable };
