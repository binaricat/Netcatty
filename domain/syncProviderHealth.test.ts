import assert from 'node:assert/strict';
import test from 'node:test';

import {
  DEFAULT_ERROR_NOTIFY_COOLDOWN_MS,
  PROVIDER_BACKOFF_SCHEDULE_MS,
  ProviderHealthTracker,
  computeProviderBackoffMs,
  isPermanentProviderError,
} from './syncProviderHealth.ts';

const T0 = 1_700_000_000_000;

test('computeProviderBackoffMs follows exponential schedule and caps at 30 minutes', () => {
  assert.equal(computeProviderBackoffMs(0), 0);
  assert.equal(computeProviderBackoffMs(1), PROVIDER_BACKOFF_SCHEDULE_MS[0]);
  assert.equal(computeProviderBackoffMs(2), PROVIDER_BACKOFF_SCHEDULE_MS[1]);
  assert.equal(computeProviderBackoffMs(3), PROVIDER_BACKOFF_SCHEDULE_MS[2]);
  assert.equal(computeProviderBackoffMs(4), PROVIDER_BACKOFF_SCHEDULE_MS[3]);
  assert.equal(computeProviderBackoffMs(5), PROVIDER_BACKOFF_SCHEDULE_MS[4]);
  assert.equal(computeProviderBackoffMs(99), PROVIDER_BACKOFF_SCHEDULE_MS[4]);
});

test('transient failure puts only the failing provider in backoff while healthy providers remain eligible', () => {
  const tracker = new ProviderHealthTracker();

  tracker.recordFailure('google', 'Network timeout connecting to googleapis.com', T0);

  // Google is in 1-minute cooldown; WebDAV and S3 remain immediately eligible.
  assert.equal(tracker.isEligibleForAutoSync('google', T0 + 30_000), false);
  assert.equal(tracker.isEligibleForAutoSync('webdav', T0 + 30_000), true);
  assert.equal(tracker.isEligibleForAutoSync('s3', T0 + 30_000), true);

  // After 1 minute, Google becomes eligible again.
  assert.equal(tracker.isEligibleForAutoSync('google', T0 + 60_000), true);

  // Second consecutive failure escalates backoff to 2 minutes.
  tracker.recordFailure('google', 'Network timeout connecting to googleapis.com', T0 + 60_000);
  assert.equal(tracker.isEligibleForAutoSync('google', T0 + 60_000 + 119_000), false);
  assert.equal(tracker.isEligibleForAutoSync('google', T0 + 60_000 + 120_000), true);

  // Success immediately clears backoff state.
  tracker.recordSuccess('google');
  assert.equal(tracker.getEntry('google'), null);
  assert.equal(tracker.isEligibleForAutoSync('google', T0 + 180_000), true);
});

test('permanent auth errors circuit-break auto-sync until explicit reset', () => {
  assert.equal(isPermanentProviderError('ONEDRIVE_REAUTH_REQUIRED: session expired'), true);
  assert.equal(isPermanentProviderError('Google Drive API error 401 Unauthorized'), true);
  assert.equal(isPermanentProviderError('OAuth invalid_grant: token revoked'), true);
  assert.equal(isPermanentProviderError('ETIMEDOUT socket hang up'), false);

  const tracker = new ProviderHealthTracker();
  const entry = tracker.recordFailure('onedrive', 'ONEDRIVE_REAUTH_REQUIRED: refresh token expired', T0);
  assert.equal(entry.permanentFailure, true);
  assert.equal(tracker.isEligibleForAutoSync('onedrive', T0 + 24 * 60 * 60_000), false);

  // Manual sync or reconnect resets the circuit breaker.
  tracker.resetProvider('onedrive');
  assert.equal(tracker.isEligibleForAutoSync('onedrive', T0 + 24 * 60 * 60_000), true);
});

test('shouldNotifyError deduplicates repeated toasts per provider within cooldown window', () => {
  const tracker = new ProviderHealthTracker();

  // First failure notifies.
  assert.equal(tracker.shouldNotifyError('google', 'Google Drive timeout at 2026-12-01T10:00:01Z', T0), true);
  // Same normalized error 10 seconds later is suppressed.
  assert.equal(tracker.shouldNotifyError('google', 'Google Drive timeout at 2026-12-01T10:00:11Z', T0 + 10_000), false);
  // Different provider still notifies independently.
  assert.equal(tracker.shouldNotifyError('github', 'GitHub Gist 502 Bad Gateway', T0 + 10_000), true);
  // Different error class on same provider notifies immediately.
  assert.equal(tracker.shouldNotifyError('google', 'Google Drive 401 Unauthorized', T0 + 20_000), true);
  // After cooldown window elapses, same error can notify once again.
  assert.equal(
    tracker.shouldNotifyError('google', 'Google Drive 401 Unauthorized', T0 + 20_000 + DEFAULT_ERROR_NOTIFY_COOLDOWN_MS),
    true,
  );
});
