function normalizeHotspot(value?: number): number {
  return Number.isFinite(value) ? Math.round(value!) : 0;
}

function getDevicePixelRatio(): number {
  const dpr = typeof window !== 'undefined' ? window.devicePixelRatio : 1;
  return Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
}

function formatCursorCss(cursorData: string, hotspotX?: number, hotspotY?: number): string {
  const wrapped = cursorData.startsWith('url(') ? cursorData : `url("${cursorData}")`;
  return `${wrapped} ${normalizeHotspot(hotspotX)} ${normalizeHotspot(hotspotY)}, auto`;
}

/**
 * Computes CSS-pixel cursor dimensions and hotspot for HiDPI displays (dpr > 1)
 * so the remote cursor matches local size and stays within the 32x32 fallback limit.
 */
export function computeScaledRdpCursorMetrics(
  width: number,
  height: number,
  hotspotX: number | undefined,
  hotspotY: number | undefined,
  devicePixelRatio: number,
) {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return null;
  }

  const baseWidth = Math.max(1, Math.round(width));
  const baseHeight = Math.max(1, Math.round(height));
  const dpr = Number.isFinite(devicePixelRatio) && devicePixelRatio > 0 ? devicePixelRatio : 1;
  const targetWidth = dpr > 1 ? Math.max(1, Math.floor(width / dpr)) : baseWidth;
  const targetHeight = dpr > 1 ? Math.max(1, Math.floor(height / dpr)) : baseHeight;
  if (targetWidth === baseWidth && targetHeight === baseHeight) {
    return {
      width: baseWidth,
      height: baseHeight,
      hotspotX: normalizeHotspot(hotspotX),
      hotspotY: normalizeHotspot(hotspotY),
      scaled: false,
    };
  }

  const rawHx = Number.isFinite(hotspotX) ? hotspotX! : 0;
  const rawHy = Number.isFinite(hotspotY) ? hotspotY! : 0;
  return {
    width: targetWidth,
    height: targetHeight,
    hotspotX: Math.max(0, Math.min(targetWidth - 1, Math.round(rawHx * (targetWidth / width)))),
    hotspotY: Math.max(0, Math.min(targetHeight - 1, Math.round(rawHy * (targetHeight / height)))),
    scaled: true,
  };
}

async function rescaleCursorCss(
  cursorData: string,
  hotspotX: number | undefined,
  hotspotY: number | undefined,
  dpr: number,
): Promise<string | null> {
  if (typeof Image === 'undefined' || typeof document === 'undefined') return null;

  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const image = new Image();
      image.onload = () => resolve(image);
      image.onerror = () => reject(new Error('Failed to decode cursor image'));
      image.src = cursorData;
    });

    const metrics = computeScaledRdpCursorMetrics(
      img.naturalWidth || img.width,
      img.naturalHeight || img.height,
      hotspotX,
      hotspotY,
      dpr,
    );
    if (!metrics) return null;
    if (!metrics.scaled) return formatCursorCss(cursorData, metrics.hotspotX, metrics.hotspotY);

    const canvas = document.createElement('canvas');
    canvas.width = metrics.width;
    canvas.height = metrics.height;
    const ctx = canvas.getContext('2d');
    if (!ctx) return null;

    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(img, 0, 0, metrics.width, metrics.height);

    const scaledDataUrl = canvas.toDataURL('image/png');
    return scaledDataUrl.startsWith('data:image/')
      ? formatCursorCss(scaledDataUrl, metrics.hotspotX, metrics.hotspotY)
      : null;
  } catch {
    return null;
  }
}

export function createRdpCursorStyleHandler(applyCursorCss: (css: string) => void) {
  let disposed = false;
  let updateSeq = 0;
  let lastUrlCursor: { cursorData: string; hotspotX?: number; hotspotY?: number } | null = null;
  let lastAppliedDpr: number | null = null;
  let watchedDpr: number | null = null;
  let removeMediaListener: (() => void) | null = null;

  const applyUrlCursor = (
    cursor: { cursorData: string; hotspotX?: number; hotspotY?: number },
    dpr: number,
  ) => {
    const seq = ++updateSeq;
    lastAppliedDpr = dpr;

    const fallbackCss = formatCursorCss(cursor.cursorData, cursor.hotspotX, cursor.hotspotY);
    if (dpr <= 1) {
      applyCursorCss(fallbackCss);
      return;
    }

    void rescaleCursorCss(cursor.cursorData, cursor.hotspotX, cursor.hotspotY, dpr).then((scaledCss) => {
      if (disposed || seq !== updateSeq) return;
      applyCursorCss(scaledCss ?? fallbackCss);
    });
  };

  const stopWatchingMedia = () => {
    removeMediaListener?.();
    removeMediaListener = null;
    watchedDpr = null;
  };

  const handleDprCheck = () => {
    if (disposed) return;
    const dpr = getDevicePixelRatio();
    if (watchedDpr !== dpr) {
      watchDevicePixelRatio(dpr);
    }
    if (lastUrlCursor && lastAppliedDpr !== dpr) {
      applyUrlCursor(lastUrlCursor, dpr);
    }
  };

  const watchDevicePixelRatio = (dpr: number) => {
    stopWatchingMedia();
    if (disposed || typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return;
    }
    watchedDpr = dpr;
    const mql = window.matchMedia(`(resolution: ${dpr}dppx)`);
    const onChange = () => handleDprCheck();
    if (typeof mql.addEventListener === 'function') {
      mql.addEventListener('change', onChange);
      removeMediaListener = () => mql.removeEventListener('change', onChange);
    } else if (typeof mql.addListener === 'function') {
      mql.addListener(onChange);
      removeMediaListener = () => mql.removeListener(onChange);
    }
  };

  watchDevicePixelRatio(getDevicePixelRatio());
  const resizeWindow =
    typeof window !== 'undefined' && typeof window.addEventListener === 'function' ? window : null;
  resizeWindow?.addEventListener('resize', handleDprCheck);

  return {
    handleCursorStyle(
      cursorKind: string,
      cursorData?: string,
      hotspotX?: number,
      hotspotY?: number,
    ) {
      if (disposed) return;

      if (cursorKind === 'hidden') {
        updateSeq += 1;
        lastUrlCursor = null;
        lastAppliedDpr = null;
        applyCursorCss('none');
        return;
      }
      if (cursorKind !== 'url' || !cursorData) {
        updateSeq += 1;
        lastUrlCursor = null;
        lastAppliedDpr = null;
        applyCursorCss('default');
        return;
      }

      const dpr = getDevicePixelRatio();
      if (watchedDpr !== dpr) {
        watchDevicePixelRatio(dpr);
      }
      lastUrlCursor = { cursorData, hotspotX, hotspotY };
      applyUrlCursor(lastUrlCursor, dpr);
    },
    dispose() {
      disposed = true;
      updateSeq += 1;
      lastUrlCursor = null;
      lastAppliedDpr = null;
      stopWatchingMedia();
      if (resizeWindow && typeof resizeWindow.removeEventListener === 'function') {
        resizeWindow.removeEventListener('resize', handleDprCheck);
      }
    },
  };
}
