<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/logo-light.svg">
    <img alt="CandyKit logo" src="docs/images/logo-light.svg" width="80" height="80">
  </picture>
  <br>
  CandyKit
</h1>

<p><strong>Native Windows desktop utility &amp; power automation in one standalone EXE.</strong></p>

<p>Prevent automatic sleep while you work, run power actions after real input inactivity,<br>schedule Windows day/night themes, automate tasks, manage startup items, Explorer's context menu, and Hosts,<br>track GitHub, npm, and Agent Skill updates, and show keyboard &amp; mouse HUDs.</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint status" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="Download x64 for 64-bit Windows" src="https://img.shields.io/badge/Download-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a></p>

</div>

> [!NOTE]
> **v4.0: Startup, Project Updates, and a sectioned config file**
> - **New pages:** **Startup** manages startup apps, scheduled tasks, and Windows services; **Project Updates** tracks GitHub releases or commits for local apps, folders, and repositories and downloads new assets in place (later updates also added **Hosts Manager**, optional **AI Quota**, and npm / Agent Skill tracking). The main window is `900 × 580`.
> - **Upgrading from v3.x:** replace the EXE and launch. The flat v3 `config.toml` is migrated once to the sectioned v4 format, and the original file is kept as `config.v3.bak`.
> - **Formerly IdleTrigger:** the app was renamed CandyKit in v3.0 (it shares its icon and color language with the mobile app CandyTick). v4 no longer migrates IdleTrigger-era data folders or instances; to keep IdleTrigger settings, run a v3.x release once before upgrading.

## 🖥️ Interface Preview

<p align="center"><sub>Highlights Overview, Day/Night, Context Menu, and Screen HUD — automatically adapts to your GitHub light/dark theme.</sub></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/showcase-en-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/showcase-en-light.png">
    <img alt="CandyKit Overview, Day/Night, Context Menu, and Screen HUD preview" src="docs/images/showcase-en-light.png" width="100%">
  </picture>
</p>

<details>
<summary>More pages: Power, Automatic Tasks, Startup, Project Updates &amp; Settings (Light / Dark)</summary>

<p align="center"><sub><strong>Light Mode</strong> · Power / Automatic Tasks / Startup / Project Updates / Settings</sub></p>
<p align="center">
  <a href="docs/images/power-en-light.png"><img src="docs/images/power-en-light.png" alt="Power page — Light" width="32%"></a>
  <a href="docs/images/tasks-en-light.png"><img src="docs/images/tasks-en-light.png" alt="Automatic Tasks page — Light" width="32%"></a>
  <a href="docs/images/startup-en-light.png"><img src="docs/images/startup-en-light.png" alt="Startup page — Light" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-en-light.png"><img src="docs/images/monitor-en-light.png" alt="Project Updates page — Light" width="32%"></a>
  <a href="docs/images/settings-en-light.png"><img src="docs/images/settings-en-light.png" alt="Settings page — Light" width="32%"></a>
</p>

<p align="center"><sub><strong>Dark Mode</strong> · Power / Automatic Tasks / Startup / Project Updates / Settings</sub></p>
<p align="center">
  <a href="docs/images/power-en-dark.png"><img src="docs/images/power-en-dark.png" alt="Power page — Dark" width="32%"></a>
  <a href="docs/images/tasks-en-dark.png"><img src="docs/images/tasks-en-dark.png" alt="Automatic Tasks page — Dark" width="32%"></a>
  <a href="docs/images/startup-en-dark.png"><img src="docs/images/startup-en-dark.png" alt="Startup page — Dark" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-en-dark.png"><img src="docs/images/monitor-en-dark.png" alt="Project Updates page — Dark" width="32%"></a>
  <a href="docs/images/settings-en-dark.png"><img src="docs/images/settings-en-dark.png" alt="Settings page — Dark" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#english">Open the full Light &amp; Dark gallery →</a></sub></p>

</details>

## ✨ At a Glance

| Capability | Built for |
| --- | --- |
| ⚡&nbsp;**Stay&nbsp;Awake** | Keep downloads, renders, backups, and remote sessions running; timed presets (30m / 1h / 2h) expire automatically. |
| ⏱️&nbsp;**Idle&nbsp;Monitoring** | Lock, sleep, hibernate, shut down, restart, or turn off the display after real keyboard and mouse inactivity. |
| 🌗&nbsp;**Day&nbsp;/&nbsp;Night&nbsp;Theme** | Switch Windows light/dark mode by schedule or sunrise/sunset with a 24-hour solar timeline, optional wallpaper/cursor linkage, snooze, fullscreen pause, and Windows 11 theme repair. |
| 🔁&nbsp;**Automatic&nbsp;Tasks** | Automate power states or system actions by process, schedule, lock/unlock, resume, or battery level using editable templates and an inline process picker. |
| 📂&nbsp;**Context&nbsp;Menu** | Read-only scanner &amp; manager for Win11 Modern, classic, COM, and by-extension menus, dedicated **New Menu** &amp; **Send To** tabs with Restore Defaults, 11 built-in enhancements (Copy Path/Content, Hash, Unblock, Folder Tree, Terminal, Take Ownership, and more), and custom rules ([guide](docs/user-guide.md#explorer-context-menu)). |
| ⌨️&nbsp;**Screen&nbsp;HUD** | **Keyboard** notices (lock-key pills + optional Keystroke HUD with 4 styles, 9-grid placement, and password-field silence) and **Mouse** locator (optional multi-monitor **Find My Mouse** spotlight via double-tap Left Ctrl or mouse shake). |
| 🚀&nbsp;**Startup** | Enable, disable, add, or delete startup apps (registry Run keys, Startup folders, Store apps), manage scheduled tasks, and start/stop Windows services or change their startup type. Admin changes are queued and applied with one UAC prompt ([guide](docs/user-guide.md#startup-management)). |
| ✨&nbsp;**AI&nbsp;Quota** | Off by default; tracks remaining subscription quotas, reset countdowns, today's local usage, and API balances for Antigravity (`agy` CLI / desktop app), Claude, Codex, Copilot, OpenRouter, and DeepSeek with read-only local credentials, DPAPI key storage, Home summary card, and tray subview ([guide](docs/user-guide.md#ai-quota)). |
| 📦&nbsp;**Project&nbsp;Updates** | Track GitHub releases or commits, global npm / pnpm packages, and Agent Skills (`.agents\.skill-lock.json`); bulk-import via local scan, download Windows assets in place or run whitelisted terminal updates, and get tray notifications ([guide](docs/user-guide.md#project-updates)). |
| 🌐&nbsp;**Hosts&nbsp;Manager** | Manage local rules, remote URL feeds, and public DoH domain resolution with exclusive environments and stackable rules, live merged preview, IPv4/IPv6-separated deduplication, permanent original backup & history snapshots, trash, batched one-shot UAC apply (or optional single-file direct write), in-place tray toggle, and automatic DNS cache flush ([guide](docs/user-guide.md#hosts-manager)). |
| 🔄&nbsp;**Self-Update** | Quiet background checks with on-demand checks from the tray or Settings; confirm once to download, verify with SHA-256, and restart. Optional download acceleration through HTTPS mirrors. |

**Lightweight and self-contained:** CandyKit is a single standalone native Windows EXE built with Rust and [`cpui`](https://github.com/DEEIX-AI/cpui). It ships with five UI languages (`English`, `简体中文`, `繁體中文`, `日本語`, `한국어`), uses system fonts only, and needs no installer, background service, WebView, simulated input, or extra runtime. All settings stay in a readable TOML file inside `%LOCALAPPDATA%\CandyKit` (or a `data` folder beside the EXE in portable mode).

> **About this project:** CandyKit is an AI-assisted project built to scratch the author's own niche Windows workflow needs—bundling Stay Awake, Day/Night themes, context-menu cleanup, startup management, and GitHub update tracking into one standalone EXE. Feature scope and defaults reflect personal habits; it is shared openly under MIT in case it fits your workflow too.

> **System requirements:** 64-bit Windows 10 1607 / Windows Server 2016 or later (x64).

## 🚀 Get Started

1. Download **CandyKit-x64.exe**.
2. Put the EXE in a writable folder you intend to keep (for in-place self-updates), then run it.
3. **Left-click** the tray icon to open the main window (with optional always-on-top pin), or **right-click** for quick toggles and timed Stay Awake presets.

## 📚 Documentation

| Document | Covers |
| --- | --- |
| 📖&nbsp;[User guide](docs/user-guide.md) | Features, automatic tasks, startup, context menu, Project Updates, Hosts Manager, AI Quota, HUD, and CLI |
| 📝&nbsp;[Configuration reference](CandyKit.example.toml) | Annotated TOML fields and enum values (Chinese comments) |
| 🎨&nbsp;[Design specification](DESIGN.md) | Mineral Cobalt tokens, layout, and motion |
| 🛠️&nbsp;[Development guide](docs/development.md) | Architecture, builds, verification, and diagnostics |
| 🔒&nbsp;[Privacy statement](docs/privacy.md) | Every network feature and what stays on your PC |
| 🗂️&nbsp;[Documentation index](docs/README.md) | Full doc list, screenshots, and release checklist |

## 🤝 Credits

CandyKit is built with [cpui](https://github.com/DEEIX-AI/cpui), [windows-rs](https://crates.io/crates/windows), and [candypack](https://github.com/JeffioZ/CandyPack) (full open-source license attributions are available in **Settings → Open-Source Licenses**). Stay Awake was inspired by [NoSleep](https://github.com/CHerSun/NoSleep). Windows 11 theme repair is an independent implementation informed by [Auto Dark Mode's DWM refresh strategy](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs). Hosts Manager is an independent implementation inspired by [SwitchHosts](https://github.com/oldj/SwitchHosts).

## 📄 License

[MIT](LICENSE)
