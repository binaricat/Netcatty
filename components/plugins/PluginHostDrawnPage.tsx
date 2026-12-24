import { useCallback, useState } from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { useHostDrawnPluginView } from '../../application/state/useHostDrawnPluginView';
import { Button } from '../ui/button';
import { PluginViewLoadingSurface } from './LazyPluginHostDrawnPage';
import { PluginSettingsEntry } from './PluginSettingsEntry';
import { SemanticSurfaceRenderer } from './SemanticSurfaceRenderer';
import { PluginRemoteSurface } from './PluginRemoteSurface';

export type PluginHostDrawnPageProps = Parameters<typeof useHostDrawnPluginView>[0] & {
  loadingLabel: string;
  /** Leaves the side column out of the loading placeholder. */
  singlePane?: boolean;
  pluginId: string;
};

type MinimalTreeNode = {
  type?: number;
  attributes?: Record<string, string>;
  children?: MinimalTreeNode[];
};

function hasFullBleedChrome(tree: unknown): boolean {
  if (!tree || typeof tree !== 'object') return false;
  const children = (tree as { children?: MinimalTreeNode[] }).children;
  if (!Array.isArray(children)) return false;
  // Check root and immediate child (hostDom wraps React trees in a mountRoot div).
  const check = (nodes: MinimalTreeNode[], depth: number): boolean => {
    for (const node of nodes) {
      if (node?.type !== 1) continue;
      if (node.attributes?.['data-plugin-chrome'] === 'full-bleed') return true;
      if (depth < 2 && Array.isArray(node.children) && check(node.children, depth + 1)) return true;
    }
    return false;
  };
  return check(children, 0);
}

function PluginHostDrawnPageSession({
  onRetry,
  ...props
}: PluginHostDrawnPageProps & { onRetry: () => void }) {
  const { t } = useI18n();
  const view = useHostDrawnPluginView(props);
  if (!view.visible) return null;
  const slotName = props.slot.split(':')[0];
  if (view.loading) return <PluginViewLoadingSurface slot={slotName} loadingLabel={props.loadingLabel} singlePane={props.singlePane} />;
  if (view.error) {
    return (
      <div
        className="relative isolate flex h-full min-h-0 w-full flex-1 flex-col items-center justify-center gap-3 bg-background p-6 text-center"
        data-plugin-view-slot={slotName}
        data-plugin-view-error=""
      >
        <p role="alert" className="text-sm text-destructive">
          {t('plugins.vault.viewError')}
        </p>
        <Button type="button" variant="outline" size="sm" onClick={onRetry}>
          {t('plugins.vault.retry')}
        </Button>
      </div>
    );
  }
  const fullBleed = hasFullBleedChrome(view.tree);
  return <div className="relative isolate h-full min-h-0 w-full flex-1" data-plugin-view-slot={slotName} data-plugin-chrome={fullBleed ? 'full-bleed' : undefined}>
    {view.semantic ? <SemanticSurfaceRenderer key={`${props.viewId}:${props.version}:${props.slot}`} nodes={view.semantic} settled={view.settled} loadImage={view.loadImage} onEvent={view.sendEvent} />
      : <PluginRemoteSurface key={`${props.viewId}:${props.version}:${props.slot}`} tree={view.tree} css={view.css} settled={view.settled} loadImage={view.loadImage} onEvent={view.sendEvent} authorizeFileDrop={view.authorizeFileDrop} />}
    {!fullBleed && (
      <div className="absolute right-3 top-3 z-10" data-plugin-settings-entry="">
        <PluginSettingsEntry key={`${props.pluginId}:${props.version}`} pluginId={props.pluginId} />
      </div>
    )}
  </div>;
}

export function PluginHostDrawnPage(props: PluginHostDrawnPageProps) {
  const [generation, setGeneration] = useState(0);
  const handleRetry = useCallback(() => {
    setGeneration((n) => n + 1);
  }, []);
  return <PluginHostDrawnPageSession key={generation} {...props} onRetry={handleRetry} />;
}
