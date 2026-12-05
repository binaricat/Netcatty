import { FileDiff, LoaderCircle } from 'lucide-react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { useComposeGitChanges } from '../../application/state/useComposeGitChanges';
import type { ComposeBarTheme } from './TerminalComposeBar';

interface Props {
  scope: Parameters<typeof useComposeGitChanges>[0];
  worktreeRoot?: string;
  theme: ComposeBarTheme;
}

export function ComposeGitChangesChip({ scope, worktreeRoot, theme }: Props) {
  const { t, resolvedLocale } = useI18n();
  const result = useComposeGitChanges(scope, worktreeRoot);
  if (!result) return null;

  let text: string;
  if (result.kind !== 'summary') {
    text = t(`terminal.gitChanges.${result.kind}`);
  } else if (result.files === 0) {
    text = t('terminal.gitChanges.clean');
  } else {
    const format = new Intl.NumberFormat(resolvedLocale);
    const plural = new Intl.PluralRules(resolvedLocale).select(result.files);
    const files = t(`terminal.gitChanges.files.${plural}`, { count: format.format(result.files) });
    text = `${files} \u00b7 +${format.format(result.additions)} \u2212${format.format(result.deletions)}`;
  }
  const label = t('terminal.gitChanges.label', { value: text });
  const Icon = result.kind === 'loading' ? LoaderCircle : FileDiff;
  return (
    <div data-compose-git-changes role="group" aria-label={label} title={label}
      className="flex h-6 min-w-0 max-w-[min(220px,40%)] shrink items-center gap-1.5 rounded border px-2 font-mono text-[11px]"
      style={{ backgroundColor: theme.chipBg, borderColor: theme.borderColor, color: theme.resolvedFg }}>
      <Icon size={12} className={result.kind === 'loading' ? 'shrink-0 motion-safe:animate-spin' : 'shrink-0'} aria-hidden="true" />
      <span className="truncate">{text}</span>
    </div>
  );
}
