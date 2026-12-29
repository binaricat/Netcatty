$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:USERNAME -ne 'runneradmin' -or
    $env:GITHUB_REPOSITORY -ne 'binaricat/Netcatty' -or $env:GITHUB_REF -ne 'refs/heads/qa/5150-installed-win-729368f') { throw 'Wrong runner or ref' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class Profile5150 {
    [DllImport("shell32.dll", PreserveSig=false)] public static extern void SHGetKnownFolderPath([MarshalAs(UnmanagedType.LPStruct)] Guid id, uint flags, IntPtr token, out IntPtr path);
}
'@
$ptr = [IntPtr]::Zero
[Profile5150]::SHGetKnownFolderPath([guid]'3eb685db-65f9-4cf6-a03a-e3ef65729f3d',0,[IntPtr]::Zero,[ref]$ptr)
$roam = [Runtime.InteropServices.Marshal]::PtrToStringUni($ptr)
[Runtime.InteropServices.Marshal]::FreeCoTaskMem($ptr)
if ($roam -ne $env:APPDATA -or $roam -ne "$env:USERPROFILE\AppData\Roaming" -or
    $env:LOCALAPPDATA -ne "$env:USERPROFILE\AppData\Local" -or (Get-ChildItem Env:PORTABLE_EXECUTABLE*) -or
    (Get-Process Netcatty -ErrorAction SilentlyContinue)) { throw 'Unexpected profile or running app' }
$link = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Netcatty.lnk'
foreach ($p in "$roam\netcatty", "$roam\netcatty-gpui", "$roam\native-v2", "$env:LOCALAPPDATA\Programs\Netcatty", $link) {
    if (Test-Path -LiteralPath $p) { throw 'Not a clean image' }
}
$sample = [guid]::NewGuid().ToByteArray()
$cipher = [Security.Cryptography.ProtectedData]::Protect($sample,$null,'CurrentUser')
$plain = [Security.Cryptography.ProtectedData]::Unprotect($cipher,$null,'CurrentUser')
if ([Convert]::ToBase64String($plain) -ne [Convert]::ToBase64String($sample)) { throw 'DPAPI failed' }
Write-Host "Known Folder: $roam; DPAPI current-user round trip OK; session $((Get-Process -Id $PID).SessionId)"
$file = "$env:RUNNER_TEMP\Netcatty-1.2.4-win-x64.exe"
Invoke-WebRequest 'https://github.com/binaricat/Netcatty/releases/download/v1.2.4/Netcatty-1.2.4-win-x64.exe' -OutFile $file
if ((Get-FileHash $file).Hash -ne '37b5803b8d61c49509c0cec05f8fd06e1e6998c595de33e1adc899f26868f7f9') { throw 'Unexpected installer digest' }
if ((Get-Content candidate/source.txt) -ne $env:SOURCE) { throw 'Unexpected candidate' }
if ($env:SCENARIO -eq 'fresh') {
    "QA5150_EXE=$env:LOCALAPPDATA\Programs\Netcatty\Netcatty.exe" >> $env:GITHUB_ENV
    return
}
$proc = Start-Process $file -ArgumentList '/S','/currentuser' -PassThru
if (!$proc.WaitForExit(150000) -or $proc.ExitCode -ne 0) { throw 'Installer failed' }
$exe = (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath
if ($exe -notlike "$env:LOCALAPPDATA\Programs\*\Netcatty.exe" -or (Get-Item $exe).VersionInfo.FileVersion -notmatch '^1\.2\.4(\.0)?$' -or
    (Test-Path (Join-Path (Split-Path $exe) 'data'))) { throw "Unexpected installed target: $exe" }
Write-Host "Installed 1.2.4: $exe"
"QA5150_EXE=$exe" >> $env:GITHUB_ENV
