const { execFileSync } = require("node:child_process");
const assert = require("node:assert/strict");
const delay = (ms) => new Promise((r) => setTimeout(r, ms));
module.exports = async (main, until, pid, attach) => {
  const spec = JSON.parse(process.env.NETCATTY_SFTP_SIDEBAR_SPEC),
    host = {
      id: "ssh-last",
      label: "Sidebar SSH",
      hostname: "127.0.0.1",
      port: spec.port,
      protocol: "ssh",
      username: "nctclone",
      password: spec.password,
      authMethod: "password",
      tags: [],
      autoOpenSftpPanel: true,
    };
  const exec = (...a) => execFileSync(...a, { encoding: "utf8" }).trim();
  const server = () =>
    exec("docker", [
      "exec",
      spec.container,
      "sh",
      "-c",
      "ps -C sftp-server -o pid= || true",
    ])
      .split(/\s+/)
      .filter(Boolean);
  await until("main Vault", () =>
    main("!!document.querySelector('[data-tab-id=vault]')"),
  );
  for (const [k, v] of [
    [
      "netcatty_hosts_v1",
      spec.hosts ??
        (spec.mode === "external-cross-source"
          ? [
              host,
              {
                ...host,
                id: "second-host",
                label: "Second SSH",
                port: spec.otherPort,
              },
            ]
          : [host]),
    ],
    ["netcatty_locale_v1", "en"],
    ...(spec.keyConflict ? [["netcatty_custom_key_bindings_v1", {
      version: 1, origin: "settings", bindings: spec.keyConflict.bindings,
    }]] : spec.filterRebound ? [["netcatty_custom_key_bindings_v1", {
      version: 1, origin: "settings", bindings: {"search-terminal": {pc: "Ctrl + G"}},
    }]] : []),
  ])
    await main(
      "localStorage.setItem(" +
        JSON.stringify(k) +
        "," +
        JSON.stringify(JSON.stringify(v)) +
        ")",
    );
  if (spec.keyConflict)
    await main("localStorage.setItem('netcatty_hotkey_scheme_v1'," + JSON.stringify(spec.keyConflict.scheme) + ")");
  if (spec.mode === "idle")
    await main(
      "localStorage.setItem('netcatty_sftp_follow_terminal_cwd_v1','false')",
    );
  if (spec.mode === "transfer")
    await main(
      'localStorage.setItem("netcatty_sftp_default_download_dir_v1",' +
        JSON.stringify(spec.out) +
        ")",
    );
  if (
    [
      "external",
      "external-off",
      "external-opens",
      "external-same-save",
      "external-cross-source",
      "external-publish-failure",
      "external-save-permission",
      "external-save-target-change",
      "external-failure",
      "external-close-pending",
    ].includes(spec.mode)
  ) {
    const associations = {
      txt: {
        openerType: "system-app",
        systemApp: {
          name: "Test editor",
          path: require("node:path").join(spec.out, "external-editor"),
        },
      },
    };
    await main(
      'localStorage.setItem("netcatty_sftp_file_associations_v1",' +
        JSON.stringify(JSON.stringify(associations)) +
        '); localStorage.setItem("netcatty_sftp_auto_sync_v1",' +
        JSON.stringify(spec.mode === "external-off" ? "false" : "true") +
        ")",
    );
  }
  if (spec.history)
    await main("localStorage.setItem('netcatty_sftp_transfer_center_v1'," + JSON.stringify(JSON.stringify(spec.history)) + ")");
  const transferRetry = spec.mode === "terminal-tools" && process.env.NETCATTY_TOOLS_TRANSFER_RETRY === "1";
  if (transferRetry) await main("localStorage.setItem('netcatty_sftp_double_click_behavior_v1', 'transfer')");
  await main("location.reload(); true");
  const card =
    "document.querySelector('[data-host-id=" +
    (spec.hosts?.[0].id ?? "ssh-last") +
    "]')";
  await until("saved host in Vault", () => main("!!(" + card + ")"));
  const xid = exec("xdotool", [
    "search",
    "--all",
    "--onlyvisible",
    "--pid",
    String(pid),
    "--name",
    "Vaults",
  ]).split(/\s+/)[0];
  const xdo = (...a) =>
    exec("xdotool", [
      "windowraise",
      xid,
      "windowfocus",
      "--sync",
      xid,
      ...a.map(String),
    ]);
  const text = (selector, label) =>
    "[...document.querySelectorAll(" +
    JSON.stringify(selector) +
    ")].find(n=>n.innerText.trim()===" +
    JSON.stringify(label) +
    " && n.getBoundingClientRect().width)";
  async function press(element, button = 1) {
    const xy = await until("actionable " + element, () =>
      main(
        "(()=>{const n=(" +
          element +
          ");if(!n)return;const r=n.getBoundingClientRect();return r.width && r.height && [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()",
      ),
    );
    xdo("mousemove", "--window", xid, ...xy, "click", button);
  }
  const pane = () => main("document.body.innerText");
  if (spec.mode === "terminal-tools" && process.env.NETCATTY_SFTP_FILE_CLIPBOARD)
    return require("./sftp-file-clipboard-reference.cjs")({spec, main, until, press, text, xdo, xid, exec, pane});
  if (transferRetry) return require("./sftp-retry-release-reference.cjs")({spec, main, until, press, text, xdo, xid, exec, pane, attach});
  if (spec.mode === "terminal-tools" && process.env.NETCATTY_TOOLS_PEER === "1")
    return require("./terminal-peer-tools-reference.cjs")({spec, main, until, press, text, xdo, xid, delay, attach});
  if (spec.mode === "terminal-tools")
    return require("./terminal-tools-reference.cjs")({spec, main, until, press, text, xdo, xid, delay});
  if (spec.mode === "credential-dismiss")
    return require("./sftp-credential-dismiss-reference.cjs")({ spec, main, until, pane, press, text, xdo, xid, server, card, delay });
  if (spec.mode === "filter")
    return require("./sftp-filter-reference.cjs")({spec, main, until, pane, press, text, xdo, xid, exec, server, card, delay});
  if (spec.mode === "editor-endpoint")
    return require("./sftp-editor-endpoint-reference.cjs")({
      spec,
      main,
      until,
      pane,
      press,
      text,
      xdo,
      xid,
      exec,
      delay,
    });
  try {
    const section =
      "document.querySelector('[data-section=terminal-side-panel]')";
    const browse =
      "document.querySelector('[data-section=terminal-sftp-panel]')";
    await press("document.querySelector('[data-tab-id=vault]')");
    const externalCases = [
      "external-opens",
      "external-same-save",
      "external-cross-source",
      "external-publish-failure",
      "external-save-permission",
      "external-save-target-change",
      "external-failure",
      "external-close-pending",
    ].includes(spec.mode);
    const runExternal = (fileRows, closeOwner) =>
      require("./sftp-external-opens-reference.cjs")({
        spec,
        main,
        until,
        exec,
        press,
        text,
        pane,
        delay,
        fileRows,
        otherOwner: async () => {
          await press("document.querySelector('[data-tab-id=vault]')");
          const card = "document.querySelector('[data-host-id=second-host]')";
          const xy = await until("second saved host card", () =>
            main(
              "(()=>{const b=(" +
                card +
                ")?.getBoundingClientRect();return b?.width&&[Math.floor(b.x+b.width/2),Math.floor(b.y+b.height/2)]})()",
            ),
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
            "75",
            "1",
          );
          await until("second distinct SSH tab", () =>
            main(
              "Array.from(document.querySelectorAll('[data-tab-type=session]')).some(e=>e.innerText.includes('Second SSH'))",
            ),
          );
          await until(
            "other remote listing or host key",
            async () =>
              (await pane()).includes("Add and continue") ||
              server().length >= 2,
          );
          if ((await pane()).includes("Add and continue"))
            await press(text("button", "Add and continue"));
          await until("second SFTP worker", () => server().length >= 2);
          await until("other remote file", () =>
            main("(" + browse + ')?.innerText.includes("opens-probe.txt")'),
          );
        },
        closeOwner: async () => {
          if (spec.mode === "external-cross-source")
            await press(text("[data-tab-id]", "Second SSH"), 2);
          await closeOwner();
        },
      });
    if (externalCases && spec.surface === "dual") {
      await press(card, 3);
      await press(text("[role=menuitem]", "Open SFTP"));
      await until("standalone SFTP connection or host key", async () =>
        /last-proof\.txt|Add and continue/.test(await pane()),
      );
      if ((await pane()).includes("Add and continue"))
        await press(text("button", "Add and continue"));
      await until("real file listing on an independent SFTP tab", async () =>
        (await pane()).includes("last-proof.txt"),
      );
      return runExternal("span", () =>
        press(
          "document.querySelector('[data-tab-type=sftp][aria-label=\"Sidebar SSH\"]')",
          2,
        ),
      );
    }
    const xy = await main(
      "(()=>{let b=(" +
        card +
        ").getBoundingClientRect();return [b.x+b.width/2,b.y+b.height/2]})()",
    );
    xdo(
      "mousemove",
      "--window",
      xid,
      ...xy.map(Math.floor),
      "click",
      "--repeat",
      "2",
      "--delay",
      "75",
      "1",
    );
    await until("actual SSH terminal", () =>
      main("!!document.querySelector('.xterm-helper-textarea')"),
    );
    await until(
      "session auto-opened SFTP or hostkey",
      async () =>
        (await main("!!(" + browse + ")")) ||
        (await pane()).includes("Add and continue"),
    );
    if ((await pane()).includes("Add and continue"))
      await press(text("button", "Add and continue"));
    if (spec.mode === "pending") {
      const pid = await until(
        "first real SFTP handshake reached server gate",
        () =>
          exec("docker", [
            "exec",
            spec.container,
            "sh",
            "-c",
            "test ! -f /tmp/entered-side || cat /tmp/entered-side",
          ]),
      );
      await press(section + '.querySelector("button:has(.lucide-x)")');
      await until("side panel dismissed during real handshake", () =>
        main("!(" + section + ")"),
      );
      exec("docker", ["exec", spec.container, "rm", "/tmp/hold-side"]);
      await until(
        "retired the pending server worker",
        () =>
          exec("docker", [
            "exec",
            spec.container,
            "sh",
            "-c",
            'test -d "/proc/$1" || echo gone',
            "sh",
            pid,
          ]) === "gone",
      );
      xdo("key", "ctrl+backslash");
      await until(
        "new SFTP channel and real listing",
        async () =>
          (await main(
            "(" + browse + ')?.innerText.includes("last-proof.txt")',
          )) && server().length === 1,
      );
      console.log("hidden pending sidebar retired its worker and reopened");
      return;
    }
    await until(
      "real sidebar listing",
      async () =>
        await main("(" + browse + ')?.innerText.includes("last-proof.txt")'),
    );
    const loaded = server();
    const inPanel = (label) =>
      "[...document.querySelectorAll('[data-section=terminal-side-panel] button')].find(n=>n.getAttribute('aria-label')===" +
      JSON.stringify(label) +
      " && n.getBoundingClientRect().width)";
    await press(inPanel("History"));
    await until(
      "History tool opened",
      async () =>
        !(await main(
          "(" + section + ')?.innerText.includes("last-proof.txt")',
        )),
    );
    assert.deepEqual(server(), loaded);
    await press(inPanel("SFTP"));
    await until(
      "returned to the original listing",
      async () =>
        await main("(" + section + ')?.innerText.includes("last-proof.txt")'),
    );
    assert.deepEqual(server(), loaded);
    console.log(
      "History and SFTP switched without releasing or redialing the real OpenSSH browse channel.",
    );
    if (externalCases)
      return runExternal("[data-section=terminal-sftp-panel] span", () =>
        press(text("[data-tab-id]", "Sidebar SSH"), 2),
      );
    if (spec.mode === "peer") {
      const source = await main(
        "document.querySelector('[data-tab-type=session]').dataset.tabId",
      );
      const tab =
        "[...document.querySelectorAll('[data-tab-type=session]')].find(e=>e.dataset.tabId===" +
        JSON.stringify(source) +
        ")";
      await press(tab, 3);
      await press(text("[role=menuitem]", "Duplicate Session"));
      await until("second tab using the same saved host", () =>
        main("document.querySelectorAll('[data-tab-type=session]').length===2"),
      );
      await until(
        "second real SSH shell connected",
        () =>
          exec("docker", [
            "exec",
            spec.container,
            "cat",
            "/tmp/remote-copy-sshd.log",
          ]).split("Starting session: shell").length >= 3,
      );
      if (!(await main("!!(" + section + ")"))) xdo("key", "ctrl+backslash");
      await until("two real browse processes", () => server().length === 2);
      await press(section + '.querySelector("button:has(.lucide-x)")');
      await until(
        "close second owner only",
        () => server().length === 1 && server()[0] === loaded[0],
      );
      await press(tab);
      await until("first owner's real file remains", () =>
        main("(" + section + ')?.innerText.includes("last-proof.txt")'),
      );
      console.log(
        "duplicate of the same saved host retained the other owner's original worker",
      );
    }
    if (spec.mode === "idle") {
      const name = text("[data-section=terminal-sftp-panel] span", "nested");
      const xy = await main(
        "(()=>{const r=(" +
          name +
          ").getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()",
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
        "68",
        "1",
      );
      await until(
        "manual navigation into real directory",
        async () =>
          await main("(" + browse + ')?.innerText.includes("inside.txt")'),
      );
      console.log(
        "before closing actual nested directory",
        await main("(" + browse + ").innerText.slice(0,500)"),
      );
      await press(section + '.querySelector("button:has(.lucide-x)")');
      await until("old browse gone", () => !server().length);
      xdo("key", "ctrl+backslash");
      await until(
        "listing reconnected",
        async () =>
          server().length &&
          (await main("(" + browse + ")?.innerText.match(/inside\.txt/)")),
      );
      await until("reconnected to the remembered nested folder", () =>
        main("(" + browse + ')?.innerText.includes("inside.txt")'),
      );
      return;
    }
    if (spec.mode === "split") {
      await press(inPanel("Split top and bottom"));
      await press(
        text("[data-radix-popper-content-wrapper] button", "History"),
      );
      const closeFilePane =
        "Array.from(document.querySelectorAll('[data-section=terminal-side-panel] button')).find(b=>b.getAttribute('aria-label')?.endsWith(': SFTP'))";
      await until("two tool panes", () =>
        main("Boolean(" + closeFilePane + ")"),
      );
      assert.deepEqual(server(), loaded);
      await press(closeFilePane);
      await until(
        "SFTP pane gone while history remains",
        async () =>
          await main(
            "Boolean(" +
              section +
              ") && !(" +
              closeFilePane +
              ") && !(" +
              section +
              ").innerText.includes('last-proof.txt')",
          ),
      );
      await until(
        "explicit pane X releases idle worker",
        () => !server().length,
      );
      await press(inPanel("SFTP"));
      await until(
        "reopened real listing",
        async () =>
          (await main(
            "(" + browse + ')?.innerText.includes("last-proof.txt")',
          )) && server().length > 0,
      );
      assert.ok(server().every((p) => !loaded.includes(p)));
      console.log(
        "explicit SFTP pane X left History open but released the original worker; toolbar reopen created new browse worker",
        loaded,
        server(),
      );
    }
    if (["external", "external-off"].includes(spec.mode)) {
      const fs = require("node:fs"),
        path = require("node:path");
      const name = text(
        "[data-section=terminal-sftp-panel] span",
        "last-proof.txt",
      );
      await press(name, 3);
      await press(text("[role=menuitem]", "Open"));
      const marker = path.join(spec.out, "local-path");
      await until(
        "configured external editor actually started",
        () => fs.existsSync(marker) && fs.statSync(marker).size > 0,
      );
      const temp = fs.readFileSync(marker, "utf8");
      assert.equal(fs.readFileSync(temp, "utf8"), "ordered\n");
      await press(section + '.querySelector("button:has(.lucide-x)")');
      await until("whole panel hidden with open external temp", () =>
        main("!(" + section + ")"),
      );
      await delay(450);
      assert.ok(loaded.every((p) => server().includes(p)));
      assert.ok(fs.existsSync(temp));
      fs.writeFileSync(path.join(spec.out, "edit-now"), "go");
      await until(
        "external application changed its temp file",
        () => fs.readFileSync(temp, "utf8") === "hidden-external-change",
      );
      if (spec.mode === "external-off") {
        await delay(1000);
        assert.equal(
          exec("docker", [
            "exec",
            spec.container,
            "cat",
            "/home/nctclone/last-proof.txt",
          ]),
          "ordered",
        );
        assert.ok(
          !exec("docker", [
            "exec",
            spec.container,
            "cat",
            "/tmp/netcatty-sftp-requests.log",
          ]).includes("flags WRITE"),
        );
        console.log(
          "disabled synchronization preserved the temp file and produced no remote write",
        );
      } else {
        await until(
          "hidden owner uploaded changed editor temp",
          () =>
            exec("docker", [
              "exec",
              spec.container,
              "cat",
              "/home/nctclone/last-proof.txt",
            ]) === "hidden-external-change",
        );
      }
      const term = "document.querySelector('.xterm-screen')";
      await press(term);
      xdo("type", "--delay", "5", "echo external-alive > /tmp/external-pty");
      xdo("key", "Return");
      await until(
        "SSH shell survived external editor and panel close",
        () =>
          exec("docker", [
            "exec",
            spec.container,
            "sh",
            "-c",
            "test ! -f /tmp/external-pty || cat /tmp/external-pty",
          ]) === "external-alive",
      );
      xdo("key", "ctrl+w");
      await until("closed source terminal tab", () =>
        main("!document.querySelector('[data-tab-type=session]')"),
      );
      await until(
        "removed hidden owner's external temp",
        () => !fs.existsSync(temp),
      );
      await until(
        "released terminal's active external edit worker",
        () => !server().length,
      );
      console.log(
        "closing the terminal removed its hidden owner's external temp and browse worker",
      );
      return;
    }
    if (spec.mode === "transfer") {
      const name = text(
        "[data-section=terminal-sftp-panel] span",
        "park-transfer.bin",
      );
      await press(name, 3);
      await press(text("[role=menuitem]", "Download"));
      const dest = require("node:path").join(spec.out, "park-transfer.bin");
      const input = (...args) => exec("xdotool", args.map(String));
      const chooser = await until("native save dialog", () => {
        const f = input("getwindowfocus");
        return (
          f !== xid && !/Vault|Only SFTP/.test(input("getwindowname", f)) && f
        );
      });
      console.log(
        "actual file chooser",
        chooser,
        input("getwindowname", chooser),
      );
      input("windowfocus", "--sync", chooser);
      await delay(1000);
      input("key", "Return");
      await delay(800);
      if (input("getwindowfocus") === chooser) input("key", "alt+s");
      const held = await until(
        "OpenSSH worker blocked on open file descriptor",
        () =>
          exec("docker", [
            "exec",
            spec.container,
            "sh",
            "-c",
            "test ! -e /tmp/stalled-transfer || cat /tmp/stalled-transfer",
          ]),
      );
      console.log("transfer is open", held, server());
      await press(section + '.querySelector("button:has(.lucide-x)")');
      await until("sidebar closed while stream is held", () =>
        main("!(" + section + ")"),
      );
      await delay(450);
      for (const pid of [...loaded, held]) assert.ok(server().includes(pid));
      exec("docker", ["exec", spec.container, "kill", "-CONT", held]);
      const hash = exec("docker", [
        "exec",
        spec.container,
        "sha256sum",
        "/home/nctclone/park-transfer.bin",
      ]).split(" ")[0];
      await until(
        "complete file arrived",
        () =>
          require("node:fs").existsSync(dest) &&
          require("node:fs").statSync(dest).size === 24 * 1024 * 1024 &&
          exec("sha256sum", [dest]).split(" ")[0] === hash,
      );
      await until("hidden idle browse worker retired after completion", () =>
        loaded.every((pid) => !server().includes(pid)),
      );
      console.log(
        "real 24 MiB download continued behind closed panel; hashes equal; original browse worker released; remaining pool workers",
        server(),
      );
      const term = "document.querySelector('.xterm-screen')";
      await press(term);
      xdo(
        "type",
        "--delay",
        "5",
        "echo alive-after-transfer > /tmp/download-pty",
      );
      xdo("key", "Return");
      await until(
        "SSH shell survived the background download",
        () =>
          exec("docker", [
            "exec",
            spec.container,
            "sh",
            "-c",
            "test ! -f /tmp/download-pty || cat /tmp/download-pty",
          ]) === "alive-after-transfer",
      );
      const pool = server();
      xdo("key", "ctrl+backslash");
      await until(
        "restored sidebar owns a new worker and remote listing",
        async () =>
          (await main(
            "(" + browse + ')?.innerText.includes("last-proof.txt")',
          )) && server().some((p) => !pool.includes(p)),
      );
      return;
    }
    if (spec.mode === "editor") {
      const name = text(
        "[data-section=terminal-sftp-panel] span",
        "last-proof.txt",
      );
      await press(name, 3);
      await press(text("[role=menuitem]", "Edit"));
      await until("editor controls", async () =>
        (await pane()).includes("Save to Remote"),
      );
      await press(
        "document.querySelector('[role=dialog] button:has(.lucide-maximize-2)')",
      );
      await until("editor promoted", () =>
        main("!!document.querySelector('[data-tab-type=editor]')"),
      );
      const editor =
        "window.monaco?.editor.getEditors().find(e=>e.getDomNode()?.getBoundingClientRect().width)";
      await until(
        "Monaco has the promoted content",
        async () => (await main(editor + "?.getValue()")) === "ordered\n",
      );
      await main(editor + ".focus()");
      xdo("key", "ctrl+a");
      xdo("type", "--clearmodifiers", "unsaved-hidden-sidebar");
      await until(
        "dirty draft in promoted Monaco",
        async () =>
          (await main(editor + "?.getValue()")) === "unsaved-hidden-sidebar",
      );
      const terminal = text("[data-tab-id]", "Sidebar SSH");
      await press(terminal);
      await until("returned to sidebar", () => main("!!(" + section + ")"));
      await press(section + '.querySelector("button:has(.lucide-x)")');
      await until("panel hidden with a promoted document", () =>
        main("!(" + section + ")"),
      );
      await delay(500);
      assert.deepEqual(server(), []);
      assert.ok(
        !(await main("!!document.querySelector('[data-tab-type=editor]')")),
      );
      const prompt = await main(
        "Array.from(document.querySelectorAll('[role=alertdialog],[role=dialog]'),n=>n.innerText)",
      );
      assert.deepEqual(prompt, []);
      assert.equal(
        exec("docker", [
          "exec",
          spec.container,
          "cat",
          "/home/nctclone/last-proof.txt",
        ]),
        "ordered",
      );
      console.log(
        "whole side panel X discarded a real unsaved promoted draft without a prompt; remote original bytes and main SSH session survived",
      );
      await press(terminal);
      xdo("key", "ctrl+backslash");
      await until(
        "reopened sidebar",
        async () =>
          (await main(
            "(" + browse + ')?.innerText.includes("last-proof.txt")',
          )) && server().length === 1,
      );
    }
    await press(section + '.querySelector("button:has(.lucide-x)")');
    await until("sidebar closed", () => main("!(" + section + ")"));
    await until("standalone sidebar worker parked", () => !server().length);
    const term = "document.querySelector('.xterm-screen')";
    await press(term);
    xdo("type", "--delay", "10", "echo side-alive > /tmp/last-sftp-check");
    xdo("key", "Return");
    await until(
      "existing SSH shell accepted input",
      () =>
        exec("docker", [
          "exec",
          spec.container,
          "sh",
          "-c",
          "test ! -e /tmp/last-sftp-check || cat /tmp/last-sftp-check",
        ]) === "side-alive",
    );
    xdo("key", "ctrl+backslash");
    await until(
      "reopened sidebar",
      async () =>
        (await main(
          "(" + browse + ')?.innerText.includes("last-proof.txt")',
        )) && server().length === 1,
    );
    console.log(
      "sidebar close preserved its SSH shell; reopen created a new SFTP channel",
      server(),
    );
  } catch (error) {
    console.log(
      "Sidebar fixture failed",
      spec.mode,
      (await pane()).slice(-900),
      server(),
    );
    throw error;
  }
};
