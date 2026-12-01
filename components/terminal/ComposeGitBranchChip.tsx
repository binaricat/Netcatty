import { GitBranch } from 'lucide-react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { useComposeGitBranch } from '../../application/state/useComposeGitBranch';
import type { ComposeBarTheme } from './TerminalComposeBar';

export function ComposeGitBranchChip({ sessionId, theme }: { sessionId: string; theme: ComposeBarTheme }) {
  const { t } = useI18n();
  const head = useComposeGitBranch(sessionId);
  if (!head) return null;
  const text = head.kind === 'branch' ? head.name : head.hash;
  const label = t(head.kind === 'branch' ? 'terminal.gitBranch.current' : 'terminal.gitBranch.detached', { value: text });
  return (
    <div
      data-compose-git-branch
      role="group"
      aria-label={label}
      title={label}
      className="flex h-6 min-w-0 max-w-[min(180px,35%)] shrink items-center gap-1.5 overflow-hidden rounded border px-2 font-mono text-[11px]"
      style={{ backgroundColor: theme.chipBg, borderColor: theme.borderColor, color: theme.resolvedFg }}
    >
      <GitBranch size={12} className="shrink-0" aria-hidden="true" />
      <span className="truncate" dir="auto">{text}</span>
    </div>
  );
}
