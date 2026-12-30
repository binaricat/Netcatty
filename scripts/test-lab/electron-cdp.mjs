// Minimal Chrome DevTools Protocol client for driving the Electron baseline inside an
// isolated profile. Used by the scripts in this directory to seed synthetic state and to
// capture same-state screenshots next to the GPUI side.
//
// Start Electron with `--remote-debugging-port=<port> --remote-debugging-address=127.0.0.1`
// (the port must stay on loopback) and point NETCATTY_ELECTRON_CDP_PORT at it.
//
//   import { connect } from './electron-cdp.mjs';
//   const cdp = await connect();
//   await cdp.clickText('New Host');
//   const info = await cdp.evaljs('document.title');
//   cdp.close();

const DEFAULT_PORT = Number(process.env.NETCATTY_ELECTRON_CDP_PORT || 9347);

export async function connect(port = DEFAULT_PORT, { timeoutMs = 30000 } = {}) {
  const deadline = Date.now() + timeoutMs;
  let page;
  while (!page) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      // The app also opens secondary windows (tray, settings); they carry a URL fragment,
      // the main window does not. Attaching to a fragment window silently drives the wrong
      // window, so prefer the fragment-less page and only then fall back to "not the tray".
      const pages = targets.filter((t) => t.type === 'page');
      page = pages.find((t) => !t.url.includes('#')) || pages.find((t) => !t.url.includes('#/tray'));
    } catch (_) {
      // Electron is still starting.
    }
    if (!page) {
      if (Date.now() > deadline) throw new Error(`no Electron page target on 127.0.0.1:${port}`);
      await new Promise((resolve) => setTimeout(resolve, 300));
    }
  }

  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = reject;
  });
  let id = 0;
  const pending = new Map();
  ws.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (pending.has(message.id)) {
      pending.get(message.id)(message);
      pending.delete(message.id);
    }
  };
  const send = (method, params = {}) =>
    new Promise((resolve) => {
      const next = ++id;
      pending.set(next, resolve);
      ws.send(JSON.stringify({ id: next, method, params }));
    });
  const evaljs = async (expression) => {
    const reply = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (reply.result && reply.result.exceptionDetails) {
      throw new Error(JSON.stringify(reply.result.exceptionDetails));
    }
    return reply.result && reply.result.result ? reply.result.result.value : undefined;
  };
  const mouse = (type, x, y, extra = {}) => send('Input.dispatchMouseEvent', { type, x, y, ...extra });
  const click = async (x, y) => {
    await mouse('mouseMoved', x, y);
    await mouse('mousePressed', x, y, { button: 'left', clickCount: 1 });
    await mouse('mouseReleased', x, y, { button: 'left', clickCount: 1 });
  };
  const key = async (name, code) => {
    for (const type of ['keyDown', 'keyUp']) {
      await send('Input.dispatchKeyEvent', {
        type,
        key: name,
        code: name,
        windowsVirtualKeyCode: code,
        nativeVirtualKeyCode: code,
      });
    }
  };
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const rectOf = (expression) =>
    evaljs(`(() => { const el = ${expression}; if (!el) return null; const r = el.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })()`);
  const clickText = async (text, { exact = false, index = 0 } = {}) => {
    const rect = await evaljs(`(() => {
      const wanted = ${JSON.stringify(text)};
      const hits = [...document.querySelectorAll('button,[role=button],[role=tab],a,label,span,div')]
        .filter((el) => {
          const r = el.getBoundingClientRect();
          if (r.width <= 0 || r.height <= 0) return false;
          const t = (el.innerText || '').trim();
          return ${exact ? 't === wanted' : 't.includes(wanted)'};
        });
      if (!hits.length) return null;
      // deepest match: the smallest box that still contains the text, so we click the button
      // and not an ancestor that merely wraps it
      hits.sort((a, b) => {
        const ra = a.getBoundingClientRect();
        const rb = b.getBoundingClientRect();
        return ra.width * ra.height - rb.width * rb.height;
      });
      const el = hits[${index}];
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return [r.x + r.width / 2, r.y + r.height / 2];
    })()`);
    if (!rect) throw new Error(`no visible element with text ${JSON.stringify(text)}`);
    await click(rect[0], rect[1]);
    return rect;
  };
  // React inputs ignore a plain `el.value = x`; set it through the native setter and fire
  // the events React listens to.
  const setValue = (selector, value) =>
    evaljs(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) throw new Error('no element for ' + ${JSON.stringify(selector)});
      const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, ${JSON.stringify(value)});
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    })()`);
  const close = () => ws.close();
  return { send, evaljs, mouse, click, key, sleep, rectOf, clickText, setValue, close };
}
