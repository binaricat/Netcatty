param(
    [Parameter(Mandatory)][string]$TestBinary,
    [Parameter(Mandatory)][string]$ExpectedSha256
)
$ErrorActionPreference = 'Stop'
if (![string]::Equals($TestBinary, 'C:\Lab\vault-tests.exe', [StringComparison]::Ordinal) -or
    ![string]::Equals($PSScriptRoot, 'C:\Lab', [StringComparison]::Ordinal) -or
    $ExpectedSha256 -notmatch '\A[0-9a-fA-F]{64}\z') { throw 'Invalid lab path or digest.' }
if ([IO.DriveInfo]::new('C').DriveType -ne 'Fixed') { throw 'Not a fixed local drive.' }
function Assert-LabFile([string]$Path) {
    if ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Lab paths cannot use reparse points.'
    }
}
Assert-LabFile 'C:\'
Assert-LabFile 'C:\Lab'
Assert-LabFile 'C:\Lab\windows-backup-dpapi.ps1'
Assert-LabFile 'C:\Lab\windows-backup-guest.ps1'
& 'C:\Lab\windows-backup-guest.ps1'
$id = [guid]::NewGuid().ToString('D')
$test = 'runtime::vault_runtime::windows_backup_lab::offline_backup_slots'
foreach ($phase in 'seed','missing','wrong','restore','reopen') {
    Assert-LabFile 'C:\Lab'
    Assert-LabFile $TestBinary
    if ((Get-FileHash -LiteralPath $TestBinary -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'Unexpected test binary.'
    }
    $env:NC_BACKUP_LAB_SHA256 = $ExpectedSha256
    $env:NC_BACKUP_LAB_ID = $id
    $env:NC_BACKUP_LAB_PHASE = $phase
    try {
        $result = & $TestBinary --ignored --exact $test --test-threads=1
        if ($LASTEXITCODE -ne 0 -or !($result -match 'test result: ok\. 1 passed;') -or
            !($result -contains "test $test ... ok")) {
            throw "Failed or missing phase: $phase"
        }
        Write-Output "$phase OK"
    } finally {
        Remove-Item Env:NC_BACKUP_LAB_ID,Env:NC_BACKUP_LAB_PHASE,Env:NC_BACKUP_LAB_SHA256 -ErrorAction SilentlyContinue
    }
}
