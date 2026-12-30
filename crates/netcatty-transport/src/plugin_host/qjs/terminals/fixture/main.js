export default {
  activate(api) {
    const forward = (name, call) =>
      api.subscriptions.add(
        api.commands.registerCommand(api.pluginId + "." + name, (params) => call(params)),
      );
    const firstLocal = async () => {
      const { sessions } = await api.terminals.listSessions();
      return sessions.find((session) => session.protocol === "local") || sessions[0] || null;
    };
    const firstMember = async () => {
      const { sessions } = await api.terminals.listSessions();
      return sessions.find((session) => Boolean(session.workspaceId)) || null;
    };
    const firstLogTab = async () => {
      const { tabs } = await api.workspace.listTabs();
      return tabs.find((tab) => tab.kind === "log") || null;
    };
    const failure = async (call) => {
      try {
        return { error: null, value: await call() };
      } catch (error) {
        return { error: String((error && error.message) || error) };
      }
    };
    forward("listSessions", (params) => api.terminals.listSessions(params));
    forward("readScreen", (params) => api.terminals.readScreen(params));
    forward("sendInput", (params) => api.terminals.sendInput(params));
    forward("openLocal", (params) => api.terminals.openLocal(params));
    forward("listTabs", (params) => api.workspace.listTabs(params));
    forward("focusTab", (params) => api.workspace.focusTab(params));
    forward("flow", async () => {
      const sessions = await api.terminals.listSessions();
      const target =
        sessions.sessions.find((session) => session.protocol === "local") ||
        sessions.sessions[0] ||
        null;
      const screen = target
        ? await api.terminals.readScreen({ sessionId: target.sessionId, maxRows: 50 })
        : null;
      const tabs = await api.workspace.listTabs();
      const focused = await api.workspace.focusTab({ tabId: "vault" });
      return { sessions, screen, tabs, focused };
    });
    forward("send", async () => {
      const target = await firstLocal();
      if (!target) return { sessionId: null, sent: false };
      const result = await api.terminals.sendInput({
        sessionId: target.sessionId,
        data: "echo netcatty-plugin-marker\n",
      });
      return { sessionId: target.sessionId, result };
    });
    forward("verify", async () => {
      const target = await firstLocal();
      if (!target) return { sessionId: null, lines: [] };
      const screen = await api.terminals.readScreen({
        sessionId: target.sessionId,
        maxRows: 200,
      });
      return { sessionId: target.sessionId, lines: screen.lines, rows: screen.rows, cols: screen.cols };
    });
    forward("focusSession", async () => {
      const target = await firstLocal();
      if (!target) return { focused: false };
      return api.workspace.focusTab({ tabId: target.sessionId });
    });
    forward("focusUnknown", () => api.workspace.focusTab({ tabId: "no-such-tab" }));
    forward("focusMember", async () => {
      const target = await firstMember();
      if (!target) return { focused: false, sessionId: null, workspaceId: null };
      const result = await api.workspace.focusTab({ tabId: target.sessionId });
      return {
        focused: result.focused,
        sessionId: target.sessionId,
        workspaceId: target.workspaceId,
      };
    });
    forward("focusWorkspace", async () => {
      const target = await firstMember();
      if (!target) return { focused: false, workspaceId: null };
      const result = await api.workspace.focusTab({ tabId: target.workspaceId });
      return { focused: result.focused, workspaceId: target.workspaceId };
    });
    forward("focusLog", async () => {
      const tab = await firstLogTab();
      if (!tab) return { focused: false, tabId: null };
      const result = await api.workspace.focusTab({ tabId: tab.id });
      return { focused: result.focused, tabId: tab.id };
    });
    forward("readMember", async () => {
      const target = await firstMember();
      if (!target) return null;
      const screen = await api.terminals.readScreen({
        sessionId: target.sessionId,
        maxRows: 3,
      });
      return {
        sessionId: target.sessionId,
        rows: screen.rows,
        cols: screen.cols,
        lines: screen.lines,
      };
    });
    forward("readUnknown", () =>
      failure(() => api.terminals.readScreen({ sessionId: "no-such-session" })),
    );
    forward("readLog", async () => {
      const tab = await firstLogTab();
      if (!tab) return { error: null, missing: true };
      return failure(() => api.terminals.readScreen({ sessionId: tab.id }));
    });
    forward("tabOnly", async () => {
      const { sessions } = await api.terminals.listSessions();
      const target = sessions.find((session) => session.protocol === "vnc") || null;
      if (!target) return { missing: true };
      const screen = await api.terminals.readScreen({ sessionId: target.sessionId });
      const sent = await api.terminals.sendInput({
        sessionId: target.sessionId,
        data: "echo tab-only\n",
      });
      return {
        sessionId: target.sessionId,
        protocol: target.protocol,
        status: target.status,
        screen,
        sent,
      };
    });
  },
};
