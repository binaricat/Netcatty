# Existing-host tunnel boundary: BLOCKED live path, synthetic scaffold

This work does not establish SSH or PostgreSQL connectivity. Docker is unavailable;
PostgreSQL server is not installed (client only), and package installation has not
been authorized. No production hosts, credentials, or keychains are consulted.

## Threat model and boundary

A compromised plugin can forge IDs, replay metadata, race cancellation and runtime
replacement, and supply hostile RPC fields. It must never choose an SSH endpoint,
forward destination, host key, credential bytes to redeem, or another source's
secret. Host metadata is not authority and selection is never connection success.

The host keeps the existing metadata-only capability and tunnelAvailable:false.
A parallel optional tunnelTest descriptor advertises only a recorded synthetic
adapter, with an opaque revision. Ordinary vault rows have no descriptor. A
separate, clearly labeled host-owned synthetic row is exposed only when both
NETCATTY_EXPERIMENTAL_DATABASE=1 and NETCATTY_DATABASE_TUNNEL_SYNTHETIC=1 are set,
and the plugin negotiates database.tunnel-test.synthetic.v1. It is an in-process
bridge fixture, not the disposable sshd and not a user vault host.

The sole allowed fixture is SSH 127.0.0.1:2222 / smoketest and forward destination
127.0.0.1:5432, with a synthetic pinned fingerprint. These are host constants;
the synthetic adapter opens no socket. No arbitrary destination or DNS resolution
is accepted. A future live adapter must pin a fixture's actual host-key digest,
reject unknown/mismatched keys before auth, and enforce the same target allowlist.
No trust-on-first-use or password retry loop is permitted.

## Flow and contracts

1. listHostsForDatabase returns metadata. No secret creation or session occurs.
2. An explicit database.testTunnel request contains only hostId, revision, testId.
   The host registers a cancellable operation before permissions, validates the
   current descriptor, and requests database read, vault.metadata and secrets
   permission. Metadata revisions and active source/runtime identity are checked
   again after prompts and adapter completion.
3. The host creates (once) a disposable random fixture credential in the existing
   PluginSecretStore and retains only its opaque reference between requests.
   Repeated tests resolve that same reference inside the host. This credential is
   only for the recorded adapter; it is NOT the smoke sshd password or key.
   safeStorage must be available; basic_text remains denied. No plaintext is sent
   back in results, errors, events or evidence.
4. The narrow host adapter open({target, credential, signal}) returns a closeable
   resource or a typed failure. The synthetic adapter can record success,
   wrong-auth, unknown-host-key and host-key-mismatch, with cancellation delays.
   Cleanup is attempted for every acquired resource in finally, including late completion after
   abort. Runtime release, revocation, lock and shutdown abort pending operations.
5. The result is a terminal status snapshot: synthetic-passed / failed / cancelled,
   a stable code, synthetic:true, connected:false, closed:true, optional opaque
   secretRef. There is no live handle, SSH connected event, stream, or PG session.
   An unexpected adapter cleanup failure returns UNAVAILABLE with closed:false;
   it must not be presented as a successful or closed probe.
   The UI shows testing then the terminal status and never promotes it to its
   SQLite connection state. No event subscription is needed for this short probe.
6. database.cancelTunnelTest({testId}) is idempotent and runtime/source scoped.
   Bounded tombstones prevent cancel-before-start races and test-ID replay.
   Operation deadlines and a bounded pending budget prevent resource exhaustion.

Schema is the only wire authority. Add DatabaseTunnelTestFeature,
DatabaseTunnelTestCapability, DatabaseTunnelTestRequest,
DatabaseTunnelCancelRequest and DatabaseTunnelTestResult plus SDK/runtime methods.
DatabaseHostMeta gets only optional tunnelTest. Existing engine:"sqlite", saved
metadata, file policy, and tunnelAvailable:false remain unchanged. Negotiation
protects older clients from the additional field. Generated TypeScript and host
schema are regenerated, packaged SDK/contract/CLI are synced to plugin vendor.

Stable probe codes: SYNTHETIC_OK, AUTH_FAILED, UNKNOWN_HOST_KEY,
HOST_KEY_MISMATCH, UNKNOWN_HOST, STALE_HOST, CANCELLED, DEADLINE_EXCEEDED,
UNAVAILABLE. RPC malformed requests, feature absence, denied permissions,
identity mismatch, replay and budget limits retain existing invalidArgument,
unsupported, permissionDenied, failedPrecondition and resourceExhausted errors.
Permission failures inside the probe become UNAVAILABLE; the surrounding RPC
identity/authorization guards can still reject with their standard codes.
Raw adapter/SecretStore errors are never surfaced. Unexpected cleanup failure
returns UNAVAILABLE with closed:false; only closed:true is eligible for synthetic
success presentation. The shipped recorded adapter has idempotent, nonthrowing
cleanup. Secret reference ownership is
resolved using the authenticated plugin/source, not client-provided identity.

## Verification and non-goals

Tests must cover recorded success (explicitly not live), wrong auth without a
handle or diagnostic bytes, unknown host/key and mismatch, abort during auth,
cancel before dispatch, late resource return, idempotent cleanup, metadata-only
selection, same-reference reconnect, host revision changes, runtime/source
isolation, revocation and feature gates. UI tests cover disabled ordinary hosts,
synthetic labels, cancellation/stale completion, and English/zh-CN copy.

No openViaHost or live connected state is implemented until a real SSH+PG fixture
is proven. Future work adds a separate live capability and PG result types rather
than reinterpreting this synthetic result. Non-goals: production keychain reuse,
jump hosts, arbitrary remote PG, MySQL, SQLCipher, arbitrary SQLite admission,
TOCTOU file rewrites, live AI, ER/history/import-export and DBX parity.

Qi's next decision is approval for a disposable local PostgreSQL server package,
or provision of a pre-seeded local fixture image/tarball with server binaries and
task-owned disposable SSH credentials. Neither apt install nor docker pull is
performed. Native live success evidence is intentionally absent in BLOCKED mode.

## Follow-up: direct saved-host port probe

The environment limitations above describe the original synthetic-scaffold pass.
A later task prepared a disposable local PostgreSQL fixture and implemented
[direct common-port probing](database-host-port-probe.md) for ordinary saved hosts.
That TCP-only capability is separate from this recorded tunnel adapter. An open
port does not authenticate PostgreSQL or open SSH, and SYNTHETIC_OK remains purely
synthetic. The plugin host live SSH-to-PostgreSQL session API is still unavailable.
