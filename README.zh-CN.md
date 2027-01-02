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

<p>防止电脑在工作期间自动睡眠，在键鼠真实空闲后执行电源动作，<br>定时或按日出日落切换 Windows 昼夜主题，按条件运行自动任务，管理启动项、右键菜单与 Hosts，<br>跟踪 GitHub、npm 与 Agent Skill 更新，并提供键盘与鼠标屏幕提示。</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint 状态" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT 许可证" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="累计下载" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="下载适用于 64 位 Windows 的 x64 版本" src="https://img.shields.io/badge/%E4%B8%8B%E8%BD%BD-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><a href="README.md">English</a> · <strong>简体中文</strong> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a></p>

</div>

> [!NOTE]
> **v4.0：启动管理、项目更新与分区配置文件**
> - **新增页面**：**启动管理**可管理开机自启、计划任务与系统服务；**项目更新**可跟踪本地软件、项目目录或 GitHub 仓库的 Release 与提交，并直接下载新版文件（后续版本陆续加入了 **Hosts 管理**、可选 **AI 额度**，以及 npm / Agent Skill 更新跟踪）。主窗口为 `900 × 580`。
> - **从 v3.x 升级**：替换 EXE 后运行即可。v3 的扁平 `config.toml` 会一次性迁移为 v4 分区格式，原文件备份为 `config.v3.bak`。
> - **原 IdleTrigger**：v3.0 起更名为 CandyKit（与移动端项目 CandyTick 共用图标与配色）。v4 不再迁移 IdleTrigger 时期的数据目录，也不再识别其运行实例；如需保留 IdleTrigger 设置，请先运行一次 v3.x 版本再升级。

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
<summary>展开查看其余页面：电源管理、自动任务、启动管理、项目更新与应用设置（浅色 / 深色）</summary>

<p align="center"><sub><strong>浅色模式</strong> · 电源管理 / 自动任务 / 启动管理 / 项目更新 / 应用设置</sub></p>
<p align="center">
  <a href="docs/images/power-zh-light.png"><img src="docs/images/power-zh-light.png" alt="浅色模式下的电源管理页" width="32%"></a>
  <a href="docs/images/tasks-zh-light.png"><img src="docs/images/tasks-zh-light.png" alt="浅色模式下的自动任务页" width="32%"></a>
  <a href="docs/images/startup-zh-light.png"><img src="docs/images/startup-zh-light.png" alt="浅色模式下的启动管理页" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-zh-light.png"><img src="docs/images/monitor-zh-light.png" alt="浅色模式下的项目更新页" width="32%"></a>
  <a href="docs/images/settings-zh-light.png"><img src="docs/images/settings-zh-light.png" alt="浅色模式下的应用设置页" width="32%"></a>
</p>

<p align="center"><sub><strong>深色模式</strong> · 电源管理 / 自动任务 / 启动管理 / 项目更新 / 应用设置</sub></p>
<p align="center">
  <a href="docs/images/power-zh-dark.png"><img src="docs/images/power-zh-dark.png" alt="深色模式下的电源管理页" width="32%"></a>
  <a href="docs/images/tasks-zh-dark.png"><img src="docs/images/tasks-zh-dark.png" alt="深色模式下的自动任务页" width="32%"></a>
  <a href="docs/images/startup-zh-dark.png"><img src="docs/images/startup-zh-dark.png" alt="深色模式下的启动管理页" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-zh-dark.png"><img src="docs/images/monitor-zh-dark.png" alt="深色模式下的项目更新页" width="32%"></a>
  <a href="docs/images/settings-zh-dark.png"><img src="docs/images/settings-zh-dark.png" alt="深色模式下的应用设置页" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#简体中文">打开完整浅色 / 深色对照图库 →</a></sub></p>

</details>

## ✨ 主要功能

| 功能 | 说明 |
| --- | --- |
| ⚡&nbsp;**保&#8288;持&#8288;唤&#8288;醒** | 防止下载、渲染、备份或远程连接期间自动睡眠；支持 30 分钟 / 1 小时 / 2 小时限时预设，到期自动恢复。 |
| ⏱️&nbsp;**空&#8288;闲&#8288;监&#8288;测** | 键盘、鼠标持续无操作后，自动锁定、睡眠、休眠、关机、重启或关闭显示器。 |
| 🌗&nbsp;**昼&#8288;夜&#8288;主&#8288;题** | 按固定时间或日出日落切换系统深浅色，内置 24 小时日照时间轴、壁纸与指针联动、临时推迟、全屏暂停及 Win11 主题修复。 |
| 🔁&nbsp;**自&#8288;动&#8288;任&#8288;务** | 按进程、计划、锁屏/解锁、睡眠恢复或低电量自动控制电源与系统动作，提供多组内置模板与抽屉式进程选择器。 |
| 📂&nbsp;**右&#8288;键&#8288;菜&#8288;单** | 只读扫描并管理 Win11 新菜单、经典项、COM 扩展与按扩展名查询；提供独立的 **新建菜单** 与 **发送到** 页签（支持恢复系统默认），内置复制路径、哈希、解除锁定、目录树等 11 项增强与自定义规则（见[指南](docs/user-guide.zh-CN.md#右键菜单)）。 |
| ⌨️&nbsp;**屏&#8288;幕&#8288;提&#8288;示** | **键盘提示**（锁定键浮卡与可选按键提示，支持 4 套样式、9 宫格停靠与密码框自动静默）和 **鼠标提示**（跨多屏「查找鼠标」聚光灯，双击左 Ctrl 或晃动鼠标即可定位光标）。 |
| 🚀&nbsp;**启&#8288;动&#8288;管&#8288;理** | 启用、禁用、添加或删除开机自启项（注册表 Run 键、启动文件夹、商店应用），管理计划任务，启动/停止系统服务或修改启动类型；需要管理员权限的改动先暂存，再通过一次 UAC 确认统一应用（见[指南](docs/user-guide.zh-CN.md#启动管理)）。 |
| ✨&nbsp;**AI&nbsp;额&#8288;度** | 默认关闭；以只读方式读取本地 CLI 凭据，或通过 DPAPI 加密保存 API Key，查看 Antigravity（`agy` CLI / 桌面端）、Claude、Codex、Copilot、OpenRouter 与 DeepSeek 的剩余额度、重置倒计时、消耗速率提醒、今日本地用量与 API 余额，启用后同步展示于首页与托盘菜单（见[指南](docs/user-guide.zh-CN.md#ai-额度)）。 |
| 📦&nbsp;**项&#8288;目&#8288;更&#8288;新** | 统一跟踪 GitHub Release/提交、npm/pnpm 全局包与 Agent Skill（`.agents\.skill-lock.json`），支持本机扫描一键批量导入、直接下载 Windows 安装文件或终端一键更新，并在发现新版时托盘通知（见[指南](docs/user-guide.zh-CN.md#项目更新)）。 |
| 🌐&nbsp;**Hosts&nbsp;管&#8288;理** | 管理本地规则、远程 URL 订阅和公共 DoH 域名解析，支持环境互斥、规则叠加、合并预览与 IPv4/IPv6 独立去重。改动先暂存，确认后一次 UAC 写入并自动刷新 DNS 缓存（可选单文件免提权），附带系统原始备份、历史快照、回收站和托盘原位切换（见[指南](docs/user-guide.zh-CN.md#hosts-管理)）。 |
| 🔄&nbsp;**自&#8288;动&#8288;更&#8288;新** | 支持后台静默检查与手动检查，确认后自动下载、完成 SHA-256 校验并重启更新；可选通过 HTTPS 镜像加速下载。 |

**轻量免安装：** CandyKit 用 Rust 与 [`cpui`](https://github.com/DEEIX-AI/cpui) 编写，是免安装的单文件 EXE。界面支持 5 种语言（`English`、`简体中文`、`繁體中文`、`日本語`、`한국어`），只使用 Windows 系统字体，不需要安装器、后台服务、WebView、模拟键鼠或额外运行时。所有配置都以可读的 TOML 文件保存在 `%LOCALAPPDATA%\CandyKit`（便携模式下为 EXE 旁的 `data` 目录）。

> **关于本项目：** CandyKit 是作者借助 AI 辅助开发、用来满足个人日常小众需求的 Windows 工具，把保持唤醒、昼夜主题、右键菜单整理、启动管理和 GitHub 项目更新跟踪这些零散习惯收进了同一个单文件 EXE。功能取舍和默认行为偏向作者自己的使用方式，按 MIT 协议开源分享，适合有类似需求的人直接拿去用或按需修改。

> **系统要求：** 64 位 Windows 10 1607 / Windows Server 2016 及以上（x64）。

## 🚀 三步开始

1. 下载 **CandyKit-x64.exe**。
2. 将 EXE 放入准备长期保留的可写目录（用于原地自动更新），然后运行。
3. **左键点击**托盘图标打开主窗口（支持顶栏置顶），**右键点击**托盘图标快速切换常用开关或限时保持唤醒。

## 📚 文档

| 文档 | 说明 |
| --- | --- |
| 📖&nbsp;[使用指南](docs/user-guide.zh-CN.md) | 功能说明、自动任务、启动管理、右键菜单、项目更新、Hosts 管理、AI 额度、屏幕提示与命令行用法 |
| 📝&nbsp;[配置参考](CandyKit.example.toml) | 完整 TOML 字段与枚举值参考（中文注释） |
| 🎨&nbsp;[设计规范](DESIGN.md) | CandyKit 矿钴色阶、布局与动效体系 |
| 🛠️&nbsp;[开发指南](docs/development.md) | 架构说明、构建验证与诊断开关 |
| 🔒&nbsp;[隐私说明](docs/privacy.md) | 全部联网行为，以及留在本机的数据 |
| 🗂️&nbsp;[文档索引](docs/README.md) | 全部文档、界面截图与发布清单 |

## 🤝 致谢

CandyKit 使用 [cpui](https://github.com/DEEIX-AI/cpui)、[windows-rs](https://crates.io/crates/windows) 与 [candypack](https://github.com/JeffioZ/CandyPack) 等开源库（完整开源协议清单可在应用内 **设置 → 开源许可** 查看）。保持唤醒功能受 [NoSleep](https://github.com/CHerSun/NoSleep) 启发；Windows 11 主题修复为独立实现，其刷新思路参考了 [Auto Dark Mode 的 DWM 刷新策略](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs)；Hosts 管理为独立实现，功能设计参考了 [SwitchHosts](https://github.com/oldj/SwitchHosts)。

## 📄 许可证

[MIT](LICENSE)
