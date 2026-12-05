import { GitPullRequest, GitPullRequestDraft, LoaderCircle } from 'lucide-react';
import type { CSSProperties } from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { useComposePullRequest } from '../../application/state/useComposePullRequest';
import type { ComposeBarTheme } from './TerminalComposeBar';

interface Props {
  scope: Parameters<typeof useComposePullRequest>[0];
  head: Parameters<typeof useComposePullRequest>[1];
  theme: ComposeBarTheme;
}

const chipClass = 'flex h-6 min-w-0 max-w-[min(180px,35%)] shrink items-center gap-1.5 rounded border bg-[var(--pull-request-chip-bg)] px-2 font-mono text-[11px]';

export function ComposePullRequestChip({ scope, head, theme }: Props) {
  const { t } = useI18n();
  const { result, open } = useComposePullRequest(scope, head);
  if (!result || result.kind === 'unsupported') return null;

  const pull = result.kind === 'pull-request' ? result : null;
  const text = pull
    ? t(`terminal.pullRequest.${pull.draft ? 'draft' : 'open'}`, { number: pull.number })
    : t(`terminal.pullRequest.${result.kind}`);
  const label = t(`terminal.pullRequest.${open ? 'openInBrowser' : 'label'}`, { value: text });
  const Icon = pull?.draft ? GitPullRequestDraft : result.kind === 'loading' ? LoaderCircle : GitPullRequest;
  const content = <>
    <Icon size={12} className={result.kind === 'loading' ? 'shrink-0 motion-safe:animate-spin' : 'shrink-0'} aria-hidden="true" />
    <span className="truncate">{text}</span>
  </>;
  const style = {
    '--pull-request-chip-bg': theme.chipBg,
    borderColor: theme.borderColor,
    color: pull ? theme.resolvedFg : theme.mutedFg,
    '--pull-request-chip-hover-bg': theme.chipHoverBg,
  } as CSSProperties;
  if (open) {
    return <button type="button" data-compose-pull-request aria-label={label} title={label}
      onClick={open}
      className={`${chipClass} hover:bg-[var(--pull-request-chip-hover-bg)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2`}
      style={style}>
      {content}
    </button>;
  }
  return <div data-compose-pull-request role="group" aria-label={label} title={label} className={chipClass} style={style}>
    {content}
  </div>;
}
