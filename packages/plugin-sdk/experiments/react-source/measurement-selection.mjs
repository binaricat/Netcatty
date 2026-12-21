// A textarea selection is local to a mounted view. JS strings and the host
// wire format use UTF-16 offsets. The native control owns the actual caret.
export function createSelection(observe) {
  let value = '';
  let start = 0, end = 0, serial = 0, props, refresh;
  let disabled = false;
  function offset(n) {
    const at = Number(n);
    return Math.max(0, Math.min(131072, value.length, Number.isFinite(at) ? Math.trunc(at) : 0));
  }
  function setSelectionRange(from, to) {
    if (!refresh || disabled) return;
    end = offset(to);
    start = Math.min(offset(from), end);
    // Re-selecting the same range after moving the caret must work. An
    // unrelated React render must never apply the same request twice.
    serial = serial === 0x7fffffff ? 1 : serial + 1;
    props = { selectionRequest: serial, selectionStart: start, selectionEnd: end };
    refresh();
  }
  const descriptors = {
    selectionStart: {
      configurable: true, get: () => start,
      set(n) { setSelectionRange(n, Math.max(offset(n), end)); },
    },
    selectionEnd: {
      configurable: true, get: () => end,
      set(n) { setSelectionRange(start, n); },
    },
    setSelectionRange: { configurable: true, value: setSelectionRange },
  };
  return {
    get props() { return props; },
    mount(update) {
      refresh = update;
      return () => {
        refresh = undefined;
        value = '';
        props = undefined;
        start = end = 0;
      };
    },
    attach(element) {
      Object.defineProperties(element, descriptors);
      Object.defineProperty(element, 'value', { configurable: true, get: () => value });
      return () => {
        for (const key of Object.keys(descriptors)) delete element[key];
        delete element.value;
      };
    },
    bind(node) {
      const next = node.target.value;
      if (next !== value) {
        value = next;
        start = offset(start);
        end = offset(end);
      }
      disabled = node.disabled;
      if (observe && !node.listeners.has('select')) node.listeners.set('select', {});
      node.selection = this;
      Object.defineProperties(node.target, descriptors);
    },
    snapshot(target, raw) {
      if (typeof raw.value === 'string') value = raw.value;
      if (Number.isInteger(raw.selectionStart) && Number.isInteger(raw.selectionEnd)) {
        end = offset(raw.selectionEnd);
        start = Math.min(offset(raw.selectionStart), end);
      }
      Object.defineProperties(target, descriptors);
    },
  };
}
