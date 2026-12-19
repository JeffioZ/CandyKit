[CmdletBinding()]
param(
    [switch]$Fast
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$cacheDir = Join-Path $repoRoot 'target'
$outputDir = Join-Path $repoRoot 'dist'
$targetTriple = 'x86_64-pc-windows-msvc'
$publishFiles = @()
$published = @()
$publishId = [Guid]::NewGuid().ToString('N')
$buildLock = $null

Push-Location -LiteralPath $repoRoot
try {
    # Hold a repository-local exclusive handle through build, publish and
    # rollback. Keep the empty lock file: deleting it would race other callers.
    New-Item -ItemType Directory -Path $cacheDir -Force | Out-Null
    try {
        $buildLock = [IO.File]::Open(
            (Join-Path $cacheDir '.candykit-build.lock'),
            [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    } catch {
        throw "Cannot acquire the build lock. Another build may be running; retry after it finishes. $($_.Exception.Message)"
    }
    New-Item -ItemType Directory -Path $outputDir -Force | Out-Null
    $profileDir = if ($Fast) { 'release-fast' } else { 'release' }
    $cargoArgs = if ($Fast) {
        @('build', '--locked', '--profile', 'release-fast')
    } else {
        @('build', '--locked', '--release')
    }
    if (-not $Fast) {
        # Trim local workspace, Cargo registry, and rustc stdlib prefixes from
        # panic/assert file paths in `.rdata` (saves ~45-60 KiB and avoids
        # leaking host paths). rustc matches `--remap-path-prefix` from last to
        # first, so more specific prefixes MUST come after broader ones.
        $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
        $remapFlags = @(
            "--remap-path-prefix=$repoRoot=.",
            "--remap-path-prefix=$cargoHome=c"
        )
        $regSrc = Join-Path $cargoHome 'registry\src'
        if (Test-Path -LiteralPath $regSrc) {
            foreach ($dir in Get-ChildItem -LiteralPath $regSrc -Directory -ErrorAction SilentlyContinue) {
                $remapFlags += "--remap-path-prefix=$($dir.FullName)=c"
            }
        }
        $rustcHash = (& rustc -vV 2>$null | Select-String '^commit-hash:\s*(\S+)' | ForEach-Object { $_.Matches[0].Groups[1].Value })
        if ($rustcHash) {
            $remapFlags += "--remap-path-prefix=/rustc/$rustcHash/library=r"
        }
        $tomlFlags = ($remapFlags | ForEach-Object { '"' + ($_ -replace '\\', '\\' -replace '"', '\"') + '"' }) -join ', '
        $cargoArgs += @('--config', "target.'cfg(all(windows, target_env = `"msvc`"))'.rustflags=[$tomlFlags]")
    }
    # Ignore per-tool target-directory overrides for this build entry point.
    $cargoArgs += @('--target', $targetTriple, '--target-dir', $cacheDir)
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed for x64 (exit $LASTEXITCODE). Executable in dist was not replaced."
    }
    # Stage complete file on the destination volume before replacing the EXE.
    $source = Join-Path $cacheDir "$targetTriple/$profileDir/CandyKit.exe"
    $destination = Join-Path $outputDir 'CandyKit-x64.exe'
    $entry = [pscustomobject]@{
        Destination = $destination
        Staged = "$destination.$publishId.new"
        Backup = "$destination.$publishId.bak"
        Existed = [IO.File]::Exists($destination)
    }
    $publishFiles += $entry
    Copy-Item -LiteralPath $source -Destination $entry.Staged
    try {
        foreach ($entry in $publishFiles) {
            if ($entry.Existed) {
                [IO.File]::Replace($entry.Staged, $entry.Destination, $entry.Backup, $true)
            } else {
                [IO.File]::Move($entry.Staged, $entry.Destination)
            }
            $published += $entry
        }
    } catch {
        $publishFailure = $_
        for ($index = $published.Count - 1; $index -ge 0; $index--) {
            $entry = $published[$index]
            try {
                if ($entry.Existed) {
                    [IO.File]::Replace($entry.Backup, $entry.Destination, $null, $true)
                } else {
                    Remove-Item -LiteralPath $entry.Destination
                }
            } catch {
                Write-Warning "Rollback failed for $($entry.Destination). Backup retained at $($entry.Backup): $_"
            }
        }
        throw $publishFailure
    }
    foreach ($entry in $publishFiles) {
        if ([IO.File]::Exists($entry.Backup)) {
            Remove-Item -LiteralPath $entry.Backup -ErrorAction Continue
        }
        if ($Fast) {
            Write-Output "Built (fast dev, not for release): $($entry.Destination)"
        } else {
            Write-Output "Built: $($entry.Destination)"
        }
    }
} finally {
    try {
        foreach ($entry in $publishFiles) {
            if ([IO.File]::Exists($entry.Staged)) {
                Remove-Item -LiteralPath $entry.Staged -ErrorAction Continue
            }
        }
    } finally {
        if ($null -ne $buildLock) { $buildLock.Dispose() }
        Pop-Location
    }
}
