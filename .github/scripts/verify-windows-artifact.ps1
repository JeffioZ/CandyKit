param(
    [Parameter(Mandatory)][string]$Path,
    [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = 'Stop'
$resolved = (Resolve-Path -LiteralPath $Path).Path
$bytes = [IO.File]::ReadAllBytes($resolved)
$pe = [BitConverter]::ToInt32($bytes, 0x3c)
if ([BitConverter]::ToUInt32($bytes, $pe) -ne 0x4550) { throw 'Invalid PE signature' }
if ([BitConverter]::ToUInt16($bytes, $pe + 4) -ne 0x8664) { throw 'Wrong PE architecture (expected x64)' }
$sections = [BitConverter]::ToUInt16($bytes, $pe + 6)
$optional = $pe + 24
$table = $optional + [BitConverter]::ToUInt16($bytes, $pe + 20)
if ([BitConverter]::ToUInt16($bytes, $optional) -ne 0x20b) { throw 'Wrong PE optional header (expected PE32+)' }
if ([BitConverter]::ToUInt16($bytes, $optional + 68) -ne 2) { throw 'Expected Windows GUI subsystem' }
$directory = $optional + 112
if ([BitConverter]::ToUInt32($bytes, $directory + 13 * 8) -ne 0) {
    throw 'Delay imports require an explicit dependency review'
}
function Convert-Rva([uint32]$Rva) {
    for ($i = 0; $i -lt $sections; $i++) {
        $section = $table + $i * 40
        $address = [BitConverter]::ToUInt32($bytes, $section + 12)
        $size = [BitConverter]::ToUInt32($bytes, $section + 16)
        if ($Rva -ge $address -and $Rva -lt [uint64]$address + $size) {
            return [int]($Rva - $address + [BitConverter]::ToUInt32($bytes, $section + 20))
        }
    }
    throw "Invalid file RVA: $Rva"
}
$offset = Convert-Rva ([BitConverter]::ToUInt32($bytes, $directory + 8))
$imports = @()
while (($nameRva = [BitConverter]::ToUInt32($bytes, $offset + 12)) -ne 0) {
    $start = Convert-Rva $nameRva
    $end = $start
    while ($end -lt $bytes.Length -and $bytes[$end] -ne 0) { $end++ }
    if ($end -eq $bytes.Length) { throw 'Unterminated import name' }
    $imports += [Text.Encoding]::ASCII.GetString($bytes, $start, $end - $start).ToLowerInvariant()
    $offset += 20
}
# Explicit list: a new dependency must be reviewed rather than silently shipped.
$systemDlls = @(
    'kernel32.dll', 'gdi32.dll', 'user32.dll', 'uxtheme.dll', 'shell32.dll',
    'comctl32.dll', 'oleaut32.dll', 'ntdll.dll', 'ole32.dll', 'pdh.dll',
    'version.dll', 'advapi32.dll', 'winhttp.dll', 'gdiplus.dll', 'powrprof.dll',
    'comdlg32.dll', 'combase.dll', 'dwmapi.dll', 'bcryptprimitives.dll',
    # bcrypt.dll: CNG hash provider (self-update SHA-256 verification);
    # inbox since Vista, part of the system-DLLs-only dependency rule.
    'bcrypt.dll',
    # shlwapi.dll: SHLoadIndirectString for read-only MUI / ms-resource
    # resolution in Context Menu Manager; inbox Windows system DLL.
    'shlwapi.dll',
    # wintrust.dll: WinVerifyTrust and CryptCATAdmin* for Authenticode and
    # Windows Catalog signature checks in Startup Manager; inbox system DLL.
    'wintrust.dll',
    # crypt32.dll: DPAPI (CryptProtectData / CryptUnprotectData) for user-scoped
    # encrypted GitHub PAT storage; inbox Windows system DLL.
    'crypt32.dll',
    # iphlpapi.dll: GetExtendedTcpTable for Antigravity local language_server
    # loopback port discovery; inbox Windows system DLL.
    'iphlpapi.dll',
    'wtsapi32.dll',
    # cpui / winit / accesskit inbox Windows system DLLs (Windows 10 1607+):
    # UI Automation, Per-Monitor DPI scaling, and IME input handling.
    'uiautomationcore.dll',
    'api-ms-win-shcore-scaling-l1-1-1.dll',
    'imm32.dll',
    'api-ms-win-core-synch-l1-2-0.dll',
    # Universal CRT API sets: inbox on Windows 10 / Server 2016+ (no VC++
    # Redistributable required; vcruntime stays statically linked).
    'api-ms-win-crt-heap-l1-1-0.dll', 'api-ms-win-crt-locale-l1-1-0.dll',
    'api-ms-win-crt-math-l1-1-0.dll', 'api-ms-win-crt-runtime-l1-1-0.dll',
    'api-ms-win-crt-stdio-l1-1-0.dll', 'api-ms-win-crt-string-l1-1-0.dll'
)
foreach ($dll in $imports) {
    if ($dll -notin $systemDlls) { throw "Unreviewed runtime import: $dll" }
}
$info = [Diagnostics.FileVersionInfo]::GetVersionInfo($resolved)
if ($info.ProductVersion -ne $Version) { throw "Product version mismatch: $($info.ProductVersion)" }
if ($info.OriginalFilename -ne 'CandyKit-x64.exe') { throw 'OriginalFilename mismatch' }
$core = ($Version.TrimStart('v') -split '[-+]')[0]
$numeric = if ($core -match '^\d+\.\d+\.\d+$') { "$core.0" } else { '0.0.0.0' }
if ($info.FileVersion -ne $numeric) { throw "Fixed version mismatch: $($info.FileVersion), expected $numeric" }
$text = [Text.Encoding]::UTF8.GetString($bytes)
foreach ($marker in 'Microsoft.Windows.Common-Controls', 'PerMonitorV2', 'True/PM') {
    if (!$text.Contains($marker)) { throw "Missing embedded manifest marker: $marker" }
}
if ($text.Contains('CANDYKIT_DEVTOOLS') -or $text.Contains('IDLETRIGGER_DEVTOOLS')) { throw 'Diagnostic switches found in release artifact' }
$softBudgetBytes = 6291456 # 6.0 MiB (v4 golden perf/size profile with 5 locales)
if ($bytes.Length -gt $softBudgetBytes) {
    Write-Warning "Artifact size ($($bytes.Length) bytes) exceeded soft budget ($softBudgetBytes bytes) for x64"
}
Write-Output "Verified x64 $Version ($($bytes.Length) bytes): $($imports -join ', ')"
