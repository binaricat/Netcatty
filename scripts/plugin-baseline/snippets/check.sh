#!/bin/bash
# Build a snippet provider using the public SDK and install it in an isolated test window.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
bin=${1:?Pass the absolute GPUI test binary}
sdk=${2:-"$root"}
mkdir -p "$root/target/plugin-baseline"
run=$(mktemp -d "$root/target/plugin-baseline/snippets.XXXXXXXX")
echo "$run"
cd "$root/crates/netcatty-transport/src/plugin_host/qjs/snippets/fixture"
shasum -a 256 netcatty.plugin.json main.js >"$run/original.sha256"
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" "$PWD" "$run/snippets.ncpkg"
shasum -a 256 -c "$run/original.sha256"
mkdir "$run/profile"
export HOME="$run/profile" TMPDIR="$run/profile" CFFIXED_USER_HOME="$run/profile" SEED=0
export NETCATTY_TEST_SNIPPET_NCPKG="$run/snippets.ncpkg"
export NETCATTY_SNIPPET_EXPECTED="$run/electron.json"
fixture="$PWD/netcatty.plugin.json"
cd "$sdk"
node --import tsx --input-type=module - "$fixture" >"$NETCATTY_SNIPPET_EXPECTED" <<'JS'
import {readFileSync} from 'node:fs';
import {handlePluginVaultDataRequest as invoke} from './application/state/pluginVaultDataHandlers.ts';
const vault = {snippets: [],updateSnippets(next){this.snippets=next;}};
const bindings = JSON.parse(readFileSync(process.argv[2],'utf8')).contributes.keybindings;
const results=[];
for(const key of ['J','G','K','L','D']){
    const {command,args}=bindings.find(b=>b.key==='Ctrl+Shift+'+key);
    results.push(await invoke(command.slice('example.'.length), args, {getVault:()=>vault}));
}
console.log(JSON.stringify(results));
JS
cd "$root/app"
"$bin" --test-threads=1 --nocapture shell::plugin_snippet_tests 2>&1 | tee "$run/interaction.log"
grep -q 'all five results match the Electron vault' "$run/interaction.log"
grep -q 'test result: ok. 1 passed' "$run/interaction.log"
