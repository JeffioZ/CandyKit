<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/logo-light.svg">
    <img alt="CandyKit 徽标" src="docs/images/logo-light.svg" width="80" height="80">
  </picture>
  <br>
  CandyKit
</h1>

<p><strong>轻量级原生 Windows 桌面效率与电源自动化工具，一个 EXE 即可使用。</strong></p>

<p>防止电脑在工作期间自动睡眠，在键鼠真实空闲后执行电源动作，<br>定时或按日出日落切换 Windows 昼夜主题，按条件运行自动任务，管理右键菜单并提供键盘与鼠标屏幕提示。</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint 状态" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT 许可证" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="累计下载" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="下载适用于 64 位 Windows 的 x64 版本" src="https://img.shields.io/badge/%E4%B8%8B%E8%BD%BD-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x86.exe"><img alt="下载适用于 32 位 Windows 的 x86 版本" src="https://img.shields.io/badge/%E4%B8%8B%E8%BD%BD-x86-64748B?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><a href="README.md">English</a></p>

</div>

> [!NOTE]
> **v3.0 更名与界面重构（原 IdleTrigger）**
> - **更名原因**：早期只做空闲触发与防休眠，如今功能已覆盖电源管理、昼夜主题、自动任务、右键菜单与屏幕提示，因此从 v3.0 起更名为 **CandyKit**（与移动端项目 CandyTick 共用同一套图标与配色语言）。
> - **新界面**：以 7 页主窗口、右侧滑出抽屉与自定义圆角托盘菜单取代旧版浮层，内置限时保持唤醒快捷档位；缩回托盘后自动回收界面内存，同时保持约 4 MiB 的单文件体量。
> - **旧版升级**：无论是从 `v2.8.0` 还是更早版本升级，直接替换运行即可自动迁移原有配置、开机自启与资源管理器右键菜单，无需重新设置。

## 🖥️ 界面预览

<p align="center"><sub>展示概览、昼夜主题、右键菜单与屏幕提示四大核心页面（预览图自动跟随当前页面深浅模式切换）。</sub></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/showcase-zh-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/showcase-zh-light.png">
    <img alt="CandyKit 概览、昼夜主题、右键菜单与屏幕提示四个核心页面预览" src="docs/images/showcase-zh-light.png" width="100%">
  </picture>
</p>

<details>
<summary>展开查看其余页面：电源管理、自动任务与应用设置（浅色 / 深色）</summary>

<p align="center"><sub><strong>浅色模式</strong> · 电源管理 / 自动任务 / 应用设置</sub></p>
<p align="center">
  <a href="docs/images/power-zh-light.png"><img src="docs/images/power-zh-light.png" alt="浅色模式下的电源管理页" width="32%"></a>
  <a href="docs/images/tasks-zh-light.png"><img src="docs/images/tasks-zh-light.png" alt="浅色模式下的自动任务页" width="32%"></a>
  <a href="docs/images/settings-zh-light.png"><img src="docs/images/settings-zh-light.png" alt="浅色模式下的应用设置页" width="32%"></a>
</p>

<p align="center"><sub><strong>深色模式</strong> · 电源管理 / 自动任务 / 应用设置</sub></p>
<p align="center">
  <a href="docs/images/power-zh-dark.png"><img src="docs/images/power-zh-dark.png" alt="深色模式下的电源管理页" width="32%"></a>
  <a href="docs/images/tasks-zh-dark.png"><img src="docs/images/tasks-zh-dark.png" alt="深色模式下的自动任务页" width="32%"></a>
  <a href="docs/images/settings-zh-dark.png"><img src="docs/images/settings-zh-dark.png" alt="深色模式下的应用设置页" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#简体中文">打开完整 7 页浅色 / 深色对照图库 →</a></sub></p>

</details>

## ✨ 主要功能

| 功能 | 说明 |
| --- | --- |
| ⚡&nbsp;**保&#8288;持&#8288;唤&#8288;醒** | 防止下载、渲染、备份或远程连接期间自动睡眠；支持 30 分钟 / 1 小时 / 2 小时限时预设，到期自动恢复。 |
| ⏱️&nbsp;**空&#8288;闲&#8288;监&#8288;测** | 键盘、鼠标持续无操作后，自动锁定、睡眠、休眠、关机、重启或关闭显示器。 |
| 🌗&nbsp;**昼&#8288;夜&#8288;主&#8288;题** | 按固定时间或日出日落切换系统深浅色，内置 24 小时日照时间轴、壁纸与指针联动、临时推迟、全屏暂停及 Win11 主题修复。 |
| 🔁&nbsp;**自&#8288;动&#8288;任&#8288;务** | 按进程、计划、锁屏/解锁、睡眠恢复或低电量自动控制电源与系统动作，提供多组内置模板与抽屉式进程选择器。 |
| 📂&nbsp;**右&#8288;键&#8288;菜&#8288;单** | 只读扫描并管理 Win11 新菜单、经典项、COM 扩展、新建菜单与「发送到」，支持无损禁用、Shift+右键、改名与删除；内置复制路径/内容、文件哈希、终端、取得权限、注册 DLL/OCX 等 9 项增强规则，并支持自定义规则（见[右键菜单指南](docs/user-guide.zh-CN.md#右键菜单)）。 |
| ⌨️&nbsp;**屏&#8288;幕&#8288;提&#8288;示** | **键盘提示**（锁定键浮卡与可选按键提示，支持 4 套样式、9 宫格停靠与密码框自动静默）和 **鼠标提示**（跨多屏「查找鼠标」聚光灯，双击左 Ctrl 或晃动鼠标即可定位光标）。 |
| 🔄&nbsp;**自&#8288;动&#8288;更&#8288;新** | 支持后台静默检查与手动检查，确认后自动下载、完成 SHA-256 校验并重启更新。 |

**轻量免安装：** CandyKit 基于 Rust 与 [`cpui`](https://github.com/DEEIX-AI/cpui) 构建，免安装单文件 EXE，仅使用 Windows 系统字体，无需安装器、后台服务、WebView、模拟键鼠或额外运行时。所有配置以可读的 TOML 文件保存在 `%LOCALAPPDATA%\CandyKit`。

> **系统要求：** Windows 10 1607 / Windows Server 2016 及以上（x64 或 x86）。

## 🚀 三步开始

1. 64 位 Windows 下载 **CandyKit-x64.exe**；32 位 Windows 下载 **CandyKit-x86.exe**。
2. 将 EXE 放入准备长期保留的可写目录（用于原地自动更新），然后运行。
3. **左键点击**托盘图标打开主窗口（支持顶栏置顶），**右键点击**托盘图标快速切换常用开关或限时保持唤醒。

## 📚 文档

| 文档 | 说明 |
| --- | --- |
| 📖&nbsp;[使用指南](docs/user-guide.zh-CN.md) | 功能说明、自动任务、右键菜单、屏幕提示与命令行用法 |
| 📝&nbsp;[配置参考](CandyKit.example.toml) | 所有 TOML 字段的中英文说明 |
| 🎨&nbsp;[设计规范](DESIGN.md) | CandyKit 矿钴色阶、布局与动效体系 |
| 🛠️&nbsp;[开发指南](docs/development.md) | 架构说明、构建验证与诊断开关 |
| 🔒&nbsp;[隐私说明](docs/privacy.md) | 仅有的两项联网行为，以及留在本机的数据 |
| 🗂️&nbsp;[文档索引](docs/README.md) | 全部文档、界面截图与发布清单 |

## 🤝 致谢

CandyKit 使用 [cpui](https://github.com/DEEIX-AI/cpui)、[windows-rs](https://crates.io/crates/windows) 与 [toml_edit](https://crates.io/crates/toml_edit) 等开源库（完整开源协议清单可在应用内 **设置 → 开源许可** 查看）。保持唤醒功能受 [NoSleep](https://github.com/CHerSun/NoSleep) 启发；Windows 11 主题修复为独立实现，其刷新思路参考了 [Auto Dark Mode 的 DWM 刷新策略](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs)。

## 📄 许可证

[MIT](LICENSE)
