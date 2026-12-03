import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { applyGroupDefaults, resolveGroupDefaults } from "./groupConfig";
import type { GroupConfig, Host, VpnProfile } from "./models";
import {
  extractOvpnExternalFileRefs,
  formatVpnProfileEndpoint,
  getVpnProfileAuthBadges,
  inlineOvpnExternalFiles,
  parseOvpnConfig,
  redactOvpnSecrets,
  removeVpnProfileReferences,
  resolveEffectiveVpnProfileId,
  resolveVpnRuntimeConfig,
  validateOpenVpnConfig,
} from "./vpn";

const SAMPLE_EXTERNAL_OVPN = `
client
dev tun
proto tcp
remote vpn.example.com 1194
resolv-retry infinite
nobind
persist-key
persist-tun
ca ca.crt
cert cert.crt
key key.key
remote-cert-tls server
tls-auth ta.key 1
verb 3
route-nopull
route 10.56.1.81 255.255.255.255 vpn_gateway
`;

const SAMPLE_INLINE_OVPN = `
client
dev tun
proto udp
remote vpn1.example.com 1194
remote vpn2.example.com 443 tcp
remote-cert-tls server
cipher AES-256-GCM
data-ciphers AES-256-GCM:AES-128-GCM
auth SHA256
auth-user-pass
key-direction 1
reneg-sec 1800
keepalive 10 60
<ca>
-----BEGIN CERTIFICATE-----
MOCKCA
-----END CERTIFICATE-----
</ca>
<cert>
-----BEGIN CERTIFICATE-----
MOCKCERT
-----END CERTIFICATE-----
</cert>
<key>
-----BEGIN PRIVATE KEY-----
MOCKKEYSECRET
-----END PRIVATE KEY-----
</key>
<tls-auth>
-----BEGIN OpenVPN Static key V1-----
MOCKTASECRET
-----END OpenVPN Static key V1-----
</tls-auth>
`;

describe("domain/vpn", () => {
  it("parses external-file .ovpn configs and extracts file references", () => {
    const parsed = parseOvpnConfig(SAMPLE_EXTERNAL_OVPN);
    assert.equal(parsed.proto, "tcp");
    assert.equal(parsed.devType, "tun");
    assert.deepEqual(parsed.remotes, [
      { host: "vpn.example.com", port: 1194, proto: "tcp" },
    ]);
    assert.equal(parsed.remoteCertTls, "server");
    assert.equal(parsed.keyDirection, 1);
    assert.equal(parsed.routeNoPull, true);
    assert.equal(parsed.routes.length, 1);
    assert.equal(parsed.routes[0].network, "10.56.1.81");

    const refs = extractOvpnExternalFileRefs(SAMPLE_EXTERNAL_OVPN);
    assert.deepEqual(refs, [
      { directive: "ca", filePath: "ca.crt" },
      { directive: "cert", filePath: "cert.crt" },
      { directive: "key", filePath: "key.key" },
      { directive: "tls-auth", filePath: "ta.key", direction: 1 },
    ]);
  });

  it("inlines external files cleanly and preserves key-direction", () => {
    const inlined = inlineOvpnExternalFiles(SAMPLE_EXTERNAL_OVPN, {
      ca: "-----BEGIN CERTIFICATE-----\nCA\n-----END CERTIFICATE-----",
      cert: "-----BEGIN CERTIFICATE-----\nCERT\n-----END CERTIFICATE-----",
      key: "-----BEGIN PRIVATE KEY-----\nKEY\n-----END PRIVATE KEY-----",
      "tls-auth": "-----BEGIN OpenVPN Static key V1-----\nTA\n-----END OpenVPN Static key V1-----",
    });

    const parsed = parseOvpnConfig(inlined);
    assert.equal(parsed.errors.length, 0);
    assert.equal(parsed.externalFiles.length, 0);
    assert.equal(parsed.keyDirection, 1);
    assert.ok(parsed.ca?.includes("CA"));
    assert.ok(parsed.cert?.includes("CERT"));
    assert.ok(parsed.key?.includes("KEY"));
    assert.ok(parsed.tlsAuth?.includes("TA"));
  });

  it("parses multi-remote inline configs with data-ciphers, auth-user-pass, and keepalive", () => {
    const parsed = parseOvpnConfig(SAMPLE_INLINE_OVPN);
    assert.equal(parsed.errors.length, 0);
    assert.deepEqual(parsed.remotes, [
      { host: "vpn1.example.com", port: 1194, proto: "udp" },
      { host: "vpn2.example.com", port: 443, proto: "tcp" },
    ]);
    assert.equal(parsed.cipher, "AES-256-GCM");
    assert.deepEqual(parsed.dataCiphers, ["AES-256-GCM", "AES-128-GCM"]);
    assert.equal(parsed.auth, "SHA256");
    assert.equal(parsed.authUserPass, true);
    assert.equal(parsed.renegSec, 1800);
    assert.equal(parsed.ping, 10);
    assert.equal(parsed.pingRestart, 60);
  });

  it("rejects dev tap and warns on unsupported LZO compression", () => {
    const parsed = parseOvpnConfig(`
      client
      dev tap
      remote vpn.example.com 1194
      comp-lzo yes
      <ca>
      CA
      </ca>
    `);
    assert.ok(parsed.errors.some((e) => e.includes("TAP")));
    assert.ok(parsed.warnings.some((w) => w.includes("LZO")));
  });

  it("redacts private key and tls-auth blocks while preserving public config", () => {
    const redacted = redactOvpnSecrets(SAMPLE_INLINE_OVPN);
    assert.ok(!redacted.includes("MOCKKEYSECRET"));
    assert.ok(!redacted.includes("MOCKTASECRET"));
    assert.ok(redacted.includes("MOCKCA"));
    assert.ok(redacted.includes("[REDACTED]"));
  });

  it("validates profiles and computes badges/endpoint summaries", () => {
    const profile: VpnProfile = {
      id: "vpn-1",
      label: "Corp VPN",
      protocol: "openvpn",
      openvpn: { ovpnContent: SAMPLE_INLINE_OVPN, username: "alice" },
      createdAt: 1,
    };
    const check = validateOpenVpnConfig(profile.openvpn);
    assert.equal(check.valid, true);
    assert.equal(formatVpnProfileEndpoint(profile), "UDP vpn1.example.com:1194");
    assert.deepEqual(getVpnProfileAuthBadges(profile), ["mTLS Cert", "tls-auth", "User/Pass"]);

    const runtime = resolveVpnRuntimeConfig(profile);
    assert.equal(runtime?.profileId, "vpn-1");
    assert.equal(runtime?.username, "alice");
    assert.equal(runtime?.idleTimeoutSec, 300);
  });

  it("resolves host and group VPN inheritance and directVpn opt-out", () => {
    const groupConfigs: GroupConfig[] = [
      { path: "Work", vpnProfileId: "vpn-work" },
      { path: "Work/Prod", vpnProfileId: "vpn-prod" },
      { path: "Work/DMZ", directVpn: true },
    ];

    const hostInWork: Host = {
      id: "h1",
      label: "Dev",
      hostname: "10.0.0.1",
      username: "root",
      group: "Work",
      tags: [],
      os: "linux",
    };
    const hostInProd: Host = { ...hostInWork, id: "h2", group: "Work/Prod" };
    const hostInDmz: Host = { ...hostInWork, id: "h3", group: "Work/DMZ" };
    const hostDirectOverride: Host = { ...hostInWork, id: "h4", group: "Work/Prod", directVpn: true };
    const hostExplicitOverride: Host = { ...hostInWork, id: "h5", group: "Work/DMZ", vpnProfileId: "vpn-special" };

    assert.equal(resolveEffectiveVpnProfileId(hostInWork, groupConfigs).vpnProfileId, "vpn-work");
    assert.equal(resolveEffectiveVpnProfileId(hostInProd, groupConfigs).vpnProfileId, "vpn-prod");
    assert.equal(resolveEffectiveVpnProfileId(hostInDmz, groupConfigs).vpnProfileId, undefined);
    assert.equal(resolveEffectiveVpnProfileId(hostDirectOverride, groupConfigs).source, "direct");
    assert.equal(resolveEffectiveVpnProfileId(hostExplicitOverride, groupConfigs).vpnProfileId, "vpn-special");

    // Verify applyGroupDefaults matches
    const effWork = applyGroupDefaults(hostInWork, resolveGroupDefaults("Work", groupConfigs));
    assert.equal(effWork.vpnProfileId, "vpn-work");

    const effDmz = applyGroupDefaults(hostInDmz, resolveGroupDefaults("Work/DMZ", groupConfigs));
    assert.equal(effDmz.vpnProfileId, undefined);
    assert.equal(effDmz.directVpn, true);

    const effDirect = applyGroupDefaults(hostDirectOverride, resolveGroupDefaults("Work/Prod", groupConfigs));
    assert.equal(effDirect.vpnProfileId, undefined);

    const effExplicit = applyGroupDefaults(hostExplicitOverride, resolveGroupDefaults("Work/DMZ", groupConfigs));
    assert.equal(effExplicit.vpnProfileId, "vpn-special");

    // Verify reference cleanup
    const cleaned = removeVpnProfileReferences("vpn-work", {
      hosts: [hostInWork, { ...hostInWork, id: "h6", vpnProfileId: "vpn-work" }],
      groupConfigs,
    });
    assert.equal(cleaned.hosts[1].vpnProfileId, undefined);
    assert.equal(cleaned.groupConfigs[0].vpnProfileId, undefined);
    assert.equal(cleaned.groupConfigs[1].vpnProfileId, "vpn-prod");
  });
});
