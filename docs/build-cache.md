# Native package CI cache

The package build always executes `cargo build --locked` and the packaging,
verification and (when explicitly authorized) signing steps. A cached build
is not an artifact or a replacement for those checks.

- Recording-tool binaries and their source archive are cached separately per
  platform, keyed by the preparation script.
- Cargo registry downloads and release compilation outputs share a platform-
  and Rust-toolchain-specific cache. The exact key changes with dependency
  manifests, the lockfile and Cargo config. If that key is absent, Actions
  can restore a prior cache for the same target and toolchain; Cargo checks
  fingerprints and rebuilds anything that changed. Legacy v1 entries are
  eligible as a one-time warm start.
- The cache is saved after successful compilation, before packaging, so a
  later installer/signing failure does not waste the compilation work.
  Signed packages, `dist/`, signing credentials and user data are excluded.
- Cache writes are restricted to trusted long-lived refs (`main`, manual
  builds on the migration branch, and that migration PR's isolated merge
  ref). Temporary refs and other PRs may restore an accessible cache but
  cannot fill the repository quota with copies of all five architectures.
  GitHub does not share cache entries between sibling refs, so dispatch
  repeated package experiments on the same long-lived branch where possible.
  Once the GPUI workflow reaches the default branch, PRs can restore its
  cache under GitHub's normal branch-isolation rules.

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
