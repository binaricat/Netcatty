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
  delay,
}) => {
  const file = "endpoint-proof.txt";
  const editor =
    "window.monaco?.editor.getEditors().find(e=>{const n=e.getDomNode(), r=n?.getBoundingClientRect();return r?.width && n.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})";
  async function openSource(i, surface) {
    const owner = "AB"[i],
      host = spec.hosts[i];
    await press("document.querySelector('[data-tab-id=vault]')");
    const hostCard = "document.querySelector('[data-host-id=" + host.id + "]')";
    if (surface === "dual") {
      await press(hostCard, 3);
      await press(text("[role=menuitem]", "Open SFTP"));
    } else {
      const xy = await main(
        "(()=>{const b=(" +
          hostCard +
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
        "75",
        "1",
      );
    }
    const unique = "only-" + owner;
    await until(
      "SSH trust prompt or listing for " + owner,
      async () =>
        /Add and continue/.test(await pane()) ||
        (await pane()).includes(unique),
    );
    if ((await pane()).includes("Add and continue"))
      await press(text("button", "Add and continue"));
    await until("real owner listing " + owner, async () =>
      (await pane()).includes(unique),
    );
    const row = text(
      surface === "sidebar"
        ? "[data-section=terminal-sftp-panel] span"
        : "span",
      file,
    );
    await press(row, 3);
    await press(text("[role=menuitem]", "Edit"));
    await until("editor modal", async () =>
      (await pane()).includes("Save to Remote"),
    );
    await press(
      "document.querySelector('[role=dialog] button:has(.lucide-maximize-2)')",
    );
    await until(
      "opened document " + owner,
      async () => (await main(editor + "?.getValue()")) === "ORIGINAL-" + owner,
    );
    await main(editor + ".focus()");
    xdo("key", "ctrl+a");
    xdo("type", "--clearmodifiers", "DRAFT-" + owner);
    await until(
      "dirty document " + owner,
      async () => (await main(editor + "?.getValue()")) === "DRAFT-" + owner,
    );
    if (process.env.NETCATTY_EDITOR_MEASURE_SAVE) {
      const saveBounds = await until("visible editor Save button", () =>
        main(`(() => {
          const button = (${text("button", "Save to Remote")});
          if (!button) return null;
          const { width, height } = button.getBoundingClientRect();
          return { width, height, font: getComputedStyle(button).fontSize };
        })()`),
      );
      assert.equal(saveBounds.height, 24);
      console.log("Save button", surface, saveBounds);
    }
    const id = await main(
      "document.querySelector('[data-tab-type=editor][data-state=active]')?.dataset.tabId || [...document.querySelectorAll('[data-tab-type=editor]')].at(-1).dataset.tabId",
    );
    console.log(surface, owner, "editor tab", id);
    return id;
  }
  const disk = (i) =>
    exec("docker", [
      "exec",
      spec.containers[i],
      "cat",
      "/home/nctclone/" + file,
    ]);
  try {
    const a = await openSource(0, spec.surface),
      b = await openSource(1, spec.surface === "dual" ? "sidebar" : "dual");
    assert.notEqual(a, b);
    if (process.env.NETCATTY_EDITOR_MEASURE_SAVE) {
      await press(text("button", "Save to Remote"));
    } else {
      xdo("key", "ctrl+s");
    }
    await until("saved B in B", () => disk(1) === "DRAFT-B");
    assert.equal(disk(0), "ORIGINAL-A");
    const bRequests = () =>
      exec("docker", [
        "exec",
        spec.containers[1],
        "cat",
        "/tmp/remote-copy-sshd.log",
      ])
        .split(/\n/)
        .filter((line) => line.includes("Connection from ")).length;
    const beforeB = bRequests();
    if (process.env.NETCATTY_EDITOR_CHANGED_ENDPOINT) {
      await press("document.querySelector('[data-tab-id=vault]')");
      await press("document.querySelector('[data-host-id=owner-A]')", 3);
      await press(text("[role=menuitem]", "Edit"));
      const field = `document.querySelector('[data-section=host-details-panel] input[placeholder="22"]')`;
      await until("current port input rendered", () =>
        main(
          "(" +
            field +
            ")?.value === " +
            JSON.stringify(String(spec.hosts[0].port)),
        ),
      );
      await main("(" + field + ").scrollIntoView({block:'center'}); true");
      await press(field);
      xdo("key", "ctrl+a");
      xdo("type", "--clearmodifiers", String(spec.hosts[1].port));
      await until("B port actually typed in A form", () =>
        main(
          "(" +
            field +
            ")?.value === " +
            JSON.stringify(String(spec.hosts[1].port)),
        ),
      );
      const save =
        "document.querySelector('[data-section=host-details-panel] button:has(.lucide-check)')";
      await main("(" + save + ").scrollIntoView({block:'nearest'}); true");
      await press(save);
      console.log(
        "form dismissal",
        await main(
          "!document.querySelector('[data-section=host-details-panel]')",
        ),
      );
      await until("Vault A saved under same host id with B port", () =>
        main(
          "JSON.parse(localStorage.netcatty_hosts_v1).find(h=>h.id==='owner-A').port===" +
            spec.hosts[1].port,
        ),
      );
      console.log(
        "Edited existing Vault A through real persistent host form",
        spec.hosts[0].port,
        spec.hosts[1].port,
      );
    }
    await press(
      "document.querySelector('[data-tab-id=" + JSON.stringify(a) + "]')",
    );
    await until(
      "pinned A selected",
      async () => (await main(editor + "?.getValue()")) === "DRAFT-A",
    );
    await main(editor + ".focus()");
    const c = spec.containers[0],
      pid = exec("docker", ["exec", c, "ps", "-C", "sftp-server", "-o", "pid="])
        .split(/\s+/)
        .filter(Boolean);
    const authCount = () =>
      exec("docker", ["exec", c, "cat", "/tmp/remote-copy-sshd.log"])
        .split(/\n/)
        .filter((line) => line.includes("Accepted password")).length;
    const priorAuth = authCount();
    assert.ok(pid.length);
    if (process.env.NETCATTY_SFTP_DROP === "tcp") {
      const workers = exec("docker", [
        "exec",
        c,
        "ps",
        "-u",
        "nctclone",
        "-o",
        "comm=,pid=",
      ])
        .split(/\n/)
        .map((l) => l.trim().split(/\s+/))
        .filter(([name]) =>
          ["sshd", "sshd-session", "sshd-auth"].includes(name),
        )
        .map((l) => l[1]);
      assert.ok(workers.length);
      console.log("Dropped SSH TCP", workers);
      exec("docker", ["exec", c, "kill", "-TERM", ...workers]);
    } else {
      exec("docker", ["exec", c, "kill", "-TERM", ...pid]);
    }
    if (process.env.NETCATTY_EDITOR_REFRESH) {
      const owner =
        spec.surface === "sidebar"
          ? text("[data-tab-type=session]", spec.hosts[0].label)
          : "document.querySelector('[data-tab-id=sftp]')";
      await press(owner);
      await until("SFTP owner A visible", async () =>
        (await pane()).includes("only-A"),
      );
      const group =
        spec.surface === "sidebar"
          ? "[data-section=terminal-sftp-panel]"
          : "[data-section=sftp-pane-right]";
      const refresh =
        "([...document.querySelectorAll('" +
        group +
        " button:has(.lucide-refresh-cw)')].find(n=>n.getBoundingClientRect().width)||[...document.querySelectorAll('button:has(.lucide-refresh-cw)')].filter(n=>n.getBoundingClientRect().width).at(-1))";
      await press(refresh);
      await until("same owner opened another real subsystem", () =>
        exec("docker", [
          "exec",
          c,
          "sh",
          "-c",
          "ps -C sftp-server -o pid= || true",
        ])
          .split(/\s+/)
          .some((x) => x && !pid.includes(x)),
      );
      await press(
        "document.querySelector('[data-tab-id=" + JSON.stringify(a) + "]')",
      );
      await until(
        "old document survived explicit refresh",
        async () => (await main(editor + "?.getValue()")) === "DRAFT-A",
      );
      await main(editor + ".focus()");
    }
    await delay(500);
    xdo("key", "ctrl+s");
    await until(
      "save A or surfaced channel error",
      async () =>
        disk(0) === "DRAFT-A" ||
        /sftp.*(not|clos|fail)|channel.*(clos|end|not)|write.*fail|no response|connection.*(clos|lost)|failure|unexpected end/i.test(
          await pane(),
        ),
    );
    if (disk(0) !== "DRAFT-A") {
      console.log("formal first save failed", await pane());
      assert.equal(await main(editor + "?.getValue()"), "DRAFT-A");
      assert.equal(disk(1), "DRAFT-B");
      if (process.env.NETCATTY_SFTP_DROP === "tcp") {
        await until(
          "terminal transport authentically reconnects",
          () => authCount() > priorAuth,
        );
        console.log("A reauthenticated in background", priorAuth, authCount());
        await delay(1000);
      }
      await main(editor + ".focus()");
      xdo("key", "ctrl+s");
    }
    await until(
      "A reached original remote after reconnect",
      () => disk(0) === "DRAFT-A",
    );
    assert.equal(disk(1), "DRAFT-B");
    assert.equal(bRequests(), beforeB, "old A connected to unrelated B");
    console.log(
      "correct server after reconnect",
      spec.surface,
      pid,
      exec("docker", ["exec", c, "ps", "-C", "sftp-server", "-o", "pid="]),
    );
  } catch (err) {
    console.log(
      "release current window",
      String(err),
      await pane(),
      await main(
        "JSON.parse(localStorage.netcatty_hosts_v1).map(h=>[h.id,h.port])",
      ),
    );
    throw err;
  }
};
