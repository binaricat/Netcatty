# Native desktop verification

The [build-packages workflow](../.github/workflows/build.yml) verifies pull requests without uploading packages. Main and manually dispatched builds store GitHub Actions artifacts for 14 days. Each archive contains SHA256SUMS and the recording tools source archive. These branch and manual builds never publish. The previous Electron build and test workflows are retained in [.github/electron-archive](../.github/electron-archive) for reference. The last Electron source revision used for this migration is `b7db0172e`.

| Runner | Packages | Scope |
| --- | --- | --- |
| macOS arm64 and x64 | ZIP, DMG | Ad hoc previews by default. Trusted manual builds can sign with Developer ID and notarize. |
| Windows x64 | NSIS, ZIP | Unsigned preview in a separate application directory. Use a disposable Windows user. |
| Linux x86_64 and aarch64 | AppImage, DEB, RPM, pacman | Native packages for testing on isolated hosts. Verify desktop and system libraries on the target distribution. |

## First launch from Electron on Windows and Linux

Test the packaged executable with a copy of a synthetic 1.2.4 profile and
default features. The `ui-tests` feature bypasses the first-run gate. Include
an SSH host with SFTP sudo enabled and local, remote and dynamic forwards
with auto-start off. Verify the IDs, settings and destinations after a cold
restart. A dynamic rule has no fixed destination. Compare the original
LevelDB files by SHA256 before and after the native launch.

Keep Electron open on a second copy. The native app should show **Profile
recovery** and leave the native vault, settings and first-window receipt
absent. Fully quit Electron and choose **Retry** or press Enter. The main
window should open in the same process. A corrupt database or a rule pointing
to a missing host should keep the recovery window open. Keep both profile
directories and any existing recovery files intact.

## Stable tags

Merge through a reviewed PR, including a version-matched
`.github/release-notes/vX.Y.Z.md`. Only a stable tag pushed by the maintainer
on the current official main commit matching Cargo.toml releases the app.
All five builds, tests, macOS signature and recovery checks must pass first.
The publishing job accepts only the same run’s release assets, verifies
their digests and four Electron channels, then checks the uploaded draft
against the local list before publication. Inspect any partial draft before
retrying. No preview or lab artifact is promoted.

The tag must still point to the original commit on main at upload time.
Later commits on main are allowed. A newer or equal public release blocks publication.
If the original tag run failed after package verification and no draft exists,
the maintainer can dispatch build-packages on main with `retry_publish_run`
set to the original run ID. This rechecks the successful jobs, downloads
only that run's artifacts, and repeats verification with the tagged release notes.

Windows retains the unsigned 1.2.4 policy. Use the installed edition to
update in place. macOS requires the in-app update for legacy installations,
so do not automatically bump an external cask that would overwrite the app.
Native successor update signing remains independent of this process.

## End-user prerequisites

The app ships its interface assets, fonts, syntax parsers, recording tools and Mosh/ET clients. Model discovery and connection checks run in process. Keep these functions available without a developer toolchain, a separate media installation or first-run helper downloads. Build inputs below apply only to maintainers.

Staging runs the asset probe with an empty PATH. macOS staging checks the app and helper library paths. Windows packaging includes the app-local x64 Visual C++ runtime in both formats. Native Linux packages declare desktop libraries for the package manager to resolve. CI checks a DEB installation in a fresh Ubuntu 24.04 container. AppImage still assumes a compatible desktop, graphics drivers and AppImage runtime support. A headless asset check does not exercise the display or GPU.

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

The independent recovery binary does not compile GPUI or its dev dependencies. The signed recovery CI still runs the same recovery test filters against the signed bundle, using `cargo test --locked --release -p netcatty-macos-recovery --bin macos_recovery`. For the additional ignored Electron profile roundtrip and recovered-profile cold-read cases, build the helper and run `cargo test --locked -p netcatty-macos-recovery --bin macos_recovery --features profile-roundtrip -- --ignored mac_content_roundtrip cold_read --test-threads=1` with the documented disposable Electron fixture (`NETCATTY_TEST_ELECTRON`); set `NETCATTY_RECOVERY_CLI` if using a nondefault target directory. These fixture-only dependencies are not part of the shipped recovery binary.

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

The new launch entry accepts only its signed installed bundle and the canonical Application Support directory for an ordinary, non-root account. A privileged ShipIt process is refused rather than opening root's data or guessing another user's directory. It retains a signed independent helper beside the app, waits for the installer and app processes to stop, verifies the rescue, publishes the existing durable two-profile transaction and the already-replaced handoff, then starts GPUI under the health monitor. Unsuccessful startup restores the original profile generation and the verified compatibility bundle; a healthy commit cannot be rolled back by this entry. The external recovery helper and all hidden recovery directories must be retained. A candidate without the pinned signed rescue is refused before its GPUI process starts. Do not drag over the installed application.

If ShipIt is interrupted after replacing the application but before calling its new launch helper, no trusted launch intent exists. Finder launch stays blocked before opening either existing profile. Do not manually invoke `___launch___` to bypass that boundary. Quit both apps, keep both profiles and all hidden recovery files, and reinstall the exact previously used signed Electron version from the official release (1.2.4 only if that was the source). A healthy native installation must never be downgraded this way. This interruption is a documented manual recovery case, not an automatically adopted legacy update.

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
