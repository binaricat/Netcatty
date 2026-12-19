import type { TerminalBackgroundImageFitMode } from '../../domain/terminalBackgroundImage';

export interface TerminalBackgroundImageLayout {
  top: string | number;
  width: string;
  height: string;
  objectFit?: 'contain' | 'cover';
  objectPosition: string;
  transform?: string;
}

export function resolveTerminalBackgroundImageLayout(
  fitMode: TerminalBackgroundImageFitMode,
  blurPx: number,
): TerminalBackgroundImageLayout {
  const fillWidth = fitMode === 'cover';
  const transforms = [
    fillWidth ? 'translateY(-50%)' : null,
    blurPx > 0 ? 'scale(1.04)' : null,
  ].filter((value): value is string => Boolean(value));

  return {
    top: fillWidth ? '50%' : 0,
    width: '100%',
    height: fillWidth ? 'auto' : '100%',
    objectFit: fillWidth ? undefined : 'contain',
    objectPosition: 'center center',
    transform: transforms.length ? transforms.join(' ') : undefined,
  };
}
