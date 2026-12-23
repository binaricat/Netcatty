import assert from "node:assert/strict";
import { test } from "node:test";

import type { Snippet } from "./models";
import { listSftpMenuSnippets, resolveSftpSnippetValues } from "./sftpSnippetMenu.ts";
import { applySnippetVariables } from "./snippetVariables.ts";

const target = (...paths: string[]) => ({ path: paths[0], paths });

function render(command: string, paths: string[], shell: Parameters<typeof resolveSftpSnippetValues>[2] = "posix") {
  const result = resolveSftpSnippetValues(command, target(...paths), shell);
  if (result.ok === false) return result.reason;
  const applied = applySnippetVariables(command, result.values);
  return applied.ok === false ? applied.missing : applied.command;
}

test("only opted-in command snippets are listed, in vault order", () => {
  const snippet = (id: string, extra: Partial<Snippet>): Snippet => ({ id, label: id, command: "ls", ...extra });
  const listed = listSftpMenuSnippets([
    snippet("b", { showInSftpMenu: true, order: 2 }),
    snippet("hidden", { order: 0 }),
    snippet("automation", { showInSftpMenu: true, kind: "script" }),
    snippet("a", { showInSftpMenu: true, order: 1 }),
  ]);
  assert.deepEqual(listed.map((item) => item.id), ["a", "b"]);
});

test("fills path, name and dir for a single entry", () => {
  assert.equal(
    render("cd {{dir}} && unzip {{name}} # {{path}}", ["/srv/my app/dist.zip"]),
    "cd '/srv/my app' && unzip dist.zip # '/srv/my app/dist.zip'",
  );
  assert.equal(render("cd {{dir}}", ["/file"]), "cd /");
});

test("fills every selected entry for plural variables", () => {
  assert.equal(
    render("zip -r out.zip {{names}} && ls {{paths}}", ["/d/a b", "/d/c"]),
    "zip -r out.zip 'a b' c && ls '/d/a b' /d/c",
  );
  assert.equal(render("zip out.zip {{names}}", ["/d/a", "/e/b"]), "mixedFolders");
  assert.equal(render("ls {{paths}}", ["/d/a", "/e/b"]), "ls /d/a /e/b");
});

test("hostile file names stay literal", () => {
  assert.equal(render("cat {{path}}", ["/d/$(reboot)"]), "cat '/d/$(reboot)'");
  assert.equal(render("cat {{name}}", ["/d/a'; reboot; '"]), "cat 'a'\\''; reboot; '\\'''");
  assert.equal(render("rm {{name}}", ["/d/-rf"]), "rm ./-rf");
  assert.equal(render("cat {{path}}", ["/d/a\nreboot"]), "unsupportedName");
  // A name that looks like a variable must not be expanded a second time.
  assert.equal(render("cat {{path}} {{name}}", ["/d/{{dir}}"]), "cat '/d/{{dir}}' '{{dir}}'");
});

test("placeholders inside quotes or heredocs are refused", () => {
  for (const command of [
    'cat "{{path}}"',
    "cat '{{path}}'",
    "bash -c 'cat {{path}}'",
    "echo `cat {{path}}`",
    "cat <<EOF\n{{path}}\nEOF",
  ]) assert.equal(render(command, ["/d/a"]), "quotedPlaceholder", command);
  assert.equal(render('echo "start"\ncat {{path}}', ["/d/a"]), 'echo "start"\ncat /d/a');
});

test("other variables are left for the prompt", () => {
  assert.deepEqual(render("tar czf {{archive}} {{name}}", ["/d/a"]), ["archive"]);
  assert.equal(render("uptime", ["/d/a"]), "uptime");
});

test("uses Windows quoting for Windows shells", () => {
  assert.equal(render("cd {{dir}}; ls {{name}}", ["/C:/my dir/it's"], "powershell"), "cd 'C:\\my dir'; ls 'it''s'");
  assert.equal(render("cd {{dir}}", ["C:\\file"], "cmd"), "cd C:\\");
  assert.equal(render("type {{path}}", ["C:\\%PATH%"], "cmd"), "unsupportedName");
});
