const roots = new WeakMap<Element, ShadowRoot>();
/** Host-owned registry; closed plugin shadows never become public DOM. */
export function registerPluginShadow(host: Element, shadow: ShadowRoot) {
  roots.set(host, shadow);
  return () => { roots.delete(host); };
}
function controls(root: ParentNode): HTMLElement[] {
  const result: HTMLElement[] = [];
  for (const node of root.querySelectorAll<HTMLElement>('*')) {
    const details = node.closest('details:not([open])');
    if (node.closest('[hidden],[inert]') || (details && !(node.tagName === 'SUMMARY' && node.parentElement === details)) || node.ownerDocument.defaultView!.getComputedStyle(node).display === 'none') continue;
    if (node.matches('button,input,select,textarea,summary,[tabindex]') && !node.matches(':disabled,[tabindex="-1"],[aria-hidden="true"]')) result.push(node);
    const shadow = roots.get(node); if (shadow) result.push(...controls(shadow));
  }
  return result;
}
function active(doc: Document): Element | null {
  let node = doc.activeElement;
  while (node && roots.get(node)?.activeElement) node = roots.get(node)!.activeElement;
  return node;
}
export function bindPluginModalFocus(dialog: HTMLElement, portal: HTMLElement, close: () => void) {
  const doc = dialog.ownerDocument;
  const previous = active(doc);
  const inert = new Map<HTMLElement, boolean>();
  const hasPrioritySurface = () => [...doc.querySelectorAll<HTMLElement>('[role="dialog"], [role="alertdialog"], [data-app-lock-overlay]')]
    .some(node => !portal.contains(node) && !node.hidden && node.getAttribute('data-state') !== 'closed'
      && doc.defaultView!.getComputedStyle(node).display !== 'none');
  const disableBackground = () => {
    const priority = hasPrioritySurface();
    portal.inert = priority;
    for (const sibling of doc.body.children) {
      if (sibling === portal || !(sibling instanceof doc.defaultView!.HTMLElement)) continue;
      if (!inert.has(sibling)) inert.set(sibling, sibling.inert === true);
      // Host dialogs and lock overlays own input while present. Their own
      // modality contains the app; plugins cannot create document-level peers.
      sibling.inert = priority ? inert.get(sibling)! : true;
    }
  };
  disableBackground();
  const observer = new doc.defaultView!.MutationObserver(disableBackground);
  observer.observe(doc.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['role', 'hidden', 'data-state', 'class', 'style'] });
  if (!hasPrioritySurface()) (controls(dialog)[0] ?? dialog).focus();
  const key = (event: KeyboardEvent) => {
    if (hasPrioritySurface()) return;
    if (event.key === 'Escape' && !event.isComposing) { event.preventDefault(); event.stopImmediatePropagation(); close(); }
    if (event.key !== 'Tab') return;
    const items = controls(dialog); const current = active(doc); const index = items.findIndex((node) => node === current);
    if (!items.length) { event.preventDefault(); dialog.focus(); return; }
    if (index < 0 || (event.shiftKey && index === 0) || (!event.shiftKey && index === items.length - 1)) {
      event.preventDefault(); (event.shiftKey ? items.at(-1)! : items[0]).focus();
    }
  };
  doc.addEventListener('keydown', key, true);
  return () => {
    observer.disconnect(); doc.removeEventListener('keydown', key, true);
    portal.inert = false;
    for (const [node, value] of inert) node.inert = value;
    if (previous instanceof doc.defaultView!.HTMLElement && previous.isConnected) previous.focus();
  };
}
