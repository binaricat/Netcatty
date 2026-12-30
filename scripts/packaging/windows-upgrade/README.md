# Windows Electron-compatible upgrade candidate

This packages the native GPUI stage without Electron using the exact
electron-builder 26.15.2 toolchain selected by the published v1.2.4. It preserves
the existing application/installer identity and generates the Electron updater
contract (NSIS installer, latest.yml and blockmap). It never publishes.

The default preview is a portable ZIP. A full preview adds the separate
side-by-side installer. The successor lab or a local run of windows.ps1 with
-DirectUpgradeCandidate writes to dist/windows-upgrade-candidate; despite their legacy-shaped
artifact filenames, never promote these lab candidates to a production feed.
A trusted stable tag runs a separate -LegacyRelease build in dist using the
existing unsigned 1.2.4 distribution policy in CODE_SIGNING_POLICY.md. Use a disposable Windows VM to check in-place
replacement of the pinned 1.2.4 installer and the new binary and bundled assets. SHA-512 provides download integrity only.
This route makes no Authenticode claim and does not enable native v2 signing.
RequireSigned is explicit and checks both the prebuilt native executable and
the installer before presenting an artifact as signed.

The installer retains the old custom shortcut and protocol behavior but no
longer runs an unconditional, global taskkill of Netcatty.exe. An explicit
Electron updater --updated --force-run command is an automatic upgrade;
manual installations remain assisted (including custom install directory).
