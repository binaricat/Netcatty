/** Local modality only: never reaches outside the plugin's closed shadow root. */
export function bindPluginDialogFocus(shadow: ShadowRoot): () => void {
  const view = shadow.ownerDocument.defaultView;
  if (!view) return () => {};
  let current: HTMLElement | null = null;
  let previous: Element | null = null;
  const controls = (dialog: HTMLElement) => [...dialog.querySelectorAll<HTMLElement>('button,input,select,textarea,[tabindex]')]
    .filter(el => !el.matches(':disabled,[hidden],[tabindex="-1"]') && !el.closest('[hidden],details:not([open])'));
  const sync = () => {
    const next = shadow.querySelector<HTMLElement>('[role="dialog"][aria-modal="true"]');
    if (next === current) return;
    if (next) { previous = shadow.activeElement; current = next; (controls(next)[0] ?? next).focus(); }
    else { current = null; if (previous instanceof view.HTMLElement && previous.isConnected) previous.focus(); previous = null; }
  };
  const key = (event: Event) => {
    if (!(event instanceof view.KeyboardEvent) || event.key !== 'Tab' || !current) return;
    const items = controls(current); const first = items[0]; const last = items.at(-1);
    if (!first || !last) { event.preventDefault(); return; }
    if (!current.contains(shadow.activeElement) || (event.shiftKey && shadow.activeElement === first) || (!event.shiftKey && shadow.activeElement === last)) {
      event.preventDefault(); (event.shiftKey ? last : first).focus();
    }
  };
  const observer = new view.MutationObserver(sync);
  observer.observe(shadow, { childList: true, subtree: true });
  shadow.addEventListener('keydown', key, true); sync();
  return () => { observer.disconnect(); shadow.removeEventListener('keydown', key, true); };
}
