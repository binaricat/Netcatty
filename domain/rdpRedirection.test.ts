import assert from 'node:assert/strict';
import test from 'node:test';
import {
  checkSameRdpRedirectTarget,
  formatCertDerFingerprintSha256,
  MAX_RDP_REDIRECTION_HOPS,
  normalizeRdpHostToken,
  resolveAllowedRdpRedirectHosts,
  resolveRdpRedirectionTransition,
} from './rdpRedirection';

test('formatCertDerFingerprintSha256 produces uppercase colon-separated hex', () => {
  assert.equal(formatCertDerFingerprintSha256(new Uint8Array([])), '');
  assert.equal(
    formatCertDerFingerprintSha256(new Uint8Array([0x00, 0x0a, 0x7f, 0xff])),
    '00:0A:7F:FF',
  );
});

test('normalizeRdpHostToken normalizes case, brackets, trailing dots, and host ports', () => {
  assert.equal(normalizeRdpHostToken('  Ubuntu.Local. '), 'ubuntu.local');
  assert.equal(normalizeRdpHostToken('[2001:db8::1]:3389'), '2001:db8::1');
  assert.equal(normalizeRdpHostToken('192.168.1.50:3389'), '192.168.1.50');
  assert.equal(normalizeRdpHostToken('2001:db8::1'), '2001:db8::1');
});

test('checkSameRdpRedirectTarget allows same-host and omitted-target redirects and rejects cross-host redirects', () => {
  // GNOME Remote Desktop omits all target host fields.
  assert.deepEqual(checkSameRdpRedirectTarget('192.168.242.142', {}), { allowed: true });

  // Matching IP / FQDN / NetBIOS short name.
  assert.deepEqual(
    checkSameRdpRedirectTarget('192.168.242.142', {
      targetNetAddress: '192.168.242.142',
    }),
    { allowed: true },
  );
  assert.deepEqual(
    checkSameRdpRedirectTarget('host01.corp.local', {
      targetNetbiosName: 'HOST01',
    }),
    { allowed: true },
  );
  assert.deepEqual(
    checkSameRdpRedirectTarget('192.168.242.142', {
      targetFqdn: 'ubuntu-desktop.local',
      targetNetAddresses: ['fe80::1', '192.168.242.142'],
    }),
    { allowed: true },
  );

  // Cross-host redirect must be rejected.
  assert.deepEqual(
    checkSameRdpRedirectTarget('192.168.242.142', {
      targetNetAddress: '10.0.0.99',
      targetFqdn: 'evil.internal',
    }),
    { allowed: false, targetLabel: '10.0.0.99' },
  );
});

test('resolveRdpRedirectionTransition handles GNOME Remote Desktop handover credentials and clears inherited domain', () => {
  const cookie = new Uint8Array([0x70, 0x00, 0x77, 0x00, 0x00, 0x00]);
  const res = resolveRdpRedirectionTransition({
    event: {
      sessionId: 0,
      passwordIsPkEncrypted: true,
      loadBalanceInfo: 'Cookie: msts=1970635492\r\n',
      username: 'grd-handover-user',
      passwordText: 'pw',
      passwordCookie: cookie,
    },
    currentHopCount: 0,
    originalHostname: '192.168.242.142',
    currentCredentials: {
      username: 'alice',
      password: 'original-password',
      domain: 'CORP',
    },
    targetCertFingerprint: 'aa:bb:cc',
  });

  assert.equal(res.ok, true);
  if ('error' in res) return;
  assert.equal(res.redirection.hopCount, 1);
  assert.equal(res.redirection.sessionId, 0);
  assert.equal(res.redirection.loadBalanceInfo, 'Cookie: msts=1970635492\r\n');
  assert.equal(res.redirection.username, 'grd-handover-user');
  assert.equal(res.redirection.domain, '');
  assert.equal(res.redirection.password, 'pw');
  assert.equal(res.redirection.passwordCookie, cookie);
  assert.equal(res.redirection.targetCertFingerprint, 'AA:BB:CC');
});

test('resolveRdpRedirectionTransition preserves user CredSSP password when only opaque binary cookie is provided', () => {
  const opaqueCookie = new Uint8Array([0x02, 0x00, 0x00, 0x80, 0x00, 0xd8]);
  const res = resolveRdpRedirectionTransition({
    event: {
      sessionId: 12,
      passwordCookie: opaqueCookie,
    },
    currentHopCount: 0,
    originalHostname: 'rdsh.example.com',
    currentCredentials: {
      username: 'alice',
      password: 'secret',
      domain: 'CORP',
    },
  });

  assert.equal(res.ok, true);
  if ('error' in res) return;
  assert.equal(res.redirection.sessionId, 12);
  assert.equal(res.redirection.username, 'alice');
  assert.equal(res.redirection.domain, 'CORP');
  assert.equal(res.redirection.password, 'secret');
  assert.equal(res.redirection.passwordCookie, opaqueCookie);
});

test('resolveRdpRedirectionTransition enforces hop limit, same-host guard, and non-empty payload', () => {
  const baseCreds = { username: 'alice', password: 'secret', domain: '' };

  const tooMany = resolveRdpRedirectionTransition({
    event: { sessionId: 1 },
    currentHopCount: MAX_RDP_REDIRECTION_HOPS,
    originalHostname: '192.168.1.10',
    currentCredentials: baseCreds,
  });
  assert.equal(tooMany.ok, false);

  const crossHost = resolveRdpRedirectionTransition({
    event: { sessionId: 1, targetNetAddress: '10.9.9.9' },
    currentHopCount: 0,
    originalHostname: '192.168.1.10',
    currentCredentials: baseCreds,
  });
  assert.equal(crossHost.ok, false);
  if ('error' in crossHost) {
    assert.match(crossHost.error, /10\.9\.9\.9/);
  }

  const empty = resolveRdpRedirectionTransition({
    event: { sessionId: 0 },
    currentHopCount: 0,
    originalHostname: '192.168.1.10',
    currentCredentials: baseCreds,
  });
  assert.equal(empty.ok, false);
});

test('resolveAllowedRdpRedirectHosts validates against tunnelTargetHost for SSH-tunneled targets and sshHost+loopback for self-tunneled companions', () => {
  // Direct connection: uses configured RDP hostname.
  assert.deepEqual(
    resolveAllowedRdpRedirectHosts({
      hostname: 'rdp.example.com',
      hostHostname: 'rdp.example.com',
      tunnelViaHostSsh: false,
    }),
    ['rdp.example.com'],
  );

  // Tunneled to distinct internal RDP host behind SSH bastion: allows rdp.internal, rejects ssh-gateway.
  const behindBastion = resolveAllowedRdpRedirectHosts({
    hostname: 'rdp.internal',
    hostHostname: 'ssh-gateway.example.com',
    tunnelViaHostSsh: true,
  });
  assert.deepEqual(behindBastion, ['rdp.internal']);
  assert.deepEqual(
    checkSameRdpRedirectTarget(behindBastion, { targetFqdn: 'rdp.internal' }),
    { allowed: true },
  );
  assert.deepEqual(
    checkSameRdpRedirectTarget(behindBastion, { targetFqdn: 'ssh-gateway.example.com' }),
    { allowed: false, targetLabel: 'ssh-gateway.example.com' },
  );

  // Tunneled to loopback on the SSH host itself: allows both the SSH host name and loopback.
  const selfTunneled = resolveAllowedRdpRedirectHosts({
    hostname: '127.0.0.1',
    hostHostname: 'ubuntu-desktop.local',
    tunnelViaHostSsh: true,
  });
  assert.deepEqual(selfTunneled, ['ubuntu-desktop.local', '127.0.0.1']);
  assert.deepEqual(
    checkSameRdpRedirectTarget(selfTunneled, { targetFqdn: 'ubuntu-desktop.local' }),
    { allowed: true },
  );
  assert.deepEqual(
    checkSameRdpRedirectTarget(selfTunneled, { targetNetAddress: '127.0.0.1' }),
    { allowed: true },
  );
  assert.deepEqual(
    checkSameRdpRedirectTarget(selfTunneled, { targetNetAddress: '10.9.9.9' }),
    { allowed: false, targetLabel: '10.9.9.9' },
  );
});

test('chained redirection preserves active handover credentials when subsequent hop only updates sessionId or routing token', () => {
  const hop1 = resolveRdpRedirectionTransition({
    event: {
      sessionId: 0,
      loadBalanceInfo: 'Cookie: msts=111111\r\n',
      username: 'grd-handover-user',
      passwordText: 'otp-secret',
    },
    currentHopCount: 0,
    originalHostname: '192.168.242.142',
    currentCredentials: {
      username: 'alice',
      password: 'original-password',
      domain: 'CORP',
    },
  });
  assert.equal(hop1.ok, true);
  if ('error' in hop1) return;

  const hop2 = resolveRdpRedirectionTransition({
    event: {
      sessionId: 7,
      loadBalanceInfo: 'Cookie: msts=222222\r\n',
    },
    currentHopCount: hop1.redirection.hopCount,
    originalHostname: '192.168.242.142',
    currentCredentials: {
      username: hop1.redirection.username,
      password: hop1.redirection.password,
      domain: hop1.redirection.domain,
    },
  });
  assert.equal(hop2.ok, true);
  if ('error' in hop2) return;
  assert.equal(hop2.redirection.hopCount, 2);
  assert.equal(hop2.redirection.sessionId, 7);
  assert.equal(hop2.redirection.loadBalanceInfo, 'Cookie: msts=222222\r\n');
  assert.equal(hop2.redirection.username, 'grd-handover-user');
  assert.equal(hop2.redirection.password, 'otp-secret');
  assert.equal(hop2.redirection.domain, '');
});
