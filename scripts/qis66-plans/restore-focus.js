(() => {
  const saved = JSON.parse(localStorage.getItem("netcatty_session_restore_v1") || "null");
  const workspace = saved?.workspaces?.[0];
  const panes = [...document.querySelectorAll('[data-section="terminal-split-pane"]')];
  return panes.map(pane => {
    const { x, y, width, height } = pane.getBoundingClientRect();
    return {
      rect: [x, y, width, height],
      selected: pane.dataset.focused === "true",
      input: pane.contains(document.activeElement),
      persisted: workspace ? workspace.focusedSessionId === pane.dataset.sessionId : null,
    };
  });
})()
