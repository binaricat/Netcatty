import { createElement } from 'react';
import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import { Terminal } from '@xterm/xterm';
import { useTerminalBackend } from './application/state/useTerminalBackend';
import { createTerminalReconnectRegistry } from './application/state/terminalReconnectRegistry';
import { createWorkspaceFromSessions, collectSessionIds } from './domain/workspace';
import { createTerminalSessionStarters } from './components/terminal/runtime/createTerminalSessionStarters';
import { createStarterContext } from './components/terminal/runtime/testSupport/starterHarness';
import { resolveTerminalSessionHost } from './domain/terminalHostResolution';
import { buildSessionRestorePayload, sanitizeSessionRestorePayload } from './domain/sessionRestore';

function Fixture() {
  const terminalBackend = useTerminalBackend();
  const registry = createTerminalReconnectRegistry();
  let panes;
  window.lab = {
    setup({ ports, password, fingerprints }) {
      const protocol = password ? 'ssh' : 'telnet';
      const host = { id: 'same', label: 'Local', hostname: '127.0.0.1', protocol, port: ports[1], username: password ? 'lab' : '', tags: [],
        password, authMethod: 'password', useSshAgent: false };
      const knownHosts = fingerprints.map((fingerprint, i) => ({ hostname: host.hostname, port: ports[i], fingerprint }));
      const workspace = createWorkspaceFromSessions('override', 'saved', { direction: 'horizontal', position: 'right' });
      const sessions = collectSessionIds(workspace.root).map((id, i) => ({ id, workspaceId: workspace.id, hostId: host.id, hostLabel: host.label,
        hostname: host.hostname, username: host.username, protocol, port: ports[i], status: 'connected' }));
      const restore = sanitizeSessionRestorePayload(buildSessionRestorePayload({ sessions, tabOrder: [workspace.id],
        workspaces: [workspace], activeTabId: workspace.id, now: Date.now() }));
      panes = collectSessionIds(restore.workspaces[0].root).map(id => {
        const session = restore.sessions.find(s => s.id === id);
        const term = new Terminal();
        term.open(document.body.appendChild(document.createElement('div')));
        const resolved = resolveTerminalSessionHost({ session, hosts: [host], groupConfigs: [], proxyProfiles: [] });
        const pane = { term, id };
        const ctx = createStarterContext({ host: resolved, sessionId: session.id, terminalBackend, knownHosts,
          updateStatus: status => { pane.status = status; }, setError: error => { pane.error = error; } });
        const { startTelnet, startSSH } = createTerminalSessionStarters(ctx);
        const start = password ? startSSH : startTelnet;
        registry.register(id, () => {
          registry.setActive(id, true);
          pane.error = pane.status = undefined;
          pane.pending = start(term).finally(() => registry.setActive(id, false));
        });
        term.onData(data => terminalBackend.writeToSession(ctx.sessionRef.current, data));
        return pane;
      });
    },
    async connect(i) {
      const pane = panes[i];
      if (!registry.request(pane.id)) throw Error('Reconnect not accepted');
      await pane.pending;
      for (let n = 0; n < 250 && !pane.error && pane.status !== 'connected'; n++) {
        await new Promise(resolve => setTimeout(resolve, 20));
      }
      return pane.status === 'connected' ? pane.status : pane.error;
    },
    send(i, text) { panes[i].term.input(text + '\r', true); },
    sees(i, text) {
      const buffer = panes[i].term.buffer.active;
      for (let row = 0; row < buffer.length; row++) {
        if (buffer.getLine(row).translateToString().includes(text)) return true;
      }
      return false;
    },
  };
  return null;
}
flushSync(() => createRoot(document.getElementById('root')).render(createElement(Fixture)));
