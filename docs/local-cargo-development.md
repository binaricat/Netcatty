# Faster local Cargo development (opt-in)

The official Rust toolchain remains `cargo +1.100.1`. These options are for
local edits, checks, tests and previews only. Plain Cargo/dev commands,
release profiles, release packaging, signatures and CI are unchanged.

## Recommended: repeat edits in one worktree

From a checkout with the normal native build prerequisites:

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

In this mode, Cargo uses `target/local-cached` for both output and build
directories, forces incremental compilation off, and uses sccache as its
compiler wrapper. A dedicated Unix-domain socket isolates its local daemon
from other sccache users. The project's private on-disk cache under
`target/local-sccache-v1/disk` is capped at **8 GiB** of cached entries by
sccache, independently of normal Cargo outputs. It doesn't load global
sccache configuration or inherited remote backend settings, and no path
normalization is configured. It doesn't install anything, change global
settings or use a remote cache. The daemon exits after five idle minutes,
or you can stop it explicitly between builds. On a very long checkout path,
the wrapper refuses to use the socket instead of falling back to the default
daemon; shorten the checkout path or use normal incremental mode.

This is useful when rebuilding the same checkout after removing its Cargo
artifacts. A warm intact Cargo output tree is usually faster than a cache
lookup; use incremental mode for repeated active development. sccache
does not cache every Rust compilation (notably applications that invoke
the linker). No blanket cross-worktree reuse is promised, and each worktree
has its own bounded cache. Windows supports the regular fast profile; this
optional cache mode currently requires Unix sockets instead of trying to
reuse a possibly unrelated Windows sccache daemon.

Leave both modes' directories alone while any build is active. Stop the
local cache daemon before removing its directory. If needed, clean just the
selected ordinary Cargo output directory with Cargo, for example (Unix,
from the workspace root, after stopping builds):

```sh
CARGO_BUILD_BUILD_DIR="$PWD/target/local-cached" \
cargo +1.100.1 clean --target-dir "$PWD/target/local-cached"
```

This retains the sccache disk cache. Don't use a broad cleanup of `target/`
when you intend to preserve other artifacts or the compiler cache. Neither
the wrapper nor the optional cache is a release-build input.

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
its synthetic Cargo output and verifies Rust cache hits with the configured
local size. These tests verify the mechanism, not a promised Netcatty
wall-clock improvement; benchmark cold builds, edits and warm rebuilds on
your actual development machine before choosing a mode.
