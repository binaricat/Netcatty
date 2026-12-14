import type { CSSProperties } from 'react';
import type { TerminalBackgroundImageFitMode } from '../domain/terminalBackgroundImage';
import { cn } from '../lib/utils';
import { resolveTerminalBackgroundImageLayout } from './terminal/terminalBackgroundImageLayout';

interface BackgroundImageLayerProps {
  dataUrl: string;
  fitMode: TerminalBackgroundImageFitMode;
  blurPx: number;
  opacity: number;
  className?: string;
  style?: CSSProperties;
}

export function BackgroundImageLayer({
  dataUrl,
  fitMode,
  blurPx,
  opacity,
  className,
  style,
}: BackgroundImageLayerProps) {
  const layout = resolveTerminalBackgroundImageLayout(fitMode, blurPx);
  return (
    <div
      className={cn('pointer-events-none absolute inset-0 z-0 overflow-hidden', className)}
      aria-hidden="true"
      style={style}
    >
      <img
        src={dataUrl}
        alt=""
        draggable={false}
        className="pointer-events-none absolute left-0"
        style={{
          ...layout,
          opacity,
          filter: blurPx > 0 ? `blur(${blurPx}px)` : undefined,
        }}
      />
    </div>
  );
}
