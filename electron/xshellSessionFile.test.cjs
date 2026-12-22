const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const {
  collectXshellSessionDeepLinkIntents,
  collectXshellSessionDeepLinkUrls,
  collectXshellSessionPaths,
  isXshellSessionPath,
  parseXshellSessionText,
  parseXshellSessionFile,
} = require("./xshellSessionFile.cjs");

const SAMPLE = `[CONNECTION]
Port=59759
Protocol=SSH
Host=127.0.0.1

[CONNECTION:AUTHENTICATION]
UserName=root
Password=PCZencryptedNotUsable
`;

test("isXshellSessionPath matches .xsh files", () => {
  assert.equal(isXshellSessionPath(String.raw`C:\Users\a\Sessions\root(SSH)@1.2.3.4.xsh`), true);
  assert.equal(isXshellSessionPath("session.XSH"), true);
  assert.equal(isXshellSessionPath("readme.txt"), false);
});

test("parseXshellSessionText reads Host Port UserName and ignores Password", () => {
  const parsed = parseXshellSessionText(SAMPLE);
  assert.equal(parsed?.hostname, "127.0.0.1");
  assert.equal(parsed?.port, 59759);
  assert.equal(parsed?.username, "root");
  assert.equal(parsed?.url, "ssh://root@127.0.0.1:59759");
  assert.equal(parsed?.password, undefined);
});

test("parseXshellSessionText handles case-insensitive INI, IPv6 hosts, and UTF-8 BOM", () => {
  const parsed = parseXshellSessionText(
    "\uFEFF[Connection]\nhost=2001:db8::10\nport=2222\nprotocol=ssh\n[connection:Authentication]\nusername=ops\n",
  );
  assert.equal(parsed?.url, "ssh://ops@[2001:db8::10]:2222");
});

test("parseXshellSessionText rejects non-SSH protocols and missing hosts", () => {
  assert.equal(parseXshellSessionText("[CONNECTION]\nProtocol=TELNET\nHost=127.0.0.1\nPort=23\n"), null);
  assert.equal(parseXshellSessionText("[CONNECTION]\nProtocol=SSH\nPort=22\n"), null);
});

test("collectXshellSessionPaths finds argv session files and ignores noise", () => {
  const paths = collectXshellSessionPaths([
    String.raw`C:\Program Files\Netcatty\Netcatty.exe`,
    "--flag",
    String.raw`C:\Users\alice\AppData\Roaming\NetSarang\Xshell\Sessions\root(SSH)@172.21.17.125.xsh`,
  ]);
  assert.equal(paths.length, 1);
  assert.match(paths[0], /\.xsh$/i);
});

test("collectXshellSessionDeepLinkIntents reads UTF-8, UTF-16 LE, tabName, and relative paths", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-xsh-"));
  const utf8Path = path.join(dir, "root(SSH)@172.21.17.125.xsh");
  const utf16Name = "utf16-session.xsh";
  const utf16Path = path.join(dir, utf16Name);
  fs.writeFileSync(utf8Path, SAMPLE, "utf8");
  fs.writeFileSync(utf16Path, Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(SAMPLE, "utf16le")]));
  try {
    const intents = collectXshellSessionDeepLinkIntents(
      ["Netcatty.exe", utf8Path, utf16Name],
      { baseDirectory: dir },
    );
    assert.deepEqual(intents, [
      {
        rawUrl: "ssh://root@127.0.0.1:59759",
        tabName: "root(SSH)@172.21.17.125",
      },
      {
        rawUrl: "ssh://root@127.0.0.1:59759",
        tabName: "utf16-session",
      },
    ]);
    assert.deepEqual(
      collectXshellSessionDeepLinkUrls(["Netcatty.exe", utf8Path]),
      ["ssh://root@127.0.0.1:59759"],
    );
    assert.equal(parseXshellSessionFile(utf8Path)?.tabName, "root(SSH)@172.21.17.125");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
