# Development / 开发

CandyKit uses Rust 1.95+ (the workspace `rust-version`), [`cpui 0.5.0`](https://github.com/DEEIX-AI/cpui) for the main window, tray right-click menu, and countdown warning popups, and native Win32 / GDI+ for system integration and translucent layered HUDs. MSVC runtime code is linked statically; runtime imports are Windows system DLLs only. Supported target is x64 MSVC (`x86_64-pc-windows-msvc`), with Windows 10 1607 / Server 2016 as the API baseline.

CandyKit 使用 Rust 1.95+（见 workspace `rust-version`），主窗口、托盘右键菜单与倒计时预警浮窗均基于 [`cpui 0.5.0`](https://github.com/DEEIX-AI/cpui) 构建，系统集成与半透明浮层采用原生 Win32 / GDI+。MSVC 运行库静态链接，运行时仅依赖 Windows 系统 DLL。支持 x64 MSVC（`x86_64-pc-windows-msvc`），API 基线为 Windows 10 1607 / Server 2016。

## Layout / 目录

| Path | Responsibility / 职责 |
| --- | --- |
| `crates/core/` (`candykit-core`) | Pure domain layer: strongly-typed sectioned v4 `AppConfig` (`schema/{mod,types,store}.rs`, `candypack` TOML/JSON reflection, atomic save with `.bak`), isolated v3→v4 migrator (`schema/migrate_v3.rs`), rules & pure models (`automation.rs`, `ctx_menu.rs`, `ctx_catalog.rs`, `key_hud.rs`, `hosts.rs`, `agent_usage.rs`), Project Updates models (`repo_monitor.rs`), version comparison (`version_compare.rs`), shared utilities (`util.rs`: ISO-8601 parsing, ASCII helpers, `atomic_write`), small shared encoders (`encoding.rs`), structured errors (`error.rs`), compile-time `O(1)` `MsgKey` multi-language locales (`locales/{en,zh-CN,zh-TW,ja,ko}.json`, DEFLATE-compressed via `miniz_oxide`), and regression/perf tests (`tests/regressions_and_perf.rs`) / 纯领域层：强类型分区 v4 配置模型（`candypack` 序列化）、独立 v3→v4 升级器、规则与业务纯模型（含 Hosts 与 AI 额度）、项目更新模型、版本比较、通用工具（`util.rs`）、编码工具、结构化错误、编译期 `O(1)` 多语言文案及回归/性能测试（`tests/regressions_and_perf.rs`） |
| `crates/platform/` (`candykit-platform`) | Windows platform adaptation layer: three-tier `StoragePaths` (with `portable` marker, `paths.rs`), centralized `HotkeyRegistry` (`hotkeys.rs`), `LayeredSurface` overlay host & GDI+ text rasterizer (`overlay/`), registry (`reg.rs`), COM/UAC helpers (`com.rs`, `elevated.rs`), DPI (`dpi.rs`), single-instance (`single_instance.rs`), display/GPU detection (`display.rs`, `gpu_activity.rs`), DPAPI secrets (`dpapi.rs`), PE file-version reading (`file_version.rs`), and shared WinHTTP (`net.rs`) / Windows 平台适配层：三层存储路径（含便携模式）、集中热键多路复用、透明穿透浮层底盘、注册表、COM/提权辅助、DPI、单实例、显示/GPU 检测、DPAPI 加密、PE 版本读取与共享 WinHTTP |
| `apps/candykit/src/app/` | v4 runtime foundation: `AppRuntime`, waker-bound `EventBus`, and generation-cancelled `TaskRunner` / 运行时底座：统一运行时、自动唤醒事件总线与代际取消后台任务调度器 |
| `apps/candykit/src/main.rs`, `host_window.rs`, `power_ctrl.rs`, `tray.rs`, `messages.rs` | Startup wiring, Win32 hidden message host & timers, Stay Awake / timed overlay / idle monitor / battery / system actions, tray icon, and shared messages / 启动装配、Win32 隐藏消息宿主、电源与空闲控制、托盘图标与共享消息 |
| `apps/candykit/src/ui/` | `cpui` interface: window shell (`mod.rs`, `shell/{rail,topbar,uac_bar,dispatch}.rs`), unified page table (`pages/table.rs`), DWM chrome (`chrome.rs`), modals & undo (`modals.rs`), tray menu (`tray_menu.rs`), countdown cards (`countdown.rs`), Mineral Cobalt tokens (`tokens.rs`), state (`state.rs`), reusable kit (`widgets/`), and modular pages (`pages/{home,power,theme_page,hud_page,settings_page,auto/,ctx/,startup/,agents/,monitor/,hosts/}`; `monitor/` = list `mod.rs`, `drawers.rs`, `sort.rs`, release-notes `markdown.rs`, `network_drawer.rs`) / 主窗口壳与单一页面表、无边框 DWM 适配、弹窗与撤销、托盘菜单、倒计时卡片、色阶令牌、组件库与模块化业务页（含启动管理、AI 额度、项目更新与 Hosts 管理） |
| `runtime.rs`, `paths.rs` | Single-source `Mutex<Option<Arc<AppConfig>>>` store (`cfg_snapshot()`), serialized atomic saves/reloads, logging, and session path adapter / 单一 `Arc<AppConfig>` 真源（`cfg_snapshot()`）、串行原子读写重载、日志与会话路径适配 |
| `automation/`, `idle_monitor.rs` | Rule runtime (`mod.rs`), pure schedule/date logic (`schedule.rs`), Toolhelp process scanner (`scanner.rs`), rule helpers (`rules.rs`), process picker (`processes.rs`), and idle clock / 自动任务运行态、排程纯逻辑、进程快照扫描与空闲时钟 |
| `warning.rs`, `popups/`, `key_hud.rs`, `find_mouse.rs` | Idle/action countdown state machines (`popups/countdown.rs`), layered Lock-Key & Keystroke HUDs (`popups/{lock_hud,key_hud}.rs`), on-demand Raw Input capture, and Find My Mouse spotlight / 倒计时状态机、分层锁定键与按键浮卡、按需 Raw Input 与查找鼠标聚光灯 |
| `ctx/` | Registry sync & STA COM selection host (`menu/`), command expansion & 11 native enhancements (`exec.rs`), read-only metadata/icon inspector (`inspect.rs`), static & by-extension scanner / `ShellNew` / `SendTo` / UAC batch (`manager/`), coordinator (`mod.rs`) / 右键注册表同步与 COM 宿主、11 项原生增强、只读检查器、扫描管理与 UAC 批处理 |
| `startup/` | Startup apps (`apps.rs`: HKCU/HKLM Run keys, Startup folders, UWP startup tasks), scheduled tasks (`tasks.rs`), and Windows services (`services.rs`) manager; UI in `ui/pages/startup/` / 开机自启（注册表 Run 键、启动文件夹、UWP 启动任务）、计划任务与系统服务管理 |
| `monitor/`, `github/` | Project Updates service, local version detection & installed-app/plugin scanning, and background sync scheduler (`monitor/{service,detector,scheduler}.rs`); GitHub API client with ETag caching (`github/api.rs`), download acceleration mirrors & node subscription (`github/accel.rs`), DPAPI token & download-folder helpers (`github/mod.rs`) / 项目更新服务、本地版本识别与软件/插件扫描、后台同步调度；GitHub API（ETag 缓存）、下载加速镜像与节点订阅、DPAPI 令牌与下载目录 |
| `hosts/` | Hosts Manager store, remote URL & DoH fetcher, atomic system write & DNS flush, UAC/ACL elevation, and background refresh scheduler (`hosts/{mod,store,net,io,elevation,scheduler}.rs`) / Hosts 方案存储、远程订阅与 DoH 解析、原子写入与 DNS 刷新、提权与后台刷新调度 |
| `agent_usage/` | AI Quota providers (`agent_usage/providers/{mod,antigravity,claude,codex,copilot,openrouter,deepseek}.rs` — Antigravity CLI / local RPC, Claude, Codex, Copilot, OpenRouter, DeepSeek), read-only local session log parsers (`logs.rs`), DPAPI key storage (`mod.rs`), and refresh scheduler (`scheduler.rs`) / AI 额度多来源查询（`providers/`）、只读本地会话日志解析、DPAPI 密钥存储与刷新调度 |
| `theme/`, `display_recovery.rs`, `iplocate.rs`, `appearance.rs`, `background_io.rs` | Day/night theme scheduling, Win11 DWM repair, display recovery, IP geolocation, and wallpaper/cursor appearance / 昼夜主题调度、Win11 DWM 修复、显示恢复、IP 定位与外观联动 |
| `system.rs`, `ipc.rs`, `selfupdate/`, `devtools.rs` | System actions & autostart, CLI & named-pipe IPC, single-channel GitHub Releases self-update (`mod/discover/download/apply`), and feature-gated devtools / 系统操作与自启、CLI 与管道 IPC、单通道自更新与开发者诊断 |
| `build/` | Build/devtools scripts (`build.ps1`, `run-devtools.ps1`) and Windows manifest/icons (`windows/`, resource IDs 1/3/4/5) / 构建与诊断脚本及 Windows 清单与图标 |
| `.github/workflows/`, `.github/scripts/` | Lint/test CI, artifact verification, and draft releases / CI 检查、产物校验与发布草稿 |
| `DESIGN.md` | Mineral Cobalt design system and component guidelines / 矿钴设计规范与组件约定 |

Config writes are serialized and published only after successful saving. `config.toml` is serialized with `candypack`; a file containing v4 section tables is never treated as v3, even without `schema_version`. Workers post messages to the UI thread rather than mutating UI state directly. Runtime task state, window pin persistence, and occurrence bookkeeping stay in `state.json`, separate from user settings in `config.toml`; module data lives under the data root (such as `hosts/`, `agent_usage.json`, `agent_*.dpapi`, and `data/monitor/repo_monitor.json`). Lock-key polling (`GetKeyState`) runs strictly on the message-pumping hidden Win32 window thread (50ms timer).

配置写入串行执行，保存成功后才发布。`config.toml` 使用 `candypack` 序列化；只要文件中已有 v4 分区表，即使缺少 `schema_version` 也不会按 v3 处理。后台线程通过消息通知 UI，不直接修改界面状态。任务运行态、窗口置顶状态、触发记录独立保存在 `state.json`，与用户配置 `config.toml` 分离；各模块数据存放在数据根目录下（如 `hosts/`、`agent_usage.json`、`agent_*.dpapi` 与 `data/monitor/repo_monitor.json`）。锁定键采样（`GetKeyState`）只在泵消息的隐藏 Win32 窗口线程（50ms 定时器）中执行。

Debug builds (`#[cfg(debug_assertions)]`) run in **coexistence mode**: they use separate `-Debug` single-instance mutex/event, named pipe, and wakeup message names, and skip autostart repair so developers can test a Debug EXE alongside an installed Release instance without conflicts.

Debug 构建（`#[cfg(debug_assertions)]`）默认启用**共存模式**：使用独立的 `-Debug` 单实例锁、命名管道与唤醒消息，并跳过开机自启修复，方便在不退出正式版托盘程序的前提下直接运行测试。

Explorer copying uses an STA local COM server inside the same EXE (`IExecuteCommand` / `IObjectWithSelection`); it receives the full selection and writes the clipboard once. Six fixed current-user CLSIDs serve the copy formats, with a seventh for custom rules; registration and cleanup follow the menu configuration, and `owned_keys()` cleans up both `CandyKit*` and pre-v3.0 `IdleTrigger*` registry keys.

资源管理器复制由同一 EXE 中的 STA 本地 COM 服务（`IExecuteCommand` / `IObjectWithSelection`）接收完整选择集，一次写入剪贴板。六个固定 CLSID 对应复制格式，第七个用于自定义规则，随菜单配置注册与清理，且 `owned_keys()` 会同时清理新 `CandyKit*` 与旧 `IdleTrigger*` 键。

## Build / 构建

Install Rust MSVC, Visual Studio C++ Build Tools, and Windows SDK. From the repository root / 安装对应工具后在仓库根目录执行：

```powershell
$env:RUSTUP_TOOLCHAIN = 'stable'
rustup toolchain install stable --profile minimal --component clippy,rustfmt --target x86_64-pc-windows-msvc
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features --target x86_64-pc-windows-msvc -- -D warnings
cargo test --locked --workspace --all-features --target x86_64-pc-windows-msvc
pwsh -NoProfile -File build/build.ps1
```

Run `pwsh -NoProfile -File build/build.ps1` to build x64 release (pass `-Fast` for quick local dev builds). Run and deliver only `dist/CandyKit-x64.exe`. Exit the executable in `dist` before replacing it.

日常执行 `pwsh -NoProfile -File build/build.ps1` 构建 x64 正式版（加 `-Fast` 快速构建本地开发版）。统一交付 `dist/CandyKit-x64.exe`，替换前先退出正在运行的程序。

`.cargo/config.toml` pins the default target to x64, the Cargo cache to `target/`, and enables static CRT linking. `CANDYKIT_VERSION` sets the displayed/resource version; local builds default to the workspace package version. Commit dependency changes with `Cargo.lock`.

`.cargo/config.toml` 固定默认 x64、缓存根目录 `target/` 和静态 CRT。`CANDYKIT_VERSION` 设置显示及资源版本，本地构建默认使用 workspace 包版本。依赖变更需同步提交 `Cargo.lock`。

CI uses stable Rust with `--locked`, runs two Clippy passes (default features and `--all-features`) and tests on x64, verifies the release artifact with `.github/scripts/verify-windows-artifact.ps1` (PE architecture, GUI subsystem, zero delay-imports, version fields, manifest markers, reviewed Windows inbox DLL allowlist including `iphlpapi.dll`, `6.0 MiB` soft size budget warning, and exclusion of diagnostic switches), uploads `dist/CandyKit-x64.exe` as a 7-day workflow artifact (`CandyKit-x64`), and also checks MSRV (`1.95.0`) compilation.

CI 使用 stable Rust 与 `--locked`，在 x64 下执行默认特性与 `--all-features` 两轮 Clippy 及全量测试，用 `.github/scripts/verify-windows-artifact.ps1` 校验正式产物（PE 架构、GUI 子系统、零延迟导入、版本字段、manifest、已审阅的系统内置 DLL 白名单含 `iphlpapi.dll`、`6.0 MiB` 体积软预算警告以及诊断开关排除），上传 7 天保留的 `CandyKit-x64` 构建产物，并同时校验 MSRV（`1.95.0`）编译。

## Diagnostics / 诊断

```powershell
cargo build --locked --release --features devtools --target x86_64-pc-windows-msvc
```

Only devtools builds recognize these switches, all requiring `CANDYKIT_DEVTOOLS=1`. Run the diagnostic EXE directly from `target/x86_64-pc-windows-msvc/release/CandyKit.exe`, never copy it into `dist/`.

仅 devtools 构建识别以下开关，均要求 `CANDYKIT_DEVTOOLS=1`。直接运行 `target/x86_64-pc-windows-msvc/release/CandyKit.exe`，不要复制到 `dist/`。

| Variable | Purpose / 用途 |
| --- | --- |
| `CANDYKIT_DEVTOOLS_LOG=1` | Force logging / 强制写日志 |
| `CANDYKIT_DEVTOOLS_INPUT_TRACE=1` | Input-state changes / 输入变化跟踪 |
| `CANDYKIT_DEVTOOLS_THEME=dark\|light` | App-only theme override / 仅覆盖应用主题 |
| `CANDYKIT_DEVTOOLS_WARNING_PREVIEW=1` | Idle-warning preview / 空闲提醒预览 |
| `CANDYKIT_DEVTOOLS_ACTION_WARNING=1` | Automation action countdown preview / 自动任务动作倒计时预览 |
| `CANDYKIT_DEVTOOLS_IDLE_MONITOR_SECONDS=10..600` | Temporary test timeout / 临时测试时长 |
| `CANDYKIT_DEVTOOLS_UPDATE_PREVIEW=1` | Self-update UI preview (9.9.9, no network) / 自更新界面预览（不联网） |
| `CANDYKIT_DEVTOOLS_CONFIG_KV=key=val` | Runtime-only config override / 运行时临时配置覆盖（不落盘） |
| `CANDYKIT_DEVTOOLS_APPDATA=<dir>` | Use a separate data folder for this session, e.g. to rehearse a v3→v4 config migration (use a disposable directory) / 为本次运行指定独立数据目录，可用于演练 v3→v4 配置迁移（请使用一次性目录） |

For convenience, `pwsh -NoProfile -File build/run-devtools.ps1` launches the diagnostic EXE with switches such as `-Preview`, `-Log`, `-AppData`, and `-Extra`.

日常可通过 `pwsh -NoProfile -File build/run-devtools.ps1` 传入 `-Preview`、`-Log`、`-AppData`、`-Extra` 启动诊断 EXE。

Cover all five UI languages (`en`, `zh-CN`, `zh-TW`, `ja`, `ko`) and light/dark themes for UI changes; follow `cpui`-first native widget conventions documented in `DESIGN.md`. Config changes must update `crates/core/src/schema/`, `CandyKit.example.toml`, tests, locales, and tooltips. Keep generated output, local config, and logs out of Git.

UI 修改需兼顾全部 5 种界面语言（`en`、`zh-CN`、`zh-TW`、`ja`、`ko`）与深浅色，并遵循 `DESIGN.md` 中的 `cpui` 原生优先约定。配置变更需同步更新 `crates/core/src/schema/`、`CandyKit.example.toml`、测试、多语言文案及工具提示；生成物、本机配置与日志不提交到 Git。
