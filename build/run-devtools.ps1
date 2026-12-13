# Devtools 诊断启动器：运行 target 中的诊断 EXE（不进 dist，符合仓库约定）。
# 用法示例：
#   pwsh -NoProfile -File build\run-devtools.ps1 -Preview                        # 检查更新到新版本 (9.9.9) + 模拟下载预览
#   pwsh -NoProfile -File build\run-devtools.ps1 -ActionWarning                  # 自动任务动作倒计时预览（不执行真实关机）
#   pwsh -NoProfile -File build\run-devtools.ps1 -WarningPreview                 # 空闲监测预警倒计时预览
#   pwsh -NoProfile -File build\run-devtools.ps1 -Preview -ActionWarning -Log    # 组合预览 + 强制日志
#   pwsh -NoProfile -File build\run-devtools.ps1 -Preview -Log -AppData D:\scratch\ck   # 数据目录演练
param(
    # 自更新 UI 预览：注入 9.9.9 模拟新版本与下载动画（不联网、不替换程序）
    [switch]$Preview,
    # 自动任务动作倒计时预览（含推迟 5 分钟与 Esc 取消，不执行真实系统动作）
    [switch]$ActionWarning,
    # 空闲监测预警倒计时预览（不执行真实系统动作）
    [switch]$WarningPreview,
    # 强制写日志
    [switch]$Log,
    # 数据目录覆盖（AppData 命名方案 + 一次性迁移演练；不传则保持 EXE 旁旧模式）
    [string]$AppData = '',
    # 额外变量，形如 -Extra CANDYKIT_DEVTOOLS_THEME=dark,CANDYKIT_DEVTOOLS_IDLE_MONITOR_SECONDS=20
    [string[]]$Extra = @()
)

$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $repo 'target\x86_64-pc-windows-msvc\release\CandyKit.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    Write-Host "诊断 EXE 不存在：$exe" -ForegroundColor Red
    Write-Host '先构建：cargo build --locked --release --features devtools --target x86_64-pc-windows-msvc'
    exit 1
}

$exeText = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if (-not $exeText.Contains('CANDYKIT_DEVTOOLS')) {
    Write-Host "当前 EXE 不含 devtools 诊断特性（可能刚执行过普通 release 构建）：$exe" -ForegroundColor Red
    Write-Host '请重新构建诊断版：cargo build --locked --release --features devtools --target x86_64-pc-windows-msvc'
    exit 1
}

$envToSet = [ordered]@{
    CANDYKIT_DEVTOOLS = '1'
}
if ($Log) { $envToSet['CANDYKIT_DEVTOOLS_LOG'] = '1' }
if ($Preview) { $envToSet['CANDYKIT_DEVTOOLS_UPDATE_PREVIEW'] = '1' }
if ($ActionWarning) { $envToSet['CANDYKIT_DEVTOOLS_ACTION_WARNING'] = '1' }
if ($WarningPreview) { $envToSet['CANDYKIT_DEVTOOLS_WARNING_PREVIEW'] = '1' }
if ($AppData) { $envToSet['CANDYKIT_DEVTOOLS_APPDATA'] = $AppData }
foreach ($raw in $Extra) {
    foreach ($pair in ($raw -split ',')) {
        if ([string]::IsNullOrWhiteSpace($pair)) { continue }
        $kv = $pair -split '=', 2
        if ($kv.Length -ne 2 -or [string]::IsNullOrWhiteSpace($kv[0])) {
            Write-Host "无效的 -Extra 参数（期望 KEY=VALUE）：$pair" -ForegroundColor Red
            exit 1
        }
        $envToSet[$kv[0].Trim()] = $kv[1]
    }
}

$dataNote = if ($AppData) { "数据目录：$AppData" } else { '数据：EXE 旁旧模式（target\...\release\CandyKit.toml）' }
Write-Host "启动诊断实例：$exe" -ForegroundColor Cyan
Write-Host "  $dataNote"
if ($Log -and -not $AppData) {
    Write-Host '  日志：target\x86_64-pc-windows-msvc\release\CandyKit.log'
}

$savedEnv = @{}
try {
    foreach ($entry in $envToSet.GetEnumerator()) {
        $savedEnv[$entry.Key] = [Environment]::GetEnvironmentVariable($entry.Key, 'Process')
        [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
    }
    & $exe
} finally {
    foreach ($entry in $savedEnv.GetEnumerator()) {
        [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
    }
}
