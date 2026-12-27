"""Read-only Windows GUI lab checks. Never launch the application or send traffic."""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
import sys


def blockers(facts):
    required = {
        'lab_user_enabled': 'Expected dedicated local account missing, disabled or unknown',
        'lab_user_standard': 'Dedicated account is an administrator or membership unknown',
        'running_as_lab_user': 'Run inside the dedicated account',
        'shell_owned_by_lab_user': 'Dedicated interactive shell not verified',
        'interactive_desktop': 'Active WinSta0 input desktop required',
        'session_active': 'Interactive session is disconnected or unknown',
    }
    errors = [message for key, message in required.items() if facts.get(key) is not True]
    if (facts.get('loopback_families') != ['IPv4', 'IPv6']
            or facts.get('non_loopback_interfaces') != 0 or facts.get('external_adapters') != 0):
        errors.append('Cannot prove both IP stacks are loopback-only')
    if (facts.get('effective_admin') is not False or facts.get('elevated') is not False
            or facts.get('elevation_type') != 'Default'):
        errors.append('Require a standard token, not an elevated or filtered administrator')
    return errors


def process_facts():
    kernel = c.WinDLL('kernel32', use_last_error=True)
    user = c.WinDLL('user32', use_last_error=True)
    security = c.WinDLL('advapi32', use_last_error=True)
    token = w.HANDLE()
    if not security.OpenProcessToken(w.HANDLE(-1), 8, c.byref(token)):
        raise c.WinError(c.get_last_error())

    def info(kind):
        value, length = w.DWORD(), w.DWORD()
        if not security.GetTokenInformation(token, kind, c.byref(value), c.sizeof(value), c.byref(length)):
            raise c.WinError(c.get_last_error())
        return value.value

    try:
        elevation_type = {1: 'Default', 2: 'Full', 3: 'Limited'}.get(info(18))
        elevated = bool(info(20))
    finally:
        kernel.CloseHandle(token)

    def name(handle):
        text, size = c.create_unicode_buffer(256), w.DWORD()
        if handle and user.GetUserObjectInformationW(w.HANDLE(handle), 2, text, c.sizeof(text), c.byref(size)):
            return text.value.lower()

    user.GetProcessWindowStation.restype = w.HANDLE
    user.GetThreadDesktop.restype = w.HANDLE
    user.OpenInputDesktop.restype = w.HANDLE
    user.GetShellWindow.restype = w.HWND
    desktop = user.OpenInputDesktop(0, False, 1)  # DESKTOP_READOBJECTS
    try:
        interactive = (name(user.GetProcessWindowStation()) == 'winsta0'
                       and name(user.GetThreadDesktop(kernel.GetCurrentThreadId())) == 'default'
                       and name(desktop) == 'default')
    finally:
        if desktop:
            user.CloseDesktop(w.HANDLE(desktop))
    shell = w.DWORD()
    user.GetWindowThreadProcessId(w.HWND(user.GetShellWindow()), c.byref(shell))
    wts = c.WinDLL('wtsapi32')
    state, size = c.POINTER(w.DWORD)(), w.DWORD()
    active = None
    # WTSConnectState for this process's session, not another logged-in desktop.
    if wts.WTSQuerySessionInformationW(None, -1, 8, c.byref(state), c.byref(size)):
        try:
            active = size.value == c.sizeof(w.DWORD) and state[0] == 0
        finally:
            wts.WTSFreeMemory(state)
    return dict(effective_admin=bool(c.windll.shell32.IsUserAnAdmin()), elevated=elevated,
                elevation_type=elevation_type, interactive_desktop=interactive, session_active=active), shell.value


def system_facts(shell_pid, lab_user):
    # Only aggregate results leave PowerShell. No account lists, addresses or routes.
    script = r'''
    $ErrorActionPreference = 'Stop'
    $r = [ordered]@{}
    try {
        $u = Get-LocalUser -Name ([WildcardPattern]::Escape($env:NETCATTY_EXPECTED_USER)) -ErrorAction SilentlyContinue
        if ($u -and $u.Name -ne $env:NETCATTY_EXPECTED_USER) { throw 'unexpected account' }
        if (!$u) { $r.lab_user_enabled = $false; throw 'no lab account' }
        $r.lab_user_enabled = $u.Enabled
        $r.running_as_lab_user = $u.SID -eq [Security.Principal.WindowsIdentity]::GetCurrent().User
        $admins = @(Get-LocalGroupMember -SID S-1-5-32-544 | ForEach-Object { $_.SID.Value })
        $r.lab_user_standard = $admins.Count -gt 0 -and $admins -notcontains $u.SID.Value
        $shell = Get-CimInstance Win32_Process -Filter 'ProcessId = SHELL_PID'
        if ($shell.Name -eq 'explorer.exe' -and $shell.SessionId -gt 0 -and
            $shell.SessionId -eq (Get-Process -Id $PID).SessionId) {
            $owner = Invoke-CimMethod -InputObject $shell -MethodName GetOwnerSid
            $r.shell_owned_by_lab_user = $owner.ReturnValue -eq 0 -and $owner.Sid -eq $u.SID.Value
        }
    } catch { if (!$r.Contains('lab_user_enabled')) { $r.lab_user_enabled = $null } }
    try {
        $ip = @(Get-NetIPInterface -IncludeAllCompartments)
        $other = @($ip | Where-Object { $_.InterfaceIndex -ne 1 })
        $r.non_loopback_interfaces = $other.Count
        $r.connected_non_loopback = @($other | Where-Object ConnectionState -eq Connected).Count
        $r.loopback_families = @($ip | Where-Object { $_.InterfaceIndex -eq 1 -and $_.ConnectionState -eq 'Connected' } |
            ForEach-Object { $_.AddressFamily.ToString() } | Sort-Object)
        $r.external_adapters = @([Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
            Where-Object NetworkInterfaceType -ne Loopback).Count
    } catch { $r.external_adapters = $null }
    try {
        $profiles = @(Get-NetFirewallProfile -PolicyStore ActiveStore)
        $r.default_allow_profiles = @($profiles | Where-Object DefaultOutboundAction -eq Allow).Count
    } catch { $r.default_allow_profiles = $null }
    $r.hypervisor_present = (Get-CimInstance Win32_ComputerSystem).HypervisorPresent
    foreach ($feature in 'Containers-DisposableClientVM','Microsoft-Hyper-V-All','VirtualMachinePlatform','HypervisorPlatform') {
        try { $r[$feature] = (Get-WindowsOptionalFeature -Online -FeatureName $feature).State.ToString() }
        catch { $r[$feature] = 'Unknown' }
    }
    $r | ConvertTo-Json -Compress
    '''
    powershell = Path(os.environ['SystemRoot']) / 'System32/WindowsPowerShell/v1.0/powershell.exe'
    result = subprocess.run([powershell, '-NoProfile', '-NonInteractive', '-Command',
                             script.replace('SHELL_PID', str(shell_pid))],
                            env=dict(os.environ, NETCATTY_EXPECTED_USER=lab_user),
                            capture_output=True, check=True, timeout=45)
    facts = json.loads(result.stdout)
    if facts.get('HypervisorPlatform') == 'Enabled':
        present, written = w.BOOL(), w.DWORD()
        # WHvCapabilityCodeHypervisorPresent only; do not create a partition.
        status = c.WinDLL('WinHvPlatform').WHvGetCapability(0, c.byref(present), c.sizeof(present), c.byref(written))
        if status == 0 and written.value == c.sizeof(present):
            facts['whp_hypervisor_present'] = bool(present.value)
    return facts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--lab-user', default='NetcattyLab', help='Expected dedicated local login, not a privilege override')
    args = parser.parse_args()
    facts = {}
    if sys.platform == 'win32':
        try:
            facts, shell_pid = process_facts()
            facts.update(system_facts(shell_pid, args.lab_user))
        except (OSError, subprocess.SubprocessError, ValueError, KeyError) as error:
            facts['probe_error'] = type(error).__name__
    else:
        facts['probe_error'] = 'Windows required'
    errors = blockers(facts)
    print(json.dumps(dict(status='NOT_READY' if errors else 'LOCAL_CHECKS_PASS',
                          facts=facts, blockers=errors), indent=2))
    return 2 if errors else 0


if __name__ == '__main__':
    sys.exit(main())
