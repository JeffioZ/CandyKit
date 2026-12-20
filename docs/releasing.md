# Releases / 发布

1. Run the development checks, build the x64 release, and inspect PE imports with `.github/scripts/verify-windows-artifact.ps1`.
2. Verify startup, second-instance activation, window pin persistence, all 9 sidebar pages and `Ctrl+1..9` navigation, task editing, inline process selection, context-menu manager/enhancements/custom rules, screen HUD (lock-key HUD, keystroke HUD, Find My Mouse), light/dark themes, all five UI languages (English, 简体中文, 繁體中文, 日本語, 한국어), and keyboard navigation. Record the actual Windows/display environments tested.
3. **Startup**: in a disposable environment, toggle, add, and delete startup apps for the current user and all users (registry Run keys, Startup folders, Store apps); enable/disable and run a scheduled task; start, stop, restart a service and change its startup type. Queue several admin changes, confirm the pending-changes bar applies them with a single UAC prompt, and check that cancelling UAC leaves the system unchanged and that protected (PPL) services stay read-only.
4. **Project Updates**: add a local EXE, a project folder, and a watch-only repo; scan installed apps and AI plugins/skills and bulk-import; run Check All and a single check; open release notes and download an asset to the default and a custom folder. With acceleration on, test auto and fixed routing, speed test, fallback to direct, and adding a node or subscription. Verify, restart with, and clear a GitHub PAT, and confirm it never appears in `config.toml` or `app.log`.
5. Confirm diagnostic previews and forced themes are unavailable in the release build. Use a disposable test environment for real system actions, theme repair, and the **v3.x → v4.0.0 upgrade rehearsal**: start from a v3.x `config.toml` and `state.json`, launch v4.0.0, and confirm `config.v3.bak` is created, settings and rules carry over, `state.json` is preserved, and a saved PAT survives a restart. Also test self-update with download acceleration on and confirm `SHA256SUMS.txt` is still fetched directly from github.com.
6. Review changes and version before tagging. Tags follow `vMAJOR.MINOR.PATCH` with optional SemVer prerelease/build metadata. The three core components must each fit 0..65535; the fixed Windows version is `MAJOR.MINOR.PATCH.0`. ProductVersion retains the complete version, including labels and metadata.
7. The workflow validates, builds and inspects the x64 artifact, calculates checksums, and creates a **draft** release. A prerelease label also sets GitHub's prerelease flag; build metadata alone does not. Review artifacts and write concise release notes in Simplified Chinese and English (only these two, even though the app ships five UI languages); polish the Chinese notes with `humanizer-zh` before publishing.
8. After the draft is created, the workflow runs the **Verify updater metadata** gate: every `SHA256SUMS.txt` line is cross-checked against the asset digests GitHub computed on upload, and a mismatch fails the release. The in-app self-updater (Settings → About & Updates → Check for Updates) treats `SHA256SUMS.txt` as its primary digest source; this gate is its integrity anchor. Do not skip or bypass a failed gate.

1. 执行开发检查、构建 x64 正式版，并使用 `.github/scripts/verify-windows-artifact.ps1` 检查 PE 导入表与产物完整性。
2. 验证启动、第二实例激活、窗口置顶记忆、侧栏全部 9 个页面及 `Ctrl+1..9` 切换、任务编辑、进程选择、右键菜单管理/增强规则/自定义规则、屏幕提示（锁定键、按键提示、查找鼠标）、深浅色主题、全部 5 种界面语言（English、简体中文、繁體中文、日本語、한국어）及键盘导航，并记录实际测试环境。
3. **启动管理**：在独立测试环境中，分别为当前用户和所有用户启停、添加、删除启动项（注册表 Run 键、启动文件夹、商店应用）；启停计划任务并立即运行一次；启动、停止、重启服务并修改启动类型。暂存多项需要管理员权限的改动，确认待应用栏只弹出一次 UAC 即全部写入；取消 UAC 时系统不发生变化；受保护（PPL）服务保持只读。
4. **项目更新**：分别添加本地 EXE、项目目录和仅关注仓库；扫描已安装软件与 AI 插件/Skill 并批量导入；执行全部检查与单项检查；查看更新说明，并把安装文件下载到默认目录和自定义目录。开启下载加速后，测试自动择优与固定节点、一键测速、失败回退直连，以及添加节点或订阅。验证 GitHub PAT、重启后确认仍然有效，再清除令牌，并确认令牌从未出现在 `config.toml` 或 `app.log` 中。
5. 确认发布版不启用诊断预览与强制主题。真实系统操作、主题修复及 **v3.x → v4.0.0 升级演练**使用独立测试环境：准备 v3.x 的 `config.toml` 与 `state.json`，启动 v4.0.0 后确认生成 `config.v3.bak`、设置与规则完整保留、`state.json` 未丢失、已保存的 PAT 重启后仍在。同时在开启下载加速的情况下测试自更新，确认 `SHA256SUMS.txt` 仍直连 github.com 获取。
6. 审查差异和版本后再打 tag。格式为 `vMAJOR.MINOR.PATCH`，可附 SemVer 预发布/构建信息；三个主版本分量各在 0..65535 内，Windows 固定版本为 `MAJOR.MINOR.PATCH.0`，ProductVersion 保留完整版本及附加信息。
7. 工作流完成验证、x64 构建、产物检查和校验和计算后创建**发布草稿**。有预发布标签时同时标记为 GitHub 预发布，只有构建信息时不标记。检查产物后填写简洁的简体中文与英文发布说明（应用界面支持 5 种语言，但发布说明只写这两种），中文说明发布前先用 `humanizer-zh` 润色。
8. 草稿创建后，工作流会执行 **Verify updater metadata** 校验步骤：逐行核对 `SHA256SUMS.txt` 与 GitHub 上传时计算的产物摘要，不一致则发布失败。应用内自更新（设置 → 关于与更新 → 检查更新）以 `SHA256SUMS.txt` 作为首要校验来源，该步骤是其完整性保障，失败时不得跳过或绕过。

Files: `CandyKit-x64.exe`, `SHA256SUMS.txt`. Describe user-visible changes and known limitations. Successful builds cannot replace unperformed hardware/UI checks.

发布产物包括 `CandyKit-x64.exe` 和 `SHA256SUMS.txt`。发布说明需写明用户可见变化与已知限制；构建通过不能替代未执行的硬件或 UI 验证。

For context-menu changes, include actual Explorer checks in a disposable Windows environment: all six copy formats with Unicode/spaced paths and multiple selections, quoting/separators, single/per-item/batch rules, folder backgrounds, legacy `IdleTrigger*` key cleanup, and EXE relocation. Check the confirmed Windows 11 classic-menu restart and recovery separately. For task-template changes, verify that opening or cancelling a template does not save or execute it. Keep both READMEs, the user guide, and [screenshots](screenshots.md) aligned with the released UI.

右键功能变更需在独立 Windows 环境实际检查资源管理器：六种复制格式、含空格及 Unicode 路径、多选、引号及分隔方式、单选/逐项/整批规则、文件夹空白处、旧版 `IdleTrigger*` 注册表清理与 EXE 迁移。Windows 11 经典菜单确认后的重启及恢复另行验收。任务模板变更需验证打开或取消模板不会保存或执行。两份 README、使用指南及[截图](screenshots.md)应与发布界面一致。

Release notes use `## 更新亮点` / `## Highlights` headings, focus on user-visible results rather than internal implementation details, group longer lists under bold subheadings, and end with the standard downloads line plus a Full Changelog compare link to the previous released tag. A release with no earlier tag omits the compare link.

发布说明使用 `## 更新亮点` / `## Highlights` 标题，聚焦用户可见的结果（不堆砌底层实现细节）；条目较多时用加粗小节分组；结尾附统一下载说明行，以及指向上一个已发布 tag 的完整变更比较链接。没有更早 tag 的首发版本省略比较链接。
