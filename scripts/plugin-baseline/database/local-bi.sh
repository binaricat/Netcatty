#!/usr/bin/env bash
# Run only against an isolated loopback Ollama server with local model weights.
set -euo pipefail
binary="${1:?path to the GPUI test binary}"
port="${NETCATTY_TEST_LOCAL_QWEN_PORT:?set the port of the isolated local instance}"
root="$(cd "$(dirname "$0")/../../.." && pwd)"
[[ -x "$binary" ]]
node - "$port" <<'JS'
const assert = require('node:assert/strict');
const port = Number(process.argv[2]);
assert(Number.isInteger(port) && port > 0 && port <= 65535);
(async () => {
  const url = 'http://127.0.0.1:' + port + '/api/tags';
  const response = await fetch(url, { redirect: 'error', signal: AbortSignal.timeout(5000) });
  assert(response.ok);
  const { models } = await response.json();
  const base = models.find(m => m.name === 'qwen3:1.7b');
  const local = models.find(m => m.name === 'netcatty-qa:latest');
  assert.equal(base?.digest, '8f68893c685c3ddff2aa3fffce2aa60a30bb2da65ca488b61fff134a4d1730e7');
  assert(local && !local.remote_host && !local.remote_model && local.size > 1e9);
  assert.equal(local.details.family, base.details.family);
  console.log('Local model', local.digest);
})().catch(e => { console.error(e); process.exitCode = 1; });
JS
mkdir -p "$root/target/plugin-baseline"
out=$(mktemp -d "$root/target/plugin-baseline/local-bi.XXXXXXXX")
echo "$out"
bash "$root/scripts/plugin-baseline/database/package.sh" "$out"
export NETCATTY_DATABASE_NCPKG="$out/database.ncpkg"
shasum -a 256 "$binary" "$NETCATTY_DATABASE_NCPKG" > "$out/inputs.sha256"
SEED=0 "$binary" --ignored --test-threads=1 --nocapture \
  chrome::plugins::assistant::tests::local_qwen_with_sample_database \
  chrome::plugins::assistant::tests::sqlite_bi_in_a_gpui_window 2>&1 | tee "$out/bi.log"
grep -Fq 'test result: ok. 2 passed;' "$out/bi.log"
