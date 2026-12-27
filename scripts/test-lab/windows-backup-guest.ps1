$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$machine = Get-CimInstance Win32_ComputerSystem
if ($identity -notmatch ('^' + [regex]::Escape($machine.Name) + '\\nc-upgrade-lab[0-9]*$') -or
    $machine.PartOfDomain -or !$machine.HypervisorPresent -or
    $machine.Model -notmatch '^(Virtual Machine|VMware Virtual Platform|VMware[0-9]+,[0-9]+|VirtualBox)$') {
    throw 'Requires a disposable workgroup VM and a dedicated local nc-upgrade-lab login.'
}
if (@(Get-NetAdapter -IncludeHidden | Where-Object Status -eq 'Up').Count -or
    @(Get-NetRoute | Where-Object DestinationPrefix -in '0.0.0.0/0','::/0').Count) {
    throw 'Disconnect all guest network adapters before running.'
}
if ((Get-CimInstance Win32_LogicalDisk -Filter "DeviceID='C:'").DriveType -ne 3) {
    throw 'Requires a fixed guest-local C: drive.'
}

function Invoke-LabEscrow {
    Add-Type -AssemblyName System.Security
    $buffer = New-Object IO.MemoryStream
    [Console]::OpenStandardInput().CopyTo($buffer)
    if ($env:NC_ESCROW -eq 'seal') {
        $bytes = [Security.Cryptography.ProtectedData]::Protect($buffer.ToArray(), $null, 'CurrentUser')
    } elseif ($env:NC_ESCROW -eq 'open') {
        $bytes = [Security.Cryptography.ProtectedData]::Unprotect($buffer.ToArray(), $null, 'CurrentUser')
    } else { throw 'Unknown escrow operation' }
    [Console]::OpenStandardOutput().Write($bytes, 0, $bytes.Length)
}
