// Resolve browser-style listeners only inside the owning plugin view. The
// active scope exists just for the duration of a synchronous author callback.
let active;

export function currentView() {
  if (!active) throw new Error('This event requires a mounted plugin view');
  return active;
}

export function viewEvents(clipboard) {
  const listeners = new Map();
  const timers = new Map();
  let closed = false;

  function run(fn, ...args) {
    const previous = active;
    active = api;
    try {
      return fn(...args);
    } finally {
      active = previous;
    }
  }
  function cancel(id) {
    const stop = timers.get(id);
    if (stop) {
      timers.delete(id);
      stop(id);
    }
  }
  const api = {
    run,
    // The existing clipboard capability checks the package permission and
    // prompts the user. A denied write must reject like the browser API.
    async writeText(text) {
      if (closed || !clipboard?.writeText) throw new Error('Clipboard unavailable');
      if (typeof text !== 'string') throw new TypeError('Expected clipboard text');
      if (text.length > 65536) throw new RangeError('Text exceeds the clipboard limit');
      if (await clipboard.writeText(text, 'Copy to Clipboard') !== true)
        throw new Error('Clipboard write denied');
    },
    add(type, callback) {
      if (closed || typeof callback !== 'function') return;
      if (!['pointermove', 'pointerup', 'pointercancel', 'blur'].includes(type))
        throw new TypeError('Unsupported view event: ' + type);
      if (!listeners.has(type)) listeners.set(type, new Set());
      const set = listeners.get(type);
      if (set.size >= 256 && !set.has(callback)) throw new RangeError('Too many view listeners');
      set.add(callback);
    },
    remove(type, callback) {
      listeners.get(type)?.delete(callback);
    },
    emit(event) {
      const set = listeners.get(event.type);
      if (closed || !set?.size || event.cancelBubble) return;
      for (const fn of [...set]) if (set.has(fn) && !closed) run(fn, event);
    },
    schedule(repeat, fn, delay, ...args) {
      if (closed) return;
      if (typeof fn !== 'function') throw new TypeError('Expected a timer callback');
      const id = (repeat ? setInterval : setTimeout)(() => {
        if (!timers.has(id)) return;
        if (!repeat) timers.delete(id);
        run(fn, ...args);
      }, delay);
      timers.set(id, repeat ? clearInterval : clearTimeout);
      return id;
    },
    cancel,
    close() {
      closed = true;
      clipboard = undefined;
      listeners.clear();
      for (const id of timers.keys()) cancel(id);
    },
  };
  return api;
}
