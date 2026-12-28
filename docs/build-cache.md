# Native package CI cache

The package build always executes `cargo build --locked` and the packaging,
verification and (when explicitly authorized) signing steps. A cached build
is not an artifact or a replacement for those checks.

- Recording-tool binaries and their source archive are cached separately per
  platform, keyed by the preparation script.
- In the native matrix, Cargo registry downloads and release compilation outputs share a platform-
  and Rust-toolchain-specific cache. The exact key changes with dependency
  manifests, the lockfile and Cargo config. If that key is absent, Actions
  can restore a prior cache for the same target and toolchain; Cargo checks
  fingerprints and rebuilds anything that changed. Legacy v1 entries are
  eligible as a one-time warm start.
- The cache is saved after successful compilation, before packaging, so a
  later installer/signing failure does not waste the compilation work.
  Signed packages, `dist/`, signing credentials and user data are excluded.
- Large native cache writes are restricted to trusted long-lived refs
  (`main` and manual builds on the migration branch). All PR merge refs and
  temporary refs may restore an accessible cache but cannot fill the quota
  with copies of all five architectures. The active migration PR may still
  write its small, separately verified recording-tools cache. This matters
  before the native build lands on main: duplicate PR Rust caches had
  already evicted warm Linux and Windows packaging-ref entries.
  GitHub does not share cache entries between sibling refs, so dispatch
  repeated package experiments on the same long-lived branch where possible.
  Once the GPUI workflow reaches the default branch, PRs can restore its
  cache under GitHub's normal branch-isolation rules.

## Intel Mac cross compilation

The Intel desktop and recovery launcher are built on Apple Silicon.
Only pushes to official main populate the Intel cache, after the verified
handoff. Official main and validated releases can restore an exact match.
PRs, temporary branches and lab builds skip this cache. The key includes
the host, target, Rust toolchain, Xcode and SDK build, release settings,
default features, Cargo config, manifests and lockfile.

With Cargo 1.100.1 the snapshot includes only crates.io package directories
under the host and target release build trees. It excludes local packages,
patched dependencies, final executables and Cargo home. Snapshots over
1 GiB compressed are skipped. The native matrix no longer schedules Intel,
so the previous native-v2-darwin-x64 entry can age out without refresh.
Recheck the package layout before upgrading Cargo.

For Intel measurements, include toolchain setup, restore, extraction,
both Cargo steps, staging and save in the job duration. Compare consecutive
runs of the same source on macos-15. Measure signing and upgrade tests
separately on the downstream Intel runner.

## Comparing native matrix runs

For comparison, read the `Compile native desktop` step duration and the
`Restore native dependency and compilation cache` logs in two consecutive
runs on the **same ref**. Report exact and fallback hits separately; cold
runs and Apple notarization times are not measurements of cache efficacy.
The repository cache budget is finite; don't increase storage limits or
introduce remote storage credentials just to keep redundant branch copies.

Reference: https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching

Manual `build-packages` runs accept a `target` choice. Leave `all` for full
cross-platform validation and for the aggregate legacy Mac metadata. Select
one OS/architecture when iterating on its installer (for example
`win32-x64`); the remaining jobs are not started. Select `macos` to build and
validate both Mac architectures and their aggregate signed legacy metadata
without rebuilding Windows or Linux. The manual concurrency key
includes the target and signing mode, so a targeted unsigned experiment no
longer cancels an ongoing all-platform signed run on the same migration ref.

For the native-to-native upgrade lab, `lab_successor=true` builds the
immediate patch successor in that isolated checkout (e.g. 2.0.1 from
2.0.0), only on a trusted manual migration-ref run. It modifies only
workspace versions, keeps every third-party lock entry intact, produces
separately labeled lab artifacts, and never publishes a release or writes
its altered compilation output to the shared cache. A lab build can restore
same-target dependency caches. The separate `native_successor_lab_source`
mode is reserved for the explicit signed Mac update verification fixture;
it must be an ARM64 Mac-only trusted run and is never a production artifact.
