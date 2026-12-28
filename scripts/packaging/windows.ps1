param([switch]$DirectUpgradeCandidate, [switch]$ReleaseBuild)

$ErrorActionPreference = 'Stop'
$version = python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])'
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
# Modern runners supply ICU even when a user's Windows image does not.
# Check the shared ZIP/installer payload, including app-local dependencies.
$dumpbin = Get-ChildItem "$vs\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" |
    Sort-Object FullName -Descending | Select-Object -First 1
if (!$dumpbin) { throw 'Missing MSVC dumpbin' }
foreach ($pe in Get-ChildItem stage/Netcatty -File -Recurse -Include *.exe,*.dll) {
    $deps = & $dumpbin.FullName /nologo /dependents $pe.FullName
    if ($LASTEXITCODE) { throw "Cannot inspect $pe" }
    if ($deps -match '^\s*icu(?:uc|in)?\.dll\s*$') { throw "Unexpected Windows ICU dependency in $pe" }
}
Compress-Archive -Path stage/Netcatty/* -DestinationPath "dist/Netcatty-$version-win-x64.zip"
if ($ReleaseBuild) {
    # Build the legacy-identity installer directly from this tag's clean stage.
    # Never promote the preview installer or any separately uploaded lab files.
    & "$PSScriptRoot/windows-upgrade/build.ps1" -AppDir stage/Netcatty -Version $version -OutputDir dist -LegacyRelease
} else {
    makensis "/DVERSION=$version" scripts/packaging/windows.nsi
    if ($LASTEXITCODE) { throw 'NSIS packaging failed' }
    $installer = "dist/Netcatty-$version-win-x64.exe"
    $probe = "$env:RUNNER_TEMP\Netcatty"
    $p = Start-Process $installer -ArgumentList "/S /D=$probe" -Wait -PassThru
    if ($p.ExitCode) { throw 'Install failed' }
    $p = Start-Process "$probe\Netcatty.exe" -ArgumentList '--check-bundled-assets' -Wait -PassThru
    if ($p.ExitCode) { throw 'Installed verification failed' }
}

# Private CI artifact, distinct from the side-by-side preview installer.
if ($DirectUpgradeCandidate -and !$ReleaseBuild) {
    & "$PSScriptRoot/windows-upgrade/build.ps1" -AppDir stage/Netcatty -Version $version -OutputDir dist/windows-upgrade-candidate
}

if (($DirectUpgradeCandidate -or $ReleaseBuild) -and $env:GITHUB_ACTIONS -eq 'true' -and $env:NETCATTY_RUNNER -eq 'github-hosted') {
    $folder = if ($ReleaseBuild) { 'dist' } else { 'dist/windows-upgrade-candidate' }
    # Exercise the actual 1.2.4 install identity on a disposable Windows runner.
    $old = Join-Path $env:RUNNER_TEMP 'Netcatty-1.2.4-win-x64.exe'
    $existing = Join-Path $env:RUNNER_TEMP 'LegacyInstall'
    $oldHash = '37b5803b8d61c49509c0cec05f8fd06e1e6998c595de33e1adc899f26868f7f9'
    curl.exe -fLsS --retry 4 https://github.com/binaricat/Netcatty/releases/download/v1.2.4/Netcatty-1.2.4-win-x64.exe -o $old
    if ($LASTEXITCODE -or (Get-FileHash $old).Hash -ne $oldHash) { throw 'Invalid 1.2.4 fixture' }
    $p = Start-Process $old -ArgumentList "/S /D=$existing" -Wait -PassThru
    if ($p.ExitCode -or !(Test-Path "$existing/resources/app.asar")) { throw 'Legacy install failed' }
    # Give just the setup process a down-level OS version, then retry the
    # same installed copy normally. A guard after uninstall would lose it.
    $legacyHash = (Get-FileHash "$existing/Netcatty.exe").Hash
    $p = Start-Process "$folder/Netcatty-$version-win-x64.exe" -ArgumentList '/S --updated' `
        -Environment @{ __COMPAT_LAYER = 'WIN8RTM' } -Wait -PassThru
    if ($p.ExitCode -ne 1150 -or !(Test-Path "$existing/resources/app.asar") -or
        (Get-FileHash "$existing/Netcatty.exe").Hash -ne $legacyHash) {
        throw 'Unsupported Windows upgrade did not preserve the legacy installation'
    }
    $p = Start-Process "$folder/Netcatty-$version-win-x64.exe" -ArgumentList '/S --updated' -Wait -PassThru
    if ($p.ExitCode -or (Test-Path "$existing/resources/app.asar")) { throw 'Legacy upgrade failed' }
    if ((Get-FileHash "$existing/Netcatty.exe").Hash -ne (Get-FileHash 'stage/Netcatty/Netcatty.exe').Hash) {
        throw 'Upgrade did not replace the old executable in place'
    }
    $p = Start-Process "$existing/Netcatty.exe" -ArgumentList '--check-bundled-assets' -Wait -PassThru
    if ($p.ExitCode) { throw 'Upgraded asset verification failed' }
}
