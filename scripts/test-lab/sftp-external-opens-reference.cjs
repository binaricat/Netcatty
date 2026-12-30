const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
module.exports = async function runExternalCase({
  spec,
  main,
  until,
  exec,
  press,
  text,
  pane,
  fileRows,
  closeOwner,
  otherOwner,
}) {
  if (spec.mode === "external-close-pending") {
    const name = text(fileRows, "pending-open.txt");
    await press(name, 3);
    await press(text("[role=menuitem]", "Open"));
    const held = await until("first external temp stream reached server", () =>
      exec("docker", [
        "exec",
        spec.container,
        "sh",
        "-c",
        "test ! -f /tmp/stalled-transfer || cat /tmp/stalled-transfer",
      ]),
    );
    assert.equal(
      fs.readdirSync(spec.out).filter((f) => /^started-/.test(f)).length,
      0,
    );
    await closeOwner();
    await until("source terminal closed before external launch", () =>
      main("!document.querySelector('[data-tab-type=session]')"),
    );
    exec("docker", [
      "exec",
      spec.container,
      "sh",
      "-c",
      'kill -CONT "$1" 2>/dev/null || true',
      "sh",
      held,
    ]);
    const receipts = () =>
      fs
        .readdirSync(spec.out)
        .filter((f) => /^started-/.test(f))
        .map((f) =>
          JSON.parse(
            fs.readFileSync(require("node:path").join(spec.out, f), "utf8"),
          ),
        );
    const launched = await until(
      "release finished opening the file after its source tab closed",
      () => receipts()[0],
    );
    assert.equal(fs.statSync(launched.path).size, 12 * 1024 * 1024);
    console.log(
      "closing the source during a 12 MiB external open still launched the release application with the entire file",
    );
    return;
  }
  if (
    [
      "external-opens",
      "external-failure",
      "external-same-save",
      "external-cross-source",
      "external-publish-failure",
      "external-save-permission",
      "external-save-target-change",
    ].includes(spec.mode)
  ) {
    const remote = (file) =>
      exec("docker", [
        "exec",
        spec.container,
        "sh",
        "-c",
        'test ! -f "$1" || cat "$1"',
        "sh",
        file,
      ]);
    const reads = () =>
      fs
        .readdirSync(spec.out)
        .filter((f) => /^started-\d+\.json$/.test(f))
        .sort(
          (a, b) =>
            fs.statSync(path.join(spec.out, a)).mtimeMs -
            fs.statSync(path.join(spec.out, b)).mtimeMs,
        )
        .map((f) =>
          JSON.parse(fs.readFileSync(path.join(spec.out, f), "utf8")),
        );
    const opened = (n) =>
      until(
        n + " external application receipts",
        () => reads().length === n && reads(),
      );
    async function open(name) {
      await press(text(fileRows, name), 3);
      const row = text("[role=menuitem]", "Open");
      const bounds = await until("visible external Open menu row", () =>
        main(`(() => {
          const item = (${row});
          if (!item) return null;
          const { width, height } = item.getBoundingClientRect();
          return [width, height];
        })()`),
      );
      assert.equal(bounds[1], 32);
      console.log(`Open menu row ${bounds[0]}×${bounds[1]} px`);
      await press(row);
    }
    async function writeFrom(record, newText, file) {
      fs.writeFileSync(path.join(spec.out, "write-" + record.pid), newText);
      await until(
        "external application uploaded " + newText,
        () => remote("/home/nctclone/" + file) === newText,
      );
    }
    if (spec.mode === "external-opens" && process.env.NETCATTY_SFTP_TEMP_NAME) {
      const source = "report:notes?.txt";
      await open(source);
      const [record] = await opened(1);
      assert.equal(record.bytes, "ordered\n");
      assert.ok(path.basename(record.path).endsWith("report_notes_.txt"), record.path);
      await writeFrom(record, "edited portable copy", source);
      console.log("External editor received a portable filename and saved to the original remote file.");
      return;
    }
    let users;
    await open("opens-probe.txt");
    const expectDestinationChange = [
      "external-cross-source",
      "external-save-target-change",
    ].includes(spec.mode);
    if (expectDestinationChange) {
      await main(`window.externalOpenFeedback = new Set(); window.externalSaveObserver = new MutationObserver(() => {
        for (const line of document.body.innerText.split(String.fromCharCode(10))) if (/Failed to sync file:|File synced to remote:/i.test(line)) window.externalOpenFeedback.add(line);
      }); window.externalSaveObserver.observe(document.body, {subtree:true,childList:true,characterData:true}); true`);
    }
    if (
      [
        "external-publish-failure",
        "external-save-permission",
        "external-save-target-change",
      ].includes(spec.mode)
    ) {
      users = await opened(1);
      require("node:child_process").execFileSync(
        "python3",
        [
          path.join(__dirname, "sftp-external-publish-failure.py"),
          spec.out,
          spec.container,
        ],
        { stdio: "inherit" },
      );
    } else if (
      ["external-same-save", "external-cross-source"].includes(spec.mode)
    ) {
      await opened(1);
      if (spec.mode === "external-cross-source") await otherOwner();
      await open("opens-probe.txt");
      users = await opened(2);
      require("node:child_process").execFileSync(
        "python3",
        [
          path.join(__dirname, "sftp-external-same-save.py"),
          spec.out,
          spec.container,
        ],
        { stdio: "inherit" },
      );
    } else if (spec.mode === "external-opens") {
      const held = await until("real SFTP read held", () =>
        remote("/tmp/stalled-transfer"),
      );
      try {
        assert.equal(reads().length, 0);
        await open("opens-probe.txt");
      } finally {
        exec("docker", ["exec", spec.container, "kill", "-CONT", held]);
      }
      users = await opened(2);
      assert.ok(users.every((r) => r.bytes === "one\n"));
      await open("other-open.txt");
      users = await opened(3);
      assert.equal(users[2].bytes, "other\n");
      await writeFrom(users[2], "independent", "other-open.txt");
      await writeFrom(users[0], "first-written", "opens-probe.txt");
      await writeFrom(users[1], "second-written", "opens-probe.txt");
    } else {
      const [first] = await opened(1);
      const files = () =>
        fs
          .readdirSync(path.dirname(first.path))
          .filter((f) => f.endsWith("opens-probe.txt"))
          .sort();
      const before = files();
      const opener = path.join(spec.out, "external-editor");
      fs.renameSync(opener, opener + ".held");
      await open("opens-probe.txt");
      await until("failed external app feedback", async () =>
        /ENOENT|No such file|Failed to (open|launch)|does not exist/i.test(
          await pane(),
        ),
      );
      assert.equal(reads().length, 1);
      assert.equal(fs.readFileSync(first.path, "utf8"), "one\n");
      assert.deepEqual(files(), before);
      await writeFrom(first, "original-after-failure", "opens-probe.txt");
      fs.renameSync(opener + ".held", opener);
      await open("opens-probe.txt");
      users = await opened(2);
      assert.equal(users[1].bytes, "original-after-failure");
      await writeFrom(users[1], "recovered-write", "opens-probe.txt");
    }
    if (expectDestinationChange) {
      const failure = await until(
        "release reports the losing external write",
        async () =>
          (await main("[...window.externalOpenFeedback]")).find((line) =>
            /Failed to sync file:.*changed/i.test(line),
          ),
      );
      console.log(
        "Release destination change error shown by the terminal window:",
        failure,
      );
      await main("window.externalSaveObserver.disconnect(); true");
    }
    const owned = users.map((u) => u.path);
    console.log(spec.mode, "externally opened files", owned);
    assert.equal(new Set(owned).size, owned.length);
    await closeOwner();
    await until("all owned temps removed when owner closed", () =>
      owned.every((p) => !fs.existsSync(p)),
    );
    return;
  }
};
