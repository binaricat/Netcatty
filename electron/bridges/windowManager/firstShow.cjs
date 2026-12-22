const DEFERRED_SHOW = Symbol("netcatty:deferred-show");

// A macOS background launch can show the window without a native show event.
function showDeferredWindow(win) {
  win.show();
  if (!win.isDestroyed() && win.isVisible?.()) win.emit(DEFERRED_SHOW);
}

function waitForWindowToShow(win) {
  return new Promise((resolve, reject) => {
    if (!win || win.isDestroyed?.()) {
      reject(new Error("Main window was destroyed before first show."));
      return;
    }
    if (win.isVisible?.()) {
      resolve();
      return;
    }

    const webContents = win.webContents;
    const cleanup = () => {
      win.removeListener("show", handleShow);
      win.removeListener(DEFERRED_SHOW, handleShow);
      win.removeListener("closed", handleClosed);
      webContents?.removeListener?.("render-process-gone", handleGone);
    };

    const handleShow = () => {
      cleanup();
      resolve();
    };
    const handleClosed = () => {
      cleanup();
      reject(new Error("Main window closed before first show."));
    };
    const handleGone = (_event, details) => {
      cleanup();
      reject(new Error(`Renderer process exited before first show: ${details?.reason || "unknown"}`));
    };

    win.once("show", handleShow);
    win.once(DEFERRED_SHOW, handleShow);
    win.once("closed", handleClosed);
    webContents?.once?.("render-process-gone", handleGone);
  });
}

module.exports = { DEFERRED_SHOW, showDeferredWindow, waitForWindowToShow };
