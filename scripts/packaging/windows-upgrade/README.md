# Windows Electron-compatible upgrade candidate

This packages the native GPUI stage without Electron using the exact
electron-builder 26.15.2 toolchain selected by the published v1.2.4. It preserves
the existing application/installer identity and generates the Electron updater
contract (NSIS installer, latest.yml and blockmap). It never publishes.

The preview installer remains separate. Windows direct-upgrade candidates are
written under dist/windows-upgrade-candidate; despite their legacy-shaped
artifact filenames, unsigned candidates must not be used for production feeds.
RequireSigned is explicit and checks both the prebuilt native executable and
the installer before presenting an artifact as signed.

The installer retains the old custom shortcut and protocol behavior but no
longer runs an unconditional, global taskkill of Netcatty.exe. An explicit
Electron updater --updated --force-run command is an automatic upgrade;
manual installations remain assisted (including custom install directory).
