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

## Gate C held identity and strict WAL rejection (Linux)

The implementation now supersedes M2's pathname-only identity checks for
fixture inode binding. `database.sqlite-fd-identity.fixture.v1` is advertised
with the existing default-off Linux file experiment. All file operations use
this hardening, including callers that only negotiate the earlier file feature;
there is no pathname-only fallback or new plugin-supplied path field.

Admission walks directories using held O_DIRECTORY|O_NOFOLLOW descriptors and
opens the main file O_RDONLY|O_NOFOLLOW. The main descriptor stays held across
approval and the session and is inherited by the worker as fd 4. Validation uses
fstat plus pathname/ancestor checks, link count, bounded size (32 MiB maximum),
mtime/ctime and SHA-256 through the held fd. Fingerprinting catches same-size
rewrites even on filesystems whose timestamps do not advance between writes.
Old saved identities without a fingerprint remain readable; a successful reopen
acquires a fingerprint for the session, and new saves include it. Persisted
records and public responses never contain descriptors.

SQLite canonicalizes `/proc/self/fd/4` back to a pathname. The worker therefore
also audits its newly opened native regular-file descriptors immediately after
DatabaseSync construction, before schema/data operations. Exactly one must
match the held inode and metadata. An unexpected descriptor or identity fails
closed. The verified native descriptor is checked around operations as well.
Holding the original inode prevents inode-reuse ABA; the native-fd audit catches
a substituted open even if the pathname has already been restored. This is
verified-inode reopening, not a custom fd-native SQLite VFS. A rejected native
open can transiently touch a replacement pathname; it cannot publish its schema
or rows. Procfs/kernel integrity and trusted single-purpose worker code are
assumptions, not an arbitrary-user-file safety claim.

Identity checks no longer reopen and close the main inode, which would release
all POSIX locks for that inode in the checking process. Tests retain a shared
SQLite transaction through 100 identity checks while a separate process fails
three exclusive-lock attempts at the 100 ms busy timeout, then succeeds after
rollback. Session close/cancel/deadline kill and reap the worker; the host closes
its held descriptors. Pending permission abort/revoke/shutdown also closes them.

WAL remains explicitly rejected: no live-reader feature is advertised. WAL
headers and any WAL/SHM/rollback-journal entry, including dangling and external
symlinks, are rejected through the held main/directory identities. Tests include
prepared WAL files and concurrent hostile sidecar replacement. No checkpoint,
recovery, live WAL or atomic snapshot is qualified. In particular, raw in-place
writes that ignore SQLite advisory locking can race inside a native call;
pre/post validation is not an atomic content snapshot and cannot prove zero SHM
side effects during an adversarial journal-mode transition. A qualified VFS or
immutable snapshot design is still needed for that stronger guarantee. Boundary
rewrite/truncate races fail closed; this is not a guarantee against content being
changed and restored entirely within a native call and filesystem timestamp tick.

The fixed M2/M3b directories, mock-only AI, readonly file surface and existing M1
resource/parent-death limitations remain. General user files and other platforms
are not admitted by this gate.

## Gate E stable WAL fixture snapshots (Linux, opt-in)

`database.sqlite-wal-readonly.fixture.v1` is advertised only with the same
Linux, default-off database file experiment. The plugin negotiates it optionally;
callers without it retain the Gate C WAL-header and all-sidecar reject lane.
There is no new path input or public contract/SDK shape. This supersedes the
blanket WAL non-claim above only for a stable prepared fixture snapshot. It is
not a native live connection to a changing WAL database.

The host retains the original main fd and ancestor descriptors. It also retains
no-follow, read-only WAL and optional SHM fds; each must be a regular singly linked
file in the same fixed fixture directory. Inode, size, timestamps, SHA-256 and
namespace checks cover admission, approval, snapshot construction, worker entry
and result publication. Absence of SHM is bound too. Rollback journals, missing
WAL, links, replacement, changed contents and unsupported files fail closed.
Saved metadata adds optional sidecar identities; older rollback records remain
readable. A changed saved WAL must be selected and saved again.

Bounded source buffers must match the captured hashes. The snapshot builder
validates WAL version, page size, salts and rolling checksums, requiring complete
frames and a final commit. It overlays the committed pages in a derived image;
only that image's journal-version bytes change to rollback mode. Partial tails,
uncommitted tails, stale reset frames, inconsistent headers and images over
32 MiB are rejected, not recovered. Main, WAL and optional SHM each have a 32 MiB
limit. Checksums follow [SQLite's WAL format](https://sqlite.org/fileformat2.html#walformat).
They detect corruption; they do not authenticate an attacker-controlled database.

The derived image is an exclusively created mode-0600 disposable fixture in the
same allowlisted directory. Its separate held fd is inherited as fd 5 and audited
against SQLite's native fd before schema/data statements. Source main remains fd
4, source WAL fd 6, optional SHM fd 7. SQLite never opens the source main or its
sidecars on this lane. SHM is fingerprinted, never interpreted, copied, mapped or
written. Tests prove unchanged source bytes and committed WAL rows for the
prepared notes/commerce corpus, and no snapshot SHM creation on these inputs.
The existing authorizer, defensive mode, query_only, trusted_schema off, output
limits and worker deadline remain. Close/cancel/revoke/deadline reap the worker,
close retained fds and unlink the owned derived image. A host crash can leave a
mode-0600 derived fixture; crash cleanup/recovery is not qualified.

The session does not refresh. Any detected source or sidecar change invalidates
it; reopen explicitly. No coordinated concurrent writer/reader, checkpoint,
recovery, custom VFS, SQLCipher or general user-file support is claimed. Acquisition
is not an atomic multi-file filesystem snapshot. Pre/post checks retain C's
residual for fully restored in-place content changes inside a timestamp tick,
and derived-image native reopening retains C's pathname/native-call residuals.
Thus this does not claim zero side effects under arbitrary hostile in-place
journal-mode transitions on the derived image. A new general user-file gate would
still require stronger isolation/VFS qualification. The parser handles a narrow
stable format subset, not a broad malformed-database or crash-recovery corpus.
Snapshot preparation runs bounded synchronous work on the host before the worker
deadline; M1 native CPU/memory quotas and event-loop overload remain unqualified.
Gate D's optional unexecuted host AI drafts are unchanged; the earlier mock-only
AI note is historical, not a rollback of Gate D.

Derived-image creation and cleanup use the retained fixture directory fd, not
mutable ancestor paths. Creation is exclusive; unlink occurs before releasing
that directory fd. If hostile replacement/permissions prevent unlink, fds still
close and no recursive deletion is attempted; an artifact may remain. Renamed
ancestor paths invalidate the source identity; no atomic namespace guarantee is
claimed beyond confinement to the retained original fixture directory inode.

## Gate F concurrent fixture writer qualification (Linux, opt-in)

`database.sqlite-wal-concurrent.fixture.v1` is an additive qualification marker,
only advertised alongside Gate E and the default-off Linux file experiment.
Gate E remains the admission switch; F alone cannot enable WAL. No new public
wire shape, plugin path input, native source connection or write capability is
introduced. English/zh-CN notices require both E and F. The C/E parser, permission and result-publication checks are unchanged; the
identity admission fence below additionally addresses a same-tick ABA failure.

A test-only separate-process writer (`scripts/sqlite-wal-concurrent-fixture.cjs`)
creates unique synthetic notes files inside the existing M2 fixture directory.
It keeps SQLite open with automatic checkpoints disabled. With a real host
snapshot session open, repeated reads return the same committed rows until a
source change is observed. Six acknowledged commits invalidate six old handles;
each fresh explicit chooser admission after writing pauses reads the new rows.
This is reselection into a new session/revision, not an in-session re-snapshot,
automatic retry or live refresh. Existing saved fingerprints reject changed
sources and require reselection/saving again. No availability promise is made
while writing continues or capture races with changes.

Commits after host preflight, during a CPU-observed native query, and between
worker result and host publication reject without returning stale rows. Detection
occurs at operation/publication boundaries, not through a background watcher.
An invalidated handle closes, kills/reaps its worker, releases held fds and
removes its derived image. Already displayed rows are historical; they are not
a continuously current view. Starting BEGIN IMMEDIATE can itself modify SHM and
invalidate a session before any row is committed. This conservative rejection
is intentional. Replacing either sidecar while a source write transaction is
held still fails at worker validation; C/E hostile-link/ABA tests remain required.

Held source fds do not establish native SQLite WAL read transactions. They do
not block or coordinate source writers/checkpoints. A second writer gets
SQLITE_BUSY (code 5) at the configured 100 ms busy timeout while the first holds
BEGIN IMMEDIATE, including across repeated host identity checks. It commits
after explicit rollback; that change invalidates the reader. Product timeout,
generic bounded SQL errors and no-automatic-retry policy are unchanged. C's
separate-process rollback shared/exclusive lock tests still apply independently.

PASSIVE/FULL/RESTART/TRUNCATE checkpoints on this narrow corpus complete with
busy=0 and invalidate the old reader. This proves rejection of observed changes,
not supported checkpoint/recovery operation or compatibility of reset WAL files.
A truncated WAL is rejected on fresh admission. Crash recovery, interrupted
commits, live refresh, continuous-writer capture, broad malformed inputs,
cross-platform locks, custom VFS and general user-file admission remain next
gates. Source SHM is still never natively opened by the product reader. C/E's
non-atomic capture, fully restored within-boundary content ABA, native snapshot
reopen, host-crash cleanup and M1 resource/parent-death residuals are retained.


Electron verification exposed an E regression: a sidecar renamed away and back
with identical bytes could retain the captured ctime within one filesystem tick.
Admission now keeps the original identities but waits until the newest captured
ctime is at least 50 ms old, then revalidates the full held set. A required wait
above 100 ms or a backward clock during the wait rejects and closes the fds.
This performs no source writes, metadata updates or descriptor reopening. The
original E ABA test is unchanged; an additional 36 immediate same-inode,
same-byte main/WAL/SHM rename/restore attempts reject. This fence is qualified on
the fixed Linux evidence filesystem, not coarse/foreign filesystems, wall-clock
rollback or privileged metadata manipulation. It is not an atomic snapshot or
namespace-history monitor. Admission may synchronously wait up to 100 ms before
the worker deadline; M1 event-loop/resource limitations remain explicit.

## Gate G post-checkpoint fresh selection (Linux, opt-in)

`database.sqlite-wal-checkpoint.fixture.v1` is a qualification marker advertised
only with the default-off Linux file experiment and E + F. E still controls WAL
admission; G alone cannot enable it. No identity, parser, worker, public wire,
source write, path input or admitted-root change. The optional English/zh-CN
notice requires file + E + F + G. Earlier E/F checkpoint non-claims describe
those gates; G adds only the following measured fresh-admission slice.

On the owned M2 notes corpus, four additional commits produce six exact rows and
five WAL frames. PASSIVE/FULL/RESTART each report busy=0, log=checkpointed=5.
The original session invalidates, its worker is reaped and derived image removed.
After writing pauses, three explicit fresh chooser opens per mode read the exact
schema and six committed rows through E's existing verified snapshot. All source
main/WAL/SHM hashes stay unchanged and fd counts return to baseline. This does
not preserve old handles or provide a checkpoint RPC, live refresh, automatic
retry or in-session re-snapshot. Saved fingerprints still require reselection.

TRUNCATE reports zeroes and leaves an empty WAL: fresh selection rejects it.
One subsequent committed insert creates a complete valid WAL that fresh selection
can read (three rows). RESTART followed by a shorter WAL epoch leaves older
physical frames on this corpus: the strict full-stream parser rejects the stale
salts instead of silently ignoring the tail. No stale-tail skipping was added.

The test-only F writer also spills 128 uncommitted synthetic rows with an eight
page cache, then is killed with SIGKILL after acknowledgement. The 8,272-byte
committed prefix remains intact inside a 519,152-byte WAL; its terminal frame
has no commit marker. Both this actual uncommitted tail and a copy of that state
with the final 17 bytes removed reject before any session publication. A native
SQLite oracle recovers separate disposable copies to exactly three committed
rows and passes integrity_check. The original source remains untouched. The
reset/stale-tail oracle recovers seven rows while the product rejects. These
are specific recoverable-input **reject** tests, not product crash recovery,
salvage, durable power-loss simulation or broad malformed-database support.

Held product fds still do not coordinate source checkpoints. With another native
connection holding BEGIN IMMEDIATE, PASSIVE reports busy=0; FULL/RESTART/TRUNCATE
report busy=1 (log=checkpointed=1). Backfill can change the source even when busy,
so the old reader invalidates. After explicit rollback the checkpoints succeed.
F's independent writer SQLITE_BUSY test and C's rollback lock test still apply;
no automatic retries, new public BUSY code or cross-platform claims.

Remaining gates: broader checkpoint/reset availability and actual recovery/tail
salvage, continuous-writer capture/live refresh, broader admission, malformed DB
corpus and cross-platform locks. C/E/F hostile-sidecar, native-inode and ABA guards
are unchanged. All prior non-atomic capture, native reopen, host-crash cleanup,
timestamp-filesystem and M1 resource/parent-death residuals remain. Evidence and
reproducible tests: `electron/plugins/sqliteFixtureService.test.cjs` (Gate G),
`scripts/sqlite-wal-concurrent-fixture.cjs`, and
`/workspace/agent-tools/database/gate-g-checkpoint-recovery/`.

## Gate H bounded writer pause / verified capture (Linux, opt-in)

`database.sqlite-wal-capture.fixture.v1` is a qualification marker alongside
file + E + F + G under the same default-off Linux experiment. It is deliberately
not a live-refresh feature. No admission root, RPC/SDK shape, source write,
identity/parser/worker check or saved-fingerprint policy changes. E remains the
WAL admission switch; H alone cannot admit WAL. Plugin en/zh-CN notices require
all dependencies and describe pause, fresh selection and historical rows.

The test-only F/G writer now has an autonomous timer lane (20-500 ms between
commits, 1-128 commits per run), pause/resume/status acknowledgements and bounded
progress waits. It retains one process and native connection across three
capture windows. Autonomous commits happen before and after each window. The
cooperating writer pauses only from capture through final read publication;
explicit chooser selection creates a new handle/revision, returns exact schema
and all committed notes, and preserves main/WAL/SHM hashes. Resuming commits
invalidates the old session and removes its worker/snapshot. Close and cancel
return descriptors to baseline. This extends F's individually commanded writes
to an autonomous writer with controlled capture windows, not uninterrupted capture.

Pause is test orchestration, **not a product API or a SQLite lock**. Users must
arrange quiescence externally and select again; the plugin cannot pause a writer.
All writers must remain quiescent through admission and reads. A second writer
can still commit during the first writer's pause and invalidate the session.
Autonomous writes during pending admission or before result publication reject
without publishing a session/rows. Pausing only long enough to copy bytes is
insufficient under E/F's source-validity contract. There is no automatic retry,
in-session refresh, silent handle reuse, polling UI or background watcher.
Already displayed rows are historical until an explicit new selection and read
succeed; they are not continuously current.

PASSIVE/FULL/RESTART/TRUNCATE during a pause still invalidate captured sessions;
G's narrow fresh-admission and empty/stale/interrupted-tail rules remain. H also
tests hostile WAL/SHM replacement during pauses and fresh partial-tail rejection.
C/E/F/G hostile identity, ABA and native lock regressions remain required. A
second native BEGIN IMMEDIATE causes the autonomous writer to report SQLITE_BUSY
(code 5), stop scheduling and perform no retry; only an explicit new test run
after rollback succeeds. Native timeout remains 100 ms. Held source fds do not
coordinate source SQLite WAL writers/checkpoints or prove cross-platform locks.

Next gates: uninterrupted capture and explicit in-session refresh, broader
checkpoint/reset availability and recovery/tail salvage, broader admission,
broad malformed corpus and macOS/Windows locks. All prior M1/C/E/F/G filesystem,
non-atomic capture, fully restored content ABA, native reopen, host-crash cleanup,
native full-GUI/release-build and Gate D SKIPPED_NO_PROVIDER residuals remain.
Evidence/design and exact test counts:
`/workspace/agent-tools/database/gate-h-continuous-writer/`.

## Gate I fixed malformed fixture rejection (Linux, opt-in)

`database.sqlite-malformed-reject.fixture.v1` is a qualification marker advertised
only with the default-off Linux file experiment and C/E/F/G/H markers. It enables
no admission or SQL capability. The safety check applies to all file clients,
including ones without I; absence of the marker is not a bypass. Memory behavior
and public contract/SDK shapes are unchanged.

Before returning a file session, the worker runs host-owned
`PRAGMA main.integrity_check(1)` after defensive, trusted-schema-off and query-only
setup and requires exactly the `ok` result. Native exceptions or non-ok diagnostics
reject initialization. The existing parent deadline/cancellation controls cover
this native scan; identity is checked before/after and again before publication.
For WAL this scans E's verified rollback image, never a native source WAL
connection. Plugin SQL still cannot run PRAGMA. Diagnostics are not exposed.

The fixed corpus has ten malformed variants: zero-length, non-SQLite bytes,
wrong magic, truncated header, truncated main DB, damaged data leaf with intact
schema/root, inconsistent freelist count, truncated WAL header, partial final
WAL frame, and a checksum-valid WAL with a damaged data leaf. The last variant
proves WAL checksums alone are insufficient. Each rejects at chooser/open with
no returned handle/schema/rows, source mutation, retained worker/fd or derived
image. Early identity rejection is `permissionDenied`; worker integrity and WAL
snapshot rejection are `failedPrecondition` with bounded content-free messages.
Two controls return exact 40/41-row IDs; existing M2/M3b and C/E/F/G/H stay required.
Close/cancel and rejection restore warmed descriptor baselines.

Reproduce the corpus with `node scripts/sqlite-malformed-fixture.cjs > inventory.json`.
The test-only builder creates unique mode-0600 files directly in the existing
M2 allowlist, prints their mutation/size/hash inventory, and never accepts an
output path. No allowlist expansion: the Gate I evidence directory itself is not
admitted. Tests remove owned inputs; retained evidence paths/hashes are recorded
in `/workspace/agent-tools/database/gate-i-malformed-corpus/corpus-manifest.json`.
SQLite-generated WAL salts vary between builds. Mutation recipes are fixed;
checksums in a manifest bind that particular evidence instance. The builder is
not packaged as a product capability.

English/zh-CN UI qualifies only this fixed Linux corpus, with broader corruption
handling and recovery explicitly unqualified. This is not a general corruption
validator, corruption repair, crash recovery, tail salvage or SQLCipher support.
Scanning has native CPU/memory cost under the existing 3-second worker deadline;
M1 hard quotas remain unqualified. No uninterrupted capture, in-session refresh,
automatic retry, broader file admission, lock coordination or macOS/Windows lock
claim. C/E/F/G/H race, ABA, timestamp/native-reopen/non-atomic capture, host-crash
cleanup and D SKIPPED_NO_PROVIDER residuals remain. See the Gate I design/report
for exact evidence, tests and next gates.

## Gate J explicit quiescent WAL session refresh (Linux, opt-in)

`database.sqlite-wal-session-refresh.fixture.v1` adds
`database.refreshSqliteFile(DatabaseHandleRequest) -> DatabaseFileOpenResult`.
The SDK/runtime use the existing canonical request/result shapes; no path is
accepted. All file/C/E/F/G/H/I markers and the default-off Linux database
experiment are required. H remains pause-required; J is **not uninterrupted
capture** or a background live view.

Pause every writer externally through refresh AND reads, then explicitly click
**Refresh WAL fixture**. A still-open WAL session keeps its handle and receives
a new opaque revision, without another chooser. The UI clears all old rows and
schema before requesting refresh, loads schema for the new revision, and runs
SQL only on another explicit action. English/zh-CN describe this requirement.
No polling, automatic retry, product writer pause, AI execution or saved-target
fingerprint update occurs. Old revisions reject. A previously invalidated or
closed session still needs chooser selection; rollback/memory sessions cannot
refresh. A failed admitted refresh closes the session and clears the UI.

Authority remains the old host-held ancestors and main fd. The main identity,
metadata and hash must be unchanged; fresh WAL/SHM must preserve inode/presence,
single-link/no-follow rules, and the entire previous WAL byte prefix. Only
appended complete committed WAL frames qualify. Full fresh C identity/hash/
timestamp-age checks, E strict reconstruction, I integrity scan, worker checks,
and final publication checks remain. Checkpoints, resets, truncation, replaced
files, rewritten prefixes, partial tails and source changes during refresh
reject. Ordinary reads retain their full old-source checks and invalidate on
resumed commits; they never silently rebase. Saved connections retain the old
fingerprint unless separately saved through the existing explicit path.

A candidate worker is linked to the original session while initializing. Query,
schema/save and duplicate refresh reject during the transition. Close/cancel,
abort, revocation and runtime release reap both workers and snapshots. Staging
uses an available slot within the unchanged global eight / runtime two worker
limits; at capacity refresh fails closed. Publication swaps the handle/revision
synchronously after checks. Old worker exit callbacks cannot delete the new
session. Repeated paused refreshes prove exact IDs 1..4, 1..6 and 1..8 with one
chooser and four distinct revisions; resume still invalidates. Lifecycle,
publication mutation, hostile sidecar and restored-name ABA tests run on Node
and Electron with warmed fd/derived-image cleanup checks.

J explicitly authorizes new sidecar bytes and metadata between revisions. It
cannot establish continuous sidecar provenance: a sidecar renamed and restored
before a fresh capture, together with otherwise valid appends, is outside that
claim. Main identity is never renewed. Within captured refresh boundaries,
main/WAL/SHM restored-name ABA still rejects; ordinary C/F checks are unchanged.
Fully restored in-place content ABA, non-atomic capture, native reopen and tested
filesystem timestamp assumptions remain. No cross-platform locking claim.

Next production gates: uninterrupted capture, refresh across broader checkpoint/
reset/recovery cases, broader admission, expanded fixed malformed/fuzz corpus
beyond I and macOS/Windows locks. All M1, C-I and D SKIPPED_NO_PROVIDER residuals
remain except this exact explicit quiescent append-only refresh lane. Earlier
sections describe their original gates; their no-refresh statements are lifted
only when J and every dependency are negotiated. Evidence/design/report:
`/workspace/agent-tools/database/gate-j-uninterrupted-capture/`.
