export type TerminalBackgroundImageFitMode = 'cover' | 'contain';
export type TerminalBackgroundImageTarget = 'terminal' | 'vaults' | 'both';
export type TerminalBackgroundImageSurface = 'terminal' | 'vaults';

export interface TerminalBackgroundImageSettings {
  enabled: boolean;
  fileName: string | null;
  opacity: number;
  blurPx: number;
  fitMode: TerminalBackgroundImageFitMode;
  applyTo: TerminalBackgroundImageTarget;
}

export const TERMINAL_BACKGROUND_IMAGE_MAX_BYTES = 10 * 1024 * 1024;
export const TERMINAL_BACKGROUND_IMAGE_MAX_DIMENSION = 4096;
export const TERMINAL_BACKGROUND_IMAGE_MIN_OPACITY = 0.05;
export const TERMINAL_BACKGROUND_IMAGE_MAX_OPACITY = 1;
export const TERMINAL_BACKGROUND_IMAGE_MIN_BLUR = 0;
export const TERMINAL_BACKGROUND_IMAGE_MAX_BLUR = 20;

export const DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS: TerminalBackgroundImageSettings = {
  enabled: false,
  fileName: null,
  opacity: 0.2,
  blurPx: 4,
  fitMode: 'cover',
  applyTo: 'terminal',
};

const clampNumber = (value: number, min: number, max: number): number =>
  Math.min(max, Math.max(min, value));

export const normalizeTerminalBackgroundImageOpacity = (value: unknown): number => {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS.opacity;
  }
  return clampNumber(value, TERMINAL_BACKGROUND_IMAGE_MIN_OPACITY, TERMINAL_BACKGROUND_IMAGE_MAX_OPACITY);
};

export const normalizeTerminalBackgroundImageBlur = (value: unknown): number => {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS.blurPx;
  }
  return Math.round(
    clampNumber(value, TERMINAL_BACKGROUND_IMAGE_MIN_BLUR, TERMINAL_BACKGROUND_IMAGE_MAX_BLUR),
  );
};

export const normalizeTerminalBackgroundImageFitMode = (
  value: unknown,
): TerminalBackgroundImageFitMode => (
  value === 'contain' ? 'contain' : DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS.fitMode
);

export const normalizeTerminalBackgroundImageTarget = (
  value: unknown,
): TerminalBackgroundImageTarget => (
  value === 'vaults' || value === 'both'
    ? value
    : DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS.applyTo
);

export const normalizeTerminalBackgroundImageFileName = (value: unknown): string | null => {
  if (typeof value !== 'string') return null;
  const fileName = value.trim();
  if (!fileName || fileName !== fileName.split(/[\\/]/).pop()) return null;
  if (!/^[A-Za-z0-9._-]+$/.test(fileName)) return null;
  if (!/\.(png|jpe?g|webp)$/i.test(fileName)) return null;
  return fileName;
};

export const normalizeTerminalBackgroundImageSettings = (
  value: unknown,
): TerminalBackgroundImageSettings => {
  const record = value && typeof value === 'object'
    ? value as Record<string, unknown>
    : null;
  const fileName = normalizeTerminalBackgroundImageFileName(record?.fileName);
  return {
    enabled: record?.enabled === true && Boolean(fileName),
    fileName,
    opacity: normalizeTerminalBackgroundImageOpacity(record?.opacity),
    blurPx: normalizeTerminalBackgroundImageBlur(record?.blurPx),
    fitMode: normalizeTerminalBackgroundImageFitMode(record?.fitMode),
    applyTo: normalizeTerminalBackgroundImageTarget(record?.applyTo),
  };
};

export const isTerminalBackgroundImageConfigured = (
  settings: Pick<TerminalBackgroundImageSettings, 'enabled' | 'fileName'>,
): boolean => settings.enabled && Boolean(settings.fileName);

export const isTerminalBackgroundImageActiveFor = (
  settings: Pick<TerminalBackgroundImageSettings, 'enabled' | 'fileName' | 'applyTo'>,
  surface: TerminalBackgroundImageSurface,
): boolean => (
  isTerminalBackgroundImageConfigured(settings)
  && (settings.applyTo === 'both' || settings.applyTo === surface)
);
