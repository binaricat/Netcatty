import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const source = readFileSync(new URL('./RemoteDesktopPane.tsx', import.meta.url), 'utf8');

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
