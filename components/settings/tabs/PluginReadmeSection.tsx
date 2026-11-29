import React from 'react';
import { useI18n } from '../../../application/i18n/I18nProvider';
import { usePluginCatalog } from '../../../application/state/usePluginCatalog';
import { Button } from '../../ui/button';
import { PluginInfo } from './PluginInfo';
import { PluginReadme } from './PluginReadme';

export function PluginReadmeSection({
  status,
  markdown,
  images,
  error,
  onRetry,
}: {
  status: 'idle' | 'loading' | 'ready' | 'error';
  markdown: string | null;
  images: Record<string, string>;
  error: string | null;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  return (
    <section data-plugin-readme-section="" className="min-w-0 border-t border-border/60 pt-4">
      <div className="flex items-center gap-1">
        <h4 className="text-sm font-semibold">README</h4>
        <PluginInfo label={t('settings.plugins.market.readmeInfo')}>
          {t('settings.plugins.market.readmeNote')}
        </PluginInfo>
      </div>
      {status === 'loading' && (
        <p className="mt-3 text-xs text-muted-foreground">{t('settings.plugins.loading')}</p>
      )}
      {status === 'error' && (
        <div role="alert" className="mt-3 space-y-2 text-xs text-destructive">
          <p>{error}</p>
          <Button variant="outline" size="sm" onClick={onRetry}>
            {t('settings.plugins.market.retry')}
          </Button>
        </div>
      )}
      {status === 'ready' && (
        markdown?.trim() ? (
          <PluginReadme markdown={markdown} images={images} />
        ) : (
          <p className="mt-3 text-xs text-muted-foreground">{t('settings.plugins.market.emptyReadme')}</p>
        )
      )}
    </section>
  );
}

function PluginCatalogBackedReadme({ pluginId, sourceId }: { pluginId: string; sourceId: string }) {
  const catalog = usePluginCatalog(pluginId, sourceId);
  const entry = catalog.entries.find((item) => item.id === pluginId);
  // Hide cleanly if the source is loaded and no longer lists this plugin.
  if (catalog.listStatus === 'ready' && !entry) return null;
  if (catalog.listStatus === 'error' && !entry) return null;
  const status = catalog.listStatus === 'loading' ? 'loading' : catalog.readmeStatus;
  return (
    <div className="space-y-4">
      {entry?.repository && entry?.commit && (
        <a
          className="block break-all text-xs text-primary underline underline-offset-4"
          href={`https://github.com/${entry.repository}/tree/${entry.commit}`}
          target="_blank"
          rel="noopener noreferrer"
        >
          {entry.repository} @ {entry.commit.slice(0, 12)}
        </a>
      )}
      <PluginReadmeSection
        status={status}
        markdown={catalog.readme}
        images={catalog.readmeImages}
        error={catalog.readmeError}
        onRetry={catalog.retryReadme}
      />
    </div>
  );
}

export function PluginInstalledReadme({ plugin }: { plugin: NetcattyInstalledPlugin }) {
  const source = plugin.source;
  if (!source || (source.kind !== 'official' && source.kind !== 'third-party')) {
    return null;
  }
  return <PluginCatalogBackedReadme key={`${source.id}:${plugin.id}`} pluginId={plugin.id} sourceId={source.id} />;
}
