# Privacy / 隐私

CandyKit runs entirely on your PC and makes no telemetry, crash-reporting, or analytics requests. There is no account, no machine identifier, and no usage statistics. Everything the app stores — configuration, task state, tracked projects, and optional logs — stays in the per-user data folder.

CandyKit 完全运行在本机，不含遥测、崩溃上报或分析请求，也没有账号、机器标识和使用统计。程序保存的所有内容（配置、任务状态、项目更新列表与可选日志）都留在用户数据文件夹内。

## Network use / 联网行为

Six features can touch the network or a local loopback port. External requests contact the listed service directly over HTTPS (except user-entered remote Hosts URLs or custom DoH templates if you explicitly enter an HTTP address), and three of them are off until you turn them on:

以下六项功能可能产生网络或本机端口通信；外部网络请求均默认通过 HTTPS 直接访问所列服务（仅 Hosts 远程订阅或自定义 DoH 模板在你主动填写 HTTP 地址时例外），其中三项默认关闭：

- **Update check** (on by default, `[app] update_check`): fetches this project's GitHub Releases feed when the window opens, plus manual checks from the tray menu and Settings. After you confirm an update, the new EXE is downloaded and must match the SHA-256 in `SHA256SUMS.txt` before it replaces the running copy. Turn the automatic check off in Settings if you prefer to update manually.

- **自动更新检查**（默认开启，`[app] update_check`）：打开主窗口时获取本项目的 GitHub Releases 信息，也可从托盘菜单与设置中手动检查；确认更新后下载新 EXE，其 SHA-256 必须与 `SHA256SUMS.txt` 一致才会替换当前程序。如需纯手动更新，可在设置中关闭自动检查。

- **Sunrise/sunset IP location** (off by default, `[theme] ip_location`): when enabled, queries `https://ipwho.is/` to estimate the city used for sunrise and sunset times. A successful result is cached in memory for 24 hours and never written to the config file; failures retry after 30 minutes. When off or unavailable, scheduling falls back to the Windows timezone, then UTC offset, then the built-in default location.

- **日出日落 IP 定位**（默认关闭，`[theme] ip_location`）：启用后请求 `https://ipwho.is/`，估算用于计算日出日落的城市；成功结果仅在内存中缓存 24 小时，不会写入配置文件；失败 30 分钟后重试。关闭或不可用时，依次回退到 Windows 时区、UTC 偏移和内置默认位置。

- **Project Updates** (only after you add projects): queries the upstream source for each item you track — GitHub API (`api.github.com`) for GitHub repos and GitHub-hosted skills, the npm Registry (`registry.npmjs.org`, or the HTTPS `@scope:registry=` / `registry=` configured in your `%USERPROFILE%\.npmrc`) for tracked npm packages, and `<sourceBaseUrl>/.well-known/agent-skills/index.json` over HTTPS for tracked Well-Known skill suites — on manual checks, when you open the page (if the last check was at least 5 minutes ago and `[monitor] check_on_open` is on), and in the background per `[monitor] sync_frequency` (default every 6 hours). Local scanning also reads `%USERPROFILE%\.npmrc` (`prefix=`), `%USERPROFILE%\.agents\.skill-lock.json`, and Windows Uninstall registry keys strictly read-only. GitHub asset downloads come from GitHub; conditional `304 Not Modified` responses don't count against GitHub's 60 req/hr anonymous limit.
  - **Optional GitHub PAT**: raises the API quota. It is encrypted with Windows DPAPI for the current user and stored in the data folder, sent only to `api.github.com`, never sent to mirrors, and never written to `config.toml` or logs. The GitHub username returned when you verify the token is saved in plain text next to it for display.

- **项目更新**（仅在添加项目后联网）：仅为你跟踪的项目请求对应上游——GitHub 仓库与 GitHub 托管的 Skill 请求 `api.github.com`，npm 包请求 npm Registry（默认 `registry.npmjs.org`，若 `%USERPROFILE%\.npmrc` 配有 HTTPS `@scope:registry=` 或 `registry=` 则自动跟随），Well-Known Skill 套件请求对应来源的 HTTPS `/.well-known/agent-skills/index.json`。扫描本机时也会只读读取 `%USERPROFILE%\.npmrc`（`prefix=`）、`%USERPROFILE%\.agents\.skill-lock.json` 与 Windows 卸载注册表项。联网时机包括手动检查、进入页面时（距上次检查满 5 分钟且开启 `[monitor] check_on_open`）以及按 `[monitor] sync_frequency` 后台检查（默认每 6 小时）。GitHub 对匿名访问的限额为每小时 60 次请求，返回 `304 Not Modified` 的条件请求不计入限额。
  - **可选 GitHub 令牌**：用于提高 GitHub 请求额度。令牌经 Windows DPAPI 按当前用户加密后保存在数据目录，只发往 `api.github.com`，不会发给加速节点，也不会写入 `config.toml` 或日志。校验令牌时获得的 GitHub 用户名会以明文保存在同一目录用于界面显示。

- **Download acceleration** (off by default, `[github.accel]`): routes GitHub `releases/download` files and raw public files through built-in or user-added HTTPS mirror nodes; you can also fetch nodes from a remote HTTPS JSON subscription you enter. It applies to Project Updates downloads and the CandyKit self-update EXE. In auto mode, mirrors are speed-tested (the first download waits up to 1.2 seconds), and by default a failed mirror falls back to a direct download. Requests to `api.github.com` and any request carrying an `Authorization` header are never routed through mirrors, `SHA256SUMS.txt` for self-updates is always fetched directly from github.com, and redirects that downgrade HTTPS to HTTP are refused.

- **下载加速**（默认关闭，`[github.accel]`）：将 GitHub `releases/download` 文件和公开 raw 文件改为通过内置或自行添加的 HTTPS 镜像节点下载，也可填写远程 HTTPS JSON 订阅地址拉取节点。适用于项目更新的下载和 CandyKit 自更新 EXE。自动模式会对节点测速（首次下载最多等待 1.2 秒），镜像失败时默认回退直连。发往 `api.github.com` 的请求和带 `Authorization` 头的请求不会经过镜像；自更新使用的 `SHA256SUMS.txt` 始终直连 github.com 获取；会拒绝将 HTTPS 降级为 HTTP 的重定向。

- **Hosts Manager** (only after you add remote URL or DoH domain profiles): fetches the remote hosts URLs you configure, or queries the public DoH resolver you choose (Ali DoH, DNSPod, Cloudflare, Google, or a custom template) for IPv4 `A` records of the domains you list — either manually or on the per-profile schedule you set. CandyKit never intercepts, proxies, or inspects your other network traffic.

- **Hosts 管理**（仅在添加远程 URL 订阅或 DoH 域名方案后联网）：按手动触发或你为方案设置的刷新周期，拉取你填写的远程 hosts 地址，或向你选择的公共 DoH 服务（Ali DoH、DNSPod、Cloudflare、Google 或自定义模板）查询所列域名的 IPv4 `A` 记录。CandyKit 不会拦截、代理或检查其他网络流量。

- **AI Quota** (off by default, `[agent_usage] enabled`): when enabled, queries the sources you select for quotas or balances — Claude (`api.anthropic.com`), Codex (`chatgpt.com`), GitHub Copilot (`api.github.com`), OpenRouter (`openrouter.ai`), and DeepSeek (`api.deepseek.com`) directly over HTTPS; Antigravity runs the official local `agy usage --json` CLI first and falls back to locating a running same-user `language_server` process via Windows `GetExtendedTcpTable` (`iphlpapi.dll`) and calling its local RPC strictly on `127.0.0.1` (never leaving the machine). Local files read when enabled are strictly read-only and never modified — Claude (`%USERPROFILE%\.claude\.credentials.json` or `$CLAUDE_CONFIG_DIR\.credentials.json` plus `projects\**\*.jsonl` modified within 7 days), Codex (`%USERPROFILE%\.codex\auth.json` plus `sessions\**\*.jsonl` modified within 7 days), Gemini CLI (`%USERPROFILE%\.gemini\oauth_creds.json`, local presence check only), and Copilot (reuses CandyKit's own DPAPI-encrypted GitHub PAT); browser cookies are never read. Optional API keys for OpenRouter and DeepSeek are encrypted with Windows DPAPI in the per-user data folder and never written to `config.toml` or logs.

- **AI 额度**（默认关闭，`[agent_usage] enabled`）：启用后按你勾选的来源查询配额或余额：Claude（`api.anthropic.com`）、Codex（`chatgpt.com`）、Copilot（`api.github.com`）、OpenRouter（`openrouter.ai`）、DeepSeek（`api.deepseek.com`）直连官方 HTTPS 接口；Antigravity 优先调用本机官方 `agy usage --json`，若 CLI 不可用则通过 Windows `GetExtendedTcpTable`（`iphlpapi.dll`）查找当前用户正在运行的 `language_server` 本地回环端口，仅向 `127.0.0.1` 发起本地 RPC（不离开本机）。启用后仅以只读方式读取本地文件，不做任何修改：Claude（`%USERPROFILE%\.claude\.credentials.json` 或 `$CLAUDE_CONFIG_DIR\.credentials.json` 及近 7 天 `projects\**\*.jsonl`）、Codex（`%USERPROFILE%\.codex\auth.json` 及近 7 天 `sessions\**\*.jsonl`）、Gemini CLI（`%USERPROFILE%\.gemini\oauth_creds.json`，仅探测存在性，不联网）与 Copilot（复用 CandyKit 自身的 DPAPI 加密 GitHub PAT）；绝不读取浏览器 Cookie。可选填写的 OpenRouter / DeepSeek API Key 经 Windows DPAPI 加密保存在数据目录，不写入 `config.toml` 或日志。

These services see what any HTTPS request from your PC reveals — your IP address and standard request headers — plus the URL being requested (for mirrors, that includes which GitHub file you download; when you configure an optional GitHub token, API key, or enabled AI Quota provider, only the corresponding official endpoint receives its authentication credential). CandyKit sends nothing else: no telemetry identifiers, no diagnostics, no content from your files.

上述服务能看到普通 HTTPS 请求自带的信息，即你的 IP 地址和标准请求头，以及所请求的 URL（经镜像下载时，镜像可以知道你下载的是哪个 GitHub 文件；若你配置了可选 GitHub 令牌、API Key 或启用对应 AI 额度来源，仅向对应官方接口附带鉴权凭据）。除此之外，CandyKit 不会发送任何遥测标识符、诊断数据或文件内容。

## Local data and system changes / 本地数据与系统改动

- The configuration (`config.toml`), runtime state (`state.json`), the Project Updates list, the encrypted GitHub PAT (if set), cached AI Quota snapshots and encrypted API keys (if enabled/set), and optional `app.log` / `panic.txt` live inside the per-user data folder `%LOCALAPPDATA%\CandyKit`, or in `<EXE folder>\data` in portable mode (an empty `portable` file beside the EXE). `app.log` is written only while logging is enabled. Upgrading from v3.x keeps the original configuration as `config.v3.bak`. Deleting the EXE folder plus the data folder removes the app together with its data; files downloaded by Project Updates go to the download folder you chose (default `%USERPROFILE%\Downloads\CandyKit`).
- 配置（`config.toml`）、运行态记录（`state.json`）、项目更新列表、加密保存的 GitHub PAT（如已设置）、AI 额度缓存与加密保存的 API Key（如已启用/设置）以及可选的 `app.log` / `panic.txt` 均保存在用户数据目录 `%LOCALAPPDATA%\CandyKit`；便携模式（EXE 旁放置空文件 `portable`）下改为 `<EXE 目录>\data`。`app.log` 仅在启用日志时写入。从 v3.x 升级时，原配置会备份为 `config.v3.bak`。删除 EXE 目录与数据目录即可同时移除程序与数据；项目更新下载的文件保存在你设置的下载目录（默认 `%USERPROFILE%\Downloads\CandyKit`）。
- Enabling **Start at sign-in** adds a per-user `CandyKit` Run entry to the registry, and the Explorer context menu registers its current-user `CandyKit*` entries in the registry as well. Sending a Windows notification also writes `notify-icon.png` into the data folder and registers the display name and icon path under `HKCU\Software\Classes\AppUserModelId\JeffioZ.CandyKit`.
- 启用 **登录后自动启动** 会在注册表写入当前用户的 `CandyKit` Run 项；资源管理器右键菜单同样在当前用户注册表中写入 `CandyKit*` 条目。发送系统通知时，会在数据目录写入 `notify-icon.png`，并在当前用户注册表 `HKCU\Software\Classes\AppUserModelId\JeffioZ.CandyKit` 写入显示名称与图标路径。
- **Startup** modifies startup entries, scheduled tasks, and services only when you act on them; changes that need administrator rights are written only after you confirm the UAC prompt. Protected (PPL) services are read-only.
- **启动管理**只在你操作后修改启动项、计划任务与服务；需要管理员权限的改动在你确认 UAC 提示后才会写入。受保护（PPL）的服务只读。
- **Keystroke HUD** and **Find My Mouse** are both off by default. When enabled, they use Win32 Raw Input (`WM_INPUT`) strictly in memory and unregister completely when turned off; keystrokes are never logged, stored, or sent anywhere, and Keystroke HUD automatically pauses in password inputs and common password managers.
- **按键提示**与**查找鼠标**默认均关闭。开启后仅在内存中通过 Win32 Raw Input（`WM_INPUT`）监听输入，关闭即停止监听并释放；按键内容不会记录、落盘或上传，且按键提示会在密码输入框与常见密码管理器内自动静默。
- **Context Menu Manager** inspects registry keys, PE version/icon resources, and MSIX `AppxManifest.xml` strictly as read-only data and never loads or executes third-party COM DLLs.
- **右键菜单管理**只读解析注册表、PE 版本/图标资源与 MSIX `AppxManifest.xml`，不加载也不执行第三方 COM DLL。
- **Hosts Manager** stores its profiles, initial system backup, rolling history, and trash under `<data folder>\hosts\`. It writes to `%SystemRoot%\System32\drivers\etc\hosts` (and flushes the Windows DNS cache) only when you apply changes or when a background refresh updates an enabled profile while direct write is already permitted. If you opt into **Grant direct write for current user**, only that single `hosts` file receives a current-user Modify grant via UAC, which can be restored to the system default ACL at any time in **Hosts Settings**.
- **Hosts 管理**将方案、初始系统备份、历史快照与回收站保存在 `<数据目录>\hosts\`。只有在你确认应用改动，或已放行免提权写入且后台刷新更新了已启用方案时，才会写入 `%SystemRoot%\System32\drivers\etc\hosts` 并刷新 Windows DNS 缓存。若你主动勾选**授权当前用户免提权写入**，只会通过一次 UAC 放开 `hosts` 单文件的当前用户写入权限，随时可在 **Hosts 设置** 中恢复系统默认权限。

Questions or concerns? [Open an issue](https://github.com/JeffioZ/CandyKit/issues).

有疑问或顾虑？[提交 Issue](https://github.com/JeffioZ/CandyKit/issues)。
