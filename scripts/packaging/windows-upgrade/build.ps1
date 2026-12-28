param(
    [Parameter(Mandatory = $true)][string]$AppDir,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [switch]$RequireSigned,
    [switch]$LegacyRelease
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$AppDir = (Resolve-Path -LiteralPath $AppDir).Path
$OutputDir = [IO.Path]::GetFullPath($OutputDir)
$exe = Join-Path $AppDir 'Netcatty.exe'
if (!(Test-Path -LiteralPath $exe) -or
    !(Test-Path -LiteralPath (Join-Path $AppDir 'resources/netcatty-package')) -or
    (Test-Path -LiteralPath (Join-Path $AppDir 'data')) -or
    (Test-Path -LiteralPath (Join-Path $AppDir 'resources/app.asar'))) {
    throw 'Expected a clean, packaged native GPUI stage; refusing to include a profile or Electron runtime.'
}
if ($Version -cnotmatch '^\d+\.\d+\.\d+(-rc\.[1-9][0-9]*)?$') { throw 'Invalid app version' }
$manualOnly = $Version.Contains('-rc.')
if (Test-Path -LiteralPath (Join-Path $OutputDir 'latest.yml')) { throw 'Output directory already has update metadata' }

# Keep the packaging tool isolated from the plugin workspaces and pin the
# same builder used by the published Electron v1.2.4 (26.15.2).
# A runner can have NODE_ENV=production or npm workspace configuration. Install
# the locked dev tooling in a standalone directory, outside the repo's workspace.
$tempBase = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$tooling = Join-Path $tempBase ('netcatty-windows-upgrade-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tooling | Out-Null
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'package.json') -Destination $tooling
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'package-lock.json') -Destination $tooling
Push-Location $tooling
try {
    npm ci --include=dev --workspaces=false --ignore-scripts --no-audit --no-fund
    if ($LASTEXITCODE) { throw 'Failed to install pinned Windows installer tooling' }
} finally { Pop-Location }

# Resolve the actual nested dependency tree selected by npm, rather than
# assuming every dependency is hoisted to a specific node_modules location.
$builder = node -p "require.resolve('electron-builder/cli.js',{paths:[process.argv[1]]})" $tooling
if ($LASTEXITCODE -or !$builder) { throw 'Could not resolve locked electron-builder CLI' }
$builderPackage = node -p "require.resolve('electron-builder/package.json',{paths:[process.argv[1]]})" $tooling
if ($LASTEXITCODE -or !$builderPackage) { throw 'Could not resolve locked electron-builder metadata' }
$libPackage = node -p "require.resolve('app-builder-lib/package.json',{paths:[process.argv[1]]})" (Split-Path $builder)
if ($LASTEXITCODE -or !$libPackage) { throw 'Could not resolve locked app-builder-lib metadata' }
$toolingPrefix = [IO.Path]::GetFullPath($tooling) + [IO.Path]::DirectorySeparatorChar
foreach ($resolved in @($builder, $builderPackage, $libPackage)) {
    if (![IO.Path]::GetFullPath($resolved).StartsWith($toolingPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Windows installer tool resolved outside its standalone lock directory'
    }
}
foreach ($metadata in @($builderPackage, $libPackage)) {
    if ((Get-Content -LiteralPath $metadata -Raw | ConvertFrom-Json).version -ne '26.15.2') {
        throw 'Unexpected Windows installer tool version; review the lock before packaging'
    }
}

# The stock StartApp invokes StdUtils.ExecShellAsUser via a retained shortcut.
# On current-user updates that shell handoff can hide the Electron data directory
# from the new process even though both have the same SID/medium token. Launch
# the exact installed executable directly only for an already unelevated
# current-user update; never inherit administrator privileges. Leave every
# elevated/per-machine or normal installation on the stock shell handoff.
$commonNsis = Join-Path (Split-Path $libPackage) 'templates/nsis/common.nsh'
$stockStart = '  ${StdUtils.ExecShellAsUser} $0 "$launchLink" "open" "$startAppArgs"'
$directStart = @'
  ${if} ${isUpdated}
    ${andIf} $installMode == "CurrentUser"
    ${andIfNot} ${UAC_IsAdmin}
      Exec '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" $startAppArgs'
  ${else}
    ${StdUtils.ExecShellAsUser} $0 "$launchLink" "open" "$startAppArgs"
  ${endif}
'@
$nsisText = [IO.File]::ReadAllText($commonNsis)
if ([regex]::Matches($nsisText, [regex]::Escape($stockStart)).Count -ne 1) {
    throw 'Unexpected pinned electron-builder StartApp template; review updater launch safety before packaging.'
}
[IO.File]::WriteAllText($commonNsis, $nsisText.Replace($stockStart, $directStart), [Text.UTF8Encoding]::new($false))

# No Electron build / runtime is packaged: metadata only, with --prepackaged.
$project = Join-Path $tooling 'app-metadata'
New-Item -ItemType Directory -Path $project | Out-Null
@{
    name = 'netcatty'
    version = $Version
    description = 'Netcatty SSH client'
    author = 'binaricat'
    private = $true
    main = 'index.js'
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $project 'package.json') -Encoding utf8

$config = @{
    appId = 'com.netcatty.app'
    productName = 'Netcatty'
    artifactName = '${productName}-${version}-win-${arch}.${ext}'
    # Required metadata for electron-builder; no Electron is downloaded or
    # copied because the stage is supplied with --prepackaged.
    electronVersion = '45.5.0'
    directories = @{ output = $OutputDir }
    protocols = @(
        @{ name = 'SSH URL'; schemes = @('ssh') },
        @{ name = 'Telnet URL'; schemes = @('telnet') },
        @{ name = 'JumpServer URL'; schemes = @('jms') }
    )
    win = @{
        target = @(@{target = 'nsis'; arch = @('x64')})
        icon = (Join-Path $repo 'public/icon-win.png')
        # Preserve the exact native executable and any pre-existing signature.
        signAndEditExecutable = $false
    }
    nsis = @{
        include = (Join-Path $repo 'build/installer.nsh')
        oneClick = $false
        perMachine = $false
        allowElevation = $true
        allowToChangeInstallationDirectory = $true
        createDesktopShortcut = $false
        createStartMenuShortcut = $true
        shortcutName = 'Netcatty'
    }
    publish = @(
        @{provider = 'github'; owner = 'binaricat'; repo = 'Netcatty'; releaseType = 'release'}
    )
}
if ($manualOnly) {
    $config.publish = $null
    $config.nsis.differentialPackage = $false
}
$configPath = Join-Path $project 'electron-builder.json'
$config | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $configPath -Encoding utf8

$oldDiscovery = $env:CSC_IDENTITY_AUTO_DISCOVERY
try {
    if ($RequireSigned) {
        if ((Get-AuthenticodeSignature -FilePath $exe).Status -ne 'Valid') {
            throw 'A signed release candidate requires the native executable to be Authenticode valid before packaging.'
        }
    } else {
        # Never silently discover personal signers, even on legacy release builds.
        if ($env:CSC_LINK -or $env:WIN_CSC_LINK) {
            throw 'Explicit Windows signing credentials require -RequireSigned.'
        }
        $env:CSC_IDENTITY_AUTO_DISCOVERY = 'false'
    }

    node $builder --config $configPath --projectDir $project --win nsis --x64 --prepackaged $AppDir --publish never
    if ($LASTEXITCODE) { throw 'Electron-compatible NSIS packaging failed' }
} finally {
    if ($null -eq $oldDiscovery) { Remove-Item Env:\CSC_IDENTITY_AUTO_DISCOVERY -ErrorAction SilentlyContinue }
    else { $env:CSC_IDENTITY_AUTO_DISCOVERY = $oldDiscovery }
}

$installer = Join-Path $OutputDir "Netcatty-$Version-win-x64.exe"
$blockmap = "$installer.blockmap"
$latest = Join-Path $OutputDir 'latest.yml'
$files = @($installer)
if ($manualOnly) {
    if (Get-ChildItem -LiteralPath $OutputDir -Filter 'latest*.yml') { throw 'Stable metadata in RC build' }
} else {
    $files += @($blockmap, $latest)
}
foreach ($file in $files) {
    if (!(Test-Path -LiteralPath $file)) { throw "Missing old-compatible update artifact: $file" }
}
if (!$manualOnly) {
    $shaBytes = [Convert]::FromHexString((Get-FileHash -LiteralPath $installer -Algorithm SHA512).Hash)
    $sha512 = [Convert]::ToBase64String($shaBytes)
    $metadata = Get-Content -LiteralPath $latest -Raw
    if (!$metadata.Contains($sha512) -or !$metadata.Contains((Split-Path $installer -Leaf)) -or !$metadata.Contains("version: $Version")) {
        throw 'Generated latest.yml does not authenticate the installer'
    }
    # Electron 1.2.4 checks this before offering an update. NSIS also guards manual installs.
    $floor = @(Select-String -LiteralPath (Join-Path $PSScriptRoot '../windows-version.nsh') -Pattern '^!define NETCATTY_MIN_BUILD (\d+)$')
    if ($floor.Count -ne 1 -or $metadata -match '(?m)^minimumSystemVersion:') { throw 'Unexpected Windows version metadata' }
    $minimum = $floor[0].Matches[0].Groups[1].Value
    Set-Content -LiteralPath $latest -Encoding utf8 -Value ($metadata.TrimEnd("`r", "`n") + "`nminimumSystemVersion: 10.0.$minimum")
}
$signature = (Get-AuthenticodeSignature -FilePath $installer).Status
if ($RequireSigned -and $signature -ne 'Valid') { throw "Installer signature is not valid: $signature" }
if (!$RequireSigned -and $signature -ne 'Valid') {
    if ($LegacyRelease) {
        Write-Warning 'Unsigned Windows release under CODE_SIGNING_POLICY.md. No publisher signature.'
    } else {
        Write-Warning 'Unsigned test candidate. Never publish a lab artifact.'
    }
}
$files | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant())  $(Split-Path $_ -Leaf)"
} | Set-Content -LiteralPath (Join-Path $OutputDir 'SHA256SUMS') -Encoding utf8
