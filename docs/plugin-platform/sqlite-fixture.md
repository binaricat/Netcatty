# Experimental SQLite fixture service

`database.sqlite-fixture.v1` is advertised only with
`NETCATTY_EXPERIMENTAL_DATABASE=1` and a host Node SQLite build with authorizer
and defensive-mode support. It is off by default, independent of advanced
plugin development mode. Public types come from the canonical contract schema.

The only target is an in-memory, synthetic `notes` fixture. There is no path,
URL, connection string, executable, argument, environment or credential field.
The host selects a fixed checked-in subprocess script and its own executable.
Private IPC carries validated operations. The subprocess inherits only
`ELECTRON_RUN_AS_NODE=1` and `NODE_NO_WARNINGS=1`, not the host environment.
Plugin scripts never run there. No DBX or external driver is loaded.

Both `database.query.read` and `database.query.write` default to Ask. The existing
owner-aware permission engine handles declarations, policy, grants and audit.
Every write additionally presents the exact immutable SQL and bound parameters
in a native host dialog with Cancel as default; generic Allow cannot skip it.
The service rechecks owner/runtime/feature/lock/policy/session after each await.
Revocation closes sessions and prevents late approved actions. Audit contains
permission/resource metadata only, never SQL, parameter values or result bodies.

SQLite's default-deny authorizer permits only SELECT and recursive SELECT,
reads of `main.notes`, an explicit finite function list and, in write mode,
INSERT/UPDATE/DELETE on notes. It rejects schema changes, PRAGMA, ATTACH, virtual
tables, extension loading, transaction commands, system-table reads and unsafe
functions. Trailing statements are rejected after prepare. Only anonymous `?`
bindings are accepted; missing/extra/named/numbered bindings fail. Parser text
alone is never read-only proof. Writes with RETURNING are unavailable.

Limits: two sessions/runtime, eight/host, one operation/session, ten-minute
absolute session lifetime, 3-second execution deadline, 16 KiB total request,
8 KiB SQL, 32 parameters/columns, 100 preview rows, 2048 characters/string and
96 KiB result rows. Blobs have length-only markers. The fixture permits at most
1000 IDs and bounded title/status values. Deadline/cancel/close kills the owned
subprocess and discards memory; no write is replayed. Native SQLite calls cannot
be reliably interrupted by `Worker.terminate`, hence the subprocess boundary.
The V8 heap flag is not a hard native-memory limit: OS memory containment and
untrusted-file handling remain qualification blockers for general databases.

## Linux worker qualification

`node --test electron/plugins/sqliteFixtureService.test.cjs` includes live Linux
process checks. They observe increasing user/system CPU ticks in `/proc` before
the default 3-second deadline, explicit cancel and RPC abort; then require
`exit(null, SIGKILL)`, disappearance from `/proc`, and `kill(pid, 0)` returning
ESRCH. A reopened fixture must contain the original three notes, including after
a cancelled session had approved writes. Malformed-query/cancel races are also
reaped; a parser error may win the race, so this is not a claim that malformed
SQL necessarily executes for a measurable duration.

SQL is limited to 8192 UTF-8 bytes as well as the wire schema's character limit.
Oversized SQL, bindings and total requests fail before IPC dispatch. More than
32 result columns fail. Row, string and result-byte excess retains the existing
bounded-preview contract (`truncated: true`), rather than returning oversized
data. Tests verify clean pending/review state and subsequent reads in each case.

These checks qualify termination on the tested Linux kernel, not hard resource
isolation. The parent event loop owns the wall-clock deadline. There is no
per-worker RLIMIT/cgroup CPU or native-memory quota, and a large SQLite
intermediate value can allocate before preview bounds apply. A parent crash
during synchronous native execution is not covered by the IPC-disconnect hook.
Hard native-memory containment, parent-death cleanup and bounded cleanup under
host overload remain production gates before arbitrary files or broader SQL
are exposed. The experimental feature remains default-off and fixture-only.

No user database opener exists in this slice. A future file opener must be a
host chooser returning identity-bound opaque handles, with path-swap defenses,
read-only open, integrity checks, and worker resource qualification. PostgreSQL
and MySQL require separately reviewed host driver/TLS/credential/tunnel services;
the plugin's engine-neutral results and schema types are not claims of support.
