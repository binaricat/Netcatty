# Local Cargo development

Use Rust 1.100.1. Ordinary development builds, checks and tests reuse
incremental compilation for workspace members. External dependencies keep
their compiled outputs without extra incremental data. Run the same command
in the same worktree after edits to keep that data warm.

```sh
cargo +1.100.1 check --locked -p netcatty-gpui --bin netcatty-gpui
cargo +1.100.1 run --locked -p netcatty-gpui --bin netcatty-gpui
```

The Unix and Windows launchers share the workspace profile. Their
`--no-incremental` option disables incremental compilation for one invocation.
CI uses fresh runners, caches compiled dependencies and disables incremental
data. On macOS, local debug builds use the Mach-O linker packaged with Rust
when available. A custom Cargo linker takes precedence. Release builds keep
the platform linker and their existing optimization settings.

## Optional isolated build directory

Use this wrapper when you want a separate set of outputs for the current checkout.
Switching from the ordinary commands starts a fresh build in that directory.

```sh
python3 scripts/dev-cargo-fast.py check
python3 scripts/dev-cargo-fast.py build
python3 scripts/dev-cargo-fast.py run
python3 scripts/dev-cargo-fast.py test --no-run
python3 scripts/dev-cargo-fast.py test -- --list
```

On Windows use `python` instead of `python3` if needed. Pass `--offline` when
dependencies have already been fetched; add `-j 8` (or a smaller number) to
tune memory/parallelism. The wrapper defaults to the existing Unix launchers'
four jobs on Mac and five on Linux, respecting an explicit environment
override or command-line job count. Use `check` for type checking when no
executable is required. `run` and `test` accept program/test-harness arguments
after `--`.

The `dev-fast` profile inherits `dev`, including line-table-only debug info
and the existing package-specific optimized interpreter and graphics/RDP
loops. It enables Rust incremental compilation for workspace members;
external dependencies keep their no-debug/no-incremental profile settings.
Cargo reuses unchanged dependencies and incremental records within that
worktree. The first build is still a full build; incremental state costs
extra disk space and may have an initial compile-time cost. Avoid needless
cleaning, flag changes, toolchain changes and switching to a different
profile: those can invalidate incremental work.

The wrapper pins **both** Cargo's final artifact directory and its internal
build directory to that checkout's `target/local-fast`, regardless of
inherited `CARGO_TARGET_DIR` or `CARGO_BUILD_BUILD_DIR`. It refuses redirected
target directories. It also disables inherited Rust compiler wrappers and
removes the global `CARGO_INCREMENTAL` override so the package-level profile
actually applies. It uses the same app package/binary and locked dependency
graph as ordinary Cargo. The existing dev scripts continue to work.

You can use the same profile with Cargo directly, e.g.:

```sh
# Unix shell, from the physical workspace root
CARGO_TARGET_DIR="$PWD/target/local-fast" \
CARGO_BUILD_BUILD_DIR="$PWD/target/local-fast" \
RUSTC_WRAPPER="" RUSTC_WORKSPACE_WRAPPER="" \
cargo +1.100.1 check --locked --profile dev-fast -p netcatty-gpui --bin netcatty-gpui
```

For direct Cargo calls also unset `CARGO_INCREMENTAL` (if set). Don't point
different worktrees at a shared target **or build directory**, even if their
final output locations differ: Cargo's intermediate files and fingerprints
are worktree-specific. Do not symlink local output roots, change compiler
flags to write elsewhere, or copy intermediate build outputs between
checkouts. Sharing Cargo's ordinary registry/git download cache is fine.

## Alternative: bounded compiler cache (macOS/Linux only)

If you already have an official [sccache](https://github.com/mozilla/sccache)
**0.23.0 or later** executable on PATH, you can explicitly choose caching
instead of incremental compilation:

```sh
python3 scripts/dev-cargo-fast.py --sccache build
python3 scripts/dev-cargo-fast.py --sccache check
python3 scripts/dev-cargo-fast.py cache-stats
python3 scripts/dev-cargo-fast.py cache-stop
```

In this mode, Cargo uses each checkout's `target/local-cached` for both
output and build directories, forces incremental compilation off, and uses
sccache as its compiler wrapper. A single project-specific Unix-domain socket
under `~/.netcatty-dev-sccache-v2` isolates a shared Netcatty daemon from any
other sccache users. The private on-disk cache in that directory's `disk`
subdirectory is capped at **8 GiB** of cached entries by sccache, independently
of ordinary Cargo outputs. The project-specific cache is shared only by this
user's opted-in Netcatty worktrees on this machine, not by other machines.
It doesn't load global sccache configuration or inherited remote backend
settings, and no path normalization is configured. It doesn't install
anything, change global settings or use a remote cache.

Parallel agents use shared leases for their builds and serialize server
startup. The wrapper verifies the daemon's local disk path, size limit,
cache mode and lack of path normalization/multilevel storage before using or
stopping it. It refuses mismatched settings instead of stopping an unknown
server. `cache-stop` refuses while any wrapper-managed cache client is
running (including a preview launched by `run`); the daemon also exits
after five idle minutes. On a very long home path, the wrapper refuses to
use the socket instead of falling back to a default daemon.

This mode can save dependency recompilation across independent worktrees
that use the same registry or git source cache on the machine. A real
offline smoke verified a Rust cache hit for a dependency in a common
vendored registry while two worktrees produced different correct
executables with separate Cargo build/target directories. Matching source
paths, compiler/toolchain, features, profile, flags, and other hashed
inputs are necessary: worktree-local path crates and final executable
linking still rebuild. There is no path rewriting and no arbitrary
cross-worktree reuse of intermediate artifacts. A warm intact Cargo output
tree is usually faster than a cache lookup; use incremental mode for
repeated active development in an already warm worktree. Windows supports
the regular fast profile; this shared cache mode currently requires Unix
sockets instead of trying to reuse a possibly unrelated Windows sccache
daemon.

Leave both modes' directories alone while their builds are active. Stop
all cache clients across the user's Netcatty worktrees and invoke
`cache-stop` before removing the private shared cache directory. If needed,
clean just the selected worktree's ordinary Cargo output directory with Cargo,
for example (Unix, from that workspace root, after stopping its builds):

```sh
CARGO_BUILD_BUILD_DIR="$PWD/target/local-cached" \
cargo +1.100.1 clean --target-dir "$PWD/target/local-cached"
```

This retains the shared sccache disk cache. Don't use a broad cleanup
of `target/` when you intend to preserve other artifacts. Neither the
wrapper nor the optional cache is a release-build input.

## Checking the workflow

```sh
python3 scripts/test_dev_cargo_fast.py -v
# Additional real local cache smoke (requires sccache on PATH)
NETCATTY_TEST_SCCACHE=1 python3 scripts/test_dev_cargo_fast.py -v
```

The smoke uses disposable tiny offline workspaces and actual official
Cargo, not the large application build. It verifies distinct worktrees
produce their own correct executable, rejects shared symlink roots,
checks inherited debug/hot-loop package flags, and observes Cargo's
incremental/fresh artifacts. The optional real-cache test cleans only
its synthetic Cargo outputs and verifies shared registry cache hits across
worktrees, separate correct outputs, concurrent clients, and the configured
cache size. It creates a temporary fake home for the cache, not a real user
cache. These tests verify the mechanism, not a promised Netcatty
wall-clock improvement; benchmark cold builds, edits and warm rebuilds on
your actual development machine before choosing a mode.
