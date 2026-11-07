import { useLayoutEffect, useRef, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { X } from 'lucide-react';
import { bindPluginModalFocus } from './pluginModalFocus';
import { useI18n } from '../../application/i18n/I18nProvider';

/** Shell owns geometry, modality and dismissal; plugin content stays contained. */
export function PluginModalShell({ title, pluginName, close, children }: { title: string; pluginName: string; close(): void; children: ReactNode }) {
  const { t } = useI18n();
  const portal = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLElement>(null);
  const closeRef = useRef(close); closeRef.current = close;
  useLayoutEffect(() => bindPluginModalFocus(dialog.current!, portal.current!, () => closeRef.current()), []);
  return createPortal(<div ref={portal} data-plugin-modal-portal>
    <div data-plugin-modal-backdrop className="fixed inset-0 z-[10000] bg-black/40" />
    <section ref={dialog} role="dialog" aria-modal="true" aria-label={title} data-plugin-dialog="true" tabIndex={-1}
      className="fixed left-1/2 top-1/2 z-[10001] flex h-[min(600px,calc(100dvh-64px))] w-[min(820px,calc(100vw-64px))] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-xl border border-border bg-background text-foreground shadow-2xl">
      <header className="app-no-drag flex h-14 shrink-0 items-center justify-between border-b border-border px-6">
        <div className="flex min-w-0 items-baseline gap-3"><h2 className="truncate text-sm font-semibold">{title}</h2><span className="truncate text-xs text-muted-foreground">{pluginName}</span></div>
        <button onClick={close} aria-label={t('common.close')} className="flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-muted focus-visible:outline focus-visible:outline-2 focus-visible:outline-ring"><X size={16} /></button>
      </header>
      <div className="flex min-h-0 flex-1 overflow-hidden">{children}</div>
    </section>
  </div>, document.body);
}
