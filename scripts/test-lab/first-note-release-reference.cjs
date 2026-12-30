// Run the full release renderer with a private profile for each initial vault state.
const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

module.exports = async ({child, main, until, launch, tmp, mode, sidebar}) => {
  assert(["missing", "empty"].includes(mode));
  const body = (sidebar ? "Sidebar " : "Vault ") + mode + " first saved note";
  const query = selector => "document.querySelector(" + JSON.stringify(selector) + ")";
  const visible = selector => "[...document.querySelectorAll(" + JSON.stringify(selector) +
    ")].find(n=>n.getBoundingClientRect().width && n.getBoundingClientRect().x>=0)";
  const textarea = visible("textarea");
  const modeTrigger = visible("[data-note-mode-dropdown-trigger]");
  const saved = () => main("JSON.parse(localStorage.getItem('netcatty_notes_v1'))");
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8"}).trim();

  async function click(element, count = 1) {
    const point = await until("visible " + element, () => main(
      "(() => {const r=(" + element + ")?.getBoundingClientRect(); return r?.width && r.height && " +
      "[Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()"
    ));
    const xid = xdo("search", "--all", "--onlyvisible", "--pid", child.pid, "--name", ".+").split(/\s+/)[0];
    xdo("windowraise", xid, "windowfocus", "--sync", xid, "mousemove", "--window", xid, ...point,
      "click", "--repeat", count, "--delay", "65", "1");
  }

  async function restart() {
    const previousPid = child.pid;
    await main("window.netcatty.quitApp();true").catch(() => {});
    await until("Electron exited", () => child.exitCode !== null || child.signalCode !== null);
    ({child, main} = await launch());
    assert.notEqual(previousPid, child.pid);
    await until("cold-start Vault mounted", () => main("!!document.querySelector('[data-tab-id=vault]')"));
    console.log("Actual process restart", previousPid, "→", child.pid);
  }

  await until("initial Vault", () => main("!!document.querySelector('[data-vault-nav-item=notes]')"));
  await main("localStorage.setItem('netcatty_locale_v1','en')");
  if (sidebar) {
    const host = {id:"notes-local", label:"Notes local shell", hostname:"localhost", protocol:"local",
      localShell:"/bin/bash", tags:[]};
    await main("localStorage.setItem('netcatty_hosts_v1'," + JSON.stringify(JSON.stringify([host])) + ")");
  }
  if (mode === "missing") await main("localStorage.removeItem('netcatty_notes_v1')");
  else await main("localStorage.setItem('netcatty_notes_v1','[]')");
  await restart();
  assert.deepEqual(await saved(), mode === "missing" ? null : []);
  if (sidebar) {
    await click(query("[data-host-id=notes-local]"), 2);
    await until("local Bash displayed its first prompt", () => main("document.body.innerText.includes('~$') || /[$#]\\s*$/.test(document.querySelector('.xterm-rows')?.innerText.trim() || '')"));
    await click(visible(".xterm-screen"));
    await until("xterm owns keyboard focus", () => main("document.activeElement?.classList.contains('xterm-helper-textarea')"));
    const marker = path.join(tmp, "notes-local-shell");
    xdo("type", "--clearmodifiers", "--", "printf ready > " + marker);
    xdo("key", "Return");
    await until("real terminal received the command", () => fs.existsSync(marker) && fs.readFileSync(marker,"utf8")==="ready");
    if (!await main("!!document.querySelector('[data-section=terminal-side-panel-tabs]')")) xdo("key", "ctrl+backslash");
    await click(query('[data-section="terminal-side-panel-tabs"] [data-tab-id="notes"]'));
  } else {
    await click(query("[data-vault-nav-item=notes]"));
  }

  const add = sidebar ? query('[data-section="terminal-notes-panel"] button:has(>svg.lucide-file-text)') :
    "[...document.querySelectorAll('button')].find(n=>n.getBoundingClientRect().width && n.innerText.trim()==='New Note')";
  await until("empty notes view offers New Note", () => main("!!(" + add + ")"));
  if (sidebar) {
    assert.equal(await main("document.querySelectorAll('[data-section=terminal-notes-panel] [data-note-id]').length"), 0);
  } else {
    assert(await main("document.body.innerText.includes('No notes yet')"));
  }
  console.log("Initial persisted notes", await saved(), "empty note list and New Note action");
  await click(add);
  const created = await until("first blank note persisted", async () => {
    const notes = await saved();
    return notes?.length === 1 && notes[0];
  });
  assert.match(created.id, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i);
  assert.equal(created.content, "");
  await click(modeTrigger);
  await click(query("[data-note-mode-option=source]"));
  await click(textarea);
  await until("source editor has keyboard focus", () => main("document.activeElement===(" + textarea + ")"));
  xdo("type", "--clearmodifiers", "--delay", "12", "--", body);
  await until("typed body persisted without leaving the editor", async () => {
    const notes = await saved();
    return notes?.[0]?.id === created.id && notes[0].content === body;
  });
  console.log(sidebar ? "Sidebar" : "Vault", "saved", created.id, body);
  await restart();
  assert.deepEqual((await saved()).map(note => [note.id, note.content]), [[created.id, body]]);
  await click(query("[data-tab-id=vault]"));
  await click(query("[data-vault-nav-item=notes]"));
  await click(query('[data-note-id="' + created.id + '"]'));
  if (!await main("!!(" + textarea + ")")) {
    await click(modeTrigger);
    await click(query("[data-note-mode-option=source]"));
  }
  await until("cold-start editor recovered the typed body", () =>
    main("(" + textarea + ")?.value === " + JSON.stringify(body))
  );
  console.log("Cold-start Vault editor reopened same id and body", created.id, body);
};
