/** Restoring from the tray may show a window without focusing it. */
function attachWindowBackgroundThrottling(win, startHidden = false) {
  let lastThrottled;
  const setThrottled = (value) => {
    if (value === lastThrottled || win.isDestroyed() || win.webContents?.isDestroyed?.()) return;
    win.webContents?.setBackgroundThrottling?.(value);
    lastThrottled = value;
  };
  const throttle = () => setThrottled(true);
  const sync = () => setThrottled(win.isFocused?.() === false || win.isMinimized?.() === true);

  if (startHidden) throttle();
  win.on("blur", throttle);
  win.on("hide", throttle);
  win.on("minimize", throttle);
  win.on("show", sync);
  win.on("restore", sync);
  win.on("focus", sync);
  return sync;
}

module.exports = { attachWindowBackgroundThrottling };
