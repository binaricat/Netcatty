# Existing host database port probe

## Scope and honest semantics
Extend Load permitted hosts and the existing Advanced host selector. Ordinary SSH
vault rows remain capability: metadata-only and tunnelAvailable: false. A negotiated
optional portProbe revision binds selection to the current sanitized metadata.
Selection makes no connection. Probe opens TCP sockets only; PROBE_OK means all five
TCP checks completed, not that any database authenticated or an SSH tunnel opened.
No credentials, payload bytes, SQL, or database session handles are involved.

Host-owned ports: 5432 PostgreSQL, 3306 MySQL / MariaDB, 1433 Microsoft SQL Server,
27017 MongoDB, 6379 Redis. Each completed socket check is open (TCP handshake),
closed (ECONNREFUSED), or timeout (local timeout / ETIMEDOUT). Other network/DNS
errors fail the operation as UNAVAILABLE rather than inventing closed results.
Probe is direct from the Netcatty host machine, not through SSH.

## Threat model
A plugin may forge destinations, ports, host IDs, revisions and cancellation IDs,
race vault changes or permission prompts, flood work, or replay another runtime's
operation. The schema rejects extra fields. Only hostId, revision, probeId enter
the probe request; the hostname comes exclusively from the sanitized authorized
vault row. No plugin-selected IP, DNS resolver, port list, SSH key or password.
The existing synthetic row may also be probed but its tunnel descriptor is not
required and does not make TCP results synthetic.

SSRF: this deliberately permits direct TCP connection to a saved host, including
private addresses, on exactly five ports. Vault metadata permission alone does not
silently initiate network activity: the explicit probe additionally requires
host permission database.query.read for database-host:common-ports. No arbitrary
network permission or payload transfer is introduced. Users who can edit trusted
vault metadata control the destination; DNS may change as with normal hostname
connections. This is not a general-purpose destination admission system.

TOCTOU: hash sanitized host metadata into an opaque revision, validate selection
after permission prompts, re-read before each socket and before returning results.
A changed/deleted selected row fails STALE_HOST, an initially unknown ID fails
UNKNOWN_HOST; no successful stale result is published. A change while an already
started TCP handshake is in flight cannot undo that handshake. Runtime/source
identity and revocation guards remain in force throughout.

Bound global and per-runtime operations, two concurrent socket checks per operation,
short per-port timers including DNS, whole-operation deadlines, bounded replay
records. Cancel is runtime/source scoped, idempotent, and remembers cancellation
that overtakes start. Abort destroys sockets, stops later checks, and suppresses
late authorization/results. Runtime release, revocation, lock, and shutdown abort.

## Contract and implementation
Schema authority: packages/plugin-contract/schema/plugin-contract.schema.json.
Feature database.host-port-probe.v1 is optional. Add DatabaseHostPortProbeCapability,
Request, CancelRequest, PortResult and Result. DatabaseHostMeta.portProbe is optional.
Methods probeHostDatabasePorts and cancelHostDatabasePorts pass through SDK,
runtimePeer and host routes to a host TCP service. Result has code, hostId, optional
hostname (only after authorization), synthetic:false, connected:false, ports.
Stable codes: PROBE_OK, UNKNOWN_HOST, STALE_HOST, CANCELLED, DEADLINE_EXCEEDED,
UNAVAILABLE. Protocol/feature/permission/budget violations retain RPC errors.
UI state lives in a separate hook and never changes SQLite session/test state.
Changing selection, reloading, closing/unmounting clears or cancels probe state.
English and zh-CN follow host locale. UI explains services, statuses, origin and
open-port versus authenticated-session/SSH-tunnel distinction.

## Qualification and non-goals
Real prepared fixture: 127.0.0.1:5432 open; 3306/1433/27017/6379 closed. Tests also
cover timeout, cancellation/deadline, stale/unknown hosts, forged fields, feature
and authorization gates, identity isolation, budgets, cleanup, and honest UI.
Existing SQLite and synthetic tunnel tests remain required. Package and React
HTML evidence are recorded; Electron smoke is attempted if practical.

Live SSH-to-PG is secondary and requires a distinct pinned-key host adapter and
host-API proof. Existing manual forward evidence is not host-API live proof.
No generic live database connection UI, production credentials, arbitrary SQLite
files, SQLCipher, AI, ER/history/import-export, or DBX parity changes. Official
DBX ports and upstream tree are untouched.

## Running focused verification

- `NETCATTY_TEST_PREPARED_DB_PROBE=1 node --test electron/plugins/databaseHostPortProbe.test.cjs` includes the already prepared loopback PostgreSQL fixture. Without the flag, this integration test is explicitly skipped; deterministic tests still run.
- `node --test electron/plugins/sqliteFixtureService.test.cjs electron/plugins/databaseTunnelTest.test.cjs electron/plugins/runtimePeer.test.cjs` covers routes, SQLite and synthetic regressions.
- `npm run test:plugin-contract` and `npm run check:plugin-contract` cover schema/SDK authority and drift.
- The plugin React lane accepts `NETCATTY_TEST_PREPARED_DB_PROBE=1` to render actual host RPC/TCP results, with permission decisions and vault rows injected for the fixture. This is not native vault/permission UI automation.

The full host experiment still requires `NETCATTY_EXPERIMENTAL_DATABASE=1` and an
available SQLite fixture runtime. Port probing does not require the synthetic
tunnel flag. User-facing host matches are limited to 20 with filtering so five
probe results fit the host remote-DOM budget over a populated workbench.

Live qualification remains BLOCKED at the plugin host API. A separate task
host-side diagnostic verified pinned SSH authentication and PostgreSQL SELECT 1
through a fixed forward using existing ssh2 plus fixture psql, including rejection
of a deliberately wrong pin. It is not a shipped live adapter or RPC. Required
follow-up: a separate live capability/result schema, host-owned credential and
session lifecycle, PostgreSQL driver/typed result path, and RPC-bound end-to-end
proof. The synthetic adapter and SYNTHETIC_OK semantics remain unchanged.
