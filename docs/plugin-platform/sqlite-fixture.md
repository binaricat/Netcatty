# Experimental SQLite fixture service

`database.sqlite-fixture.v1` is advertised only with
`NETCATTY_EXPERIMENTAL_DATABASE=1` and a host Node SQLite build with authorizer
and defensive-mode support. It is off by default, independent of advanced
plugin development mode. Public types come from the canonical contract schema.

The original target is an in-memory, synthetic `notes` fixture. M2 adds the
restricted Linux chooser described below. There is no path,
URL, connection string, executable, argument, environment or credential field.
The host selects a fixed checked-in subprocess script and its own executable.
Private IPC carries validated operations. The subprocess inherits only
`ELECTRON_RUN_AS_NODE=1` and `NODE_NO_WARNINGS=1`, not the host environment.
Plugin scripts never run there. No DBX or external driver is loaded.

Both `database.query.read` and `database.query.write` default to Ask. The existing
owner-aware permission engine handles declarations, policy, grants and audit.
Every in-memory write additionally presents the exact immutable SQL and bound parameters
in a native host dialog with Cancel as default; generic Allow cannot skip it.
The service rechecks owner/runtime/feature/lock/policy/session after each await.
Revocation closes sessions and prevents late approved actions. Audit contains
permission/resource metadata only, never SQL, parameter values or result bodies.

SQLite's default-deny authorizer permits only SELECT and recursive SELECT,
reads of admitted fixture objects in `main`, an explicit finite function list and, in write mode,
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
are exposed. The experimental feature remains default-off and disposable-fixture-only.

## M2 restricted Linux file chooser

`database.sqlite-file-fixture.v1` is negotiated separately, under the same
experiment flag on Linux. `database.openSqliteFile({})` calls the injected
Electron native chooser; cancellation returns null. No plugin path is accepted.
Only direct regular `.sqlite`/`.db` files under the fixed evidence directory
`/workspace/agent-tools/database/m2-chooser/fixtures/` are admitted. This is not
a general user database opener. This M2 directory still exposes only ordinary `notes`.

Approval binds realpath, device/inode, size, mtime and ctime. Symlinks,
noncanonical ancestors, hard links, WAL headers, and any WAL/SHM/journal sidecar
are rejected. Checks run after approval and before/after worker open and queries.
Changes invalidate sessions. These checks detect stable path/content changes;
they do not eliminate native pathname-open TOCTOU/ABA races against hostile
local writers. Keep the directory trusted and disposable.

The result has only an opaque handle, required revision, constant display label,
engine, fixture and readOnly flags. File requests must echo the revision; memory
requests remain backward compatible. Owner/runtime/source checks still apply.
The distinct read resource is `sqlite:disposable-file`. File writes are denied
before any write grant/review and independently by the worker, SQLite read-only
open and query_only. Defensive mode, trusted_schema off, a 100 ms busy timeout,
existing result limits and worker deadlines apply. Cancellation kills the worker;
it does not delete the fixture file. Close can release a target after deletion.

Tests cover chooser cancellation, feature negotiation, file read/close/reap,
read-only defenses, revisions/ownership, chooser/approval/worker-boundary swaps,
content changes, deletion, sidecar gates and an external-process exclusive lock.
WAL correctness, corrupt files, concurrent sidecar races, hostile filesystem
writers, arbitrary schemas, file writes and hard resource isolation remain
unqualified. PostgreSQL/MySQL and other platforms are out of scope.

## M3b readonly multi-table fixture

The same chooser additionally admits direct regular `.sqlite`/`.db` files under
`/workspace/agent-tools/database/m3b-multitable/fixtures/`. No configurable root,
plugin-supplied path or arbitrary user-file admission is added. All M2 identity,
link, sidecar, permission, revision, worker-open and saved-reopen checks apply
unchanged. The new directory is trusted, synthetic evidence only; the old M2
directory and memory fixture remain notes-only. `openFixture` still opens memory;
`openSqliteFile` opens the new file through the existing host chooser.

Only this new directory enables discovery of ordinary tables and views in `main`.
The authorizer reads only that discovered object set; `sqlite_*`, PRAGMA, unsafe
functions, virtual/shadow tables and all file writes remain unavailable. View
queries also authorize their underlying reads/functions. Generated columns are
not qualified. Discovery fails closed above 32 objects, 32 columns/object or
96 KiB serialized metadata, or above the contract's identifier/type limits.
Existing query deadlines, row/byte limits and kill/reap behavior are unchanged.

`DatabaseSchemaResult.tables` now holds up to 32 table/view objects. Optional
`kind` distinguishes them (absent means table for legacy hosts); optional column
`nullable` reports SQLite NULL acceptance, including rowid aliases, ordinary
nullable primary keys, STRICT and WITHOUT ROWID tables. View nullability is
omitted, not inferred. No DDL, index details or defaults are returned. Existing
single-table responses remain valid; paired host/plugin builds are required for
the expanded schema response. There is no second private structure API.

The disposable `commerce.sqlite` fixture and reproducible creation helper live
under the M3b evidence directory. It contains `customers`, `products`, `orders`,
`order_items` and view `order_totals`. Its SHA and test results are recorded in
`fixture.json` and `astra-m3b-multitable-report.md` in the evidence workspace.
Native full-host GUI/chooser/keychain/IME acceptance remains the next gate.
