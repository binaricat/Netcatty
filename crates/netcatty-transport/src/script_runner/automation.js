// Per-run bridge. Only JSON values cross the boundary. No system or module loader.
(rawBoot => {
  const boot = JSON.parse(rawBoot);
  globalThis.SharedArrayBuffer = undefined;
  const queue = [];
  const active = new Map();
  let serial = 0, pending = 0, notifications = 0, logged = 0;
  let total = 0, current = 0;
  // As in Electron, synchronous notifications have separate limits from
  // promise-returning requests. A burst of logs must not block the next send.
  function countNotification() {
    if (++notifications > 20000) throw Error("Script exceeded the 20000 notification limit");
  }
  function rpc(method, params = {}) {
    if (pending >= 128) throw Error("Script exceeded the 128 pending host request limit");
    const frame = JSON.stringify({ method, params });
    pending++;
    return new Promise((resolve, reject) => queue.push({ frame, resolve, reject }));
  }
  const action = (method, params) => rpc(method, params).then(() => undefined);
  function progress(method, params = {}) {
    countNotification();
    if (method === "start") {
      total = Math.max(1, params.total || 1);
      current = 0;
    } else if (method === "step" || method === "set") {
      const value = method === "step" ? current + 1 : params.current;
      current = Math.max(0, Math.min(total, value || 0));
      if (notifications > 64) {
        method = "set";
        params = { current, detail: params.detail };
      }
    }
    const frame = JSON.stringify({ method: "progress." + method, params });
    const last = queue[queue.length - 1];
    if (method === "set" && last?.replaceable) last.frame = frame;
    else queue.push({ frame, replaceable: method === "set" });
  }
  const host = Object.freeze(boot.host || {});
  const screenState = {
    rows: Number(boot.screen && boot.screen.rows) || 24,
    cols: Number(boot.screen && boot.screen.cols) || 80,
    currentRow: Number(boot.screen && boot.screen.currentRow) || 0,
  };
  let connected = boot.connected !== false;
  function updateSnapshot(snapshot) {
    connected = snapshot.connected;
    if (snapshot.screen) Object.assign(screenState, snapshot.screen);
  }
  // Electron treats slash strings as regexes, except in waitForText.
  // Only string arguments to waitForRegex implicitly match across lines.
  function encodePattern(value, forceRegex = false) {
    let re = value;
    if (!(re instanceof RegExp)) {
      const text = String(value ?? "");
      const slash = text.match(/^\/(.+)\/([gimsuy]*)$/);
      if (!slash && !forceRegex) return { pattern: text, regex: false };
      const flags = slash ? slash[2] : "";
      re = new RegExp(slash ? slash[1] : text,
        forceRegex && !flags.includes("s") ? flags + "s" : flags);
    }
    return { pattern: re.toString(), regex: true };
  }
  function encodeWaitPatterns(patterns) {
    if (!Array.isArray(patterns) || !patterns.length) {
      throw new TypeError("waitForAny requires a non-empty patterns array");
    }
    return patterns.map(p => encodePattern(p));
  }
  const terminal = {
    send: (text, options) => action("terminal.send", { text: String(text ?? ""), sensitive: !!options?.sensitive }),
    sendLine: (text, opts) => action("terminal.sendLine", { text: String(text ?? ""), sensitive: Boolean(opts && opts.sensitive) }),
    sendCtrlC: () => rpc("terminal.sendCtrlC", {}),
    waitFor: (pattern, timeoutMs) => rpc("terminal.waitFor", { ...encodePattern(pattern), timeoutMs }),
    waitForRegex: (pattern, timeoutMs) => rpc("terminal.waitForRegex", { ...encodePattern(pattern, true), timeoutMs }),
    waitForAny: (patterns, timeoutMs) => rpc("terminal.waitForAny", { patterns: encodeWaitPatterns(patterns), timeoutMs }),
    waitForPrompt: (timeoutMs) => rpc("terminal.waitForPrompt", { timeoutMs }),
    readOutput: (maxBytes) => rpc("terminal.readOutput", { maxBytes: maxBytes ?? 65536 }),
    clearBuffer: () => rpc("terminal.clearBuffer", {}),
  };
  const sleep = (ms) => action("sleep", { ms: Number(ms) || 0 });
  function log(msg, level = "info") {
    countNotification();
    if (++logged > 512) throw Error("Script exceeded the 512 log notification limit");
    queue.push({ frame: JSON.stringify({ method: "log", params: { message: String(msg ?? ""), level } }) });
  }
  const notify = (title, body = "") => rpc("notify", { title: String(title ?? ""), body: String(body ?? "") });
  const nct = {
    version: String(boot.version || "0.0.0"),
    progress: {
      start: (label, total) => progress("start", {label, total: Number(total)}),
      set: (current, detail) => progress("set", {current: Number(current), detail}),
      step: detail => progress("step", {detail}),
      done: () => progress("done", {}),
    },
    dialog: {
      alert: (message) => rpc("dialog.alert", { message: String(message ?? "") }),
      confirm: (message) => rpc("dialog.confirm", { message: String(message ?? "") }),
      prompt: (message, defaultValue = "", options = {}) => rpc("dialog.prompt", { message: String(message ?? ""), defaultValue: String(defaultValue ?? ""), sensitive: !!options?.sensitive }),
      form: (titleOrConfig, fields) => {
        if (titleOrConfig && typeof titleOrConfig === "object" && !Array.isArray(titleOrConfig)) {
          return rpc("dialog.form", titleOrConfig);
        }
        return rpc("dialog.form", { message: String(titleOrConfig ?? ""), fields: Array.isArray(fields) ? fields : [] });
      },
      select: (message, options = [], defaultValue) => rpc("dialog.select", { message: String(message ?? ""), options: Array.isArray(options) ? options : [], defaultValue }),
      radio: (message, options = [], defaultValue) => rpc("dialog.radio", { message: String(message ?? ""), options: Array.isArray(options) ? options : [], defaultValue }),
      checkbox: (message, defaultChecked = false) => rpc("dialog.checkbox", { message: String(message ?? ""), defaultChecked: Boolean(defaultChecked) }),
      waitForTimeout: (pattern, timeoutMs) => rpc("dialog.waitForTimeout", { pattern: String(pattern ?? ""), timeoutMs: Number(timeoutMs) || 30000 }),
    },
    session: {
      get connected() { return connected; },
      name: host.label || "",
      hostname: host.hostname || "",
      username: host.username || "",
      isConnected: () => rpc("session.isConnected", {}),
      getMeta: () => rpc("session.getMeta", {}),
      startLog: (path) => action("session.startLog", { path: path == null ? null : String(path) }),
      stopLog: () => action("session.stopLog", {}),
      disconnect: () => action("session.disconnect", {}),
      sleep,
    },
    screen: {
      send: terminal.send,
      sendLine: terminal.sendLine,
      waitFor: terminal.waitFor,
      waitForText: (text, timeoutMs) => rpc("terminal.waitForText", { pattern: String(text ?? ""), regex: false, timeoutMs }),
      waitForRegex: terminal.waitForRegex,
      waitForAny: terminal.waitForAny,
      waitForPrompt: terminal.waitForPrompt,
      getText: async (startRow, endRow) => {
        const params = {};
        if (typeof startRow === "number" && Number.isFinite(startRow)) params.startRow = Math.max(0, Math.floor(startRow));
        if (typeof endRow === "number" && Number.isFinite(endRow)) params.endRow = Math.max(0, Math.floor(endRow));
        const snap = await rpc("screen.getText", params);
        if (snap && typeof snap === "object") {
          if (typeof snap.rows === "number") screenState.rows = snap.rows;
          if (typeof snap.cols === "number") screenState.cols = snap.cols;
          if (typeof snap.currentRow === "number") screenState.currentRow = snap.currentRow;
          return String(snap.text ?? "");
        }
        return String(snap ?? "");
      },
      get rows() { return screenState.rows; },
      get cols() { return screenState.cols; },
      get currentRow() { return screenState.currentRow; },
      clear: () => action("screen.clear", {}),
    },
    sleep,
    log,
    notify,
  };

  const console = { log: (...args) => log(args.map(String).join(" ")) };
  const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
  return {
    run() {
      let src = boot.source.trim();
      if (!src) throw Error("Script content is empty");
      if (/^\(\s*async\s*(?:function\s*)?\(\s*\)/.test(src)) {
        src = "return " + src;
      } else if (/\bfunction\s+main\s*\(/.test(src)) {
        src = src.replace(/\n\s*;?\s*await\s+main\s*\(\s*\)\s*;?\s*$/, "");
        src += "\nawait main();";
      }
      const fn = new AsyncFunction("terminal", "nct", "host", "sleep", "log", "notify", "console", src);
      return fn(terminal, nct, host, sleep, log, notify, console);
    },
    next() {
      const entry = queue.shift();
      if (!entry) return;
      const id = ++serial;
      if (entry.resolve) active.set(id, entry);
      return [id, entry.frame];
    },
    reply(id, raw) {
      const msg = JSON.parse(raw);
      const entry = active.get(id);
      if (!entry) return;
      active.delete(id);
      pending--;
      updateSnapshot(msg.snapshot);
      if (msg.ok) entry.resolve(msg.result);
      else entry.reject(new Error(msg.error));
    },
  };
})
