import React, { useId, useState } from 'react';
import { useI18n } from '../../../../application/i18n/I18nProvider';
import { useTitleNamingPreference } from '../../../../application/state/titleNamingPreference';
import {
  DEFAULT_HISTORY_TITLE_NAMING_PROMPT,
  normalizeTitleNamingPreference,
  TITLE_NAMING_PREFERENCE_MAX_LENGTH,
} from '../../../../domain/aiSessionTitle';
import { Button } from '../../../ui/button';
import { Textarea } from '../../../ui/textarea';

export function TitleNamingPreference() {
  const { t } = useI18n();
  const id = useId();
  const { saved, save, reset } = useTitleNamingPreference();
  const [draft, setDraft] = useState(saved || DEFAULT_HISTORY_TITLE_NAMING_PROMPT);
  const [status, setStatus] = useState<'saved' | 'resetDone' | 'failed'>();
  const normalized = draft === DEFAULT_HISTORY_TITLE_NAMING_PROMPT ? '' : normalizeTitleNamingPreference(draft);

  function apply(nextStatus: 'saved' | 'resetDone') {
    const restoring = nextStatus === 'resetDone';
    if (!(restoring ? reset() : save(normalized))) {
      setStatus('failed');
      return;
    }
    setDraft((restoring ? '' : normalized) || DEFAULT_HISTORY_TITLE_NAMING_PROMPT);
    setStatus(nextStatus);
  }

  return (
    <div className="space-y-2 border-t border-border py-3">
      <label htmlFor={id} className="text-sm font-medium">{t('ai.chatHistory.namingPreference')}</label>
      <p id={`${id}-help`} className="text-xs text-muted-foreground">
        {t('ai.chatHistory.namingPreference.help')}
      </p>
      <Textarea
        id={id}
        aria-describedby={`${id}-help`}
        rows={5}
        maxLength={TITLE_NAMING_PREFERENCE_MAX_LENGTH}
        placeholder={DEFAULT_HISTORY_TITLE_NAMING_PROMPT}
        value={draft}
        onChange={(event) => { setDraft(event.target.value); setStatus(undefined); }}
        className="min-h-16 max-w-2xl resize-y focus-visible:ring-2 focus-visible:ring-ring"
      />
      <div className="flex flex-wrap items-center gap-2">
        <Button type="button" size="sm" onClick={() => apply('saved')} disabled={normalized === saved}>
          {t('ai.chatHistory.namingPreference.save')}
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={() => apply('resetDone')} disabled={!saved && draft === DEFAULT_HISTORY_TITLE_NAMING_PROMPT}>
          {t('ai.chatHistory.namingPreference.reset')}
        </Button>
        {status && (
          <span role="status" className={status === 'failed' ? 'text-xs text-destructive' : 'text-xs text-muted-foreground'}>
            {t(`ai.chatHistory.namingPreference.${status}`)}
          </span>
        )}
      </div>
    </div>
  );
}
