import React, { useCallback, useState } from 'react';
import { AlertCircle, ImagePlus, Trash2 } from 'lucide-react';
import { useI18n } from '../../../application/i18n/I18nProvider';
import {
  terminalBackgroundImageStore,
  useTerminalBackgroundImage,
  type TerminalBackgroundImageErrorCode,
} from '../../../application/state/terminalBackgroundImageStore';
import {
  TERMINAL_BACKGROUND_IMAGE_MAX_BYTES,
  TERMINAL_BACKGROUND_IMAGE_MAX_DIMENSION,
} from '../../../domain/terminalBackgroundImage';
import { Button } from '../../ui/button';
import { Select, SettingRow, Toggle } from '../settings-ui';

const MAX_MB = Math.round(TERMINAL_BACKGROUND_IMAGE_MAX_BYTES / (1024 * 1024));

const ERROR_KEYS: Record<TerminalBackgroundImageErrorCode, string> = {
  unsupported: 'settings.terminal.backgroundImage.error.unsupported',
  too_large: 'settings.terminal.backgroundImage.error.tooLarge',
  unsupported_format: 'settings.terminal.backgroundImage.error.unsupportedFormat',
  decode_failed: 'settings.terminal.backgroundImage.error.decode',
  save_failed: 'settings.terminal.backgroundImage.error.save',
  load_failed: 'settings.terminal.backgroundImage.error.load',
  unknown: 'settings.terminal.backgroundImage.error.generic',
};

export function TerminalBackgroundImageSettings() {
  const { t } = useI18n();
  const backgroundImage = useTerminalBackgroundImage();
  const [actionError, setActionError] = useState<TerminalBackgroundImageErrorCode | null>(null);
  const busy = backgroundImage.status === 'loading';
  const hasImage = Boolean(backgroundImage.fileName);
  const hasPreview = Boolean(backgroundImage.dataUrl);
  const canEnable = hasImage && backgroundImage.status !== 'missing';
  const errorCode = actionError
    ?? (backgroundImage.status === 'error' ? backgroundImage.error ?? 'unknown' : null);
  const opacityPercent = Math.round(backgroundImage.opacity * 100);

  let statusMessage: string | null = null;
  if (backgroundImage.status === 'missing') {
    statusMessage = t('settings.terminal.backgroundImage.missing');
  } else if (errorCode) {
    statusMessage = t(ERROR_KEYS[errorCode], { maxMb: MAX_MB });
  }

  const handleSelect = useCallback(async () => {
    setActionError(null);
    const result = await terminalBackgroundImageStore.selectImage(
      t('settings.terminal.backgroundImage.select'),
    );
    if (!result.ok && !result.cancelled) {
      setActionError(result.error ?? 'unknown');
    }
  }, [t]);

  const handleRemove = useCallback(async () => {
    setActionError(null);
    await terminalBackgroundImageStore.removeImage();
  }, []);

  return (
    <div className="rounded-lg border bg-card px-4">
      <SettingRow
        anchorId="terminal-background-image-enabled"
        label={t('settings.terminal.backgroundImage.enabled')}
        description={t('settings.terminal.backgroundImage.enabled.desc')}
      >
        <Toggle
          checked={backgroundImage.enabled}
          disabled={!canEnable || busy}
          onChange={(enabled) => terminalBackgroundImageStore.setEnabled(enabled)}
        />
      </SettingRow>

      <SettingRow
        anchorId="terminal-background-image-file"
        label={t('settings.terminal.backgroundImage.file')}
        description={t('settings.terminal.backgroundImage.file.desc', {
          maxMb: MAX_MB,
          maxDimension: TERMINAL_BACKGROUND_IMAGE_MAX_DIMENSION,
        })}
      >
        <div className="flex items-center gap-3">
          <div className="flex h-12 w-20 shrink-0 items-center justify-center overflow-hidden rounded border bg-muted">
            {hasPreview ? (
              <img
                src={backgroundImage.dataUrl ?? undefined}
                alt={t('settings.terminal.backgroundImage.previewAlt')}
                className="h-full w-full object-cover"
              />
            ) : (
              <ImagePlus size={18} className="text-muted-foreground" aria-hidden="true" />
            )}
          </div>
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="sm"
              className="gap-1.5"
              disabled={busy}
              onClick={handleSelect}
            >
              <ImagePlus size={14} />
              {hasPreview
                ? t('settings.terminal.backgroundImage.change')
                : t('settings.terminal.backgroundImage.select')}
            </Button>
            {hasImage && (
              <Button
                variant="ghost"
                size="sm"
                className="text-destructive hover:text-destructive"
                disabled={busy}
                onClick={handleRemove}
                aria-label={t('settings.terminal.backgroundImage.remove')}
                title={t('settings.terminal.backgroundImage.remove')}
              >
                <Trash2 size={14} />
              </Button>
            )}
          </div>
        </div>
      </SettingRow>

      <SettingRow
        anchorId="terminal-background-image-apply-to"
        label={t('settings.terminal.backgroundImage.applyTo')}
        description={t('settings.terminal.backgroundImage.applyTo.desc')}
      >
        <Select
          value={backgroundImage.applyTo}
          options={[
            {
              value: 'terminal',
              label: t('settings.terminal.backgroundImage.applyTo.terminal'),
            },
            {
              value: 'vaults',
              label: t('settings.terminal.backgroundImage.applyTo.vaults'),
            },
            {
              value: 'both',
              label: t('settings.terminal.backgroundImage.applyTo.both'),
            },
          ]}
          onChange={(value) => terminalBackgroundImageStore.setApplyTo(
            value === 'vaults' ? 'vaults' : value === 'both' ? 'both' : 'terminal',
          )}
          disabled={!hasPreview || busy}
          className="w-48"
        />
      </SettingRow>

      <SettingRow
        anchorId="terminal-background-image-fit-mode"
        label={t('settings.terminal.backgroundImage.fitMode')}
        description={t('settings.terminal.backgroundImage.fitMode.desc')}
      >
        <Select
          value={backgroundImage.fitMode}
          options={[
            {
              value: 'cover',
              label: t('settings.terminal.backgroundImage.fitMode.cover'),
            },
            {
              value: 'contain',
              label: t('settings.terminal.backgroundImage.fitMode.contain'),
            },
          ]}
          onChange={(value) => terminalBackgroundImageStore.setFitMode(
            value === 'contain' ? 'contain' : 'cover',
          )}
          disabled={!hasPreview || busy}
          className="w-48"
        />
      </SettingRow>

      {statusMessage && (
        <div className="flex items-start gap-2 py-2 text-xs text-destructive">
          <AlertCircle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
          <span>{statusMessage}</span>
        </div>
      )}

      <SettingRow
        anchorId="terminal-background-image-opacity"
        label={t('settings.terminal.backgroundImage.opacity')}
        description={t('settings.terminal.backgroundImage.opacity.desc')}
      >
        <div className="flex items-center gap-2">
          <input
            type="range"
            aria-label={t('settings.terminal.backgroundImage.opacity')}
            min={5}
            max={100}
            step={5}
            value={opacityPercent}
            disabled={!hasPreview || busy}
            onChange={(event) => terminalBackgroundImageStore.setOpacity(
              Number(event.target.value) / 100,
            )}
            className="w-24 accent-primary"
          />
          <span className="w-10 text-center text-sm text-muted-foreground">
            {opacityPercent}%
          </span>
        </div>
      </SettingRow>

      <SettingRow
        anchorId="terminal-background-image-blur"
        label={t('settings.terminal.backgroundImage.blur')}
        description={t('settings.terminal.backgroundImage.blur.desc')}
      >
        <div className="flex items-center gap-2">
          <input
            type="range"
            aria-label={t('settings.terminal.backgroundImage.blur')}
            min={0}
            max={20}
            step={1}
            value={backgroundImage.blurPx}
            disabled={!hasPreview || busy}
            onChange={(event) => terminalBackgroundImageStore.setBlurPx(
              Number(event.target.value),
            )}
            className="w-24 accent-primary"
          />
          <span className="w-10 text-center text-sm text-muted-foreground">
            {backgroundImage.blurPx}px
          </span>
        </div>
      </SettingRow>

      <p className="pb-3 text-xs leading-relaxed text-muted-foreground">
        {t('settings.terminal.backgroundImage.applyHint')}
      </p>
    </div>
  );
}
