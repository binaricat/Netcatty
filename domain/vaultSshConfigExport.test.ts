import assert from "node:assert/strict";
import test from "node:test";
import { getActiveGlobalDefaultProxyProfileId, publishActiveGlobalDefaultProxyProfileId } from "./globalDefaultProxy";
import type { Host, Identity, SSHKey } from "./models";
import { importVaultHostsFromText } from "./vaultImport";
import { exportVaultSshConfig } from "./vaultSshConfigExport";

const host = (id: string, fields: Partial<Host> = {}): Host => ({
  id, label: id, hostname: id + ".test", username: "", tags: [], os: "linux", ...fields,
});

test("OpenSSH export resolves group credentials, preserves jump aliases, and round trips without secrets", () => {
  const identity: Identity = { id: "admin", label: "Admin", username: "deploy", keyId: "k", authMethod: "key", created: 0 };
  const key: SSHKey = { id: "k", label: "Key", type: "ED25519", category: "key", source: "reference",
    filePath: "/keys/dev key", privateKey: "PRIVATE-DATA", passphrase: "KEY-SECRET", created: 0 };
  const hosts = [host("a", { label: "Edge", password: "HOST-SECRET" }), host("b", { label: "E dge" }),
    host("c", { label: "Edge-2" }), host("app", { group: "Work", hostChain: { hostIds: ["b"] }, useKeychain: true })];
  const { text, skippedCount } = exportVaultSshConfig(hosts, [{ path: "Work", identityId: "admin", port: 2202 }], [identity], [key]);
  assert.equal(skippedCount, 0);
  assert.match(text, /Host Edge-3\n\s+HostName b\.test/);
  assert.match(text, /ProxyJump Edge-3/);
  assert.match(text, /^IgnoreUnknown UseKeychain/);
  assert.doesNotMatch(text, /PRIVATE-DATA|KEY-SECRET|HOST-SECRET/);
  const imported = importVaultHostsFromText("ssh_config", text);
  const app = imported.hosts.find(entry => entry.hostname === "app.test");
  assert.equal(app?.port, 2202);
  assert.equal(app?.username, "deploy");
  assert.deepEqual(app?.identityFilePaths, ["/keys/dev key"]);
  assert.equal(imported.hosts.length, 4);
});

test("excludes non-SSH transports, unsupported routes and their dependants", () => {
  const chain = (id: string, hop: string): Host => host(id, { hostChain: { hostIds: [hop] } });
  const dual = host("dual", { protocol: "telnet", port: 23, protocols: [{ protocol: "ssh", enabled: true, port: 2266 }] });
  const { text, skippedCount } = exportVaultSshConfig([host("serial", { protocol: "serial" }),
    host("proxy", { proxyProfileId: "proxy" }), chain("via", "proxy"), chain("nested", "via"),
    chain("loop", "loop"), chain("missing", "gone"), dual], [], [], []);
  assert.equal(skippedCount, 6);
  assert.equal(text, "Host dual\n    HostName dual.test\n    Port 2266\n");
  assert.equal(exportVaultSshConfig([host("local", { protocol: "local" })], [], [], []).text, "");
});

test("a global proxy applies to exported routes, unless this host explicitly connects directly", (t) => {
  const previous = getActiveGlobalDefaultProxyProfileId();
  t.after(() => publishActiveGlobalDefaultProxyProfileId(previous));
  publishActiveGlobalDefaultProxyProfileId("global");
  const hosts = [host("routed"), host("direct", { directProxy: true })];
  const { text, skippedCount } = exportVaultSshConfig(hosts, [], [], [], new Set(["global"]));
  assert.equal(skippedCount, 1);
  assert.match(text, /^Host direct$/m);
  assert.doesNotMatch(text, /routed/);
});
