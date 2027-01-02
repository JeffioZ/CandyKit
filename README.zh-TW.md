<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/logo-light.svg">
    <img alt="CandyKit 標誌" src="docs/images/logo-light.svg" width="80" height="80">
  </picture>
  <br>
  CandyKit
</h1>

<p><strong>輕量級原生 Windows 桌面效率與電源自動化工具，單一 EXE 即可使用。</strong></p>

<p>防止電腦在工作期間自動睡眠，在鍵鼠真實閒置後執行電源動作，<br>定時或依日出日落切換 Windows 晝夜主題，依條件執行自動任務，管理啟動項、右鍵選單與 Hosts，<br>追蹤 GitHub、npm 與 Agent Skill 更新，並提供鍵盤與滑鼠螢幕提示。</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint 狀態" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT 授權" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="累計下載" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="下載適用於 64 位元 Windows 的 x64 版本" src="https://img.shields.io/badge/%E4%B8%8B%E8%BC%89-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <strong>繁體中文</strong> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a></p>

</div>

> [!NOTE]
> **v4.0：啟動管理、專案更新與分區設定檔**
> - **新增頁面**：**啟動管理**可管理開機自啟、排程工作與系統服務；**專案更新**可追蹤本機軟體、專案目錄或 GitHub 倉庫的 Release 與提交，並直接下載新版檔案（後續版本陸續加入了 **Hosts 管理**、可選 **AI 額度**，以及 npm / Agent Skill 更新追蹤）。主視窗為 `900 × 580`。
> - **從 v3.x 升級**：替換 EXE 後執行即可。v3 的扁平 `config.toml` 會一次性遷移為 v4 分區格式，原檔案備份為 `config.v3.bak`。
> - **原 IdleTrigger**：v3.0 起更名為 CandyKit（與行動端專案 CandyTick 共用圖示與配色）。v4 不再遷移 IdleTrigger 時期的資料目錄，也不再辨識其運作中的執行個體；如需保留 IdleTrigger 設定，請先執行一次 v3.x 版本再升級。

## 🖥️ 介面預覽

<p align="center"><sub>展示概覽、晝夜主題、右鍵選單與螢幕 HUD 四大頁面（預覽圖自動跟隨 GitHub 深淺主題切換）。</sub></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/showcase-zh-tw-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/showcase-zh-tw-light.png">
    <img alt="CandyKit 概覽、晝夜主題、右鍵選單與螢幕 HUD 預覽" src="docs/images/showcase-zh-tw-light.png" width="100%">
  </picture>
</p>

<details>
<summary>展開檢視其餘頁面：電源管理、自動任務、啟動管理、專案更新與設定（淺色 / 深色）</summary>

<p align="center"><sub><strong>淺色模式</strong> · 電源管理 / 自動任務 / 啟動管理 / 專案更新 / 設定</sub></p>
<p align="center">
  <a href="docs/images/power-zh-tw-light.png"><img src="docs/images/power-zh-tw-light.png" alt="淺色模式下的電源管理頁" width="32%"></a>
  <a href="docs/images/tasks-zh-tw-light.png"><img src="docs/images/tasks-zh-tw-light.png" alt="淺色模式下的自動任務頁" width="32%"></a>
  <a href="docs/images/startup-zh-tw-light.png"><img src="docs/images/startup-zh-tw-light.png" alt="淺色模式下的啟動管理頁" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-zh-tw-light.png"><img src="docs/images/monitor-zh-tw-light.png" alt="淺色模式下的專案更新頁" width="32%"></a>
  <a href="docs/images/settings-zh-tw-light.png"><img src="docs/images/settings-zh-tw-light.png" alt="淺色模式下的設定頁" width="32%"></a>
</p>

<p align="center"><sub><strong>深色模式</strong> · 電源管理 / 自動任務 / 啟動管理 / 專案更新 / 設定</sub></p>
<p align="center">
  <a href="docs/images/power-zh-tw-dark.png"><img src="docs/images/power-zh-tw-dark.png" alt="深色模式下的電源管理頁" width="32%"></a>
  <a href="docs/images/tasks-zh-tw-dark.png"><img src="docs/images/tasks-zh-tw-dark.png" alt="深色模式下的自動任務頁" width="32%"></a>
  <a href="docs/images/startup-zh-tw-dark.png"><img src="docs/images/startup-zh-tw-dark.png" alt="深色模式下的啟動管理頁" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-zh-tw-dark.png"><img src="docs/images/monitor-zh-tw-dark.png" alt="深色模式下的專案更新頁" width="32%"></a>
  <a href="docs/images/settings-zh-tw-dark.png"><img src="docs/images/settings-zh-tw-dark.png" alt="深色模式下的設定頁" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#繁體中文">開啟完整淺色 / 深色對照圖庫 →</a></sub></p>

</details>

## ✨ 主要功能

| 功能 | 說明 |
| --- | --- |
| ⚡&nbsp;**保持喚醒** | 防止下載、算圖、備份或遠端連線期間自動睡眠；支援 30 分鐘 / 1 小時 / 2 小時限時預設，到期自動恢復。 |
| ⏱️&nbsp;**閒置監測** | 鍵盤、滑鼠持續無操作後，自動鎖定、睡眠、休眠、關機、重新啟動或關閉顯示器。 |
| 🌗&nbsp;**晝夜主題** | 依固定時間或日出日落切換系統深淺色，內建 24 小時日照時間軸、桌布與游標聯動、臨時延後、全螢幕暫停與 Win11 主題修復。 |
| 🔁&nbsp;**自動任務** | 依處理程序、排程、鎖定/解鎖、睡眠喚醒或低電量自動控制電源與系統動作，提供多組內建範本與抽屜式處理程序選擇器。 |
| 📂&nbsp;**右鍵選單** | 唯讀掃描並管理 Win11 新選單、傳統項目、COM 擴充與依副檔名查詢；提供獨立的 **新增選單** 與 **傳送到** 分頁（支援恢復系統預設），內建複製路徑、雜湊、解除封鎖、目錄樹等 11 項增強與自訂規則（見[英文指南](docs/user-guide.md#explorer-context-menu) / [簡中指南](docs/user-guide.zh-CN.md#右键菜单)）。 |
| ⌨️&nbsp;**螢幕 HUD** | **鍵盤提示**（鎖定鍵浮卡與可選按鍵提示，支援 4 套樣式、9 宮格停靠與密碼欄自動靜默）與 **滑鼠提示**（跨多螢幕「尋找滑鼠」聚光燈，雙擊左 Ctrl 或晃動滑鼠即可定位游標）。 |
| 🚀&nbsp;**啟動管理** | 啟用、停用、新增或刪除開機自啟項（登錄 Run 機碼、啟動資料夾、市集應用程式），管理排程工作，啟動/停止系統服務或修改啟動類型；需要系統管理員權限的變更會先暫存，再透過一次 UAC 確認統一套用（見[英文指南](docs/user-guide.md#startup-management) / [簡中指南](docs/user-guide.zh-CN.md#启动管理)）。 |
| ✨&nbsp;**AI&nbsp;額度** | 預設關閉；唯讀本機 CLI 憑證或透過 DPAPI 加密儲存 API Key，檢視 Antigravity（`agy` CLI / 桌面端）、Claude、Codex、Copilot、OpenRouter 與 DeepSeek 的剩餘額度、重設倒數、今日本機用量與 API 餘額，啟用後同步顯示於首頁與系統匣選單（見[英文指南](docs/user-guide.md#ai-quota) / [簡中指南](docs/user-guide.zh-CN.md#ai-额度)）。 |
| 📦&nbsp;**專案更新** | 統一追蹤 GitHub Release/提交、npm/pnpm 全域套件與 Agent Skill（`.agents\.skill-lock.json`），支援本機掃描批次匯入、直接下載 Windows 安裝檔或終端更新，並在發現新版時系統匣通知（見[英文指南](docs/user-guide.md#project-updates) / [簡中指南](docs/user-guide.zh-CN.md#项目更新)）。 |
| 🌐&nbsp;**Hosts&nbsp;管理** | 管理本機規則、遠端 URL 訂閱與公共 DoH 網域解析，支援環境互斥、規則疊加、合併即時預覽與 IPv4/IPv6 獨立去重。變更先暫存，確認後一次 UAC 寫入並自動重新整理 DNS 快取（可選單檔免 UAC 授權），附帶系統原始備份、歷史快照、資源回收筒與系統匣原位切換（見[英文指南](docs/user-guide.md#hosts-manager) / [簡中指南](docs/user-guide.zh-CN.md#hosts-管理)）。 |
| 🔄&nbsp;**自動更新** | 支援背景靜默檢查與手動檢查，確認後自動下載、完成 SHA-256 校驗並重新啟動更新；可選透過 HTTPS 鏡像加速下載。 |

**輕量免安裝：** CandyKit 以 Rust 與 [`cpui`](https://github.com/DEEIX-AI/cpui) 撰寫，為免安裝單一執行檔。介面支援 5 種語言（`English`、`简体中文`、`繁體中文`、`日本語`、`한국어`），僅使用 Windows 系統字型，不需要安裝程式、背景服務、WebView、模擬輸入或額外執行階段。所有設定以可讀的 TOML 檔案保存在 `%LOCALAPPDATA%\CandyKit`（可攜模式下為 EXE 旁的 `data` 目錄）。

> **關於本專案：** CandyKit 是作者借助 AI 輔助開發、用來滿足個人日常小眾需求的 Windows 工具，將保持喚醒、晝夜主題、右鍵選單整理、啟動管理與 GitHub 專案更新追蹤等零散習慣整合進同一個單檔 EXE。功能取捨與預設行為偏向作者自身使用習慣，以 MIT 授權開源分享，適合有類似需求的使用者直接使用或依需求修改。

> **系統需求：** 64 位元 Windows 10 1607 / Windows Server 2016 及以上（x64）。

## 🚀 三步開始

1. 下載 **CandyKit-x64.exe**。
2. 將 EXE 放入準備長期保留的可寫目錄（用於原地自動更新），然後執行。
3. **左鍵點擊**系統匣圖示開啟主視窗（支援頂欄釘選置頂），**右鍵點擊**系統匣圖示快速切換常用開關或限時保持喚醒。

## 📚 文件

| 文件 | 說明 |
| --- | --- |
| 📖&nbsp;[使用指南（English）](docs/user-guide.md) / [简体中文](docs/user-guide.zh-CN.md) | 功能說明、自動任務、啟動管理、右鍵選單、專案更新、Hosts 管理、AI 額度、螢幕 HUD 與命令列用法 |
| 📝&nbsp;[設定參考](CandyKit.example.toml) | 完整 TOML 欄位與列舉值參考（簡體中文註解） |
| 🎨&nbsp;[設計規範](DESIGN.md) | CandyKit 礦鈷色階、版面與動效體系 |
| 🛠️&nbsp;[開發指南](docs/development.md) | 架構說明、建置驗證與診斷開關 |
| 🔒&nbsp;[隱私說明](docs/privacy.md) | 全部聯網行為與留在本機的資料 |
| 🗂️&nbsp;[文件索引](docs/README.md) | 全部文件、介面截圖與發布清單 |

## 🤝 致謝

CandyKit 使用 [cpui](https://github.com/DEEIX-AI/cpui)、[windows-rs](https://crates.io/crates/windows) 與 [candypack](https://github.com/JeffioZ/CandyPack) 等開源函式庫（完整開源授權清單可在應用程式內 **設定 → 開源授權** 檢視）。保持喚醒功能受 [NoSleep](https://github.com/CHerSun/NoSleep) 啟發；Windows 11 主題修復為獨立實作，其重新整理思路參考了 [Auto Dark Mode 的 DWM 刷新策略](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs)；Hosts 管理為獨立實作，功能設計參考了 [SwitchHosts](https://github.com/oldj/SwitchHosts)。

## 📄 授權

[MIT](LICENSE)
