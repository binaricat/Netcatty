# Linux release package preflight

Run offline as an unprivileged disposable user with Python 3.11+, PyYAML, binutils, dpkg, GNU tar, bsdtar, rpm/rpmkeys and squashfs-tools. Supply the original asset name, GitHub release API JSON for `binaricat/Netcatty` and the same release's `latest-linux.yml` (or `latest-linux-arm64.yml`). Keep the JSON from a trusted fetch; agreement with it is not publisher authentication.

```sh
python3 linux-package-preflight.py Netcatty-1.2.4-linux-amd64.deb release.json latest-linux.yml
```

Both v1.2.3 and v1.2.4 passed size, release SHA-256, updater SHA-512 and ELF machine checks for AppImage, DEB, RPM and Pacman on x64 and arm64 (16 files). Each main ELF declared 34 dependencies. Truncation and the wrong architecture manifest were rejected.

All four AppImage desktop entries pass `--no-sandbox`; AppRun also has a user-namespace fallback. The embedded signature sections contained no signature. Do not launch these entries for credential acceptance. All twelve distribution packages include a hook attempting mode 4755 on chrome-sandbox. No hooks ran. RPM digest checks do not establish signer identity. This scan does not demonstrate installation, dependency resolution, upgrade, uninstall or ARM execution. Only the separately isolated extracted amd64 DEBs were exercised at runtime.

## RPM and Pacman transition review

Save the scanner's JSON for each version in a private temporary directory. Compare the same format and architecture in both directions with `jq -es -f linux-package-transition.jq old.json new.json` and reversed arguments. Read `.scripts` as text, never source it. The filter checks known path and owner boundaries, compares dependencies, desktop content, hooks and shared modes, and lists added and removed paths. Its profile pattern is a review aid, not proof of script safety. Unlike `linux-deb-rollback.sh`, this runs no package transactions.

On both architectures 1.2.3 → 1.2.4 adds four bundled SDK files and Pacman also lists their new directory. All members have UID/GID 0:0. Neither format owns user profiles or directly references them in its hooks. Both keep the desktop entry pointing directly at `/opt/Netcatty/netcatty %U` with SSH, Telnet and JMS handlers. Dependencies are unchanged within each pair; neither explicitly requires a Secret Service provider. RPM needs rich dependency support and xdg-utils; Pacman lists 14 dependencies including libappindicator-gtk3. This does not check repository availability.

The CLI link and AppArmor policy are hook-managed. RPM post-uninstall removes the alternative or link and removes the policy without checking the remaining package count. An old scriptlet could undo new registration. Pacman has post_install and post_remove but no post_upgrade, so do not assume an upgrade reapplies sandbox mode 4755, refreshes caches or repairs the link. Verify those effects, desktop handlers and synthetic profile hashes on disposable native systems before claiming rollback.
