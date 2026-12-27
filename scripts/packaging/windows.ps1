param([switch]$DirectUpgradeCandidate)

$ErrorActionPreference = 'Stop'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([\d.]+)"').Matches[0].Groups[1].Value
if (!$version) { throw 'Missing workspace version' }
Rename-Item stage/Netcatty/netcatty-gpui.exe Netcatty.exe
# Ship the x64 redistributable beside the app, including in the portable ZIP.
# The runner's System32 already has the CRT, so a launch test alone misses this.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vs) { throw 'Missing Visual Studio C++ installation' }
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory |
    Where-Object { $_.Parent.Parent.Name -match '^\d+\.\d+\.\d+(\.\d+)?$' } |
    Sort-Object { [version]$_.Parent.Parent.Name } -Descending | Select-Object -First 1
if (!$crt) { throw 'Missing app-local x64 C++ runtime' }
foreach ($name in 'vcruntime140.dll','vcruntime140_1.dll','msvcp140.dll','msvcp140_1.dll','msvcp140_2.dll','msvcp140_atomic_wait.dll','msvcp140_codecvt_ids.dll') {
    Copy-Item (Join-Path $crt.FullName $name) stage/Netcatty/
}
Compress-Archive -Path stage/Netcatty/* -DestinationPath "dist/Netcatty-$version-win-x64.zip"
makensis "/DVERSION=$version" scripts/packaging/windows.nsi
if ($LASTEXITCODE) { throw 'NSIS packaging failed' }
$installer = "dist/Netcatty-$version-win-x64.exe"
$probe = "$env:RUNNER_TEMP\Netcatty"
$p = Start-Process $installer -ArgumentList "/S /D=$probe" -Wait -PassThru
if ($p.ExitCode) { throw 'Install failed' }
$p = Start-Process "$probe\Netcatty.exe" -ArgumentList '--check-bundled-assets' -Wait -PassThru
if ($p.ExitCode) { throw 'Installed verification failed' }

# Private CI artifact, distinct from the side-by-side preview installer.
if ($DirectUpgradeCandidate) {
    & "$PSScriptRoot/windows-upgrade/build.ps1" -AppDir stage/Netcatty -Version $version -OutputDir dist/windows-upgrade-candidate
}
