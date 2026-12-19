import assert from 'node:assert/strict';
import test from 'node:test';
import {
  checkSameRdpRedirectTarget,
  formatCertDerFingerprintSha256,
  MAX_RDP_REDIRECTION_HOPS,
  normalizeRdpHostToken,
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
