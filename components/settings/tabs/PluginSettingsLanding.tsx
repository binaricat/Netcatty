import React, { useCallback, useMemo, useState } from 'react';
import { ArrowUpCircle, Loader2, RefreshCw, Settings } from 'lucide-react';
import { useI18n } from '../../../application/i18n/I18nProvider';
import type { usePluginUpdateCheck } from '../../../application/state/usePluginUpdateCheck';
import type { usePluginManager } from '../../../application/state/usePluginManager';
import { Button } from '../../ui/button';
import { Input } from '../../ui/input';
import { PluginBrandIcon } from '../../plugins/PluginBrandIcon';
import { PluginAuthorRow } from '../../plugins/PluginAuthorRow';
import { SettingCard, SettingRow, SettingsSection, Toggle } from '../settings-ui';
import { PluginLogSettings } from './PluginLogSettings';

type Manager = ReturnType<typeof usePluginManager>;

export function PluginSettingsLanding({ manager, settingsAvailable, settingsError, managerButtonRef, updates, onManage, onOpenDetail }: {
  manager: Manager;
  settingsAvailable: ReadonlySet<string>;
  settingsError?: string;
  managerButtonRef?: React.Ref<HTMLButtonElement>;
  updates?: ReturnType<typeof usePluginUpdateCheck>;
  onManage: (pluginId: string | null, opener: HTMLElement) => void;
  onOpenDetail?: (pluginId: string, opener: HTMLElement) => void;
}) {
  const { t, resolvedLocale } = useI18n();
  const [search, setSearch] = useState('');
  const localized = useCallback((value: string | Record<string, string> | undefined) => typeof value === 'string' ? value : value?.[resolvedLocale] ?? value?.en ?? '', [resolvedLocale]);
  const nameOf = (plugin: NetcattyInstalledPlugin) => localized(plugin.manifest?.displayName) || plugin.manifest?.name || plugin.id;
  const visible = useMemo(() => {
    const term = search.trim().toLocaleLowerCase();
    return manager.plugins.filter((plugin) => [localized(plugin.manifest?.displayName), plugin.manifest?.name, plugin.id, plugin.manifest?.publisher, localized(plugin.manifest?.description), plugin.source?.name].some((value) => String(value ?? '').toLocaleLowerCase().includes(term)));
  }, [manager.plugins, search, localized]);
  const statusOf = (plugin: NetcattyInstalledPlugin) => {
    if (!manager.statusKnown) return t('settings.plugins.permissions.statusUnknown');
    const state = plugin.runtime.status;
    if (['starting', 'stopping', 'error', 'quarantined'].includes(state)) return t(`settings.plugins.landing.status.${state}`);
    if (state !== 'stopped' && state !== 'running') return t('settings.plugins.landing.status.unknown');
    return null;
  };
  return <>
    <SettingsSection title={t('settings.plugins.landing.options')}>
      <SettingCard divided>
        <SettingRow label={t('settings.plugins.landing.manager')} description={t('settings.plugins.landing.managerDescription')}>
          <Button ref={managerButtonRef} className="focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2" variant="outline" size="sm" onClick={(event) => onManage(null, event.currentTarget)}>{t('settings.plugins.landing.browse')}</Button>
        </SettingRow>
        <PluginLogSettings />
      </SettingCard>
    </SettingsSection>
    <SettingsSection title={`${t('settings.plugins.manager.installed')} · ${manager.plugins.length}`} actions={<>
      {updates && <Button className="focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2" variant="outline" size="sm" disabled={updates.busy || manager.busy || !manager.available || !manager.statusKnown || manager.plugins.length === 0} onClick={() => void updates.check()}>{t(updates.busy ? 'settings.plugins.landing.checkingUpdates' : 'settings.plugins.landing.checkUpdates')}</Button>}
      <Button className="focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2" variant="ghost" size="icon" disabled={manager.busy} aria-label={t('settings.plugins.landing.refresh')} onClick={() => void manager.refresh({ clearError: true }).catch(() => {})}><RefreshCw size={16} /></Button>
    </>}>
      {updates?.error && <p role="alert" className="text-sm text-destructive">{updates.error}</p>}
      {updates?.updateError && <p role="alert" className="text-sm text-destructive">{updates.updateError}</p>}
      {updates?.result && <p role="status" className="text-xs text-muted-foreground">{t('settings.plugins.landing.updateSummary').replace('{checked}', String(updates.result.checked)).replace('{updates}', String(updates.result.updates.length)).replace('{skipped}', String(updates.result.skipped))}{updates.result.failedSources > 0 && ` ${t('settings.plugins.landing.updateSourcesFailed').replace('{count}', String(updates.result.failedSources))}`} {t('settings.plugins.landing.updateReview')}</p>}
      {settingsError && <p role="alert" className="text-sm text-destructive">{settingsError}</p>}
      {manager.error && <p role="alert" className="text-sm text-destructive">{manager.error}</p>}
      {!manager.statusKnown && !manager.error && <p role="status" className="text-sm text-muted-foreground">{t('settings.plugins.landing.loading')}</p>}
      {manager.statusKnown && !manager.available && <p role="status" className="text-sm text-muted-foreground">{t('settings.plugins.landing.unavailable')}</p>}
      {manager.statusKnown && manager.available && manager.plugins.length === 0 && <p className="text-sm text-muted-foreground">{t('settings.plugins.landing.empty')}</p>}
      {manager.plugins.length > 0 && <>
        <Input aria-label={t('settings.plugins.landing.search')} placeholder={t('settings.plugins.landing.search')} value={search} onChange={(event) => setSearch(event.target.value)} />
        {visible.length === 0 ? <p role="status" className="text-sm text-muted-foreground">{t('settings.plugins.market.noResults')}</p> : <SettingCard divided>
          {visible.map((plugin) => {
            const name = nameOf(plugin);
            const status = statusOf(plugin);
            const hasError = manager.statusKnown && ['error', 'quarantined'].includes(plugin.runtime.status);
            const availableUpdate = updates?.result?.updates.find((item) => item.pluginId === plugin.id && item.sourceId === plugin.source?.id);
            const declaredSettings = Boolean(plugin.manifest?.contributes?.settings?.length);
            return <SettingRow key={plugin.id} leading={onOpenDetail ? <button type="button" data-plugin-open-detail={plugin.id} aria-label={`${t('settings.plugins.manager.details')} ${name}`} title={`${t('settings.plugins.manager.details')} · ${name}`} onClick={(event) => onOpenDetail(plugin.id, event.currentTarget)} className="rounded-lg transition-opacity hover:opacity-85 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"><PluginBrandIcon plugin={plugin} size={40} /></button> : <PluginBrandIcon plugin={plugin} size={40} />} description={<div className="flex min-w-0 flex-col gap-1 text-xs text-muted-foreground">
              <span className="flex min-w-0 flex-wrap items-center gap-2 text-sm font-medium text-foreground">
                {onOpenDetail ? <button type="button" onClick={(event) => onOpenDetail(plugin.id, event.currentTarget)} className="min-w-0 truncate rounded text-left hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" title={name}>{name}</button> : <span className="truncate" title={name}>{name}</span>}
                {status && <span role="status" className={`inline-flex h-5 shrink-0 items-center justify-center rounded-full px-2 text-[10px] font-medium leading-4 ${hasError ? 'bg-red-500/15 text-red-600 dark:text-red-400' : 'bg-muted text-muted-foreground'}`}>{status}</span>}
                {plugin.activeVersion && <span className="shrink-0 text-xs font-normal text-muted-foreground">{plugin.activeVersion}</span>}
                {availableUpdate && <button
                  type="button"
                  data-plugin-quick-update={plugin.id}
                  disabled={manager.busy || Boolean(updates?.updatingId)}
                  onClick={() => void updates?.installUpdate(availableUpdate, plugin.enabled)}
                  title={t('settings.plugins.landing.updateAvailable').replace('{version}', availableUpdate.availableVersion)}
                  className="inline-flex h-5 shrink-0 items-center gap-1 rounded-full bg-emerald-600 px-2 text-[11px] font-medium text-white transition-colors hover:bg-emerald-500 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
                >
                  {updates?.updatingId === plugin.id
                    ? <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                    : <ArrowUpCircle size={11} aria-hidden="true" />}
                  <span>{updates?.updatingId === plugin.id ? t('settings.plugins.market.updating') : `${t('settings.plugins.market.update')} ${availableUpdate.availableVersion}`}</span>
                  <span className="sr-only">{t('settings.plugins.landing.updateAvailable').replace('{version}', availableUpdate.availableVersion)}</span>
                </button>}
              </span>
              <PluginAuthorRow plugin={plugin} showSource />
            </div>}>
              <div className="flex shrink-0 items-center gap-2">
                {declaredSettings && <Button className="h-8 w-8 rounded-full text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2" variant="ghost" size="icon" disabled={manager.busy || !manager.statusKnown || !settingsAvailable.has(plugin.id)} aria-label={t('settings.plugins.landing.settingsFor').replace('{name}', name)} title={t(settingsAvailable.has(plugin.id) ? 'common.settings' : !plugin.enabled ? 'settings.plugins.landing.enableSettings' : 'settings.plugins.landing.settingsUnavailable')} onClick={(event) => onManage(plugin.id, event.currentTarget)}><Settings size={15} /></Button>}
                <Toggle checked={plugin.enabled} disabled={manager.busy || !manager.available || !manager.statusKnown} ariaLabel={`${t(plugin.enabled ? 'settings.plugins.manager.disable' : 'settings.plugins.manager.enable')} ${name}`} onChange={(enabled) => void manager.setEnabled(plugin.id, enabled)} />
              </div>
            </SettingRow>;
          })}
        </SettingCard>}
      </>}
    </SettingsSection>
  </>;
}
