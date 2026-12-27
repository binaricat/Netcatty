const assert = require("node:assert/strict");

module.exports = async ({
  spec,
  main,
  until,
  pane,
  press,
  text,
  xdo,
  xid,
  exec,
  server,
  card,
  delay,
}) => {
  await press(card, 3);
  await press(text("[role=menuitem]", "Open SFTP"));
  await until(
    "initial SFTP host trust or list",
    async () =>
      (await pane()).includes("remote-marker.txt") ||
      (await pane()).includes("Add and continue"),
  );
  if ((await pane()).includes("Add and continue"))
    await press(text("button", "Add and continue"));
  const searchKey = spec.filterRebound ? "ctrl+g" : "ctrl+f";
  async function check(scope, name, marker) {
    const base = `document.querySelector(${JSON.stringify(scope)})`;
    const find = (s) => `${base}.querySelector(${JSON.stringify(s)})`;
    const chosen = (label) =>
      `[...${base}.querySelectorAll("span,button")].find(n=>n.innerText.trim()===${JSON.stringify(label)} && n.getBoundingClientRect().width)`;
    await until("remote list", () => main("!!(" + chosen(marker) + ")"));
    const field = find('input[placeholder="Filter by filename..."]');
    const value = () => main("(" + field + ")?.value ?? null");
    const focus = () => main("document.activeElement === (" + field + ")");
    const path = find("[data-section=terminal-sftp-path]"),
      pathField = find("[data-section=terminal-sftp-path] input");
    async function inputPath() {
      await delay(400);
      await until("path input open on double click", async () => {
        if (await main("!!(" + pathField + ")")) return true;
        const xy = await main(
          "(()=>{const b=(" +
            path +
            ").getBoundingClientRect();return [Math.floor(b.right-3),Math.floor(b.y+b.height/2)]})()",
        );
        xdo(
          "mousemove",
          "--window",
          xid,
          ...xy,
          "click",
          "--repeat",
          "2",
          "--delay",
          "65",
          "1",
        );
        await delay(320);
        return main("!!(" + pathField + ")");
      });
    }
    if (process.env.NETCATTY_SFTP_MODAL_KEYS === "1") {
      return require("./sftp-modal-keys-reference.cjs")({spec, name, main, until, xdo, xid, press, chosen, marker, find, delay});
    }
    if (process.env.NETCATTY_SFTP_MENU_GEOMETRY === "1") {
      return require("./sftp-menu-geometry-reference.cjs")({name, main, until, xdo, xid, press, chosen, marker, find, delay});
    }
    if (process.env.NETCATTY_HISTORY_SNIPPET_KEYS === "1") {
      if (name === "sidebar") await require("./history-shortcut-reference.cjs")({main, until, xdo, press});
      return;
    }
    if (spec.keyConflict?.bindings["sftp-rename"]) {
      return require("./sftp-rename-shortcut-reference.cjs")({
        spec, main, until, press, xdo, name, marker, chosen, find, inputPath, pathField, field, delay,
      });
    }
    if (process.env.NETCATTY_SFTP_ENTRY_DIALOGS === "1") {
      return require("./sftp-entry-defaults-reference.cjs")({
        spec, main, until, press, xdo, name, marker, chosen, find, delay,
      });
    }
    if (spec.keyConflict) {
      const quick = "document.querySelector('input[placeholder=\"Search hosts or tabs\"]')";
      async function checkChord(origin) {
        xdo("key", spec.keyConflict.chord);
        await delay(600);
        const quickOpen = await main("!!(" + quick + ")");
        const filterOpen = (await value()) !== null;
        assert.equal(quickOpen, spec.keyConflict.quick, name + " " + origin + " Quick Switch");
        assert.equal(filterOpen, spec.keyConflict.filter, name + " " + origin + " file filter");
        if (quickOpen) {
          assert(await main("document.activeElement === (" + quick + ")"));
          xdo("key", "Escape");
          await until("Quick Switch dismissed", () => main("!(" + quick + ")"));
        }
        if (filterOpen) {
          await press(field);
          xdo("key", "Escape");
          await until("filter dismissed", async () => (await value()) === null);
        }
        console.log(name, origin, {quickOpen, filterOpen});
      }
      await press(chosen(marker));
      await inputPath();
      await checkChord("path");
      if (await main("!!(" + pathField + ")")) xdo("key", "Escape");
      await press(find('[aria-label="Switch to tree view"]'));
      await checkChord("tree toolbar");
      await press(find('[aria-label="Switch to list view"]'));
      return;
    }
    await press(chosen(marker));
    xdo("key", searchKey);
    await until("filter opened and focused", focus);
    const sizes = await main(
      "(()=>{const f=(" +
        field +
        "),bar=f.closest('[data-section=terminal-sftp-filter-bar]');const close=bar.querySelector('button:last-child');const rect=n=>{const b=n.getBoundingClientRect();return [b.width,b.height]};return {bar:rect(bar),input:rect(f),close:rect(close)}})()",
    );
    assert.equal(sizes.bar[1], 32);
    assert.equal(sizes.input[1], 24);
    assert.deepEqual(sizes.close, [24, 24]);
    console.log(name, "filter layout", sizes);
    xdo("type", "--clearmodifiers", "--", "marker");
    await until("query applied", async () => (await value()) === "marker");
    await press(chosen(marker));
    xdo("key", searchKey);
    await until("search shortcut re-focused already-open query", focus);
    assert.equal(await value(), "marker");
    const selection = await main(
      "(()=>{const e=(" +
        field +
        ");return [e.selectionStart,e.selectionEnd]})()",
    );
    console.log(
      name,
      `${searchKey} from filtered result refocused query; selection`,
      selection,
    );
    const filter = find("button:has(.lucide-search)");
    async function toggle() {
      if (await main("!!(" + filter + ")")) return press(filter);
      const more = find("button:has(.lucide-ellipsis)");
      await press(more);
      await press(text("button", "Filter"));
    }
    await toggle();
    await until("query bar hidden", async () => (await value()) === null);
    assert(
      !(await main("!!(" + chosen("visible-lab") + ")")),
      "hidden filter remained applied",
    );
    await toggle();
    await until("bar refocused", focus);
    assert.equal(await value(), "marker");
    await toggle();
    await until("filter hidden before focusing the path", async () => (await value()) === null);
    await inputPath();
    const cwd = await main("(" + pathField + ").value");
    if (spec.filterRebound) {
      xdo("key", "ctrl+f");
      await delay(250);
      assert.equal(await value(), null);
      assert(await main("document.activeElement === (" + pathField + ")"));
    }
    xdo("key", searchKey);
    await until("editable path handed focus to the file filter", focus);
    assert.equal(await value(), "marker");
    xdo("key", searchKey);
    await until("search shortcut kept focus in the filter", focus);
    await until("path closed on blur", () => main("!(" + pathField + ")"));
    xdo("key", "Home", "shift+Right", "shift+Right", searchKey);
    xdo("type", "--clearmodifiers", "--", "z");
    await until("search shortcut preserved selected query text", async () => (await value()) === "zrker");
    xdo("key", "ctrl+a");
    xdo("type", "--clearmodifiers", "--", "marker");
    await until("original query restored", async () => (await value()) === "marker");
    console.log(name, "editable path handed the retained query to the focused filter");
    async function navigate(pathname, key = "Return") {
      await inputPath();
      xdo("key", "ctrl+a");
      xdo("type", "--clearmodifiers", "--", pathname);
      xdo("key", key);
      await until("path edit closed", () => main("!(" + pathField + ")"));
      await delay(600);
    }
    const cancelled = cwd + "/cancelled-filter-path-" + name;
    await navigate(cancelled, "Escape");
    xdo("key", searchKey);
    await until("search retained after cancelling the path", focus);
    assert.equal(await value(), "marker");
    assert(await main("!!(" + chosen(marker) + ")"));
    assert(!exec("docker", ["exec", spec.container, "cat", "/tmp/netcatty-sftp-requests.log"]).includes(cancelled));
    async function busyInput(word) {
      // The loading overlay covers the file pane, but keyboard focus may still enter its filter.
      await press(field);
      xdo("key", searchKey);
      await delay(150);
      for (let index = 0; !(await focus()) && index < 65; index++)
        xdo("key", "Tab");
      assert(await focus(), "keyboard reached the filter during loading");
      xdo("key", "ctrl+a");
      xdo("type", "--clearmodifiers", "--delay", "12", "--", word);
      await until(
        "typed the in-flight query",
        async () => (await value()) === word,
      );
    }
    const workers = server();
    assert(workers.length);
    exec("docker", ["exec", spec.container, "kill", "-STOP", ...workers]);
    try {
      await navigate(cwd + "/missing-proof");
      await until(
        "optimistic filter clear before directory read",
        async () => (await value()) === "",
      );
      await busyInput("during");
      await press("document.querySelector('[data-tab-id=vault]')");
      const search = "document.querySelector('input[placeholder*=hostname]')";
      await press(search);
      xdo("type", "--clearmodifiers", "--", "side-focus-proof");
    } finally {
      exec("docker", ["exec", spec.container, "kill", "-CONT", ...workers]);
    }
    await until("failed remote operation handled", async () =>
      exec("docker", [
        "exec",
        spec.container,
        "sh",
        "-c",
        "cat /tmp/netcatty-sftp-requests.log 2>/dev/null || true",
      ]).includes("missing-proof"),
    );
    await delay(350);
    assert(await main("document.activeElement?.value==='side-focus-proof'"));
    xdo("key", "ctrl+a", "BackSpace");
    await press(
      name === "dual"
        ? "document.querySelector('[data-tab-id=sftp]')"
        : "[...document.querySelectorAll('[data-tab-type=session]')].find(n=>n.textContent.includes('Filter proof'))",
    );
    await until(
      "settled failure restored original query to its owner tab",
      async () => (await value()) === "marker",
    );
    await navigate(cwd + "/visible-lab", searchKey);
    assert.equal(await value(), "");
    await until("new listing visible", () =>
      main("!!(" + chosen("remote-child.txt") + ")"),
    );
    console.log(name, "search committed the typed directory on blur; Escape left it unchanged");
    await press(field);
    xdo("type", "--clearmodifiers", "--", "child");
    await until("new filter applied", async () => (await value()) === "child");
    // An uncached successful navigation clears even a newly typed in-flight query.
    const successDir = cwd + "/success-" + name;
    exec("docker", [
      "exec",
      "-u",
      "nctclone",
      spec.container,
      "mkdir",
      "-p",
      successDir,
    ]);
    exec("docker", [
      "exec",
      "-u",
      "nctclone",
      spec.container,
      "touch",
      successDir + "/success-proof",
    ]);
    exec("docker", ["exec", spec.container, "kill", "-STOP", ...workers]);
    try {
      await navigate(successDir);
      await until(
        "optimistic filter cleared",
        async () => (await value()) === "",
      );
      await busyInput("pending-success");
    } finally {
      exec("docker", ["exec", spec.container, "kill", "-CONT", ...workers]);
    }
    await until(
      "successful directory superseded in-flight filter",
      async () =>
        (await value()) === "" &&
        (await main("!!(" + chosen("success-proof") + ")")),
    );
    await navigate(cwd + "/visible-lab");
    // A failing refresh of the current directory preserves text entered while waiting.
    const refresh = find("button:has(.lucide-refresh-cw)");
    exec("docker", [
      "exec",
      spec.container,
      "chmod",
      "000",
      cwd + "/visible-lab",
    ]);
    exec("docker", ["exec", spec.container, "kill", "-STOP", ...workers]);
    try {
      await press(refresh);
      await delay(350);
      await busyInput("child");
    } finally {
      exec("docker", ["exec", spec.container, "kill", "-CONT", ...workers]);
    }
    try {
      await until("permission error", async () =>
        /permission denied/i.test(await pane()),
      );
      assert.equal(await value(), "child");
    } finally {
      exec("docker", [
        "exec",
        spec.container,
        "chmod",
        "755",
        cwd + "/visible-lab",
      ]);
    }
    await press(refresh);
    await delay(450);
    assert.equal(await value(), "child");
    await press(field);
    xdo("key", "Escape");
    await until("Escape cleared query", async () => (await value()) === "");
    xdo("key", "Escape");
    await until(
      "Escape hid empty filter",
      async () => (await value()) === null,
    );
    await press(filter);
    await until("empty filter was opened", focus);
    await press(filter);
    await until("empty filter hid", async () => (await value()) === null);
    await press(filter);
    await until("empty filter reopened", focus);
    assert.equal(await value(), "");
    xdo("type", "--clearmodifiers", "--", "child");
    await until(
      "tree switch source query",
      async () => (await value()) === "child",
    );
    await press(find('[aria-label="Switch to tree view"]'));
    await until(
      "tree clears and hides filter",
      async () => (await value()) === null,
    );
    if (spec.filterRebound) {
      xdo("key", "ctrl+f");
      await delay(250);
      assert.equal(await value(), null);
    }
    xdo("key", searchKey);
    await until("toolbar activation kept the search shortcut with this pane", focus);
    assert.equal(await value(), "");
    xdo("key", "Escape");
    await until("empty filter closed", async () => (await value()) === null);
    console.log(name, "tree toolbar kept the shortcut in the same file pane");
    await press(find('[aria-label="Switch to list view"]'));
    await press(filter);
    await until("list opens empty filter", focus);
    assert.equal(await value(), "");
    await press(filter);
    await navigate(cwd);
    await until("original working directory listed", () =>
      main("!!(" + chosen(marker) + ")"),
    );
    await press(find('[aria-label="Switch to tree view"]'));
    const row = find(
      '[data-section="terminal-sftp-tree-row"][data-entry-name="visible-lab"]',
    );
    const chevron = row + '.querySelector("svg.lucide-chevron-right")';
    await press(chevron);
    await until("tree listed the expanded child", () =>
      main("!!(" + chosen("remote-child.txt") + ")"),
    );
    await toggle();
    await until("tree filter focused", focus);
    xdo("type", "--clearmodifiers", "--", "CHILD");
    await until(
      "tree retained the matching child and its directory",
      async () =>
        (await value()) === "CHILD" &&
        !!(await main(
          "(" +
            row +
            ") && (" +
            chosen("remote-child.txt") +
            ") && !(" +
            chosen(marker) +
            ")",
        )),
    );
    await press(chevron);
    await until("collapsed directory without name match removed", () =>
      main("!(" + row + ") && !(" + chosen("remote-child.txt") + ")"),
    );
    await press(field);
    xdo("key", "ctrl+a");
    xdo("type", "--clearmodifiers", "--", "folder");
    const parent = find(
      '[data-section="terminal-sftp-tree-row"][data-entry-name=".."]',
    );
    await until(
      "folder kind excluded; parent row remains",
      async () =>
        (await value()) === "folder" &&
        !!(await main("!(" + row + ") && !!(" + parent + ")")),
    );
    await press(field);
    xdo("key", "ctrl+a");
    xdo("type", "--clearmodifiers", "--", "nctclone");
    await until(
      "tree ignores file owner",
      async () =>
        (await value()) === "nctclone" &&
        !(await main("!!(" + chosen(marker) + ")")),
    );
    await press(find('[aria-label="Switch to list view"]'));
    await until(
      "return to list preserved the tree query",
      async () => (await value()) === "nctclone",
    );
    await press(
      find('[data-section="terminal-sftp-filter-bar"] > button'),
    );
    await until(
      "footer Close hid and cleared the filter",
      async () => (await value()) === null,
    );
    await until("list after filtered tree", () =>
      main("!!(" + chosen(marker) + ")"),
    );
    console.log(
      name,
      "expanded child retained its ancestor; collapse removed both; file owner excluded",
    );
    console.log(
      name,
      "explicit hide kept filter, show refocused, failed path preserved query, new path cleared, refresh kept, Escape cleared then hid",
    );
  }
  if (process.env.NETCATTY_SFTP_MODAL_KEYS === "1") {
    const leftSelector = "[data-section=terminal-sftp-pane][data-sftp-pane-side=left]";
    await until("isolated local marker loaded", () => main(
      `document.querySelector(${JSON.stringify(leftSelector)})?.innerText.includes('local-marker.txt')`,
    ));
    await check(leftSelector, "local", "local-marker.txt");
  }
  await check(
    "[data-section=terminal-sftp-pane][data-sftp-pane-side=right]",
    "dual",
    "remote-marker.txt",
  );
  await press("document.querySelector('[data-tab-id=vault]')");
  const xy = await main(
    "(()=>{const b=(" +
      card +
      ").getBoundingClientRect();return [Math.floor(b.x+b.width/2),Math.floor(b.y+b.height/2)]})()",
  );
  xdo(
    "mousemove",
    "--window",
    xid,
    ...xy,
    "click",
    "--repeat",
    "2",
    "--delay",
    "70",
    "1",
  );
  await delay(850);
  if ((await pane()).includes("Add and continue"))
    await press(text("button", "Add and continue"));
  try {
    await check(
      "[data-section=terminal-sftp-panel]",
      "sidebar",
      "remote-marker.txt",
    );
    if (process.env.NETCATTY_SFTP_ENTRY_DIALOGS === "1") return;
  } catch (e) {
    console.log(
      "Sidebar final DOM",
      (await pane()).slice(-1100),
      await main(
        "[...document.querySelectorAll('[data-section*=sftp]')].map(n=>[n.dataset.section,n.getBoundingClientRect().width])",
      ),
    );
    throw e;
  }
  if (spec.keyConflict || process.env.NETCATTY_SFTP_MODAL_KEYS === "1" || process.env.NETCATTY_SFTP_MENU_GEOMETRY === "1") return;
  const canvas = "[...document.querySelectorAll('.xterm-screen')].find(e=>e.getBoundingClientRect().width && e.getBoundingClientRect().x>=0 && e.getBoundingClientRect().x<innerWidth)";
  await press(canvas);
  xdo("key", searchKey);
  await until("SSH canvas opened terminal search while the sidebar remained visible", () => main(
    "!!document.querySelector('input[placeholder=\"Search...\"]') && !!document.querySelector('[data-section=terminal-sftp-panel]') && !document.querySelector('[data-section=terminal-sftp-panel] input[placeholder=\"Filter by filename...\"]')",
  ));
  console.log("Focused SSH canvas opened terminal search and left the file filter closed");
};
