param([Parameter(Mandatory)][string]$TestBinary)
$ErrorActionPreference = 'Stop'
if ([Environment]::UserName -notmatch '^nc-upgrade-lab[0-9]*$') {
    throw 'Use a dedicated nc-upgrade-lab account in an offline Windows VM.'
}
Add-Type -AssemblyName System.Security
function Protect-LabBytes([byte[]]$Bytes) {
    return [Security.Cryptography.ProtectedData]::Protect($Bytes, $null, 'CurrentUser')
}
$key = New-Object byte[] 32
$rng = [Security.Cryptography.RandomNumberGenerator]::Create()
try {
    $rng.GetBytes($key)
    $wrapped = [Convert]::ToBase64String([Text.Encoding]::ASCII.GetBytes('DPAPI') + (Protect-LabBytes $key))
    $state = @{os_crypt = @{encrypted_key = $wrapped}} | ConvertTo-Json -Compress
    $env:NC_TEST_STATE = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($state))
    $env:NC_TEST_LEGACY = [Convert]::ToBase64String((Protect-LabBytes ([Text.Encoding]::UTF8.GetBytes('synthetic-secret'))))
    $env:NC_TEST_FIELD = [Convert]::ToBase64String($key) | node -e '
        const crypto = require(`node:crypto`);
        const key = Buffer.from(require(`node:fs`).readFileSync(0, `utf8`).trim(), `base64`);
        const iv = crypto.randomBytes(12);
        const c = crypto.createCipheriv(`aes-256-gcm`, key, iv);
        console.log(Buffer.concat([Buffer.from(`v10`), iv, c.update(`synthetic-secret`), c.final(), c.getAuthTag()]).toString(`base64`));'
    if ($LASTEXITCODE) { throw 'Failed to create synthetic field' }
    $test = 'storage::desktop::windows_io::credentials::tests::windows_dpapi_fixture'
    $result = & $TestBinary --ignored --exact $test
    if ($LASTEXITCODE -or !($result -match 'test result: ok. 1 passed;')) { throw 'DPAPI fixture failed or missing' }
    $result
} finally {
    $rng.Dispose()
    [Array]::Clear($key, 0, $key.Length)
    Remove-Item Env:NC_TEST_STATE,Env:NC_TEST_FIELD,Env:NC_TEST_LEGACY -ErrorAction SilentlyContinue
}
