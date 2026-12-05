$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)

try {
    $rawInput = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($rawInput)) {
        [Console]::Out.WriteLine('{"ok":false,"error":"empty_input"}')
        exit 0
    }
    $req = ConvertFrom-Json -InputObject $rawInput
} catch {
    [Console]::Out.WriteLine('{"ok":false,"error":"invalid_input"}')
    exit 0
}

$op = if ($null -ne $req.op) { [string]$req.op } else { '' }
$target = if ($null -ne $req.target) { [string]$req.target } else { '' }

if ([string]::IsNullOrWhiteSpace($target)) {
    [Console]::Out.WriteLine('{"ok":false,"error":"missing_target"}')
    exit 0
}

$csharpSource = @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class NetcattyWinCred
{
    public const uint CRED_TYPE_GENERIC = 1;
    public const uint CRED_TYPE_DOMAIN_PASSWORD = 2;
    public const uint CRED_PERSIST_SESSION = 1;
    public const int ERROR_NOT_FOUND = 1168;

    [StructLayout(LayoutKind.Sequential)]
    private struct FILETIME
    {
        public uint dwLowDateTime;
        public uint dwHighDateTime;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct CREDENTIAL
    {
        public uint Flags;
        public uint Type;
        public string TargetName;
        public string Comment;
        public FILETIME LastWritten;
        public uint CredentialBlobSize;
        public IntPtr CredentialBlob;
        public uint Persist;
        public uint AttributeCount;
        public IntPtr Attributes;
        public string TargetAlias;
        public string UserName;
    }

    [DllImport("advapi32.dll", EntryPoint = "CredReadW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredRead(string target, uint type, uint reservedFlag, out IntPtr credentialPtr);

    [DllImport("advapi32.dll", EntryPoint = "CredWriteW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredWrite([In] ref CREDENTIAL userCredential, [In] uint flags);

    [DllImport("advapi32.dll", EntryPoint = "CredDeleteW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredDelete(string target, uint type, uint flags);

    [DllImport("advapi32.dll", EntryPoint = "CredFree", SetLastError = false)]
    private static extern void CredFree([In] IntPtr buffer);

    private static int ReadOneType(string target, uint type)
    {
        IntPtr ptr = IntPtr.Zero;
        try
        {
            if (CredRead(target, type, 0, out ptr))
            {
                return 1;
            }
            int err = Marshal.GetLastWin32Error();
            if (err == ERROR_NOT_FOUND)
            {
                return 0;
            }
            return err > 0 ? -err : -1;
        }
        finally
        {
            if (ptr != IntPtr.Zero)
            {
                CredFree(ptr);
            }
        }
    }

    public static int ReadDomain(string target)
    {
        return ReadOneType(target, CRED_TYPE_DOMAIN_PASSWORD);
    }

    public static int ReadGeneric(string target)
    {
        return ReadOneType(target, CRED_TYPE_GENERIC);
    }

    public static int Exists(string target)
    {
        int domainResult = ReadOneType(target, CRED_TYPE_DOMAIN_PASSWORD);
        if (domainResult != 0)
        {
            return domainResult;
        }
        return ReadOneType(target, CRED_TYPE_GENERIC);
    }

    public static int Write(string target, string username, string password)
    {
        string rawPassword = password ?? string.Empty;
        int charByteCount = Encoding.Unicode.GetByteCount(rawPassword);
        // Store CRED_TYPE_DOMAIN_PASSWORD as UTF-16LE with terminating NUL: (lstrlen(password) + 1) * sizeof(WCHAR).
        byte[] secretBytes = new byte[charByteCount + 2];
        if (rawPassword.Length > 0)
        {
            Encoding.Unicode.GetBytes(rawPassword, 0, rawPassword.Length, secretBytes, 0);
        }
        IntPtr blobPtr = IntPtr.Zero;
        try
        {
            if (secretBytes.Length > 0)
            {
                blobPtr = Marshal.AllocCoTaskMem(secretBytes.Length);
                Marshal.Copy(secretBytes, 0, blobPtr, secretBytes.Length);
            }

            CREDENTIAL cred = new CREDENTIAL();
            cred.Flags = 0;
            cred.Type = CRED_TYPE_DOMAIN_PASSWORD;
            cred.TargetName = target;
            cred.Comment = null;
            cred.CredentialBlobSize = (uint)secretBytes.Length;
            cred.CredentialBlob = blobPtr;
            cred.Persist = CRED_PERSIST_SESSION;
            cred.AttributeCount = 0;
            cred.Attributes = IntPtr.Zero;
            cred.TargetAlias = null;
            cred.UserName = string.IsNullOrEmpty(username) ? null : username;

            if (CredWrite(ref cred, 0))
            {
                return 0;
            }
            int err = Marshal.GetLastWin32Error();
            return err > 0 ? err : -1;
        }
        finally
        {
            if (blobPtr != IntPtr.Zero)
            {
                if (secretBytes.Length > 0)
                {
                    byte[] zeros = new byte[secretBytes.Length];
                    Marshal.Copy(zeros, 0, blobPtr, zeros.Length);
                }
                Marshal.FreeCoTaskMem(blobPtr);
            }
            Array.Clear(secretBytes, 0, secretBytes.Length);
        }
    }

    private static int DeleteOneType(string target, uint type)
    {
        if (CredDelete(target, type, 0))
        {
            return 1;
        }
        int err = Marshal.GetLastWin32Error();
        if (err == ERROR_NOT_FOUND)
        {
            return 0;
        }
        return err > 0 ? -err : -1;
    }

    public static int Delete(string target)
    {
        return Delete(target, true);
    }

    public static int Delete(string target, bool includeGeneric)
    {
        int domainResult = DeleteOneType(target, CRED_TYPE_DOMAIN_PASSWORD);
        int genericResult = includeGeneric ? DeleteOneType(target, CRED_TYPE_GENERIC) : 0;
        if (domainResult < 0)
        {
            return domainResult;
        }
        if (genericResult < 0)
        {
            return genericResult;
        }
        return (domainResult == 1 || genericResult == 1) ? 1 : 0;
    }
}
'@

try {
    if (-not ([System.Management.Automation.PSTypeName]'NetcattyWinCred').Type) {
        Add-Type -TypeDefinition $csharpSource -Language CSharp
    }
} catch {
    [Console]::Out.WriteLine('{"ok":false,"error":"init_failed"}')
    exit 0
}

try {
    if ($op -eq 'read') {
        $domainRc = [NetcattyWinCred]::ReadDomain($target)
        if ($domainRc -lt 0) {
            $code = -$domainRc
            [Console]::Out.WriteLine(('{"ok":false,"exists":false,"existsDomain":false,"existsGeneric":false,"errorCode":' + $code + '}'))
            exit 0
        }
        $genericRc = [NetcattyWinCred]::ReadGeneric($target)
        if ($genericRc -lt 0) {
            $code = -$genericRc
            [Console]::Out.WriteLine(('{"ok":false,"exists":false,"existsDomain":false,"existsGeneric":false,"errorCode":' + $code + '}'))
            exit 0
        }
        $existsDomain = ($domainRc -eq 1)
        $existsGeneric = ($genericRc -eq 1)
        $exists = ($existsDomain -or $existsGeneric)
        $existsJson = if ($exists) { 'true' } else { 'false' }
        $domainJson = if ($existsDomain) { 'true' } else { 'false' }
        $genericJson = if ($existsGeneric) { 'true' } else { 'false' }
        [Console]::Out.WriteLine(('{"ok":true,"exists":' + $existsJson + ',"existsDomain":' + $domainJson + ',"existsGeneric":' + $genericJson + '}'))
        exit 0
    }

    if ($op -eq 'write') {
        $username = if ($null -ne $req.username) { [string]$req.username } else { '' }
        $password = if ($null -ne $req.password) { [string]$req.password } else { '' }
        if ($password.Length -eq 0) {
            [Console]::Out.WriteLine('{"ok":false,"error":"missing_password"}')
            exit 0
        }
        $rc = [NetcattyWinCred]::Write($target, $username, $password)
        if ($rc -eq 0) {
            [Console]::Out.WriteLine('{"ok":true}')
        } else {
            [Console]::Out.WriteLine(('{"ok":false,"errorCode":' + $rc + '}'))
        }
        exit 0
    }

    if ($op -eq 'delete') {
        $domainOnly = ($null -ne $req.domainOnly -and [bool]$req.domainOnly)
        $rc = if ($domainOnly) { [NetcattyWinCred]::Delete($target, $false) } else { [NetcattyWinCred]::Delete($target) }
        if ($rc -eq 1) {
            [Console]::Out.WriteLine('{"ok":true,"deleted":true}')
        } elseif ($rc -eq 0) {
            [Console]::Out.WriteLine('{"ok":true,"deleted":false}')
        } else {
            $code = -$rc
            [Console]::Out.WriteLine(('{"ok":false,"errorCode":' + $code + '}'))
        }
        exit 0
    }

    [Console]::Out.WriteLine('{"ok":false,"error":"unknown_op"}')
} catch {
    [Console]::Out.WriteLine('{"ok":false,"error":"operation_failed"}')
}
