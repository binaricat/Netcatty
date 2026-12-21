"use strict";

const REMOTE_DESKTOP_KEYBOARD_GRAB = Symbol("netcattyRemoteDesktopKeyboardGrab");
const REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH = Symbol("netcattyRemoteDesktopKeyboardGrabDetach");

function hasRemoteDesktopKeyboardGrab(win) {
  return win?.[REMOTE_DESKTOP_KEYBOARD_GRAB] === "remote";
}

function setRemoteDesktopKeyboardGrabForWindow(win, active) {
  if (!win || win.isDestroyed?.() || !win.webContents || win.webContents.isDestroyed?.()) {
    return false;
  }
  const enabled = active === true;
  if (enabled && (win.isMinimized?.() || win.isVisible?.() === false)) return false;
  try {
    win.webContents.setIgnoreMenuShortcuts(enabled);
    win[REMOTE_DESKTOP_KEYBOARD_GRAB] = enabled ? "remote" : "local";
    return true;
  } catch {
    win[REMOTE_DESKTOP_KEYBOARD_GRAB] = "local";
    return false;
  }
}

/** Notify the renderer of a complete release even when blur precedes minimize or hide. */
function attachRemoteDesktopKeyboardGrab(win) {
  if (!win || win.isDestroyed?.() || !win.webContents) {
    return () => {};
  }
  if (typeof win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH] === "function") {
    return win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH];
  }

  const wc = win.webContents;

  const resetGrab = (reason) => {
    const state = win[REMOTE_DESKTOP_KEYBOARD_GRAB];
    const isBlur = reason === "blur";
    if (!state || state === "local" || (state === "suspended" && isBlur)) return;
    win[REMOTE_DESKTOP_KEYBOARD_GRAB] = isBlur ? "suspended" : "local";
    if (win.isDestroyed?.() || wc.isDestroyed?.()) return;
    try {
      wc.setIgnoreMenuShortcuts(false);
      wc.send("netcatty:remote-desktop:keyboard-grab-changed", { active: false, reason });
    } catch {
      // The window may already be destroyed when the renderer exits.
    }
  };

  const onBlur = () => resetGrab("blur");
  const onHide = () => resetGrab("hide");
  const onMinimize = () => resetGrab("minimize");
  const onRenderProcessGone = () => resetGrab("render-process-gone");

  const onDidStartNavigation = (_event, _url, isInPlace, isMainFrame) => {
    if (isMainFrame === false || isInPlace === true) return;
    resetGrab("navigation");
  };

  const onBeforeInputEvent = () => {
    if (!hasRemoteDesktopKeyboardGrab(win)) return;
    try {
      wc.setIgnoreMenuShortcuts?.(true);
    } catch {
      // ignore
    }
  };

  win.on?.("blur", onBlur);
  win.on?.("hide", onHide);
  win.on?.("minimize", onMinimize);
  wc.on?.("render-process-gone", onRenderProcessGone);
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
    if (hasRemoteDesktopKeyboardGrab(win)) setRemoteDesktopKeyboardGrabForWindow(win, false);
    delete win[REMOTE_DESKTOP_KEYBOARD_GRAB];
    delete win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH];
    win.removeListener?.("closed", detach);
    try { win.removeListener?.("blur", onBlur); } catch { /* ignore */ }
    try { win.removeListener?.("hide", onHide); } catch { /* ignore */ }
    try { win.removeListener?.("minimize", onMinimize); } catch { /* ignore */ }
    try { wc.removeListener?.("render-process-gone", onRenderProcessGone); } catch { /* ignore */ }
    try { wc.removeListener?.("did-start-navigation", onDidStartNavigation); } catch { /* ignore */ }
    try { wc.removeListener?.("before-input-event", onBeforeInputEvent); } catch { /* ignore */ }
  };

  win.once?.("closed", detach);
  win[REMOTE_DESKTOP_KEYBOARD_GRAB_DETACH] = detach;
  return detach;
}

module.exports = {
  attachRemoteDesktopKeyboardGrab,
  hasRemoteDesktopKeyboardGrab,
  setRemoteDesktopKeyboardGrabForWindow,
};
