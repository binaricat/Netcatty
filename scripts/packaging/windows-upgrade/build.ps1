param(
    [Parameter(Mandatory = $true)][string]$AppDir,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [switch]$RequireSigned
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
if ($Version -notmatch '^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$') { throw 'Invalid app version' }
if (Test-Path -LiteralPath (Join-Path $OutputDir 'latest.yml')) { throw 'Output directory already has update metadata' }

# Keep the packaging tool isolated from the plugin workspaces and pin the
# same builder used by the published Electron v1.2.4 (26.15.2).
npm ci --prefix $PSScriptRoot --ignore-scripts --no-audit --no-fund
if ($LASTEXITCODE) { throw 'Failed to install pinned Windows installer tooling' }
$builder = Join-Path $PSScriptRoot 'node_modules/electron-builder/cli.js'

# The stock StartApp invokes StdUtils.ExecShellAsUser via a retained shortcut.
# On current-user updates that shell handoff can hide the Electron data directory
# from the new process even though both have the same SID/medium token. Launch
# the exact installed executable directly only for an already unelevated
# current-user update; never inherit administrator privileges. Leave every
# elevated/per-machine or normal installation on the stock shell handoff.
$commonNsis = Join-Path $PSScriptRoot 'node_modules/app-builder-lib/templates/nsis/common.nsh'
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
$project = Join-Path $repo ('target/windows-upgrade-project-' + [Guid]::NewGuid().ToString('N'))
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
$configPath = Join-Path $project 'electron-builder.json'
$config | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $configPath -Encoding utf8

$oldDiscovery = $env:CSC_IDENTITY_AUTO_DISCOVERY
try {
    if ($RequireSigned) {
        if ((Get-AuthenticodeSignature -FilePath $exe).Status -ne 'Valid') {
            throw 'A signed release candidate requires the native executable to be Authenticode valid before packaging.'
        }
    } else {
        # Unsigned local CI artifact, never silently discover personal signers.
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
foreach ($file in @($installer, $blockmap, $latest)) {
    if (!(Test-Path -LiteralPath $file)) { throw "Missing old-compatible update artifact: $file" }
}
$shaBytes = [Convert]::FromHexString((Get-FileHash -LiteralPath $installer -Algorithm SHA512).Hash)
$sha512 = [Convert]::ToBase64String($shaBytes)
$metadata = Get-Content -LiteralPath $latest -Raw
if (!$metadata.Contains($sha512) -or !$metadata.Contains((Split-Path $installer -Leaf)) -or !$metadata.Contains("version: $Version")) {
    throw 'Generated latest.yml does not authenticate the installer'
}
$signature = (Get-AuthenticodeSignature -FilePath $installer).Status
if ($RequireSigned -and $signature -ne 'Valid') { throw "Installer signature is not valid: $signature" }
if (!$RequireSigned -and $signature -ne 'Valid') {
    Write-Warning 'Unsigned Windows upgrade test candidate: do not publish as a trusted production update.'
}
@($installer, $blockmap, $latest) | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant())  $(Split-Path $_ -Leaf)"
} | Set-Content -LiteralPath (Join-Path $OutputDir 'SHA256SUMS') -Encoding utf8
