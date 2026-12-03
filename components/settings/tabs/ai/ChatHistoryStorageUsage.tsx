import React from 'react';
import { useI18n } from '../../../../application/i18n/I18nProvider';
import { useAiSessionStorageUsage } from '../../../../application/state/useAiSessionStorageUsage';
import { Button } from '../../../ui/button';
import { SettingRow } from '../../settings-ui';

function formatSize(bytes: number, locale: string) {
  const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte', 'terabyte'];
  const unitIndex = bytes > 0 ? Math.min(units.length - 1, Math.floor(Math.log10(bytes) / 3)) : 0;
  return new Intl.NumberFormat(locale, {
    style: 'unit', unit: units[unitIndex], unitDisplay: 'short', maximumFractionDigits: 1,
  }).format(bytes / 1000 ** unitIndex);
}

export function ChatHistoryStorageUsage() {
  const { t, resolvedLocale } = useI18n();
  const { measurement, measure } = useAiSessionStorageUsage();
  let description = t('ai.chatHistory.storageUsage.description');
  if (measurement.status === 'error') description = t('ai.chatHistory.storageUsage.error');
  if (measurement.status === 'ready') {
    const { recordCount, jsonBytes, unmeasuredCount } = measurement.usage;
    description = t('ai.chatHistory.storageUsage.result', {
      count: recordCount.toLocaleString(resolvedLocale),
      size: formatSize(jsonBytes, resolvedLocale),
    });
    if (unmeasuredCount) {
      description += ' ' + t('ai.chatHistory.storageUsage.partial', {
        count: unmeasuredCount.toLocaleString(resolvedLocale),
      });
    }
  }
  return (
    <SettingRow anchorId="ai-chat-history-storage-usage"
      label={t('ai.chatHistory.storageUsage')}
      description={<span role="status">{description}</span>}
    >
      <Button size="sm" variant="outline" disabled={measurement.status === 'loading'} onClick={measure}>
        {measurement.status === 'loading' ? t('ai.chatHistory.storageUsage.measuring') : t('ai.chatHistory.storageUsage.measure')}
      </Button>
    </SettingRow>
  );
}
