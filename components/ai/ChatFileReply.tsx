import { useMemo, useState } from 'react';
import { Download, FileText } from 'lucide-react';

import { useI18n } from '../../application/i18n/I18nProvider';
import { saveDeliveredChatTextFile } from '../../application/state/chatTextFileDelivery';
import type { ChatTextFile } from '../../domain/chatTextFile.shared.mjs';
import { splitChatTextFileOffers } from '../../domain/chatTextFileOffers';
import { LazyMessageResponse } from '../ai-elements/LazyMessageResponse';

const previewLimit = 32 * 1024;

function ChatFileOffer({ file }: { file: ChatTextFile }) {
  const { t } = useI18n();
  const [preview, setPreview] = useState(false);
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<'saved' | 'exists' | 'failed' | 'unavailable'>();
  const saveFile = async () => {
    setStatus(undefined);
    setSaving(true);
    try {
      const result = await saveDeliveredChatTextFile(file);
      if (result !== 'cancelled') setStatus(result);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="my-2 min-w-0 rounded-md border border-border bg-muted/35 px-3 py-2" data-chat-text-file>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex min-w-0 flex-1 items-start gap-2 text-sm">
          <FileText size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-muted-foreground" />
          <div className="min-w-0">
            <div className="break-all font-semibold">{file.name}</div>
            <div className="text-muted-foreground">{t('ai.chat.deliveredTextFile.source')}</div>
          </div>
        </div>
        <button type="button" className="rounded px-1 py-0.5 text-sm underline focus-visible:outline-2 focus-visible:outline-ring"
          aria-expanded={preview} onClick={() => setPreview(value => !value)}
        >{t(`ai.chat.deliveredTextFile.${preview ? 'hidePreview' : 'preview'}`)}</button>
        <button type="button" className="inline-flex items-center gap-1 rounded border border-border px-2 py-1 text-sm font-medium focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60"
          disabled={saving} onClick={() => { void saveFile(); }}
        ><Download size={14} aria-hidden="true" />{t(`ai.chat.deliveredTextFile.${saving ? 'saving' : 'save'}`)}</button>
      </div>
      {status && <p role="status" className="mt-2 text-sm">{t(`ai.chat.deliveredTextFile.${status}`)}</p>}
      {preview && (
        <>
          <pre className="mt-2 max-h-64 overflow-auto whitespace-pre-wrap break-words rounded-sm border border-border bg-background px-2 py-1 font-mono text-xs">{file.content.slice(0, previewLimit)}</pre>
          {file.content.length > previewLimit && <p className="mt-1 text-sm text-muted-foreground">{t('ai.chat.deliveredTextFile.previewPartial')}</p>}
        </>
      )}
    </div>
  );
}

export function ChatFileReply({ content, isAnimating }: { content: string; isAnimating?: boolean }) {
  const parsed = useMemo(() => isAnimating ? null : splitChatTextFileOffers(content), [content, isAnimating]);
  if (!parsed?.files.length) return <LazyMessageResponse isAnimating={isAnimating}>{content}</LazyMessageResponse>;
  return (
    <>
      {parsed.markdown.trim() && <LazyMessageResponse>{parsed.markdown}</LazyMessageResponse>}
      {parsed.files.map((file, index) => <ChatFileOffer key={`${index}:${file.name}`} file={file} />)}
    </>
  );
}
