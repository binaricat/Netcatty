# Database 0.3.6 PostgreSQL connection loss

Run from the GPUI project root, with local Docker and the cached dependencies of the original V1 checkout. Only the generated disposable PostgreSQL container is used. The observer accepts no server address or login.

```bash
set -euo pipefail
docker image inspect postgres:17-alpine@sha256:84962f84a57fd2e6333de040999ad81cb6497e10bbf428579955fec06c5db325 >/dev/null
mkdir -p target/plugin-baseline
out="$(mktemp -d "$PWD/target/plugin-baseline/reconnect.XXXXXX")"
python3 -B scripts/dev-macos.py test --offline --print-test-binary >"$out/build.stdout"
cp "$(tail -1 "$out/build.stdout")" "$out/test"
bash scripts/plugin-baseline/database/package.sh "$out"
export NETCATTY_TEST_BINARY="$out/test" NETCATTY_SOURCE_PACKAGES="$out"
observer="$PWD/scripts/plugin-baseline/db/postgres-reconnect.mjs"
mkdir "$out/source"
git -C ../netcatty-database-plugin archive cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad | tar -xf - -C "$out/source"
cd "$out/source"
npm ci --offline --ignore-scripts --no-audit --no-fund
node --import tsx "$observer" | tee "$out/reconnect.log"
# Optional on macOS
NETCATTY_NATIVE_LEAKS=1 node --import tsx "$observer" | tee "$out/leaks.log"
```

One instance of the original GPUI workbench creates a row and repeats three cycles. For each cycle it begins a transaction, writes a new value, checks the returned cell and issues a uniquely labelled sleeping query. A second client verifies the previous committed value, checks that the sleeping backend has an assigned transaction ID and ends that backend only. The workbench must show the disconnect banner, retain the interrupted SQL through a click on Reconnect, read the previous committed row and save a replacement. The observer rejects extra simultaneous clients and unexpected backend changes.

After recovery the existing workbench tests run SQL and table insert, edit and delete with readbacks. The test checks one host stream after each reconnect, then zero streams and released page and window references on shutdown. The observer verifies the final saved value and absence of other clients before closing itself. This covers an interrupted PostgreSQL query over a direct loopback connection. It does not establish recovery from a whole server outage, from idle or tunnel disconnects, or for other engines. An exit leak check is not a long-running memory measurement.

Local evidence in `target/plugin-baseline/reconnect362` uses the prebuilt `../live343/database.ncpkg` and the extracted V1 sources under `target/v1-design/database`. Run `bash run.sh` there, or `NETCATTY_NATIVE_LEAKS=1 bash run.sh`. Input hashes are in `inputs.sha256`. With PostgreSQL 17.12, `two.log` shows backends 91 → 92 → 93 → 94 and `leaks.log` shows 92 → 93 → 94 → 95 in a separate fresh fixture. Both runs independently read saved-3 and found no remaining workbench clients. The macOS exit report found 0 leaked bytes under restricted process inspection.
