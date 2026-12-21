import test from "node:test";
import assert from "node:assert/strict";

import {
  buildHostConnectionTestPlan,
  formatConnectionTestProgressLog,
  resolveHostConnectionTestDeadlineMs,
  resolveRemoteDesktopConnectionTestDeadlineMs,
} from "./hostConnectionTest";
import type { Host, SSHKey } from "./models";

const host = (overrides: Partial<Host> = {}): Host => ({
  id: "host-1",
  label: "Target",
  hostname: "target.example.test",
  port: 22,
  username: "alice",
  tags: [],
  os: "linux",
  protocol: "ssh",
  ...overrides,
});

const key = (overrides: Partial<SSHKey> = {}): SSHKey => ({
  id: "key-1",
  label: "id_ed25519",
  type: "ED25519",
  privateKey: "PRIVATE KEY MATERIAL",
  source: "generated",
  category: "key",
  created: 1,
  ...overrides,
});

const base = {
  hosts: [],
  keys: [],
  identities: [],
  knownHosts: [],
  groupConfigs: [],
  proxyProfiles: [],
  sessionId: "test-session",
  bootEpoch: 7,
};

test("builds password-auth options without proxy or chain", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: "secret", authMethod: "password" }),
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.needsCredentialReentry, false);
  assert.equal(plan.options.hostname, "target.example.test");
  assert.equal(plan.options.port, 22);
  assert.equal(plan.options.username, "alice");
  assert.equal(plan.options.password, "secret");
  assert.equal(plan.options.authMethod, "password");
  assert.equal(plan.options.proxy, undefined);
  assert.equal(plan.options.jumpHosts, undefined);
  assert.equal(plan.options.sessionId, "test-session");
  assert.equal(plan.options.bootEpoch, 7);
  assert.equal(plan.options.verifyHostKeys, true);
});

test("builds key-auth options with the resolved private key", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ identityFileId: "key-1" }),
    keys: [key()],
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.options.privateKey, "PRIVATE KEY MATERIAL");
  assert.equal(plan.options.keyId, "key-1");
  assert.equal(plan.options.password, undefined);
});

test("resolves a jump-host chain by id", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ hostChain: { hostIds: ["jump-1"] } }),
    hosts: [
      host({
        id: "jump-1",
        label: "Bastion",
        hostname: "jump.example.test",
        username: "root",
        password: "jump-pass",
        authMethod: "password",
      }),
    ],
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.options.jumpHosts?.length, 1);
  assert.equal(plan.options.jumpHosts?.[0].hostname, "jump.example.test");
  assert.equal(plan.options.jumpHosts?.[0].username, "root");
  assert.equal(plan.options.jumpHosts?.[0].password, "jump-pass");
});

test("fails when a configured chain host is missing", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ hostChain: { hostIds: ["missing-1"] } }),
  });

  assert.equal(plan.ok, false);
  if (plan.ok) return;
  assert.match(plan.error, /jump host is missing/);
});

test("flags an undecryptable primary password for re-entry and strips it", () => {
  const encrypted = `enc:v1:${Buffer.from(`v10${"\0".repeat(16)}`).toString("base64")}`;
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: encrypted, authMethod: "password" }),
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.needsCredentialReentry, true);
  assert.equal(plan.options.password, undefined);
});

test("sanitizes an encrypted proxy credential into a failure plan", () => {
  const encrypted = `enc:v1:${Buffer.from(`v10${"\0".repeat(16)}`).toString("base64")}`;
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({
      proxyConfig: {
        type: "socks5",
        host: "proxy.example.test",
        port: 1080,
        username: "proxy-user",
        password: encrypted,
      },
    }),
  });

  assert.equal(plan.ok, false);
  if (plan.ok) return;
  assert.match(plan.error, /Proxy credentials cannot be decrypted/);
});

test("pins auto + password to a single password attempt", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: "secret", authPolicyVersion: 1 }),
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.options.authMethod, "password");
  assert.equal(plan.options.password, "secret");
});

test("uses short test-only connection timeouts", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: "secret", authMethod: "password" }),
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.options.sshTcpConnectTimeoutMs, 8000);
  assert.equal(plan.options.sshAuthReadyTimeoutMs, 15000);
});

test("formats single-hop progress log lines", () => {
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 1, label: "target.example.test", phase: "connecting" }),
    "Connecting to target.example.test...",
  );
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 1, label: "target.example.test", phase: "authenticated" }),
    "target.example.test - Authenticated",
  );
});

test("formats jump-host progress log lines with a hop prefix", () => {
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 2, label: "jump.example.test", phase: "tcp-connected" }),
    "[1/2] jump.example.test - TCP connected",
  );
  assert.equal(
    formatConnectionTestProgressLog({ hop: 2, total: 2, label: "target.example.test", phase: "authenticating" }),
    "[2/2] target.example.test - Key exchange complete",
  );
  assert.equal(
    formatConnectionTestProgressLog({ hop: 2, total: 2, label: "target.example.test", phase: "error", error: "boom" }),
    "[2/2] target.example.test - Error: boom",
  );
});

test("test deadline follows the probe timeouts, not the host's terminal timeouts", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: "secret", sshTcpConnectTimeoutSeconds: 3, sshAuthReadyTimeoutSeconds: 5 }),
  });
  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;

  // 8s TCP + 15s auth sent to the bridge, plus grace — never the host's 5s.
  assert.equal(resolveHostConnectionTestDeadlineMs(plan.options), 8000 + 15000 + 2000);
});

test("test deadline adds every jump hop's dial and auth timeouts", () => {
  const deadline = resolveHostConnectionTestDeadlineMs({
    sshTcpConnectTimeoutMs: 8000,
    sshAuthReadyTimeoutMs: 15000,
    jumpHosts: [
      { sshTcpConnectTimeoutMs: 20000, sshAuthReadyTimeoutMs: 120000 },
      { sshTcpConnectTimeoutMs: 1000, sshAuthReadyTimeoutMs: 2000 },
    ],
  });

  assert.equal(deadline, 8000 + 15000 + 20000 + 120000 + 1000 + 2000 + 2000);
});

test("builds zero-credential standalone RDP and VNC probe plans without ever serializing desktop passwords", () => {
  const rdpPlan = buildHostConnectionTestPlan({
    ...base,
    host: host({
      protocol: "rdp",
      port: 3390,
      username: "Administrator",
      password: "RDP_SECRET_PASSWORD",
      rdpConfig: {
        port: 3390,
        securityMode: "nla",
        loadBalanceInfo: "Cookie: mstshash=web",
      },
    }),
    knownRemoteDesktopFingerprints: ["AA:BB:CC"],
  });

  assert.equal(rdpPlan.ok, true);
  if (!rdpPlan.ok || rdpPlan.kind !== "remote-desktop") {
    assert.fail("Expected remote-desktop RDP plan");
  }
  assert.equal(rdpPlan.needsCredentialReentry, false);
  assert.equal(rdpPlan.options.protocol, "rdp");
  assert.equal(rdpPlan.options.hostname, "target.example.test");
  assert.equal(rdpPlan.options.port, 3390);
  assert.equal(rdpPlan.options.securityMode, "nla");
  assert.equal(rdpPlan.options.loadBalanceInfo, "Cookie: mstshash=web");
  assert.deepEqual(rdpPlan.options.knownCertFingerprints, ["AA:BB:CC"]);
  assert.ok(!JSON.stringify(rdpPlan.options).includes("RDP_SECRET_PASSWORD"));
  assert.equal(resolveRemoteDesktopConnectionTestDeadlineMs(rdpPlan.options), 8000 + 8000 + 2000);

  const vncPlan = buildHostConnectionTestPlan({
    ...base,
    host: host({
      protocol: "vnc",
      port: 5902,
      password: "VNC_SECRET_PASSWORD",
    }),
  });
  assert.equal(vncPlan.ok, true);
  if (!vncPlan.ok || vncPlan.kind !== "remote-desktop") {
    assert.fail("Expected remote-desktop VNC plan");
  }
  assert.equal(vncPlan.options.protocol, "vnc");
  assert.equal(vncPlan.options.port, 5902);
  assert.ok(!JSON.stringify(vncPlan.options).includes("VNC_SECRET_PASSWORD"));
});

test("builds companion RDP probe plan over SSH tunnel with SSH tunnel config and extended deadline", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({
      protocol: "ssh",
      port: 2222,
      username: "ops",
      password: "SSH_TUNNEL_PASSWORD",
      authMethod: "password",
      rdpConfig: {
        enabled: true,
        port: 3389,
        tunnelViaHostSsh: true,
        tunnelTargetHost: "127.0.0.1",
      },
    }),
    protocolOverride: "rdp",
  });

  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "remote-desktop") {
    assert.fail("Expected companion remote-desktop plan");
  }
  assert.equal(plan.options.tunnelViaHostSsh, true);
  assert.equal(plan.options.hostname, "127.0.0.1");
  assert.equal(plan.options.port, 3389);
  assert.equal(plan.options.sshTunnelConfig?.hostname, "target.example.test");
  assert.equal(plan.options.sshTunnelConfig?.port, 2222);
  assert.equal(
    resolveRemoteDesktopConnectionTestDeadlineMs(plan.options),
    (8000 + 15000) + 8000 + 8000 + 2000,
  );
});

test("formats remote desktop probe progress phases", () => {
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 1, label: "win.lan:3389", phase: "resolving" }),
    "Resolving win.lan:3389...",
  );
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 1, label: "win.lan:3389", phase: "tcp-connected", error: "12 ms" }),
    "win.lan:3389 - TCP connected (12 ms)",
  );
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 1, label: "win.lan:3389", phase: "x224-negotiated", error: "RDP (NLA / CredSSP)" }),
    "win.lan:3389 - RDP X.224 negotiated (RDP (NLA / CredSSP))",
  );
  assert.equal(
    formatConnectionTestProgressLog({ hop: 1, total: 1, label: "mac.lan:5900", phase: "rfb-banner", error: "RFB 003.889" }),
    "mac.lan:5900 - VNC banner: RFB 003.889",
  );
});

test("propagates sshDebugLogEnabled to direct SSH and tunneled RDP test plans", () => {
  const sshPlan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: "secret", authMethod: "password" }),
    sshDebugLogEnabled: true,
  });
  assert.equal(sshPlan.ok, true);
  if (!sshPlan.ok || sshPlan.kind !== "ssh") return;
  assert.equal(sshPlan.options.sshDebugLogEnabled, true);

  const rdpPlan = buildHostConnectionTestPlan({
    ...base,
    host: host({
      protocol: "ssh",
      port: 2222,
      username: "ops",
      password: "secret",
      authMethod: "password",
      rdpConfig: {
        enabled: true,
        port: 3389,
        tunnelViaHostSsh: true,
        tunnelTargetHost: "127.0.0.1",
      },
    }),
    protocolOverride: "rdp",
    sshDebugLogEnabled: true,
  });
  assert.equal(rdpPlan.ok, true);
  if (!rdpPlan.ok || rdpPlan.kind !== "remote-desktop") return;
  assert.equal(rdpPlan.options.sshTunnelConfig?.sshDebugLogEnabled, true);
});

test("supports SSH agent authOverride in connection test plans", () => {
  const plan = buildHostConnectionTestPlan({
    ...base,
    host: host({ password: "wrong", authMethod: "password", useSshAgent: false }),
    authOverride: {
      authMethod: "auto",
      username: "deploy",
      useSshAgent: true,
    },
  });
  assert.equal(plan.ok, true);
  if (!plan.ok || plan.kind !== "ssh") return;
  assert.equal(plan.options.username, "deploy");
  assert.equal(plan.options.authMethod, "auto");
  assert.equal(plan.options.useSshAgent, true);
  assert.equal(plan.options.password, undefined);
});