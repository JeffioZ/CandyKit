<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/logo-light.svg">
    <img alt="CandyKit ロゴ" src="docs/images/logo-light.svg" width="80" height="80">
  </picture>
  <br>
  CandyKit
</h1>

<p><strong>単一 EXE で動作するネイティブ Windows デスクトップ効率化＆電源自動化ツール。</strong></p>

<p>作業中の自動スリープ防止、実際の操作アイドル後の電源アクション実行、<br>Windows の昼夜テーマ自動切替、自動タスク、スタートアップ・コンテキストメニュー・Hosts 管理、<br>GitHub・npm・Agent Skill の更新追跡、キーボード＆マウス HUD をひとつにまとめています。</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="最新リリース" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint ステータス" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT ライセンス" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="累計ダウンロード数" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="64-bit Windows 向け x64 版をダウンロード" src="https://img.shields.io/badge/Download-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <strong>日本語</strong> · <a href="README.ko.md">한국어</a></p>

</div>

> [!NOTE]
> **v4.0：スタートアップ、プロジェクト更新、セクション分け設定ファイル**
> - **新ページ**：**スタートアップ**（スタートアップアプリ、タスクスケジューラ、Windows サービス管理）と **プロジェクト更新**（ローカルアプリ・フォルダ・リポジトリの GitHub Release／コミット追跡と直接ダウンロード）を追加（その後の更新で **Hosts 管理**、任意の **AI クォータ**、npm／Agent Skill 追跡も追加）。メインウィンドウは `900 × 580` です。
> - **v3.x からのアップグレード**：EXE を置き換えて起動するだけで完了します。v3 のフラットな `config.toml` は初回起動時に v4 形式へ自動移行され、元ファイルは `config.v3.bak` として保存されます。
> - **旧称 IdleTrigger**：v3.0 より CandyKit へ改称しました（モバイル版 CandyTick とアイコン・配色言語を共有）。v4 では IdleTrigger 時代のデータフォルダ移行を行わないため、設定を引き継ぐ場合は一度 v3.x を起動してからアップグレードしてください。

## 🖥️ 画面プレビュー

<p align="center"><sub>概要・昼夜モード・コンテキストメニュー・画面 HUD のプレビュー（GitHub のライト／ダーク表示に自動追従します）。</sub></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/showcase-ja-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/showcase-ja-light.png">
    <img alt="CandyKit 概要・昼夜モード・コンテキストメニュー・画面 HUD プレビュー" src="docs/images/showcase-ja-light.png" width="100%">
  </picture>
</p>

<details>
<summary>その他のページ：電源・自動タスク・スタートアップ・プロジェクト更新・設定（ライト / ダーク）</summary>

<p align="center"><sub><strong>ライトモード</strong> · 電源 / 自動タスク / スタートアップ / プロジェクト更新 / 設定</sub></p>
<p align="center">
  <a href="docs/images/power-ja-light.png"><img src="docs/images/power-ja-light.png" alt="電源ページ — ライト" width="32%"></a>
  <a href="docs/images/tasks-ja-light.png"><img src="docs/images/tasks-ja-light.png" alt="自動タスクページ — ライト" width="32%"></a>
  <a href="docs/images/startup-ja-light.png"><img src="docs/images/startup-ja-light.png" alt="スタートアップページ — ライト" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-ja-light.png"><img src="docs/images/monitor-ja-light.png" alt="プロジェクト更新ページ — ライト" width="32%"></a>
  <a href="docs/images/settings-ja-light.png"><img src="docs/images/settings-ja-light.png" alt="設定ページ — ライト" width="32%"></a>
</p>

<p align="center"><sub><strong>ダークモード</strong> · 電源 / 自動タスク / スタートアップ / プロジェクト更新 / 設定</sub></p>
<p align="center">
  <a href="docs/images/power-ja-dark.png"><img src="docs/images/power-ja-dark.png" alt="電源ページ — ダーク" width="32%"></a>
  <a href="docs/images/tasks-ja-dark.png"><img src="docs/images/tasks-ja-dark.png" alt="自動タスクページ — ダーク" width="32%"></a>
  <a href="docs/images/startup-ja-dark.png"><img src="docs/images/startup-ja-dark.png" alt="スタートアップページ — ダーク" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-ja-dark.png"><img src="docs/images/monitor-ja-dark.png" alt="プロジェクト更新ページ — ダーク" width="32%"></a>
  <a href="docs/images/settings-ja-dark.png"><img src="docs/images/settings-ja-dark.png" alt="設定ページ — ダーク" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#日本語">ライト＆ダーク全画面ギャラリーを開く →</a></sub></p>

</details>

## ✨ 主な機能

| 機能 | 概要 |
| --- | --- |
| ⚡&nbsp;**スリープ防止** | ダウンロード・レンダリング・バックアップ・リモート作業中の自動スリープを防止。30 分 / 1 時間 / 2 時間のタイマー付きプリセットは満了後に自動解除されます。 |
| ⏱️&nbsp;**アイドル監視** | キーボード・マウスの無操作が続いたあと、ロック・スリープ・休止・シャットダウン・再起動・ディスプレイ電源オフを自動実行。 |
| 🌗&nbsp;**昼夜モード** | 固定時刻または日の出・日の入りに合わせて Windows のライト／ダークを切替。24 時間太陽タイムライン、壁紙・カーソル連動、スヌーズ、フルスクリーン一時停止、Windows 11 テーマ修復に対応。 |
| 🔁&nbsp;**自動タスク** | プロセス・スケジュール・ロック／アンロック・スリープ復帰・バッテリー残量に応じて電源状態やシステム操作を自動化。編集可能なテンプレートとインラインプロセスピッカーを備えています。 |
| 📂&nbsp;**コンテキストメニュー** | Win11 モダン／クラシック／COM／拡張子別メニューの読み取り専用スキャンと管理、**新規作成**＆**送る**タブ（既定復元付き）、11 種の組み込み拡張（パス／内容コピー、ハッシュ、ブロック解除、フォルダツリー、ターミナル、所有権取得など）とカスタムルール（[英語ガイド](docs/user-guide.md#explorer-context-menu)）。 |
| ⌨️&nbsp;**画面 HUD** | **キーボード**通知（ロックキー通知＋4 スタイル・9 分割配置・パスワード欄自動ミュート対応のキー入力 HUD）と **マウス**検出（左 Ctrl 2 回押し／マウスシェイクで起動するマルチモニター対応スポットライト）。 |
| 🚀&nbsp;**スタートアップ** | スタートアップアプリ（レジストリ Run キー・スタートアップフォルダ・ストアアプリ）、スケジュール済みタスク、Windows サービスを一括管理。管理者権限が必要な変更はキューにまとめ、1 回の UAC 承認でまとめて適用します（[英語ガイド](docs/user-guide.md#startup-management)）。 |
| ✨&nbsp;**AI&nbsp;クォータ** | 既定オフ。ローカル CLI 資格情報の読み取り専用参照や DPAPI 暗号化 API キーで、Antigravity（`agy` CLI／デスクトップアプリ）・Claude・Codex・Copilot・OpenRouter・DeepSeek の残量、リセット時刻、本日のローカル使用量、API 残高を確認でき、有効時はホームとトレイにも表示されます（[英語ガイド](docs/user-guide.md#ai-quota)）。 |
| 📦&nbsp;**プロジェクト更新** | GitHub Release／コミット、グローバル npm／pnpm パッケージ、Agent Skill（`.agents\.skill-lock.json`）をまとめて追跡。ローカルスキャンによる一括取り込み、Windows アセットの直接ダウンロードやターミナル更新、トレイ通知に対応（[英語ガイド](docs/user-guide.md#project-updates)）。 |
| 🌐&nbsp;**Hosts&nbsp;管理** | ローカルルール・リモート URL 購読・公開 DoH 解決をまとめて管理。排他環境と重ね掛けルール、リアルタイム結合プレビュー、IPv4/IPv6 別の重複除外、元のシステムバックアップ・履歴スナップショット、ごみ箱、変更をまとめて 1 回の UAC で適用（任意の単一ファイル直接書き込み権限付与も可）、トレイ内切替、自動 DNS キャッシュ更新に対応（[英語ガイド](docs/user-guide.md#hosts-manager)）。 |
| 🔄&nbsp;**自動アップデート** | バックグラウンドでの静かな確認と手動チェックに対応。確認後にダウンロード、SHA-256 検証、再起動を自動で行います。HTTPS ミラー経由のダウンロード高速化も選択可能。 |

**軽量・単体完結：** CandyKit は Rust と [`cpui`](https://github.com/DEEIX-AI/cpui) で構築された単一のネイティブ Windows EXE です。UI は 5 言語（`English`、`简体中文`、`繁體中文`、`日本語`、`한국어`）に対応し、システムフォントのみを使用。インストーラー、常駐サービス、WebView、入力エミュレーション、追加ランタイムは不要です。設定は `%LOCALAPPDATA%\CandyKit`（ポータブルモードでは EXE と同階層の `data` フォルダ）に可読な TOML 形式で保存されます。

> **このプロジェクトについて：** CandyKit は、作者自身のニッチな Windows 作業環境に合わせて AI の支援を受けながら開発した個人向けユーティリティです。スリープ防止、昼夜テーマ、コンテキストメニュー整理、スタートアップ管理、GitHub 更新追跡といった日常の細かい要望を 1 つの単体 EXE にまとめています。機能の取捨選択や既定値は作者の使い方に寄せていますが、同じような用途に合う方がそのまま使ったり改変したりできるよう MIT ライセンスで公開しています。

> **動作環境：** 64-bit Windows 10 1607 / Windows Server 2016 以降（x64）。

## 🚀 はじめ方

1. **CandyKit-x64.exe** をダウンロードします。
2. 書き込み可能な任意のフォルダに配置し（自動アップデートの上書きに必要）、そのまま実行します。
3. トレイアイコンを**左クリック**でメインウィンドウを開閉（最前面ピン留め対応）、**右クリック**で主要スイッチやタイマー付きスリープ防止を素早く操作できます。

## 📚 ドキュメント

| ドキュメント | 内容 |
| --- | --- |
| 📖&nbsp;[ユーザーガイド（English）](docs/user-guide.md) / [简体中文](docs/user-guide.zh-CN.md) | 全機能・自動タスク・スタートアップ・コンテキストメニュー・プロジェクト更新・Hosts 管理・AI クォータ・画面 HUD・CLI |
| 📝&nbsp;[設定リファレンス](CandyKit.example.toml) | 全 TOML フィールドの解説（中国語コメント） |
| 🎨&nbsp;[デザイン仕様](DESIGN.md) | Mineral Cobalt トークン、レイアウト、モーション仕様 |
| 🛠️&nbsp;[開発ガイド](docs/development.md) | アーキテクチャ、ビルド、検証、診断スイッチ |
| 🔒&nbsp;[プライバシー](docs/privacy.md) | ネットワーク通信とローカル保存データの詳細 |
| 🗂️&nbsp;[ドキュメント一覧](docs/README.md) | 全ドキュメント、スクリーンショット、リリース手順 |

## 🤝 クレジット

CandyKit は [cpui](https://github.com/DEEIX-AI/cpui)、[windows-rs](https://crates.io/crates/windows)、[candypack](https://github.com/JeffioZ/CandyPack) などのオープンソースライブラリを使用しています（詳細はアプリ内の **設定 → オープンソースライセンス** をご覧ください）。スリープ防止は [NoSleep](https://github.com/CHerSun/NoSleep) から着想を得ており、Windows 11 のテーマ修復は [Auto Dark Mode の DWM リフレッシュ手法](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs)を参考にした独自実装です。また、Hosts 管理は [SwitchHosts](https://github.com/oldj/SwitchHosts) の設計を参考にした独自実装です。

## 📄 ライセンス

[MIT](LICENSE)
