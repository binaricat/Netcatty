# Live SSH PostgreSQL fixture (experimental gate B)

`database.host-live-ssh-pg.fixture.v1` is optional and off by default. Enable both
`NETCATTY_EXPERIMENTAL_DATABASE=1` and
`NETCATTY_DATABASE_LIVE_SSH_PG_FIXTURE=1` to advertise it when the experimental
database runtime is available. The fixture row is host-owned; ordinary vault
hosts remain metadata-only with `tunnelAvailable:false`, even at the same address.

This development gate is intentionally tied to the prepared fixture at
`/workspace/agent-tools/database/existing-host-probe/fixture`. It installs nothing.
The host reads its mode-600 `ssh/id_ed25519` and `pg-connect.env` into
PluginSecretStore, and uses its `pg/pgsql/bin/psql` client. Secure OS storage is
required; `basic_text` is rejected. No secret value is exposed to the plugin.
Fixture references use a host-only source namespace, so plugin secrets RPC cannot
replace or resolve them. Encryption and source ownership continue to be enforced
by PluginSecretStore.

The host fixes SSH to `127.0.0.1:2222` / `smoketest`, pins SHA256
`b9cebvdhVKqAto25HDIEv+hOU6v3LM86OOvQDQLyVe0` before authentication and forwards
only to `127.0.0.1:5432`. PostgreSQL is fixed to `nc_probe` / `nc_db_probe`. The
plugin cannot supply SQL, network targets, users, keys, passwords or file paths.
The host-side psql process has a minimal environment, ignores startup files and
executes only `SELECT 1`. PG traffic runs inside the authenticated SSH forward.

1. `listHostsForDatabase` returns an optional `liveSshPg` fixture descriptor and
   revision; selecting it does not connect or access secrets.
2. `openHostLiveSshPgFixture({hostId, revision, openId})` authorizes vault metadata,
   secrets and database read access to `database-host:live-ssh-pg-fixture`.
   The host checks revision and runtime identity around prompts, before dialing
   and before returning proof. Only authenticated `SELECT 1 = 1` can return
   `LIVE_OK`, `connected:true`, `fixture:true`, and a session ID.
3. `closeHostLiveSshPgSession({sessionId})` is owner-scoped and idempotent. Its
   closed acknowledgement waits for the PostgreSQL process and listener cleanup.
   `cancelHostLiveSshPgFixture({openId})` cancels pending work or closes that open's
   resource and remembers cancellation overtaking open.

Sessions expire after 30 seconds. Opens have a 15-second deadline; pending and
retained resources share an 8-global/2-per-runtime budget. Runtime release,
revocation, lock, shutdown and transport failures clean resources. No general SQL
query method is exposed. The plugin immediately closes successful sessions and
shows a completed fixture live-test result without changing SQLite connection
state. Synthetic `SYNTHETIC_OK` and TCP `PROBE_OK` retain their existing meanings.

Run the prepared-fixture integration tests explicitly:

```sh
NETCATTY_TEST_LIVE_SSH_PG=1 node --test electron/plugins/databaseHostLiveSshPg.test.cjs
```

Node tests use an explicitly identified AES-GCM test backend for PluginSecretStore;
they do not qualify native safeStorage. A real desktop secure backend is required
for native use. No production hosts, arbitrary SQLite admission, MySQL, SQLCipher,
AI, history, import/export or ER features are included.
