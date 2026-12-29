# Native desktop verification

Pull requests and pushes to main run the [test workflow](../.github/workflows/test.yml).
Plugin and packaging tests run alongside Rust tests and a Linux desktop check.
The required `lint-and-test` result includes both jobs. Rust warnings fail the
checked builds, including inside the Linux packaging container.

The [build-packages workflow](../.github/workflows/build.yml) runs for a release
tag, a manual request or a scheduled cross-platform verification on the official
repository each Monday and Thursday at 19:17 UTC. Select a single target for
a manual preview. Scheduled and manual builds keep preview artifacts for 14
days. Only a verified release tag or an explicit retry of a verified tag run
can publish. Each package set includes SHA256SUMS and recording tool sources.

### Choosing a package

Default manual and scheduled builds produce a portable ZIP on Windows,
an ad hoc signed app ZIP on Mac, and an AppImage on Linux. Only the desktop
crate skips optimization in these builds. Use them to check features. Select
`full_packages` for performance measurements and installer testing.
Signed Mac builds, upgrade labs, RC tags and stable tags always use normal
release optimizations. The existing signed ZIP lab still produces only its
migration ZIP. An unsigned full preview never publishes.

Linux jobs reuse the EL8 compiler image by architecture, Dockerfile digest
and calendar month. Only the base image and system packages are included.
A manual build on main warms the shared cache. A build on a feature branch
can restore that cache and any new image it saves stays on the branch.

Main-branch checks and trusted preview runs populate separate dependency
caches. A workspace version bump keeps the cache key. Changes to dependencies,
the lockfile or Cargo settings update it. Release runs read the dependency
caches without saving signed products or secrets.

Manual quick previews also save the unsigned desktop executable and the Mac
recovery launcher in GitHub Actions before packaging. Repeating a preview
with the same source, embedded assets, version, build scripts, workflow,
target, runner image, toolchain and calendar month can skip compilation.
Editing documentation alone keeps this cache valid. Staging, verification
and packaging still run. A hit is reported separately with zero compilations.
Scheduled builds, full packages, signing runs, upgrade labs and release tags
always bypass this shortcut.

The native library tests and desktop package builds also share Rust library
compilations through sccache and the private `netcatty-sccache` R2 bucket.
Main pushes, unsigned main previews and verified official release builds can
write. Each compiler saves eligible objects as it finishes, independently of
other platforms and subsequent packaging. Signed products stay out of R2.
Other branches use read-only credentials. Fork PRs without secrets still use GitHub caches.
Metadata-only checks and final linking run locally on each runner. Each build
prints sccache hits, hit rate and compiler invocations. These counters cover
wrapped commands only. Linking and metadata-only checks are outside the hit rate.

Upgrade rehearsals are manual. For macOS, run
`bash scripts/packaging/check-upgrade.sh` with the signed migration package.
Use a disposable Windows VM for manual installation tests. To verify Linux
installations, place one architecture's DEB and RPM in `dist/` and run
`bash scripts/packaging/check-linux-install.sh` with Docker on that architecture.
Regular builds check package contents and dependencies
without installing an old version or exercising recovery.

### Compiler cache maintenance

The [daily workflow](../.github/workflows/sccache-cleanup.yml) runs at 05:43 UTC.
Manual dispatch defaults to a preview. Edit the [repository variables](https://github.com/binaricat/Netcatty/settings/variables/actions)
under Settings > Secrets and variables > Actions > Variables. Each run shows
the effective policy. Changes apply to the next run without a code change.

| Variable | Default | Meaning |
| --- | ---: | --- |
| `SCCACHE_MAX_GB` | 20 | Start size-based eviction above this many decimal GB |
| `SCCACHE_TRIM_TO_GB` | 17 | Remove least recently used entries until at or below this size |
| `SCCACHE_TTL_DAYS` | 30 | Remove entries unused for this many days |

Use positive whole numbers and keep the trim target below the maximum.
Removing a variable restores its default. The bucket can exceed the target
between runs. Keep age-based R2 object expiry off.

Each build saves only the latest completed S3 read time per object and operation
counts in its own GitHub artifact. The raw log stays in a temporary directory.
sccache 0.23.0 reports completed reads before decompression, so a downloaded
but invalid entry can be touched even when the compiler counts a miss. A
cancelled job or a failed upload can lose its unreported reads. The daily job
merges records by maximum timestamp, uses the write time as a floor, and keeps
one compact index in R2. Only the standard compiler key layout is evicted.
If a build is running, deletion waits for the next sweep.

The cost estimate uses 30 days of observed read and write starts and the
post-cleanup size projected over a month. The R2 free allowance is shared
across the account. Other projects, maintenance, retries and daily peaks
can raise the bill. Storage targets do not limit request costs.
See [R2 pricing](https://developers.cloudflare.com/r2/pricing/).

For rotation, create bucket-scoped R2 object tokens with read-only and read/write
permissions. Use `gh secret set` via standard input for `SCCACHE_R2_ENDPOINT`
and both pairs of `SCCACHE_R2_{READ,WRITE}_{ACCESS_KEY_ID,SECRET_ACCESS_KEY}`.
Only the S3 credentials are needed. Keep the Cloudflare management token out
of GitHub.

The previous Electron build and test workflows are retained in [.github/electron-archive](../.github/electron-archive) for reference. The last Electron source revision used for this migration is `b7db0172e`.

| Runner | Full preview packages | Scope |
| --- | --- | --- |
| macOS arm64 and x64 | ZIP, DMG | Ad hoc previews by default. Trusted manual builds can sign with Developer ID and notarize. |
| Windows x64 | NSIS, ZIP | Unsigned preview in a separate application directory. Use a disposable Windows user. |
| Linux x86_64 and aarch64 | AppImage, DEB, RPM, pacman | Native packages for testing on isolated hosts. Verify desktop and system libraries on the target distribution. |

## First launch from Electron on Windows and Linux

Test the packaged executable with a copy of a synthetic 1.2.4 profile and
default features. The `ui-tests` feature bypasses the first-run gate. Include
an SSH host with SFTP sudo enabled and local, remote and dynamic forwards
against a loopback test server. Enable auto-start on one valid rule only.
Verify the IDs, settings and destinations after a cold restart. Confirm that
only the selected rule starts. A dynamic rule has no fixed destination. Compare the original
LevelDB files by SHA256 before and after the native launch.

Use a second copy to check that a locked or unreadable database cannot
overwrite the original profile with empty data. A missing forwarding target
must not start a connection. Confirm that valid hosts remain available when
an unrelated display preference is obsolete. Normal upgrades should open the
original data directly without a recovery prompt or a background import loop.

## Release candidates are manual downloads only

| Tag | Actions packages | GitHub Release | Public files including SHA256SUMS |
| --- | --- | --- | --- |
| `v2.0.1-rc.1` | `netcatty-<target>-rc` | Prerelease from draft through publication, `make_latest=false` | 20: Windows x64 EXE/ZIP, macOS Intel and Apple Silicon DMG/ZIP, both Linux CPUs in all four formats, five recording source archives and checksums |
| `v2.0.1` | `netcatty-<target>-release` | Stable, explicitly Latest at publication | 27: also two migration ZIPs, the EXE blockmap and four validated `latest*.yml` files |

RC builds skip migration ZIPs and the legacy Mac update channel job.
Do not publish an update manifest, bump Homebrew or Nix, or promote a draft RC
to stable. Rebuild the final version from its own reviewed commit and tag.
Use a disposable profile and a separate machine or VM for manual testing.
On macOS, quit the old app and replace it with the official signed app from the DMG or ZIP.
Verify that hosts and groups appear on first launch and again after reopening.
Include Electron 1.2.4, a completed 2.0.0 upgrade, successive RCs and the final build.

### Rehearse without publishing

Run from the repository root with Python 3.11+, Node 24+, Bash, jq and sha256sum.
The packaging tests substitute local Git and GitHub responses, including failed
uploads and retries. Never run `publish.sh` directly as a dry run.

```sh
python3 -m unittest discover -s scripts/packaging -p 'test*.py'
python3 scripts/test_stage_native_app.py
node --test .github/scripts/test-update-nix-release.js
cargo +1.100.1 test --locked -p netcatty-domain release_check
```

For the original Electron provider, verify the official 1.2.4 Mac ZIP against
`mac_package_roles.ROLLBACK`, extract it, then run `python3 scripts/packaging/check-electron-mac-feed.py /path/to/Netcatty.app/Contents/Resources/app.asar`.
The replay puts an RC first in Atom. Both 1.2.4 update checks use the stable
GitHub provider, which resolves `/releases/latest` before reading the channel.
Its notification service also trusts the REST Latest response. The 2.0.0
startup and Settings checks use REST Latest and reject drafts, prereleases and
non-numeric tags. Keep that boundary even if an RC appears first in the list.

### Prepare and review a real release

1. Record the current public Latest **ID and tag** from both endpoints below.
   Use the actual responses, not the newest tag or the first Atom entry.
   Merge a reviewed change to `workspace.package.version`, the corresponding
   workspace entries in `Cargo.lock` and `.github/release-notes/<tag>.md`.
   Use `X.Y.Z-rc.N` with N from 1 to 255, no leading zeros, or `X.Y.Z` for final.
   Document manual installation, backup and known limitations. Do not claim
   upgrade recovery or RDP fixes without separate acceptance evidence.
2. Verify the clean checkout matches `origin/main`, the release commit passed CI,
   and `python3 scripts/packaging/release.py --channel v2.0.1-rc.1 <current-latest-tag>`
   returns `rc` (substitute the intended tag). Only after release approval may
   `binaricat` push that single lightweight tag on the official main tip. **The
   tag push publishes automatically** after all five builds and tests pass.
3. Check both Mac signatures, notarization, stapling, Gatekeeper and recovery
   logs. Test Windows NSIS in-place replacement and portable ZIP, both Mac
   architectures, and AppImage, DEB, RPM and pacman on matching systems.
   Test RC to final manually: `2.0.1-rc.1` precedes `2.0.1-rc.10` and `2.0.1`.
   The first RC uses Windows PE `2.0.0.1`, Mac short version `2.0.1` with build
   `2.0.1fc1`, DEB/RPM `2.0.1~rc.1` and Arch `2.0.1rc1`. The app keeps full
   SemVer. A newer announcement does not enable native automatic installation.
4. Repeat both Latest reads. For RC, require unchanged ID/tag, `draft=false`,
   `prerelease=true`, exactly the manual inventory above and no stable feeds.
   Download the release into an empty directory and run `sha256sum -c SHA256SUMS`.
   On isolated 1.2.4 and 2.0.0 systems exercise automatic and manual checks:
   an existing stable update is allowed; no RC prompt or RC asset request is.

```sh
gh api repos/binaricat/Netcatty/releases/latest --jq '{id,tag_name}'
curl -fsSL -H 'Accept: application/json' https://github.com/binaricat/Netcatty/releases/latest | jq '{id,tag_name}'
gh api repos/binaricat/Netcatty/releases/tags/v2.0.1-rc.1 --jq '{draft,prerelease,assets:[.assets[].name]}'
```

### Retry only the original verified upload

If publication fails, first check whether the release is already public. Stop
if it is. Inspect any partial draft and obtain approval to discard only that
draft, keeping the tag. The workflow will not adopt or overwrite it. Once no
draft remains, dispatch `build-packages` on main with `retry_publish_run` set
to the original failed tag run ID, within artifact retention. Do not rerun the
original jobs or move the tag. Retry checks the original first-attempt jobs,
tagged version, notes and package digests again. Main may have advanced but
must contain the tag commit. An equal or newer stable Latest blocks publication.
Repeat the post-publication review above.

Windows retains the unsigned 1.2.4 policy. Use the installed edition to
update in place. macOS supports in-app updates and manual replacement
with a signed build. Keep external package manager updates on the stable channel.
Native successor update signing remains independent of this process.

## End-user prerequisites

The app ships its interface assets, fonts, syntax parsers, recording tools and Mosh/ET clients. Model discovery and connection checks run in process. Keep these functions available without a developer toolchain, a separate media installation or first-run helper downloads. Build inputs below apply only to maintainers.

Staging runs the asset probe with an empty PATH. macOS staging checks the app and helper library paths. Windows packaging includes the app-local x64 Visual C++ runtime in both formats. Native Linux packages declare desktop libraries for the package manager to resolve. The manual installation check uses fresh Ubuntu 24.04 and AlmaLinux 8 containers. AppImage still assumes a compatible desktop, graphics drivers and AppImage runtime support. A headless asset check does not exercise the display or GPU.

Optional integrations that run an external agent, local Git or a custom command need that program. Remote Mosh and ET sessions also need their corresponding server software.

## Build inputs

Use Rust 1.100.1 with the checked-in Cargo.lock, CMake, Python 3.11+, Node.js 24+, a C/C++ toolchain, make, curl, tar and pkg-config. On x86 use NASM. See [Ubuntu dependencies](../scripts/packaging/linux-deps.sh). On Windows use the MSVC toolchain for Rust and MSYS2 MinGW64 with POSIX Python for recording tools. Use NSIS for the installer. On macOS use Xcode and Homebrew OpenSSL 3 or 4. Staging copies the RDP compatibility libraries and license into the application and verifies loading without Homebrew in PATH. Build the recovery executable with the same Cargo profile as the app.

```sh
export CMAKE_POLICY_VERSION_MINIMUM=3.5
cargo +1.100.1 build --locked --release -p netcatty-gpui --bin netcatty-gpui
node scripts/prepare-roaming-clients.cjs
python3 scripts/prepare-recording-tools.py --resources resources
# macOS
cargo +1.100.1 build --locked --release -p netcatty-macos-recovery --bin macos_recovery
python3 scripts/stage-native-app.py --output stage/Netcatty.app
# Windows or Linux
python3 scripts/stage-native-app.py --output stage/Netcatty
```

Choose the staging command for your OS. Use a clean output directory. Staging executes the embedded asset check and validates the media tools. CI uses release optimization with LTO disabled and 16 codegen units to reduce memory pressure. See the workflow for final packaging commands.

The independent recovery binary does not compile GPUI or its dev dependencies. Run recovery tests locally with `cargo test --locked --release -p netcatty-macos-recovery --bin macos_recovery`. For the additional ignored Electron profile roundtrip and recovered-profile cold-read cases, build the helper and run `cargo test --locked -p netcatty-macos-recovery --bin macos_recovery --features profile-roundtrip -- --ignored mac_content_roundtrip cold_read --test-threads=1` with the documented disposable Electron fixture (`NETCATTY_TEST_ELECTRON`); set `NETCATTY_RECOVERY_CLI` if using a nondefault target directory. These fixture-only dependencies are not part of the shipped recovery binary.

## macOS upgrade exercise

Use the same-repository, manually dispatched signing job on a reviewed commit. It requires the existing Apple Developer ID certificate, password, account, team and app-specific password secrets. PR events do not receive these credentials. Use the artifact ending in `developer-id` only after checking the run and commit. Validate the archive with `shasum -a 256 -c SHA256SUMS`. A successful upload alone does not prove the subsequent upgrade tests passed.

Run in a disposable macOS account or VM. Keep a snapshot. Use an official Electron 1.2.4 copy and synthetic hosts, notes, snippets and credentials. Quit Netcatty. Extract the matching native ZIP with `ditto -xk` outside the installed app. Leave the original in place. Use absolute, canonical paths and a writable installation directory on the same volume.

```sh
APP="/Applications/Netcatty.app"
NEXT="$HOME/Candidate/Netcatty.app"
python3 scripts/check-macos-handoff.py "$APP" "$NEXT"
spctl -a -t exec -vv "$NEXT"
HELPER="$NEXT/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt"
cp -p "$HELPER" "$HOME/macOS-recovery"
codesign --verify --strict "$HOME/macOS-recovery"
"$HOME/macOS-recovery" --protect-before-install "$APP" "$NEXT"
"$HOME/macOS-recovery" --install-protected "$APP" "$NEXT"
```

Stop on any error. Keep the independent helper, both profiles, the candidate and hidden rescue directories. Check application launch, host references, vault unlock, OS credential prompts, notes, settings and a second launch. Test interruption and rollback on a fresh snapshot. The CI monitor test uses actual signed app copies, temporary profiles and simulated readiness signals. It cannot verify the real user's keychain or GUI.

### Direct update from the legacy Electron updater (experimental)

The signed macOS GPUI bundle preserves `CFBundleExecutable=Netcatty` and `Contents/MacOS/Netcatty`; its sealed `NetcattyNativeRuntime=gpui` marker distinguishes it from Electron. Squirrel uses the executable name to rename the installed bundle; retaining the default name prevents removal of the original ShipIt launch path. Electron 1.2.4's updater uses Squirrel ShipIt to verify and replace the old application, then invokes the new ShipIt with `___launch___`. By that time the exact old application may have been deleted. The Developer ID packaging job embeds the official architecture-matched Electron 1.2.4 ZIP as `Contents/Resources/rollback.zip` **before** signing and notarization. The ZIP digest is pinned, its signed app is checked independently and the retained rescue is stored outside the installed app. This is a **compatible Electron 1.2.4 rescue baseline**, not proof of the version just overwritten. Earlier source versions need independent compatibility verification before they are advertised as supported.

The new launch entry accepts only its signed installed bundle and the canonical Application Support directory for an ordinary, non-root account. A privileged ShipIt process is refused rather than opening root's data or guessing another user's directory. It retains a signed independent helper beside the app, waits for the installer and app processes to stop, verifies the rescue, publishes the existing durable two-profile transaction and the already-replaced handoff, then starts GPUI under the health monitor. Unsuccessful startup restores the original profile generation and the verified compatibility bundle; a healthy commit cannot be rolled back by this entry. The external recovery helper and all hidden recovery directories must be retained. A candidate without the pinned signed rescue is refused before its GPUI process starts.

### Manual macOS installation

The first launch of a different official build uses the existing local profiles.
It tries to copy them into a private `Netcatty Backup …` folder under
`~/Library/Application Support` before opening them. If this additional copy
fails the app logs the failure and still opens readable data. The manual path
does not replace the app automatically on failure. The signed build record
tracks the currently installed copy for the next in-app update.

If ShipIt stopped before publishing an update transaction, a Finder launch
follows this same manual path. An active transaction still belongs to the
installer and its recovery helper. Preserve the original profiles and recovery
files. A completed transaction allows a development build to open the profile
without changing the last signed build record.

The signed fixture tests exercise the post-replacement transaction and actual signed bundle checks with synthetic profiles and simulated child readiness. They do not replace an isolated test of the original Electron application's normal update UI, download/metadata verification, real ShipIt replacement and actual GPUI data/credential use. Keep production feeds unchanged until the complete test matrix passes.

### Native Windows/Linux install-form manifest (contract only)

The independent, signed native v2 manifest is named
`netcatty-gpui-update-v2.json`, with an exact 64-byte detached Ed25519
signature in the adjacent `.sig` file. It describes a version, platform,
architecture, install form, exact official asset name, URL, size and SHA-256.
It is separate from the macOS v1 manifest and from all Electron updater
metadata. It does not authorize a local installation or enable automatic
updates on Windows or Linux.

The offline preparation tool accepts `--schema 2` and repeated
`--asset OS ARCH FORM PATH SHA256` records. The supplied SHA must come from
the reviewed CI artifact for the stated package form. Do not infer a form by
renaming a file, or treat the filename/checksum alone as a platform signature.
The private Windows preview NSIS has the same basename as the official
legacy-compatible installer; the preview form is deliberately unsupported by
this manifest until it has a separately reviewed, distinct distribution name.
Windows x64 portable ZIP has a distinct form, not an installed NSIS update.

For example, with an already reviewed local Linux DEB artifact and its
reviewed digest:

```sh
python3 scripts/packaging/native-update-manifest.py prepare \
  --schema 2 --version 2.0.1 \
  --asset linux x86_64 linux-deb Netcatty-2.0.1-linux-amd64.deb REVIEWED_SHA256 \
  --manifest netcatty-gpui-update-v2.json
```

Replace `REVIEWED_SHA256` with the actual independently reviewed checksum;
the tool does not sign, publish or provision trusted keys. The verification
mode additionally requires an explicitly approved public key and detached
signature. An application adapter must first prove the installed form and
architecture independently, then call `select_update_asset_for_install`.
Unknown, ambiguous, portable-as-installed, cross-installer and cross-package
manager fallback routes must remain disabled. The shared Settings route
supports verified manual download and reveal only: it rechecks the exact
platform proof before download, after completion and again before revealing
the digest-verified package. It never launches a v2 installer or quits the
application. The Windows and Linux detector hooks in
`app/src/runtime/app_update/install_form/` currently return no proof.
Until a detector is implemented and independently validated, Windows/Linux
remain announcement-only; the production release key also remains absent.
The macOS v1 installer and private laboratory route are unchanged.
