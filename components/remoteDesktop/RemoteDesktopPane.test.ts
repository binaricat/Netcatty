import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const source = readFileSync(new URL('./RemoteDesktopPane.tsx', import.meta.url), 'utf8');

test('RemoteDesktopPane keeps keyboard grab in visible solo and focus panes and honors split focus', () => {
  const terminalLayerSource = readFileSync(new URL('../terminalLayer/TerminalLayerSupport.tsx', import.meta.url), 'utf8');
  const paneProps = terminalLayerSource.match(/<LazyRemoteDesktopPane\b[\s\S]*?\/>/)?.[0];
  assert.ok(paneProps, 'RemoteDesktopPane must be wired into the terminal layer');
  assert.match(paneProps, /isVisible=\{isVisible\}/);
  // Solo and focus modes have no split contention; only split siblings use the focus boolean.
  assert.match(paneProps, /isFocused=\{paneState.mode === 'split' \? isFocusedPane : true\}/);
});

test('RemoteDesktopPane scopes all pane UI portals to the pane only in session fullscreen', () => {
  assert.match(source, /import \{ PortalContainerProvider \} from '\.\.\/ui\/portal-container'/);
  assert.match(source, /const \[portalContainer, setPortalContainer\] = useState<HTMLDivElement \| null>\(null\)/);
  assert.match(source, /const paneContent = \([\s\S]*<RemoteDesktopToolbar[\s\S]*<RemoteDesktopAuditDialog/);
  assert.match(
    source,
    /<PortalContainerProvider container=\{isFullscreen \? portalContainer : null\}>\s*\{paneContent\}\s*<\/PortalContainerProvider>/,
  );
});

test('RemoteDesktopPane uses the same root for fullscreen ownership and the portal container', () => {
  assert.match(
    source,
    /const setPaneRoot = useCallback\(\(node: HTMLDivElement \| null\) => \{\s*paneRootRef.current = node;\s*setPortalContainer\(node\);\s*\}, \[\]\)/,
  );
  assert.match(source, /const paneContent = \(\s*<div\s+ref=\{setPaneRoot\}/);
  assert.match(
    source,
    /const root = paneRootRef.current;\s*setIsFullscreen\(Boolean\(root && document.fullscreenElement === root\)\)/,
  );
  assert.match(source, /document.addEventListener\('fullscreenchange', handleFsChange\)/);
  assert.match(source, /document.removeEventListener\('fullscreenchange', handleFsChange\)/);
  assert.match(source, /const root = paneRootRef.current;[\s\S]*root.requestFullscreen\(\)/);
});

test('Electron grants fullscreen and keyboard lock to app windows', () => {
  const mainSource = readFileSync(new URL('../../electron/main.cjs', import.meta.url), 'utf8');
  const allowedMatch = mainSource.match(/const APP_ALLOWED_PERMISSIONS = new Set\(\[([\s\S]*?)\]\);/);
  assert.ok(allowedMatch, 'electron/main.cjs must define APP_ALLOWED_PERMISSIONS');
  assert.match(allowedMatch[1], /"fullscreen"/);
  assert.match(allowedMatch[1], /"keyboardLock"/);
});

test('RemoteDesktopPane wires ephemeral RDP server redirection into RdpCanvasView and clears it on manual reconnect/disconnect (#4514)', () => {
  assert.match(source, /onServerRedirection=\{handleServerRedirection\}/);
  assert.match(source, /redirectedSessionId=\{activeRedirection\?\.sessionId\}/);
  assert.match(source, /redirectionPasswordCookie=\{activeRedirection\?\.passwordCookie\}/);
  assert.match(source, /extraKnownCertFingerprints: currentRedirection\?\.targetCertFingerprint/);
  assert.match(source, /originalHostname: resolveAllowedRdpRedirectHosts\(spec\)/);
  assert.match(source, /const currentCreds = activeRedirectionRef\.current/);
  assert.match(source, /const handleReconnect = useCallback\(\(\) => \{\s*clearActiveRedirection\(\);/);
  assert.match(source, /const handleDisconnect = useCallback\(\(\) => \{\s*clearActiveRedirection\(\);/);
});
