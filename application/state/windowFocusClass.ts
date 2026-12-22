export const WINDOW_UNFOCUSED_CLASS = 'netcatty-window-unfocused';

type WindowFocusEventTarget = Pick<Window, 'addEventListener' | 'removeEventListener'>;
type DocumentFocusTarget = Pick<
  Document,
  'hasFocus' | 'visibilityState' | 'documentElement' | 'addEventListener' | 'removeEventListener'
>;

/** Pause continuous animations via a class on the window root. */
export function installWindowFocusClass(
  win: WindowFocusEventTarget | undefined = typeof window !== 'undefined' ? window : undefined,
  doc: DocumentFocusTarget | undefined = typeof document !== 'undefined' ? document : undefined,
): () => void {
  if (!win || !doc?.documentElement) {
    return () => {};
  }

  const sync = (explicitFocused?: boolean) => {
    const root = doc.documentElement;
    if (!root) return;
    const isVisible = doc.visibilityState !== 'hidden';
    const isFocused = typeof explicitFocused === 'boolean'
      ? explicitFocused && isVisible
      : isVisible && (typeof doc.hasFocus === 'function' ? doc.hasFocus() : true);
    root.classList.toggle(WINDOW_UNFOCUSED_CLASS, !isFocused);
  };

  const handleFocus = () => sync(true);
  const handleBlur = () => sync(false);
  const handleVisibilityChange = () => sync();

  sync();
  win.addEventListener('focus', handleFocus);
  win.addEventListener('blur', handleBlur);
  doc.addEventListener('visibilitychange', handleVisibilityChange);

  return () => {
    win.removeEventListener('focus', handleFocus);
    win.removeEventListener('blur', handleBlur);
    doc.removeEventListener('visibilitychange', handleVisibilityChange);
    doc.documentElement?.classList.remove(WINDOW_UNFOCUSED_CLASS);
  };
}
