# Native GPUI successor update contract

This is the **GPUI → GPUI** trust boundary, distinct from the Electron
update channel used for Electron → GPUI migration. A successful legacy
download, installation or migration does not prove that a GPUI installation
can update itself. Native selection is intentionally disabled on Windows
and Linux and remains fail-closed on all platforms until the independent
release verification key is approved.

## Existing v1 contract

The native client accepts announcements from the official GitHub release
repository but **only** an independent, pinned Ed25519 key can authorize
a binary. It verifies the exact bytes of `netcatty-gpui-update-v1.json`
and its raw 64-byte `.sig`, stable canonical version and tag, product
`com.netcatty.app`, channel `stable`, canonical asset name/URL, architecture,
size and SHA256. The download and installer validate package bytes again.
The currently implemented automatic installer is the macOS ZIP protected
handoff; Windows/Linux identity is not established by v1.

The native v1 manifest references the same exact public macOS ZIP names
emitted by signed packaging and used in the Electron updater metadata:
`Netcatty-{version}-mac-arm64.zip` and `Netcatty-{version}-mac-x64.zip`.
No additional GPUI-named ZIP alias is needed or accepted. The common name
does not authorize an update: only the independent native manifest
signature, reviewed package SHA256, and the local installer validating
the platform-signed native runtime identity can do that.

Use the original final signed CI ZIP bytes and their reviewed SHA256
without renaming, rebuilding, or modifying the packages.

### Offline manifest review

A maintainer may use the following **local only** helper; it has no publish
capability or private-key handling and does not change application trust:

```sh
python3 scripts/packaging/native-update-manifest.py prepare \
  --version 2.0.0 \
  --mac-arm64 Netcatty-2.0.0-mac-arm64.zip --mac-arm64-sha256 "$CI_ARM_SHA256" \
  --mac-x64 Netcatty-2.0.0-mac-x64.zip --mac-x64-sha256 "$CI_INTEL_SHA256" \
  --manifest netcatty-gpui-update-v1.json
```

Review the exact canonical bytes and both signed assets. The independent
offline signer must produce a raw detached Ed25519 signature over the
file **as written**, not a re-serialized JSON object or a hash. Once the
independently approved public key and detached signature are available,
run the same command with `verify` in place of `prepare`, plus:

```sh
--signature netcatty-gpui-update-v1.json.sig \
--approved-public-key-hex "$APPROVED_RAW_ED25519_PUBLIC_KEY_HEX"
```

The public key argument is 32 raw bytes encoded as exactly 64 hex
characters. Supplying a public key to the helper is **not** approval
to pin it in the application. Verification includes the exact manifest
contents, both reviewed package digests and the signature. It requires an
OpenSSL implementation with Ed25519 support. It never proves notarization
or Authenticode itself. The helper tests use a disposable fixture key,
never a release key.

The release owner must approve an independent public key and its fingerprint
over a trusted channel, document who controls the offline signer/HSM,
review a source change that pins those exact public bytes, and agree on a
rotation/retirement policy (a reviewed code update pinned by the current
trusted distribution; no unsigned key replacement). Keep the private key
outside the repository, build logs, app binaries and ordinary CI packaging.
Do not substitute an environment override, a key downloaded with the
manifest, or the legacy Electron SHA512 as native update authorization.
Production application behavior remains unchanged by this helper.

## Proposed v2 identities (not implemented; needs separate review)

The authenticated asset should include an explicit, enumerated install form
in addition to platform, CPU, product, channel, version, tag, asset name,
size and digest. Each platform selects a **single** exact compatible form
or refuses installation. Unknown fields/forms, duplicates and ambiguity
fail closed. v1 continues refusing Windows/Linux installs; do not
retroactively infer identity from signed v1 filenames.

| Local installed identity | Authenticated asset form | Required local evidence |
| --- | --- | --- |
| macOS packaged | `mac-bundle-zip` | Canonical running app path and signed bundle ID/team, matching executable and helper, native Mach-O, Gatekeeper approval. |
| Windows per-user/system installed | Separate `windows-nsis-user` / `windows-nsis-machine` | Expected fixed uninstall identity, correct registry hive and ACL, canonical current executable under the recorded verified install root, expected native executable and independently verified Authenticode publisher. Reject reparse-point, writable machine-root, scope and product mismatches. |
| Windows portable | Distinct `windows-portable-zip` | Explicit opt-in supported portable contract, verified current artifact identity and canonical root. Until a trustworthy replacement/rollback mechanism exists, remain manual. |
| Linux DEB | `linux-deb` | Actual executable owned by expected product/package and architecture, verified via the trusted local package manager at its installed path. |
| Linux RPM | `linux-rpm` | Actual executable owned by expected product/package and architecture, verified via the trusted local package manager and RPM signing policy. |
| Linux Pacman | `linux-pacman` | Actual executable owned by expected package, architecture and package signing policy. |
| Linux AppImage | `linux-appimage` | Verify actual running AppImage origin and canonical user-writable image path, not environment variables or marker files alone. Validate signed replacement and platform/runtime assumptions. |

A registry value, user-editable JSON receipt, environment variable,
filename suffix or CPU alone is not local identity. Add an installer-created
receipt with the appropriate native permissions where necessary, and
cross-check against canonical execution and package-manager evidence. Never
derive an elevated command or path from unsigned release notes or a
untrusted writable marker. Repeat identity and byte verification immediately
before handoff. Separate a per-user replacement path from a machine-level
privileged path.

Windows needs a trusted signed installer capable of matching the old scope
and original app identity, explicit consent/UAC for elevation, process and
file-lock handling, a separately retained verified old package and profile
rollback. Never use an interpolated shell, global process killing, or an
unsigned replacement. Linux package-manager installs should use the actual
system manager/policy, require explicit privileged consent, and preserve
ordinary package signature checks; no `--nogpgcheck`, `--allow-unsigned-rpm`,
generic elevated shell, or implicit root privilege. If no safe local
activation exists, do not register an automatic installer. AppImage
replacement needs a same-volume staging/backup/atomic swap with provenance
and a recovery path. Unknown formats remain announcement/manual-only.

## Required real successor-update acceptance

Test with a higher signed version (e.g. 2.0.0 → 2.0.1), exact intended
installation form and synthetic protected profiles in disposable accounts,
VMs or isolated paths. Do not modify production update feeds. Use only a
test-only isolated fetch harness or private signed test transport with a
throwaway key; never compile a test key into the production executable.

* Verify the application checks, obtains a correctly signed manifest,
  selects only its exact local form, downloads and validates the package,
  executes a true platform handoff, restarts to the higher version, and
  reads/writes the intended data and credentials.
* Reject invalid signature, unapproved key, old/equal/replayed version,
  tampered URL/size/digest, wrong architecture/form, untrusted or
  mismatched OS signature/installer identity, mutable or symlink/reparse
  paths, duplicate/ambiguous candidates, and interrupted downloads.
* On consent/elevation rejection, locks, insufficient space, incomplete
  snapshot, first-start health failure, user termination and interruption
  at each replacement boundary, preserve a verified old executable and
  both data profiles or an explicit safe recovery state. Repeated retries
  and recovery must be idempotent.
* An actual provider, package manager, platform trust and app startup
  must be exercised; pure Rust/Python test results alone are not D PASS.

The existing protected Mac installation helper provides useful
transaction/recovery coverage. Production automatic Mac download/selection
still needs approved key provisioning and actual successor testing.
Windows/Linux cannot be marked PASS until the identity, installer and
platform tests above are real. Keep their production selection disabled
until then.

### Private signed macOS successor lab (not a release build)

The optional `native-successor-lab` feature is only for a private signed
source artifact, never a production or public package. It must be built
without `ui-tests` so the application's ordinary startup health gate,
data transaction and native installer are active. Build the source at
2.0.0 with the feature; before Developer ID signing, seal its extra
Info.plist value `NetcattyPrivateLab=native-successor-v1`. Build the
2.0.1 successor normally, with neither the feature nor that marker. Both
must be signed and notarized by the existing private CI process.

Use an ordinary GUI account with a disposable profile. If the dedicated
agent account must be reused, first quit both apps, establish an
independently verified atomic backup of all existing profile generations,
build/transaction receipts and relevant caches, and retain those files
outside Application Support. Only after the originals are safely isolated,
establish synthetic profiles. Do not move or overwrite the original
backup while the lab runs. The lab application never reads or restores
the backup itself.

The private laboratory directory is the canonical
`$HOME/NetcattyNativeSuccessorLab`, mode 0700, owned by the ordinary
user. It contains the signed source `Netcatty.app` and private
`profile-backup` directory. The operator creates an isolation marker
`$HOME/Library/Application Support/.netcatty-native-successor-lab`
(mode 0600), whose exact contents are a newly generated 64-character
hexadecimal token (no trailing newline). Only do this after isolation.

Start the private fixture server with the actual signed 2.0.1 ZIP,
reviewed CI SHA256, architecture and that token:

```sh
python3 scripts/test-lab/native-successor-fixture.py \
  --candidate /private/path/Netcatty-2.0.1-mac-arm64.zip \
  --sha256 "$REVIEWED_CI_SHA256" --cpu arm64 --version 2.0.1 \
  --isolation-token "$LAB_TOKEN"
```

The fixture creates a random disposable Ed25519 key, signs the exact
canonical production-shaped manifest, destroys the private key, binds
to IPv4 loopback only, and publishes the private `config.json` in the
laboratory directory. Confirm all paths and the independently reviewed
artifact before launching:

```sh
"$HOME/NetcattyNativeSuccessorLab/Netcatty.app/Contents/MacOS/Netcatty" --native-successor-lab
```

The lab-only executable rejects normal profile launch without this
explicit mode. Feature-off builds reject the mode. The lab checks the
signed bundle marker, ordinary-user canonical home, private directories,
isolated profile marker, exact public key format and package identity.
The manual Settings update check uses loopback instead of contacting
the public release feed, then validates the independent signature and
package bytes with the same native manifest and package verification
used by normal builds. The real Settings confirmation, restart request,
protected macOS installer, actual signed successor, durable profile
transaction and real startup health gate remain active. The source
version must match its signed bundle. The candidate must not have a
private lab marker. The only intentionally substituted steps are HTTP
fixture transport and the independent test signing trust; GitHub CDN
transport itself is not a lab result.

Exercise bad signature, tampered package and interrupted package with
the server's `--fault signature|package|interrupt` modes before the
successful update (quit the source, stop the old server and remove only
its lab `config.json` to start another fixture). Verify no installation
or profile write is triggered by a bad artifact; check real startup
2.0.1, health/receipt state, retained data and second launch after the
successful update. A source restored by a failed update is still a
private lab build and requires explicit lab mode to launch. Never
publish a lab artifact, key or manifest to any release. At the end,
quit all lab processes and restore the previously verified originals
through the operator's isolation plan.
