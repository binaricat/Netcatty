// Run by verify-terminal-environment.py in the Electron source checkout.
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const {createRequire} = require("node:module");
const sourceRequire = createRequire(path.join(process.cwd(), "package.json"));
const ts = sourceRequire("typescript");
const {Client} = sourceRequire("ssh2");
const {openBoundedSshShell} = sourceRequire("./electron/bridges/boundedSshChannelOpen.cjs");

// Both helpers are private to modules with UI/main-process dependencies. Compile
// the actual declarations only, so this read-only probe can run outside Electron.
function readDeclaration(filename, name) {
  const source = fs.readFileSync(filename, "utf8");
  const parsed = ts.createSourceFile(filename, source, ts.ScriptTarget.Latest, true);
  const declaration = parsed.statements.find(node => node.name?.text === name ||
    node.declarationList?.declarations.some(item => item.name.text === name));
  if (!declaration) throw new Error("Missing Electron declaration " + name);
  const text = declaration.getText(parsed).replace(/^export\s+/, "");
  return vm.runInNewContext(ts.transpile(text) + "\n" + name);
}
const buildEnv = readDeclaration("components/terminal/runtime/terminalSessionAttachment.ts", "buildTermEnv");
const bridge = "electron/bridges/sshBridge/startSession.cjs";
const shellOptions = readDeclaration(bridge, "buildInteractiveShellOptions");
const ptyTypes = Array.from(fs.readFileSync(bridge, "utf8").matchAll(/openBoundedSshShellCallback\(\s*conn,\s*\{\s*term:\s*"([^"]+)"/g), m => m[1]);
if (ptyTypes.length !== 2 || new Set(ptyTypes).size !== 1) throw new Error("Review Electron's new and reused PTY paths");

function run(fixture) {
  return new Promise((resolve, reject) => {
    const client = new Client();
    const timeout = setTimeout(() => { client.end(); reject(new Error("Reference shell timed out")); }, 15000);
    client.once("error", reject);
    client.once("ready", async () => {
      try {
        const env = buildEnv({environmentVariables:fixture.variables}, {terminalEmulationType:"xterm"});
        const shell = await openBoundedSshShell(client, {term:ptyTypes[0], rows:24, cols:100}, shellOptions({env, singleChannelSsh:fixture.single}));
        let text = "";
        shell.on("data", data => {
          text += data.toString();
          const match = text.match(/NCTREF=([^!\r\n]*)!/);
          if (match) { clearTimeout(timeout); client.end(); resolve({...fixture, result:match[1]}); }
        });
        shell.write("printf '\\nNCT%s=%s/%s/%s!\\n' REF \"$TERM\" \"$COLORTERM\" \"$NCT_TEST_ENV\"\r");
      } catch (error) { clearTimeout(timeout); client.end(); reject(error); }
    });
    client.connect({host:"127.0.0.1", port:fixture.port, username:"termtest", password:process.env.NETCATTY_TERM_PASSWORD});
  });
}
(async () => {
  const results=[];
  for (const fixture of JSON.parse(process.env.NETCATTY_TERM_CASES)) results.push(await run(fixture));
  process.stdout.write(JSON.stringify(results));
})().catch(error => { console.error(error.message); process.exitCode=1; });
