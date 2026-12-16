import assert from 'node:assert/strict';
import test from 'node:test';
import {
  classifyRdpConnectFailure,
  type RdpIronErrorKindMap,
} from './RdpCanvasView';

const IRON_ERROR_KIND: RdpIronErrorKindMap = {
  General: 0,
  WrongPassword: 1,
  LogonFailure: 2,
  AccessDenied: 3,
  RDCleanPath: 4,
  ProxyConnect: 5,
  NegotiationFailure: 6,
};

function makeIronError(kind: number, backtrace: string) {
  return {
    kind: () => kind,
    backtrace: () => backtrace,
  };
}

test('classifyRdpConnectFailure falls back straight to rdp on xrdp STANDARD_RDP_SECURITY General error in auto mode', () => {
  const err = makeIronError(
    IRON_ERROR_KIND.General,
    '[Initiation] reason: client advertised SSL | HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY\n  at ironrdp_connector',
  );

  const outcome = classifyRdpConnectFailure(err, IRON_ERROR_KIND, 'auto', 'none');
  assert.equal(outcome.nextFallbackStage, 'rdp');
  assert.equal(outcome.isAuthError, false);
  assert.equal(outcome.kind, IRON_ERROR_KIND.General);
  assert.equal(
    outcome.message,
    '[Initiation] reason: client advertised SSL | HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY',
  );

  // Also works if already at the 'tls' fallback stage
  const fromTls = classifyRdpConnectFailure(
    makeIronError(
      IRON_ERROR_KIND.General,
      '[Initiation] reason: client advertised SSL, but server selected STANDARD_RDP_SECURITY',
    ),
    IRON_ERROR_KIND,
    'auto',
    'tls',
  );
  assert.equal(fromTls.nextFallbackStage, 'rdp');

  // Never loops once already at 'rdp' stage
  const fromRdp = classifyRdpConnectFailure(err, IRON_ERROR_KIND, 'auto', 'rdp');
  assert.equal(fromRdp.nextFallbackStage, null);
});

test('classifyRdpConnectFailure never auto-downgrades explicit security modes', () => {
  const initiationMismatch = makeIronError(
    IRON_ERROR_KIND.General,
    '[Initiation] reason: client advertised SSL | HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY',
  );
  const negoFailure = makeIronError(
    IRON_ERROR_KIND.NegotiationFailure,
    'SSL_NOT_ALLOWED_BY_SERVER',
  );

  for (const mode of ['nla', 'tls', 'rdp'] as const) {
    assert.equal(
      classifyRdpConnectFailure(initiationMismatch, IRON_ERROR_KIND, mode, 'none').nextFallbackStage,
      null,
      `${mode} must not downgrade on initiation mismatch`,
    );
    assert.equal(
      classifyRdpConnectFailure(negoFailure, IRON_ERROR_KIND, mode, 'none').nextFallbackStage,
      null,
      `${mode} must not downgrade on NegotiationFailure`,
    );
  }
});

test('classifyRdpConnectFailure never retries on auth, RDCleanPath, ProxyConnect, or unrelated General/JS errors', () => {
  const authCases = [
    [IRON_ERROR_KIND.WrongPassword, 'wrong password'],
    [IRON_ERROR_KIND.LogonFailure, 'logon failure'],
    [IRON_ERROR_KIND.AccessDenied, 'access denied'],
    // Even if an auth error somehow contained the initiation mismatch substring, auth errors must never auto-retry
    [
      IRON_ERROR_KIND.WrongPassword,
      '[Initiation] reason: client advertised SSL | HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY',
    ],
  ] as const;

  for (const [kind, msg] of authCases) {
    const outcome = classifyRdpConnectFailure(
      makeIronError(kind, msg),
      IRON_ERROR_KIND,
      'auto',
      'none',
    );
    assert.equal(outcome.isAuthError, true);
    assert.equal(outcome.nextFallbackStage, null);
  }

  // Transport / proxy / unrelated general / plain JS errors must never trigger fallback
  const nonFallbackErrors: unknown[] = [
    makeIronError(
      IRON_ERROR_KIND.RDCleanPath,
      'TLS handshake failed: certificate verify failed',
    ),
    makeIronError(
      IRON_ERROR_KIND.RDCleanPath,
      '[Initiation] reason: client advertised SSL | HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY',
    ),
    makeIronError(IRON_ERROR_KIND.ProxyConnect, 'WebSocket is Closed'),
    makeIronError(IRON_ERROR_KIND.General, 'read frame: [TPKT version] unsupported version (251) at offset 1'),
    makeIronError(IRON_ERROR_KIND.General, 'connection timed out'),
    new Error('client advertised SSL, but server selected STANDARD_RDP_SECURITY'),
  ];

  for (const err of nonFallbackErrors) {
    const outcome = classifyRdpConnectFailure(err, IRON_ERROR_KIND, 'auto', 'none');
    assert.equal(outcome.isAuthError, false);
    assert.equal(outcome.nextFallbackStage, null);
  }
});

test('classifyRdpConnectFailure steps NegotiationFailure none -> tls -> rdp -> null in auto mode', () => {
  const genericNego = makeIronError(IRON_ERROR_KIND.NegotiationFailure, 'SSL_REQUIRED_BY_SERVER');
  assert.equal(
    classifyRdpConnectFailure(genericNego, IRON_ERROR_KIND, 'auto', 'none').nextFallbackStage,
    'tls',
  );
  assert.equal(
    classifyRdpConnectFailure(genericNego, IRON_ERROR_KIND, 'auto', 'tls').nextFallbackStage,
    'rdp',
  );
  assert.equal(
    classifyRdpConnectFailure(genericNego, IRON_ERROR_KIND, 'auto', 'rdp').nextFallbackStage,
    null,
  );
});
