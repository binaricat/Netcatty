import { Children, useState, type ComponentPropsWithoutRef } from 'react';
import { defaultRemarkPlugins } from 'streamdown';
import { useI18n } from '../../application/i18n/I18nProvider';

const marker = 'netcatty-file-link:';

type FileLocation =
  | { kind: 'local' | 'sandbox'; path: string }
  | { kind: 'remote'; host: string; path: string };

export function classifyFileLocation(value: string): FileLocation | null {
  if (!value || value.length > 2048 || /\p{Cc}/u.test(value)) return null;
  if (/^[a-z]:[/\\]/i.test(value)) return { kind: 'local', path: value };
  try {
    const url = new URL(value);
    if (url.username || url.password || url.search || url.hash || !url.pathname.startsWith('/')) return null;
    const decoded = decodeURIComponent(url.pathname);
    if (/\p{Cc}/u.test(decoded)) return null;
    switch (url.protocol) {
      case 'file:':
        return { kind: 'local', path: url.hostname ? `//${url.hostname}${decoded}` : decoded.replace(/^\/(?=[a-z]:\/)/i, '') };
      case 'sandbox:':
        return url.host ? null : { kind: 'sandbox', path: `sandbox:${decoded}` };
      case 'sftp:': case 'ssh:':
        return url.hostname ? { kind: 'remote', host: url.host, path: decoded } : null;
      default:
        return null;
    }
  } catch {
    return null;
  }
}

type MarkdownNode = {
  type: string; url?: string; identifier?: string; children?: MarkdownNode[];
  data?: { hName?: string; hProperties?: Record<string, unknown> };
};

function walk(node: MarkdownNode, visit: (item: MarkdownNode) => void) {
  visit(node);
  node.children?.forEach(child => walk(child, visit));
}

// Preserve the file reference as inert text before the usual URL sanitizer
// removes its href. This never extends Streamdown's navigation policy.
function remarkFileLinkNotices() {
  return (root: MarkdownNode) => {
    const references = new Map<string, string>();
    walk(root, node => {
      if (node.type === 'definition' && node.identifier && node.url && !references.has(node.identifier)) {
        references.set(node.identifier, node.url);
      }
    });
    walk(root, node => {
      const target = node.type === 'link' ? node.url
        : node.type === 'linkReference' ? references.get(node.identifier ?? '') : undefined;
      if (target && classifyFileLocation(target)) {
        node.data = { ...node.data, hName: 'span', hProperties: { title: marker + target } };
      }
    });
  };
}

export const chatFileRemarkPlugins = [...Object.values(defaultRemarkPlugins), remarkFileLinkNotices];

export function ChatFileLinkSpan({ title, children, ...rest }: ComponentPropsWithoutRef<'span'> & { node?: unknown }) {
  const { t } = useI18n();
  const [copyStatus, setCopyStatus] = useState<'copied' | 'failed'>();
  const file = title?.startsWith(marker) ? classifyFileLocation(title.slice(marker.length)) : null;
  const blocked = title?.startsWith('Blocked URL:');
  if (!file && !blocked) {
    const { node: _node, ...props } = rest;
    return <span {...props} title={title}>{children}</span>;
  }

  return (
    <span data-chat-file-link={file?.kind ?? 'blocked'} className="rounded-sm border border-border bg-muted/50 px-1.5 py-0.5 text-foreground [box-decoration-break:clone]">
      <span className="font-semibold">{Children.toArray(children).filter(child => child !== ' [blocked]')}</span>
      {' ('}{t(`ai.chat.fileLink.${file?.kind ?? 'blocked'}`)}{')'}
      {file && (
        <>
          {file.kind === 'remote' && <> {' '}<code className="break-all">{file.host}</code></>}
          {' '}
          <button type="button" className="rounded-sm px-0.5 font-medium underline underline-offset-2 focus-visible:outline-2 focus-visible:outline-ring"
            onClick={() => { void (async () => {
              try { await navigator.clipboard.writeText(file.path); setCopyStatus('copied'); }
              catch { setCopyStatus('failed'); }
            })(); }}
          >{t('ai.chat.fileLink.copy')}</button>
          {copyStatus && <span role="status">{' '}{t(`ai.chat.fileLink.${copyStatus}`)}</span>}
          {copyStatus === 'failed' && <code className="break-all">{' '}{file.path}</code>}
        </>
      )}
    </span>
  );
}
