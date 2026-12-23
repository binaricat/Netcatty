import assert from "node:assert/strict";
import { test } from "node:test";

import type { Snippet } from "./models";
import { buildSftpSnippetCommand, listSftpMenuSnippets, resolveSftpSnippetValues } from "./sftpSnippetMenu.ts";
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

test("odd file names stay literal", () => {
  assert.equal(render("cat {{path}}", ["/d/it's (Live) #1"]), "cat '/d/it'\\''s (Live) #1'");
  assert.equal(render("rm {{name}}", ["/d/-rf"]), "rm ./-rf");
  assert.equal(render("cat {{name}}", ["/srv/-report.txt"], "powershell"), "cat ./-report.txt");
  assert.equal(render("type {{name}}", ["C:\\d\\-report.txt"], "cmd"), "type .\\-report.txt");
  assert.equal(render("cat {{path}}", ["/d/a\nreboot"]), "unsupportedName");
  // A name that looks like a variable must not be expanded a second time.
  assert.equal(render("cat {{path}} {{name}}", ["/d/{{dir}}"]), "cat '/d/{{dir}}' '{{dir}}'");
});

test("names that can start a command are refused", () => {
  const shells = ["posix", "fish", "unix-portable", "powershell", "cmd"] as const;
  for (const shell of shells) {
    for (const name of ["$(reboot)", "`reboot`", "a; reboot", "a&b", "a|b", "a<b", "a>b", "a!b"]) {
      assert.equal(render("cat {{name}}", ["/d/" + name], shell), "unsupportedName", `${shell}: ${name}`);
    }
  }
  // Text that is already quoted can still be evaluated here.
  assert.equal(render("[[ {{name}} -eq 0 ]]", ["/d/a[$(reboot)0]"]), "unsupportedName");
  assert.equal(render("echo \"$(case x in x) echo '\"{{name}}\"';; esac)\"", ["/d/$(reboot)"]), "unsupportedName");
  // Only the values that the script uses matter.
  assert.equal(render("cd {{dir}}", ["/d/R&D.zip"]), "cd /d");
});

test("names with parentheses need a plain script", () => {
  const song = ["/d/Song (Live).mp3"];
  assert.equal(render("cat {{name}} | wc -l", song), "cat 'Song (Live).mp3' | wc -l");
  assert.equal(render('echo "x"; cat {{name}}', song), "unsupportedName");
  assert.equal(render('echo "x"; cat {{name}}', ["/d/a (1).txt"]), "echo \"x\"; cat 'a (1).txt'");
  assert.equal(
    render('echo "x" & cd {{dir}}', ["C:\\Program Files (x86)\\a.txt"], "cmd"),
    'echo "x" & cd "C:\\Program Files (x86)"',
  );
  const result = resolveSftpSnippetValues("echo {{msg}} {{name}}", target(...song), "posix");
  assert.ok(result.ok);
  assert.equal(buildSftpSnippetCommand("echo {{msg}} {{name}}", { ...result.values, msg: "'a'" }, "posix"), null);
  assert.equal(
    buildSftpSnippetCommand("echo {{msg}} {{name}}", { ...result.values, msg: "a" }, "posix"),
    "echo a 'Song (Live).mp3'",
  );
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

test("quotes in comments do not hide a quoted placeholder", () => {
  const refused: Array<[string, Parameters<typeof render>[2]]> = [
    ["# don't change the file\necho '{{name}}'", "posix"],
    ["ls # don't\necho '{{name}}'", "posix"],
    ["ls \\\n# don't\necho '{{name}}'", "posix"],
    ["echo $(ls # don't\necho '{{name}}')", "posix"],
    ["# don't change the file\necho '{{name}}'", "unix-portable"],
    ["# don't change the file\necho '{{name}}'", "fish"],
    ["# don't change the file\necho '{{name}}'", "powershell"],
    ["<# don't #>\necho '{{name}}'", "powershell"],
    ["<# {{name}} #>", "powershell"],
    ["echo a=#\"\n{{name}}\"", "powershell"],
    ["$a = @'\ndon't\n'@\necho '{{name}}'", "powershell"],
    ['rem 5" disk\necho "{{name}}"', "cmd"],
    // zsh reads this as an open quote, because it has no comments at the prompt.
    ["# don't change the file\necho {{name}}", "posix"],
  ];
  for (const [command, shell] of refused) {
    assert.equal(render(command, ["/d/$(reboot)"], shell), "quotedPlaceholder", `${shell}: ${command}`);
  }

  assert.equal(render("# show the file\ncat {{name}}", ["/d/a b"]), "# show the file\ncat 'a b'");
  assert.equal(render("echo a#b '#' $# {{name}}", ["/d/a"]), "echo a#b '#' $# a");
  assert.equal(render("# don't\ncat {{name}}", ["/d/a b"], "fish"), "# don't\ncat 'a b'");
  assert.equal(render("# don't\ncat {{name}}", ["/d/a b"], "powershell"), "# don't\ncat 'a b'");
});

test("other variables are left for the prompt", () => {
  assert.deepEqual(render("tar czf {{archive}} {{name}}", ["/d/a"]), ["archive"]);
  assert.equal(render("uptime", ["/d/a"]), "uptime");
});

test("entered text must not change the quoting around a file name", () => {
  const build = (command: string, entered: Record<string, string>, shell: Parameters<typeof render>[2] = "posix") => {
    const result = resolveSftpSnippetValues(command, target("/d/a b"), shell);
    assert.ok(result.ok);
    return buildSftpSnippetCommand(command, { ...entered, ...result.values }, shell);
  };
  for (const msg of ["don't", 'say "', "`", "a\\", "$(( ", "cat <<EOF", "# don't"]) {
    assert.equal(build("echo {{msg}}{{name}}", { msg }), null, msg);
  }
  assert.equal(build("echo {{msg:don't}} {{name}}", { msg: "" }), null);
  assert.equal(build("echo {{msg}} {{name}}", { msg: "don't" }, "powershell"), null);
  assert.equal(build("echo {{msg}} {{name}}", { msg: '5"' }, "cmd"), null);

  assert.equal(build("echo {{msg}} {{name}}", { msg: "'my file'" }), "echo 'my file' 'a b'");
  assert.equal(build("echo {{msg:hi}} {{name}}", { msg: "" }), "echo hi 'a b'");
  // Text after the last file name cannot change the quoting before it.
  assert.equal(build("ls {{name}} # {{msg}}", { msg: "don't" }), "ls 'a b' # don't");
  assert.equal(build("echo {{msg}}", { msg: "don't" }), "echo don't");
});

test("uses Windows quoting for Windows shells", () => {
  assert.equal(render("cd {{dir}}; ls {{name}}", ["/C:/my dir/it's"], "powershell"), "cd 'C:\\my dir'; ls 'it''s'");
  assert.equal(render("cd {{dir}}", ["C:\\file"], "cmd"), "cd C:\\");
  assert.equal(render("type {{path}}", ["C:\\%PATH%"], "cmd"), "unsupportedName");
});
