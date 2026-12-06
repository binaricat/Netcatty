"use strict";

const REMOTE_DESKTOP_KEYBOARD_GRAB = Symbol("netcattyRemoteDesktopKeyboardGrab");
const REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH = Symbol("netcattyRemoteDesktopKeyboardGrabDetach");
const REMOTE_DESKTOP_IME_SUPPRESSED = Symbol("netcattyRemoteDesktopImeSuppressed");
const REMOTE_DESKTOP_IME_HOOKED_MESSAGES = Symbol("netcattyRemoteDesktopImeHookedMessages");

// Win32 IME activation / composition / input-language messages suppressed while
// keyboard grab ("Keys: Remote") is active on Windows.
const WM_INPUTLANGCHANGEREQUEST = 0x0050;
const WM_IME_STARTCOMPOSITION = 0x010d;
const WM_IME_COMPOSITION = 0x010f;
const WM_IME_SETCONTEXT = 0x0281;
const WM_IME_NOTIFY = 0x0282;

const WINDOWS_IME_MESSAGES = Object.freeze([
  WM_INPUTLANGCHANGEREQUEST,
  WM_IME_STARTCOMPOSITION,
  WM_IME_COMPOSITION,
  WM_IME_SETCONTEXT,
  WM_IME_NOTIFY,
]);

function hasRemoteDesktopKeyboardGrab(win) {
  return win?.[REMOTE_DESKTOP_KEYBOARD_GRAB] === true;
}

function isRemoteDesktopImeSuppressed(win) {
  return win?.[REMOTE_DESKTOP_IME_SUPPRESSED] === true;
}

function setLocalImeSuppressed(win, suppressed) {
  if (!win) return;
  const hookedMessages = win[REMOTE_DESKTOP_IME_HOOKED_MESSAGES];
  if (suppressed === true && Array.isArray(hookedMessages) && hookedMessages.length > 0) {
    win[REMOTE_DESKTOP_IME_SUPPRESSED] = true;
  } else {
    win[REMOTE_DESKTOP_IME_SUPPRESSED] = false;
  }
}

function setRemoteDesktopKeyboardGrabForWindow(win, active) {
  if (!win || win.isDestroyed?.() || !win.webContents || win.webContents.isDestroyed?.()) {
    return false;
  }
  const enabled = active === true;
  try {
    win[REMOTE_DESKTOP_KEYBOARD_GRAB] = enabled;
    setLocalImeSuppressed(win, enabled);
    win.webContents.setIgnoreMenuShortcuts?.(enabled);
    return true;
  } catch {
    return false;
  }
}

/**
 * Attach per-window remote desktop keyboard-grab lifecycle guards to any
 * BrowserWindow (both mainWindow and terminalPopupWindow).
 *
 * When grab is active:
 * - `before-input-event` (registered via `prependListener` so it runs before
 *   Cmd+W / Zoom interception in mainWindow.cjs) keeps
 *   `setIgnoreMenuShortcuts(true)`.
 * - On Windows, IME window messages (`WM_IME_SETCONTEXT`, composition, and
 *   input-language-change requests) are hooked once and swallowed while grab
 *   is active, then passed through again as soon as grab is cleared.
 * - On `blur`, `hide`, `minimize`, `render-process-gone`, or
 *   `did-start-navigation`, grab is automatically cleared and both
 *   `setIgnoreMenuShortcuts(false)` and local IME are restored so host
 *   shortcuts and IME never get stuck.
 */
function attachRemoteDesktopKeyboardGrab(win, options = {}) {
  if (!win || win.isDestroyed?.() || !win.webContents) {
    return () => {};
  }
  if (typeof win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH] === "function") {
    return win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH];
  }

  const wc = win.webContents;
  const platform = typeof options.platform === "string" ? options.platform : process.platform;
  const hookedMessages = [];

  if (platform === "win32" && typeof win.hookWindowMessage === "function") {
    const onWindowsImeMessage = () => {
      if (!hasRemoteDesktopKeyboardGrab(win) || !isRemoteDesktopImeSuppressed(win)) {
        return false;
      }
      return true;
    };

    for (const message of WINDOWS_IME_MESSAGES) {
      try {
        if (typeof win.isWindowMessageHooked === "function" && win.isWindowMessageHooked(message)) {
          continue;
        }
        win.hookWindowMessage(message, onWindowsImeMessage);
        hookedMessages.push(message);
      } catch {
        // Ignore unavailable or rejected Win32 message hooks
      }
    }
  }

  win[REMOTE_DESKTOP_IME_HOOKED_MESSAGES] = hookedMessages;
  win[REMOTE_DESKTOP_IME_SUPPRESSED] = false;

  const resetGrab = () => {
    const wasActive = hasRemoteDesktopKeyboardGrab(win);
    win[REMOTE_DESKTOP_KEYBOARD_GRAB] = false;
    setLocalImeSuppressed(win, false);
    try {
      if (!win.isDestroyed?.() && wc && !wc.isDestroyed?.()) {
        wc.setIgnoreMenuShortcuts?.(false);
        if (wasActive) {
          wc.send?.("netcatty:remote-desktop:keyboard-grab-changed", { active: false });
        }
      }
    } catch {
      // Ignore teardown races
    }
  };

  const onDidStartNavigation = (_event, _url, isInPlace, isMainFrame) => {
    if (isMainFrame === false || isInPlace === true) return;
    resetGrab();
  };

  const onBeforeInputEvent = () => {
    if (!hasRemoteDesktopKeyboardGrab(win)) return;
    try {
      wc.setIgnoreMenuShortcuts?.(true);
    } catch {
      // ignore
    }
  };

  win.on?.("blur", resetGrab);
  win.on?.("hide", resetGrab);
  win.on?.("minimize", resetGrab);
  wc.on?.("render-process-gone", resetGrab);
  wc.on?.("did-start-navigation", onDidStartNavigation);
  if (typeof wc.prependListener === "function") {
    wc.prependListener("before-input-event", onBeforeInputEvent);
  } else {
    wc.on?.("before-input-event", onBeforeInputEvent);
  }

  let detached = false;
  const detach = () => {
    if (detached) return;
    detached = true;
    win[REMOTE_DESKTOP_KEYBOARD_GRAB] = false;
    setLocalImeSuppressed(win, false);
    if (!win.isDestroyed?.() && typeof win.unhookWindowMessage === "function") {
      for (const message of hookedMessages) {
        try {
          win.unhookWindowMessage(message);
        } catch {
          // ignore
        }
      }
    }
    hookedMessages.length = 0;
    delete win[REMOTE_DESKTOP_IME_HOOKED_MESSAGES];
    delete win[REMOTE_DESKTOP_IME_SUPPRESSED];
    delete win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH];
    try { win.removeListener?.("blur", resetGrab); } catch { /* ignore */ }
    try { win.removeListener?.("hide", resetGrab); } catch { /* ignore */ }
    try { win.removeListener?.("minimize", resetGrab); } catch { /* ignore */ }
    try { wc.removeListener?.("render-process-gone", resetGrab); } catch { /* ignore */ }
    try { wc.removeListener?.("did-start-navigation", onDidStartNavigation); } catch { /* ignore */ }
    try { wc.removeListener?.("before-input-event", onBeforeInputEvent); } catch { /* ignore */ }
  };

  win.once?.("closed", detach);
  win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH] = detach;
  return detach;
}

module.exports = {
  WINDOWS_IME_MESSAGES,
  WM_IME_COMPOSITION,
  WM_IME_NOTIFY,
  WM_IME_SETCONTEXT,
  WM_IME_STARTCOMPOSITION,
  WM_INPUTLANGCHANGEREQUEST,
  attachRemoteDesktopKeyboardGrab,
  hasRemoteDesktopKeyboardGrab,
  isRemoteDesktopImeSuppressed,
  setRemoteDesktopKeyboardGrabForWindow,
};
