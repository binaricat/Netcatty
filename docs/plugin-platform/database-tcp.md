# Host-owned database TCP sessions

The existing `NETCATTY_EXPERIMENTAL_DATABASE=1` gate now advertises the optional
`database.tcp.v1` capability. It does not enable the optional SSH fixture.
`database.openTcp` is part of the public plugin contract and SDK. Requests and
responses are schema validated. Browser plugins remain offline; only the host
opens sockets after `database.query.read` approval for `database:tcp`.

The reviewed registry is `packages/plugin-contract/schema/database-drivers.json`.
Contract generation copies it into the packaged host, and `--check` checks drift.
It records the source mapping, fields, category, port, wire family and qualification.
SQL dialect similarity alone is insufficient: notably GBase requires its vendor
driver in DBX and remains catalog-only here. GoldenDB's DBX agent explicitly uses
`jdbc:mysql`; MariaDB/TiDB/OceanBase profiles use MySQL. PG-compatible profiles
remain best-effort aliases, with vendor-specific authentication unsupported.

PostgreSQL supports SCRAM-SHA-256 with server proof validation, MD5 and password
authentication. MySQL supports native password and caching SHA authentication;
full caching SHA password exchange requires verified TLS. Unknown authentication
methods fail closed. No authentication plugins, local-file requests, JDBC clients,
URLs, socket paths or dynamically loaded modules are accepted from plugins.

Non-loopback targets require TLS with system certificate verification. Cleartext
transport is restricted to literal `127.0.0.1` and `::1`. Custom trust stores,
client certificates, SSH forwarding and production compatibility qualification
are outside this implementation. The existing optional pinned SSH PG test is
unchanged and is not a general database session.

Network sessions are read-only and temporary. Passwords travel only in the open
request and are never written to metadata or returned; only owner-scoped handles
are returned. TCP sessions cannot be saved through the SQLite saved-connection
API. Runtime release, source changes, revocation, app lock, cancellation, deadline
and idle expiry close resources. Opens are limited to eight globally and two per
runtime, with bounded packet sizes and independent operation deadlines.

Existing `readSchema`, `query`, `cancel` and `close` dispatch by opaque session
ownership. Metadata covers the current schema/database, bounded to the public
contract. Queries use anonymous `?` bindings; PostgreSQL converts these to protocol
parameters, MySQL converts string values to UTF-8 hex literals. Multiple
statements, comments, dollar quoting and backslash escapes are rejected in this
small SQL surface. Queries run inside server read-only transactions. Write mode,
file export clauses and selected side-effect functions are rejected. Result bounds
are enforced before crossing the plugin boundary. Oversized or invalid results
fail closed. Use a database account with SELECT grants for an additional server
boundary; read-only transactions do not prohibit every possible server function.

SQLite workers, file identity/WAL guards, opaque secret storage, saved fixtures,
write review and insert-only AI drafts retain their existing boundaries.

Focused tests:

```sh
NETCATTY_TEST_DATABASE_FIXTURE=/absolute/disposable/connections.json \
  node --test electron/plugins/databaseTcpService.test.cjs
```

The file contains `postgres` and/or `mysql` entries matching
`DatabaseTcpOpenRequest`. Do not log its contents. Without a fixture the actual
engine test emits an explicit skip. The T306 evidence contains local preparation,
cleanup, native Electron and fixture status scripts. PostgreSQL is qualified
against the prepared loopback server. MySQL has an implemented wire path but
remains unqualified until a real local MySQL/MariaDB fixture is available.
