$ErrorActionPreference = 'Stop'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([\d.]+)"').Matches[0].Groups[1].Value
if (!$version) { throw 'Missing workspace version' }
Rename-Item stage/Netcatty/netcatty-gpui.exe Netcatty.exe
Compress-Archive -Path stage/Netcatty/* -DestinationPath "dist/Netcatty-$version-win-x64.zip"
makensis "/DVERSION=$version" scripts/packaging/windows.nsi
if ($LASTEXITCODE) { throw 'NSIS packaging failed' }
$installer = "dist/Netcatty-$version-win-x64.exe"
$probe = "$env:RUNNER_TEMP\Netcatty"
$p = Start-Process $installer -ArgumentList "/S /D=$probe" -Wait -PassThru
if ($p.ExitCode) { throw 'Install failed' }
$p = Start-Process "$probe\Netcatty.exe" -ArgumentList '--check-bundled-assets' -Wait -PassThru
if ($p.ExitCode) { throw 'Installed verification failed' }
