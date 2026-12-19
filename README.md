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

<p>Prevent automatic sleep while you work, run power actions after real input inactivity,<br>schedule Windows day/night themes, automate tasks, manage Explorer's context menu, and show keyboard &amp; mouse HUDs.</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint status" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="Download x64 for 64-bit Windows" src="https://img.shields.io/badge/Download-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x86.exe"><img alt="Download x86 for 32-bit Windows" src="https://img.shields.io/badge/Download-x86-64748B?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><a href="README.zh-CN.md">简体中文</a></p>

</div>

> [!NOTE]
> **v3.0 Rename & UI Rebuild (formerly IdleTrigger)**
> - **Why the rename:** Expanded from an idle-trigger and stay-awake utility into a desktop toolkit covering power management, day/night themes, automatic tasks, Explorer context menus, and screen HUD, the app is named **CandyKit** starting with v3.0 (sharing its icon and color language with its sister mobile app CandyTick).
> - **New interface:** Replaces the legacy tray popup with a 7-page main window, slide-over editor drawers, and a custom rounded tray menu with quick timed Stay Awake presets. Hiding to the tray automatically releases UI memory while keeping the app a single ~4 MiB EXE.
> - **Upgrading from IdleTrigger:** Whether upgrading from `v2.8.0` or an earlier version, replace the binary and launch—your settings, sign-in autostart entry, and Explorer context-menu rules migrate automatically.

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
<summary>More pages: Power, Automatic Tasks &amp; Settings (Light / Dark)</summary>

<p align="center"><sub><strong>Light Mode</strong> · Power / Automatic Tasks / Settings</sub></p>
<p align="center">
  <a href="docs/images/power-en-light.png"><img src="docs/images/power-en-light.png" alt="Power page — Light" width="32%"></a>
  <a href="docs/images/tasks-en-light.png"><img src="docs/images/tasks-en-light.png" alt="Automatic Tasks page — Light" width="32%"></a>
  <a href="docs/images/settings-en-light.png"><img src="docs/images/settings-en-light.png" alt="Settings page — Light" width="32%"></a>
</p>

<p align="center"><sub><strong>Dark Mode</strong> · Power / Automatic Tasks / Settings</sub></p>
<p align="center">
  <a href="docs/images/power-en-dark.png"><img src="docs/images/power-en-dark.png" alt="Power page — Dark" width="32%"></a>
  <a href="docs/images/tasks-en-dark.png"><img src="docs/images/tasks-en-dark.png" alt="Automatic Tasks page — Dark" width="32%"></a>
  <a href="docs/images/settings-en-dark.png"><img src="docs/images/settings-en-dark.png" alt="Settings page — Dark" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#english">Open full 7-page Light &amp; Dark gallery →</a></sub></p>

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
| 🔄&nbsp;**Self-Update** | Quiet background checks with on-demand checks from the tray or Settings; confirm once to download, verify with SHA-256, and restart. |

**Lightweight and self-contained:** CandyKit is a single standalone native Windows EXE built with Rust and [`cpui`](https://github.com/DEEIX-AI/cpui). It uses system fonts only and needs no installer, background service, WebView, simulated input, or extra runtime. All settings stay in a readable TOML file inside `%LOCALAPPDATA%\CandyKit`.

> **System requirements:** Windows 10 1607 / Windows Server 2016 or later (x64 or x86).

## 🚀 Get Started

1. Download **CandyKit-x64.exe** for 64-bit Windows, or **CandyKit-x86.exe** for 32-bit Windows.
2. Put the EXE in a writable folder you intend to keep (for in-place self-updates), then run it.
3. **Left-click** the tray icon to open the main window (with optional always-on-top pin), or **right-click** for quick toggles and timed Stay Awake presets.

## 📚 Documentation

| Document | Covers |
| --- | --- |
| 📖&nbsp;[User guide](docs/user-guide.md) | Features, automatic tasks, context menu, HUD, and CLI |
| 📝&nbsp;[Configuration reference](CandyKit.example.toml) | Every TOML field in English and Chinese |
| 🎨&nbsp;[Design specification](DESIGN.md) | Mineral Cobalt tokens, layout, and motion |
| 🛠️&nbsp;[Development guide](docs/development.md) | Architecture, builds, verification, and diagnostics |
| 🔒&nbsp;[Privacy statement](docs/privacy.md) | The only two network features and what stays on your PC |
| 🗂️&nbsp;[Documentation index](docs/README.md) | Full doc list, screenshots, and release checklist |

## 🤝 Credits

CandyKit is built with [cpui](https://github.com/DEEIX-AI/cpui), [windows-rs](https://crates.io/crates/windows), and [serde](https://serde.rs) / [toml](https://github.com/toml-rs/toml) (full open-source license attributions are available in **Settings → Open-Source Licenses**). Stay Awake was inspired by [NoSleep](https://github.com/CHerSun/NoSleep). Windows 11 theme repair is an independent implementation informed by [Auto Dark Mode's DWM refresh strategy](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs).

## 📄 License

[MIT](LICENSE)
