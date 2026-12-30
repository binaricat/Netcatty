# Database 0.3.6 InfluxDB 1.8 point checks

Use the original V1 package and a test binary built from the GPUI checkout. Run only with local Docker. The commands check the pinned image is cached. Each run uses a new container on a random loopback port, an empty profile and the V1 SQL workbench.

```bash
set -eu
base="$PWD/target/plugin-baseline"
out="$(mktemp -d "$base/influx-points.XXXXXX")"
docker image inspect influxdb@sha256:299ebda2c7e308dbef42e26ac9b8fd1d9b3bcb8a0aee80c6509aa0219c1d0290 >/dev/null
python3 -B scripts/dev-macos.py test --offline --print-test-binary >"$out/build.stdout"
cp "$(tail -1 "$out/build.stdout")" "$out/test"
export NETCATTY_TEST_BINARY="$out/test" NETCATTY_SOURCE_PACKAGES="$base/live343"
node scripts/plugin-baseline/db/native.mjs influxdb
node scripts/plugin-baseline/db/influx-observer.mjs
# Optional exit check on macOS
NETCATTY_NATIVE_LEAKS=1 node scripts/plugin-baseline/db/native.mjs influxdb
```

The helper prepares two source points only. The GPUI workbench still creates, lists and drops an empty test database. Then the original editor runs SELECT INTO twice in the source database to create the destination series and overwrite a single point. It sends a timestamp-specific DELETE. Each step reads the destination through the editor. The independent observer also reads the server every 25 ms and checks the remaining point again after exit.

| Action | 2026-01-01 midnight UTC | 2026-01-02 midnight UTC |
|---|---|---|
| Copy from seed | 37, before | 120, keep |
| Overwrite first timestamp | 53, 已编辑 | 120, keep |
| Delete first timestamp | absent | 120, keep |

This covers native InfluxQL commands in the V1 window. Preparing the source through the HTTP write endpoint is a test setup step. The run does not exercise direct line-protocol input in the UI, inline grid editing, InfluxDB 2 or InfluxDB 3.

## Recorded run

The `target/plugin-baseline/ob356` directory contains the isolated `test356` run against InfluxDB 1.8.10. The original editor and independent observer checked the three states (`witness.log`). The checked-in scripts were rerun separately with the same result (`observe.log`, `final.log`). The final readback check correctly rejected an empty series, an omitted deletion and an incorrectly overwritten neighboring point (`negative.log`). The exit check reported zero leaked bytes with restricted process inspection (`leaks.log`).

The same directory contains a separate feasibility probe for the remaining OceanBase Oracle-mode entry. On an internal network without published ports, the locally cached OceanBase CE 4.3.5.6 image reported MYSQL for every tenant. A request to create a disposable Oracle-mode tenant returned error 1235 (0A000) explicitly rejecting Oracle mode (`internal.sh`, `internal.log`). This observation is specific to the installed image. The Oracle-mode GPUI entry remains unverified.

## Multiple InfluxQL series and Flux tables

Run the following commands from the GPUI root with a UI test binary and both package directories. The fixture listens on a random loopback port. The original mode checks that the first header incorrectly limits both results to two columns. The repaired mode requires three columns, including the later station names 西站 and 北站.

```bash
export NETCATTY_TEST_BINARY="$testbin"
NETCATTY_SOURCE_PACKAGES="$original" python3 -B scripts/plugin-baseline/db/influx-columns.py original
NETCATTY_SOURCE_PACKAGES="$repaired" python3 -B scripts/plugin-baseline/db/influx-columns.py repaired
```

The fixture responds to a v1 ping, an InfluxQL request and an explicit Flux query in the same GPUI connection. It does not start a real database or exercise v2 authentication. The HTTP driver tests in `influx-columns.patch` check row alignment, missing fields, duplicate tag and field names, CSV defaults, multiline values, truncation and the sparse expansion limit. Both the driver tests and the repaired window case run with `NETCATTY_UPGRADE_CHECKS=1` in `build-repaired.sh`.

## InfluxDB 2 live authentication and Flux grid

Use the running Apple Container service with the cached Alpine arm64 image pinned in [influx2-live.mjs](influx2-live.mjs). Use a disposable directory for the [InfluxDB 2.7.11 Linux arm64 archive](https://github.com/influxdata/influxdb/releases/tag/v2.7.11) and verify it before extraction. From the GPUI checkout, set `testbin` to the current UI test binary and `original` and `repaired` to their package directories.

```bash
set -eu
tmp=$(mktemp -d)
(
  cd "$tmp"
  curl -fsSL https://dl.influxdata.com/influxdb/releases/influxdb2-2.7.11_linux_arm64.tar.gz -o dist.tar.gz
  echo '3bdc8b84fb9c54dd04a5cea0d1900e93cd336ef01a7fddcad4ac53ce7ef8a09f  dist.tar.gz' | shasum -a 256 -c -
  tar -xzf dist.tar.gz influxdb2-2.7.11/usr/bin/influxd
)
export NETCATTY_INFLUXD="$tmp/influxdb2-2.7.11/usr/bin/influxd" NETCATTY_TEST_BINARY="$testbin"
NETCATTY_SOURCE_PACKAGES="$original" node scripts/plugin-baseline/db/influx2-live.mjs original
NETCATTY_SOURCE_PACKAGES="$repaired" node scripts/plugin-baseline/db/influx2-live.mjs repaired
```

The helper verifies the executable digest and sends it over stdin into a fresh VM. It creates a temporary organization and bucket, seeds two points by HTTP, checks anonymous denial and rejected SQL UPDATE, and compares independent Flux reads before and after GPUI. The original control expects a false positive for an invalid token and an editable grid. The repaired case requires a failed connection test, a successful query using the corrected token and a read-only grid. After disabling and enabling the package it checks a fresh sum, verifies protected token storage and clears the token on the next activation. The build script can run the repaired case with `NETCATTY_INFLUX2_CHECKS=1`. This covers local token authentication and reads. It does not test Cloud, OAuth, line-protocol writes from the workbench or a full application restart.

### Restricted bucket reader

With the same environment, use `NETCATTY_INFLUX2_SCOPE=fixed` for a reader authorized only for the probe bucket. To reproduce the false positive, use `prior` with a package built through `influx2-access.patch` before applying `influx2-scope.patch`. Both use the repaired package mode because the original 0.3.6 package has a separate health-only credential check.

```bash
NETCATTY_INFLUX2_SCOPE=prior NETCATTY_SOURCE_PACKAGES="$prior" node scripts/plugin-baseline/db/influx2-live.mjs repaired
NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_SOURCE_PACKAGES="$repaired" node scripts/plugin-baseline/db/influx2-live.mjs repaired
```

Each invocation creates an independent VM. The setup token creates a second bucket and a read-only authorization. Only the restricted token goes to the GPUI connection form. Verify the private bucket is invisible to the reader, the API rejects a write, and the UI rejects the private bucket and the absent organization. Correct both fields in the same form, connect, read, reactivate the package, run a fresh sum and clear the token. The build flag `NETCATTY_INFLUX2_CHECKS=1` runs both the standard and restricted cases.

### Bucket catalog across empty pages

Use the same Linux server and package paths as above. Use the package through `influx2-scope.patch` as the prior control and the package through `influx2-catalog.patch` as the fix.

```bash
NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_INFLUX2_CATALOG=prior NETCATTY_SOURCE_PACKAGES="$prior" node scripts/plugin-baseline/db/influx2-live.mjs repaired
NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_INFLUX2_CATALOG=fixed NETCATTY_SOURCE_PACKAGES="$repaired" node scripts/plugin-baseline/db/influx2-live.mjs repaired
```

The helper creates 210 intervening buckets in a fresh guest and gives the reader access only to probe and zzz_remote. Direct requests at offsets 0, 100 and 200 return probe, an empty page and zzz_remote respectively. None has a next link. The GPUI check requires exactly the two authorized choices, switches to zzz_remote, opens remote_sample and verifies 北区 and 7081, closes it and switches back before the usual query and restart checks. This third instance is included in `NETCATTY_INFLUX2_CHECKS=1`.

The driver uses the first visible name in descending order as its stopping point for ascending pagination. All requests stay on the configured endpoint and share a single timeout. Each direction is bounded to 100 pages of 100 entries. This case uses a named starting bucket. See the additional test below for an empty starting field.

### No starting bucket

Use the repaired package through `influx2-discovery.patch`. Set the same binary and package paths as above.

```bash
NETCATTY_INFLUX2_UNTARGETED=1 NETCATTY_INFLUX2_CATALOG=fixed NETCATTY_INFLUX2_SCOPE=fixed NETCATTY_SOURCE_PACKAGES="$repaired" node scripts/plugin-baseline/db/influx2-live.mjs repaired
```

The fixture places 105 hidden buckets before and 105 after the two readable ones. Both end pages are empty. Offsets 0, 100 and 200 must yield no rows, the two allowed names and no rows respectively. The reader clears the starting field, corrects the organization, opens both grids and reconnects. Verify that the saved field remains empty. The same VM also issues a token with write access only to the private test bucket. In a separate GPUI profile check that it gets no readable choices and record the time to open the SQL editor. No write is requested from that profile.

An empty page can represent either a permission gap or the end of the list. When both initial pages are empty and no starting name was given, allow up to 1.5 seconds of additional reverse lookup within the shared deadline and page bound. Once a name is found, normal forward pagination resumes. Catalogs beyond those bounds can still require an explicit starting bucket.
