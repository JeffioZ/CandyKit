---
name: CandyKit Desktop Design System
description: Pure-solid Mineral Cobalt design specification for CandyKit v4.x on Windows (cpui 0.5.0 + lightweight Win32 tray & layered HUD)
colors:
  l0-light: "#F4F6F9"
  l1-light: "#FFFFFF"
  l2-light: "#EAEFF5"
  l3-light: "#FFFFFF"
  l0-dark: "#0F1115"
  l1-dark: "#171A20"
  l2-dark: "#20242D"
  l3-dark: "#252A34"
  primary-light: "#2658D6"
  primary-dark: "#6FA0FF"
  primary-container-light: "#E8F0FE"
  primary-container-dark: "#1C2A4A"
  text1-light: "#111622"
  text2-light: "#4E586B"
  text3-light: "#616D82"
  text1-dark: "#EEF1F6"
  text2-dark: "#A4AEBF"
  text3-dark: "#8993A6"
  outline-light: "#DCE2EC"
  outline-dark: "#2D3340"
  divider-light: "#E6EBF2"
  divider-dark: "#252B36"
  success-light: "#137A55"
  success-dark: "#4DD19D"
  warning-light: "#965405"
  warning-dark: "#F0B44C"
  error-light: "#C42B37"
  error-dark: "#F57680"
typography:
  page:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "18px"
    fontWeight: 600
  modal:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "14.5px"
    fontWeight: 600
  card:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "13.5px"
    fontWeight: 600
  body:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "13px"
    fontWeight: 500
  ctrl:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "12px"
    fontWeight: 500
  sub:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "11.5px"
    fontWeight: 400
  meta:
    fontFamily: "Segoe UI, Microsoft YaHei UI, sans-serif"
    fontSize: "11px"
    fontWeight: 500
  mono:
    fontFamily: "Cascadia Mono, Consolas, monospace"
    fontSize: "11.5px"
    fontWeight: 400
rounded:
  sm: "6px"
  ctrl: "8px"
  row: "9px"
  menu: "10px"
  sheet-card: "12px"
  card: "14px"
  pill: "99px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  page-x: "20px"
components:
  l1-card:
    backgroundColor: "{colors.l1-light}"
    rounded: "{rounded.card}"
    padding: "2px"
  sheet-card:
    backgroundColor: "{colors.l1-light}"
    rounded: "{rounded.sheet-card}"
    padding: "11px 13px"
  button-sm:
    rounded: "{rounded.ctrl}"
    height: "28px"
  button-md:
    rounded: "{rounded.ctrl}"
    height: "30px"
  sidebar-item:
    rounded: "{rounded.ctrl}"
    height: "32px"
---

# CandyKit Desktop Design System Specification (`DESIGN.md`)

> **版本基线：** CandyKit v4.x × `cpui 0.5.0` 桌面端设计规范  
> **目标平台：** Windows 10 1607 / Windows Server 2016 及以上（`x86_64-pc-windows-msvc`）  
> **UI 栈：** `cpui 0.5.0`（纯 Rust CPU 渲染 + 内置 `Motion` / `cpui-icons` / `FileDialog`）+ 轻量 Win32 系统托盘与分层浮卡  
> **家族对齐：** 视觉基调、色阶与动效语汇与移动端产品 `CandyTick` 保持一致（Mineral Cobalt + L0–L3 纯实底、无实时模糊）

---

## 1. 设计定位与架构约束

CandyKit 是常驻 Windows 托盘的电源与系统自动化工具，属于 **Operate（工具操作）** 界面：优先保证信息易扫读、控件行为可预期、内存占用低，不追求装饰性动效或复杂材质。

1. **单自包含 EXE，不依赖 WebView 或 GPU 驱动：**
   - 运行时仅依赖 Windows 系统 DLL，不引入 WebView2、后台服务、安装器或 UPX。
   - 不内嵌中文字体，直接复用 `cpui-render` 内置 Windows 系统字体表（`Segoe UI`、`Microsoft YaHei`、`Cascadia Mono` / `Consolas`）；在 CJK 界面按语言设置 `cjk_language`（`zh-cn` / `zh-tw` / `ja` / `ko`），英文界面留空跟随系统区域设置。
2. **混合窗口载体边界：**
   - **唯一主窗口（`ui/mod.rs`）：** 标准尺寸 `900 × 580` 逻辑像素；当主屏逻辑工作区高度低于 `596px` 时自动钳制到 `(work_h - 16).clamp(440, 580)`。由 `cpui::run_in_background` 托管，无系统标题栏（`decorations(false).transparent(false).resizable(false)`）。通过 `DwmSetWindowAttribute(DWMWCP_ROUND)` + `DWMWA_BORDER_COLOR`（Win10 回退 1px `DwmExtendFrameIntoClientArea` + 窗口内 1px `Outline` 描边）提供原生圆角与阴影；冷启动采用 2 帧 `DWMWA_CLOAK` 门控避免深色首帧白闪；置顶状态持久化至 `state.json`，弹出系统 `FileDialog` 时自动临时让出 `HWND_TOPMOST`。
   - **系统托盘与自绘右键菜单（`tray.rs` / `ui/tray_menu.rs`）：** 托盘图标保留纯 Win32 `Shell_NotifyIconW`，随 `SystemUsesLightTheme` 切换资源 ID 3/4；左键单击开关主窗（双击防抖避免连触关闭）；右键弹出独立无边框非透明 `cpui` 窗口（`Window::named("candykit_tray_menu")`），固定宽度中文 `188px` / 英文 `208px`，基础高度 `299px`（Win10 含 1px 外框为 `301px`），每展示一项可选内联入口（存在自定义 Hosts 方案时的 Hosts 入口，或已开启时的 AI 额度入口）高度增加 `30px`，并支持在原位切换至 Hosts 快捷开关子视图与 AI 额度子视图；预同步 `L3` 类背景刷，关闭前先 `SW_HIDE` 再销毁。菜单内嵌常驻「限时保持唤醒」三档快捷胶囊（`30m / 1h / 2h`）及生效倒计时 / `×` 取消按钮，支持 `↑/↓/←/→/Enter/Space/Esc` 与鼠标共享单一焦点索引。
   - **两级托盘闲置资源回收：**
     1. **一级即时回收（0–2s）：** 托盘菜单关闭后立即 `close_window` 销毁窗口与视图；主窗隐藏至托盘后停止绘制，2s 后由 `cpui` 释放 `softbuffer` 帧缓冲，同时进入 30s 热启动宽限期。
     2. **二级深度回收（隐藏 30s 后）：** 若无托盘菜单打开且无未保存抽屉草稿，销毁 `Window::MAIN` 释放 `winit::Window`、`AccessKit`、`Touchpad`、`FrameClock` 与共享 `FontSystem`/字形图集，清理临时缓存，并调用 `SetProcessWorkingSetSize(..., usize::MAX, usize::MAX)` 回收空闲工作集；无主窗时右键菜单关闭后立即触发工作集回收。
   - **桌面非激活浮层（`popups/` / `key_hud.rs` / `find_mouse.rs` / `ui/countdown.rs`）：**
     - 锁定键胶囊 HUD 与按键提示（Keystroke HUD）共用 Win32 `UpdateLayeredWindow` 分层浮卡载体：前者由主线程 50ms `GetKeyState` 轮询驱动（仅开启时运行），固定最小高度 `38px`、停留不透明度 `236/255`（约 92.5%）；后者仅在开启时注册 `WM_INPUT` 原始键盘输入并遵循密码框静默规则，内置 4 套浮卡样式（CandyKit 胶囊 / 立体键帽 / 极简平面 / 机械键帽）与 3 种进出动效（上浮淡入 / 缩放弹出 / 仅淡入），与锁定键浮卡共享安全区避让（纵向 `8px` 间距）及「屏幕提示 → 键盘提示」页 1:1 预览。
     - 查找鼠标（Find My Mouse）使用覆盖全虚拟桌面的非激活顶层分层窗（`CandyKitFindMouse`），由独立 `DwmFlush` VSync 线程驱动，结合 `UpdateLayeredWindowIndirect` 脏矩形上传、扫描线区间填充与 DWM `SourceConstantAlpha` 硬件淡入淡出，闲置时零内存常驻；唤起时通过 `SetWindowPos(HWND_TOPMOST, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)` 置于其他顶层窗口之上。视觉上采用 50% 中性炭灰遮罩、内圈微光（深色 14% / 浅色 5%）与 `±2px` `C²` 五次平滑边缘，圆心对齐光标 hotspot 像素中心，支持 `84 / 116 / 156 px` 三档半径、跨屏 DPI 阻尼平滑与独立全屏暂停，并遵循系统减弱动画（零缩放直显/直隐）与高对比度（`2px` 抗锯齿系统高亮描边）。
     - 空闲预警与自动任务动作倒计时统一使用 `cpui` 非激活圆角窗口（`ui/countdown.rs`，`412 × 164px`，随系统文字缩放动态增高，`WS_EX_NOACTIVATE`），不抢占当前前台应用焦点。
3. **`cpui` 优先原则：**
   - 凡 `cpui` 原生提供的控件（`Switch`、`Checkbox`、`Select`、`Segmented`、`TextInput`、`Textarea`、`DatePicker`、`TimeInput`、`DropdownMenu`、`Collapsible`、`List`、`Sidebar`、`Separator`、`Sheet`、`Dialog`、`AlertDialog`、`Alert`、`Badge`、`Progress`、`Empty`、`Toast`、`Tooltip`、`FileDialog`），均直接使用原生组件并映射 CandyKit 主题 Token。`ui.canvas` 仅用于无原生替代的 V3-B 矢量 Logo、AI 额度来源单色矢量图标与 24 小时太阳时间轴。

---

## 2. 配色体系：Mineral Cobalt（L0–L3 纯实底）

全应用禁用实时背景模糊与液态玻璃，以四级中性实底表面、1px 细描边与克制主色（单屏彩色占比 ≤ 10%）建立视觉层级。完整 Token 定义见 `apps/candykit/src/ui/tokens.rs`。

### 2.1 核心色板

| 类别 | Token | 浅色模式 (Light) | 深色模式 (Dark) | 用途 |
|---|---|---|---|---|
| **表面阶梯** | `L0` | `#F4F6F9` | `#0F1115` | 主窗画布、自定义顶栏、左侧 `176px` 分组侧栏、右侧抽屉外画布、快捷键预览盒底 |
| | `L1` | `#FFFFFF` | `#171A20` | 分组卡片、首页 Bento 卡、抽屉内分组卡 |
| | `L2` | `#EAEFF5` | `#20242D` | 开关底槽、未选中胶囊底、导轨悬停底、命令/规则预览盒 |
| | `L3` | `#FFFFFF` | `#252A34` | 浮层菜单、托盘右键菜单、确认/更新弹窗、Toast、桌面浮卡 |
| **交互面与行态** | `Theme::surface` | `#FFFFFF` | `#1D212A` | 控件静息表面（深色下严格保持 `surface < muted < secondary` 的递进亮度） |
| | `Theme::muted` | `#EAEFF5` | `#282E3B` | `Outline` / `Ghost` / `Select` 控件悬停填充 |
| | `Theme::secondary` | `#E2E8F2` | `#2E3646` | 卡片与弹窗内默认次级按钮底色 |
| | `RowHover` / `RowActive` | `#EAF0F8` / `#DCE6F4` | `#222731` / `#282E3A` | `L1` 卡片内可点击行的悬停 / 按下底色 |
| | `MenuHover` / `MenuActive` | `#EAEFF5` / `#DCE4F0` | `#313847` / `#3B4354` | `L3` 托盘右键菜单行的悬停 / 按下底色 |
| | `Segmented` 轨道 / 滑块 | `#E2E8F1` / `#FFFFFF` | `#1B1F28` / `#30384A` | 分段控制器凹槽与选中滑块（在 `L0` 与 `L1` 上均可清晰辨认） |
| | `Tooltip` 底 / 字 | `#2E3646` / `#F4F6FA` | `#3B4457` / `#F4F6FA` | `cpui` 原生无边框文字提示浮层 |
| **品牌主色** | `Primary` | `#2658D6` | `#6FA0FF` | 主按钮、开关激活态、太阳时间轴指针 |
| | `PrimaryHover` / `Active` | `#13338F` / `#0E2770` | `#9EBEFF` / `#5280F5` | 主按钮悬停 / 按下态 |
| | `OnPrimary` | `#FFFFFF` | `#0B152E` | 主色前景文字与图标 |
| | `PrimaryVariant` | `#1E4EC7` | `#87AAFF` | 幽灵强调按钮、文本链接、倒计时辅助强调文字 |
| | `PrimaryContainer` | `#E8F0FE` | `#1C2A4A` | 导轨选中指示底、选中胶囊底、状态徽章底 |
| | `OnPrimaryContainer` | `#193E9E` | `#C7DAFF` | `PrimaryContainer` 前景文字与图标 |
| **文字对比** | `Text1` | `#111622` | `#EEF1F6` | 页面标题、行标题、正文（对比度 ≥ 13:1） |
| | `Text2` | `#4E586B` | `#A4AEBF` | 副文案、表单标签、未选中导轨/页签（≥ 6.5:1） |
| | `Text3` | `#616D82` | `#8993A6` | 分组小标题、占位符、刻度标签、次级图标（≥ 4.5:1） |
| **描边与遮罩** | `Outline` | `#DCE2EC` | `#2D3340` | 卡片、输入框、按钮、弹窗 `1px` 描边及 Win11 窗口外框 |
| | `OutlineHover` | `#B2BFD4` | `#424B5F` | 交互控件悬停描边 |
| | `Divider` | `#E6EBF2` | `#252B36` | 卡片行分割线、导轨竖线、抽屉顶/底分割线（深色 `L3` 托盘菜单内抬升至 `#3E4657`） |
| | `WindowDim` | `rgba(11,15,25,0.28)` | `rgba(5,7,11,0.56)` | 右侧抽屉与模态弹窗背景遮罩 |
| | `Ring` / `Selection` | `Primary @ 34%` / `24%` | `Primary @ 42%` / `36%` | 键盘焦点环 / 输入框文本选区底色 |
| **语义色** | `Success` / `Bg` | `#137A55` / `#E5F5EE` | `#4DD19D` / `#172B26` | 启用态标签、成功 Toast、在线电源指示点 |
| | `Warning` / `Bg` | `#965405` / `#FDF3E3` | `#F0B44C` / `#2D2518` | 互斥自动停用提醒、可逆动作倒计时（锁屏/睡眠/休眠/熄屏）、测试版标签、配置冲突提示 |
| | `Error` / `Bg` | `#C42B37` / `#FCEBEC` | `#F57680` / `#4A252F` | 危险确认按钮、破坏性倒计时（深色胶囊字 `#FFB5BB`）、校验错误、关闭/删除按钮悬停；深色托盘菜单「退出」悬停统一复用 `MenuHover` `#313847` 配 `#FF949D` 亮红字 |
| **太阳时间轴** | `Night / Dawn / Day` | `#D8E0EE` / `#EBDCC9` / `#F8E2B4` | `#252C3B` / `#6A5A4D` / `#B59150` | 24 小时只读昼夜进度轨渐变色 |
| **锁定键浮卡** | `Rim` / `DotOn` | `#DCE2EC` / `#137A55` | `#363E4F` / `#5CE0AA` | 桌面胶囊外描边与开启指示点 |
| | `BadgeOn` 底 / 字 | `#DCF2E8` / `#117350` | `#244A40` / `#62E3AE` | 锁定键「已开启 / ON」状态胶囊 |
| | `BadgeOff` 底 / 字 | `#EAEFF5` / `#4E586B` | `#2F3644` / `#B2BCCB` | 锁定键「已关闭 / OFF」状态胶囊 |

### 2.2 阴影与 Windows 高对比度模式

- **克制阴影：** 浅色 `L1` 卡片带极轻接触影（`shadow_card = rgba(11,15,25,0.045)`，半径 `4px`、下偏 `1px`），深色 `L1` 卡片零阴影、仅靠亮度阶梯与 `1px Outline` 区分层级；`L3` 浮层阴影为 `rgba(11,15,25,0.16)`（浅）/ `rgba(0,0,0,0.45)`（深）。右侧 `Sheet` 外壳显式清零阴影以规避圆角溢出伪影，进入抽屉内容区后通过 `sheet_inner_theme` 恢复 `shadow_l3`。
- **禁用态防双重变暗：** `Theme::disabled_opacity` 为 `0.44`（高对比度 `0.55`）。`setting_row` 禁用时仅对左侧静态文本列施加 `0.54` 透明度，右侧控件单独交由 `cpui` 原生 `.disabled(true)` 处理，避免父子叠加导致 `0.44 × 0.44 ≈ 19%` 过暗。
- **高对比度兜底（`theme/contrast.rs`）：** 检测到 `SPI_GETHIGHCONTRAST` 时自动切换至系统四色对（`COLOR_WINDOW` / `COLOR_WINDOWTEXT` / `COLOR_HIGHLIGHT` / `COLOR_HIGHLIGHTTEXT`），清零所有阴影并将边框抬升至 `1.5px`（锁定键浮卡）或 `1px` 高亮描边。

---

## 3. 排版、布局与同心圆角

### 3.1 7 档字号阶梯与防抖规则

| Token | 字号 / 字重 | 用途 |
|---|---|---|
| `FS_PAGE` | `18px / 600` | 11 个一级页面主标题（状态概览、电源管理、自动任务、昼夜主题、屏幕提示、启动管理、右键菜单、AI 额度、项目更新、Hosts 管理、应用设置） |
| `FS_MODAL` | `14.5px / 600` | 更新弹窗、右侧抽屉（任务/规则/开源许可）、倒计时预警卡标题 |
| `FS_CARD` | `13.5px / 600` | 首页 Bento 卡片标题、昼夜时间轴主标题、锁定键浮卡键名 |
| `FS_BODY` | `13px / 500` | 设置行主标题、任务/规则列表标题 |
| `FS_CTRL` | `12px / 400–600` | 按钮、输入框、下拉框、折叠条、Toast 正文；分组小标题 `section_label` 使用 `600` |
| `FS_SUB` | `11.5px / 400–500` | 设置行副文案、表单字段标签、页签与状态胶囊 |
| `FS_META` | `11px / 400–500` | 左导轨标签、状态角标、抽屉分组标题（`600`）、页脚版本信息 |
| Micro | `10.5px / 400–600` | 太阳时间轴刻度与当前时间胶囊、全局快捷键键帽（等宽） |

- **防抖与等宽数字：** 所有动态倒计时、电量百分比、时间刻度与版本号均启用 `tabular_nums(true)`；页签、胶囊、左导轨在默认/悬停/选中态保持恒定 `500` 字重，避免切换状态时文字宽窄跳动。
- **防孤字折行与长路径保护：** 提示条、`Alert` 与设置行副文案在目标容器净宽下须精炼为单行或均衡多行，严禁末尾仅掉出 1–3 个字单独成行（孤字/寡字折行）；等宽注册表路径、命令行或无空格长字符串统一交由 `render_mono_path_box` 以单个 `.w_fill().selectable()` 文本节点交由 `cpui` 原生软折行渲染（不往原始文本中硬插 `\n`，保证跨行拖选与复制结果干净无多余换行，且不在无固定高度 `column` 上叠加 `.overflow_hidden()`），严禁冲出容器圆角边界。

### 3.2 布局网格与控件尺寸

- **主窗口骨架：** 左侧全高 `176px` 分组侧栏（顶部 `48px` 可拖拽品牌行，含 `24×24` 品牌徽标 + 应用名与版本号；导航区直接使用 `cpui` 原生 `sidebar_label` + `sidebar_item`，自带键盘焦点环与 AccessKit `Link` / `AriaCurrent::Page` 语义；存在待提权系统更改时通过原生 `.badge(count)` 提示；底部「应用设置」+ 原生 `separator`）+ `1px` 竖分割线 + 右侧主列（净宽 `683px`）。
- **右侧主列：** `48px` 可拖拽融合顶栏（左 `20px` / 右 `10px`，与左侧品牌行水平中轴齐平）+ 可选吸顶子工具栏（`px 20 / pt 2 / pb 8`）+ 滚动浮现 `1px` 分割线（滚动超过 `2px` 时 `120ms` 淡入）+ 滚动内容区（`px 20 / pt 2 / pb 16`）。顶栏左侧放 `18px` 页面主标题及上下文胶囊（首页带电池设备展示供电胶囊，电源管理页异常暂停态展示警告胶囊，AI 额度页展示低额度/未开启胶囊，项目更新页展示「N 个可更新」`topbar_pill`），右侧只放更新胶囊、置顶图钉与隐藏到托盘按钮（业务操作按钮一律不进 48px 窗口顶栏）；子工具栏的次级图标动作统一采用 `28 × 28` 纯图标轮廓钮（悬停 Tooltip），页面内设置统一命名为「功能设置」，「刷新」锚定最右侧。
- **分组与卡片节奏：** `section_label` 上距 `14px`（首组 `2px`）、下距 `6px`、左缩进 `2px`，保持上宽下紧的归属感；`L1` 卡片内边距 `2px`，标准 `setting_row` 内边距 `px 12 / py 10`，可点击行内缩 `3px` 留出悬停圆角呼吸边。
- **右侧抽屉（`Sheet`）：** 全部 `404px` 抽屉统一经由共享封装 `right_drawer`（`ui/widgets/cards.rs`，收口 `sheet_canvas_theme`、`Side::Right`、`sheet_inner_theme` 与 `column().fill()`）构建，使用 `L0` 外画布衬托内部 `L1` `sheet_card`（内边距 `11px 13px`、项距 `10px`），滚动区右侧预留 `10px` 避免卡片贴靠滚动条；校验错误 `Alert` 固定停靠在底栏上方，确保滚动时仍可见。
- **控件高度与两档宽度收敛：** `control_height_sm = 28px`（页面与弹窗操作按钮、输入框、下拉框主力高度）、`control_height = 30px`、`control_height_lg = 36px`、`row_height = 28px`。固定宽表单控件统一收敛为两档（定义于 `ui/tokens.rs`）：`W_CTRL_SM = 120px`（`int_input` 及标准单选下拉框，保证同卡片相邻控件左边缘像素级对齐）与 `W_CTRL_LG = 180px`（用于壁纸/光标长文件名与方案名，以及屏幕提示的样式、动效、多屏与触发方式等较长选项选择器）。
- **数字输入复合控件（`int_input`）：** `56px` 数字输入框 + `4px` + `28px (−)` + `4px` + `28px (+)` = `120px`（`W_CTRL_SM`），输入时即时过滤非数字，失焦自动钳制到 `[min, max]`，支持键盘 `↑ / ↓` 步进。
- **主窗快捷键与撤销栈：** 无抽屉/弹窗打开时支持 `Ctrl+1..9` / `Ctrl+0` 按侧栏顺序切页（`Ctrl+8` AI 额度、`Ctrl+9` 项目更新、`Ctrl+0` Hosts 管理）、`Ctrl+,` 打开应用设置；`Ctrl+Z` 在 6 秒内撤销最近一条可撤销删除（Hosts 本地文本编辑器聚焦时主动让出，不劫持编辑撤销），点击通知栏「撤销」按钮有效期为 10 秒，撤销栈最多保留 8 条。长标题与路径摘要统一使用共享 `truncated_text`（单行 `.truncate()` 并在显示宽度达到阈值时自动附带悬停 Tooltip）。
- **系统工具列表统一规范（启动管理 / 右键菜单 / 项目更新）：** 行图标一律用 `AppIconStyle` `28 × 28` 槽位；单行状态胶囊 ≤ 3 个，次要属性（如启动类型）并入副文案；「系统 / 微软」归属用 `Neutral`，仅受保护与待应用项用 `Warning`；搜索/筛选 0 命中空态必须提供「清除筛选」（含隐藏微软项开关）；虚拟列表（启动管理 3 页签、右键菜单管理 / 新建 / 发送到、自动任务进程选择器）统一复用 `l1_virtual_list`（单层滚动，每条槽位严格锁定固定 `ROW_H`，行分割线内嵌于槽位列内避免累计高度漂移；内容超出时 `l1_card_fill` + `List::h_fill()` 填满剩余高度，不足一屏时按实测视口收缩紧包内容）；项目更新的「全部」视图按 **已置顶 / 可更新 / 需处理 / 已最新（含仅关注或待检查时显示「暂无更新」）** 分组显示（每组独立 `l1_card`），名称按界面语言区域自然排序，批量检查期间冻结顺序防止跳行。
- **AI 额度卡片与详情规范：** 供应商卡片采用 `quota_progress_bar` 展示 1–2 栏滚动窗口进度条，剩余比例 ≤ 20% 切换警告色；当 `5h`/`7d` 窗口消耗速率超出可持续节奏 35% 以上且预计在重置前用尽时，右侧以 `FS_META` 警告色显示预计耗尽倒计时（Pace 提示）；多模型分组额度收口在 `404px` 详情抽屉内展示。开启 AI 额度且存在紧迫/低额条目时，首页「更多工具」2×2 卡片下方自动展示一张紧急额度概览卡。
- **项目更新抽屉交互规范：** 「添加项目」与「扫描本机」收口在同一 `404px` 右侧抽屉内（顶部单层切 `扫描本机 / 手动添加`，扫描区按 Skill 与插件 / npm 全局包 / 已安装软件三组平铺，不在抽屉上叠加居中弹窗）；「项目详情」优先展示顶部摘要与主更新/下载操作（有更新时主色突出、已最新时降级），下方展示更新说明、最近提交或套件清单，本地路径与 Skill 指纹折叠沉底；「功能设置」拆分为 `常规与提醒` 与 `GitHub 网络与加速` 两档，加速节点列表默认折叠且测速按钮常驻外层；主窗口重新获得焦点时自动静默重读本地版本清单。
- **图钉切换钮（`pin_toggle_icon_btn`）：** 主窗顶栏与项目详情抽屉共用；未置顶 `Ghost + Pin`，已置顶 `Secondary` 钴蓝淡底 + `PinOff`。

### 3.3 7 档同心圆角（外圆角 = 内圆角 + 内边距）

| Token | 数值 | 适用元素 |
|---|---|---|
| 窗口外圆角 | `8px` | Win11 原生 `DWMWCP_ROUND`（同步 `DWMWA_BORDER_COLOR`） |
| `R_CARD` | `14px` | `L1` 分组卡片、首页 Bento 卡片、锁定键预览舞台 |
| `R_SHEET_CARD` | `12px` | 抽屉内 `sheet_card`、命令/规则预览盒、Toast 卡片 |
| `R_MENU` | `10px` | 浮层菜单、左导轨导航项与滑块指示器、更新弹窗说明盒 |
| `R_ROW` | `9px` | `L1` 卡片内可点击行（`14 - 2 - 3 = 9px`）、倒计时图标底、抽屉内行内警告条 |
| `R_CTRL` | `8px` | 按钮、输入框、下拉触发器、分段器轨道、图标徽章、快捷键预览盒 |
| `R_SM` | `6px` | 小图标按钮、同心子项、托盘菜单行与限时胶囊（快捷键键帽与托盘取消钮为 `5px`） |
| Pill | `99px` | 开关、胶囊芯片、状态标签、顶栏更新胶囊、锁定键浮卡、进度轨 |

---

## 4. 核心组件与按钮层级规范

- **按钮表面分工：**
  - `Primary`（实心 `Primary`）：每页/每弹窗仅一个主行动（立即切换深浅色、新建任务、添加规则、保存、立即更新）。
  - `Outline`（`L0` 上带描边实底）：用于 `L0` 顶栏工具条与抽屉底栏次级操作（修复主题、添加分隔线、重新写入菜单项、抽屉取消、数字步进钮、文件夹浏览钮）；纯图标工具钮使用 `.icon_only()` 固定 `28 × 28` 方形轮廓（如右键菜单管理器的刷新钮），多按钮工具栏中「刷新」锚定最右侧，条件按钮（如「还原 (N)」）从左侧平滑展开。
  - `Secondary`（无边框柔和实底）：用于 `L1` 卡片与 `L3` 弹窗内部的次级操作（打开目录、重置设置、检查更新、恢复默认、稍后再说）。
  - `Ghost`（静息透明）：用于顶栏置顶图钉、关闭按钮、列表行编辑/复制/上下移/删除图标钮（危险项仅悬停淡入柔红 `error_bg`），以及 `ghost_accent_btn`（`PrimaryVariant` 文字的链接式轻操作，如「查看发布说明」「工作日」「每天」「清除已选」「打开文件位置」「定位注册表」）。
- **右键菜单图标槽位规则：** 通过 `PrivateExtractIconsW`（64px）+ `GetIconInfo`/`GetDIBits` 无损提取带 Alpha 图标；列表行固定 `28 × 28` 外槽位（`AppIconStyle`），普通彩色图标在内按 `26 × 26`（抽屉头 `34 × 34`）无框直出；基于色度与亮度判定为单色白/黑剪影的图标自动衬高对比度圆角底板（浅色 `#232B3A` / 深色 `#E6ECF5`）；未命中图标时使用带 `1px Outline` 描边的 `L1/L2` 兜底槽位，避免在列表行悬停态融底。
- **状态胶囊（`pill_tag`）：** 基于原生 `cpui::Badge`，其中 `Neutral` 使用透明墨色叠加（浅色 `Text1 @ 7.5%` / 深色 `10%`），确保父行悬停或按下时胶囊边界依然清晰。
- **开关胶囊（`chip_button`）：** 采用原生 `Button::small()` 驱动（激活态 `PrimaryContainer / OnPrimaryContainer`，未激活态 `L2 / Text2`），确保激活态仍具备完整的悬停与按下反馈。
- **拆分行（Split Row）与工具入口卡：** 首页「快捷开关」（空闲监测 / 自动任务 / 右键菜单）与任务/规则/Hosts 列表统一采用「左侧圆角可点击导航/编辑区（`R_ROW`）+ `1px × 18px` 竖分割线 + 右侧独立 `Switch`」，避免误触开关（自动任务为空时右侧开关保持原位并设为原生禁用态）；首页下方纯导航入口（屏幕提示 / 启动管理 / 项目更新 / Hosts 管理）归入「更多工具」2×2 同级 `L1` 卡片，避免有/无开关混排。
- **分组下拉（`menu_select`）：** 当下拉列表需要分组分隔线或底部动作项（如壁纸「浏览图片… / 移除当前壁纸」、光标「安装 .inf…」）时，以统一触发器样式挂载原生 `DropdownMenu`；其余纯平铺单选一律使用原生 `cpui::Select`（`select_index`）。
- **顶栏上下文胶囊与空态引导：** 融合顶栏左侧不展示全局运行态胶囊，仅在对应页面紧跟标题展示上下文胶囊（首页带电池设备展示供电状态胶囊，点击直达电源管理页；电源管理页异常暂停态展示警告胶囊；AI 额度页展示低额度/未开启胶囊；项目更新页展示「N 个可更新」胶囊）；顶栏右侧保留新版本/下载中更新胶囊；自动任务与右键菜单在总开关开启且列表为空时，于空态说明下方提供 2 个高频模板 `Secondary` 快捷入口。

---

## 5. 品牌标识（V3-B · 方圆缺口框）与图标资产

承接 CandyTick V3-B 海蓝宝石釉底 / 炭墨夜底与霜白几何语言，采用 **方圆缺口框 + 居中冰玻方核 + 右上冰蓝触点**：
- `docs/images/logo-light.svg` / `docs/images/logo-dark.svg`：浅色为海蓝宝石斜向渐变底（`#4585FF → #295EE0 → #1C44BA`），深色为炭墨夜渐变底（`#222836 → #151922 → #0D1017`，外圈 10% 白色细描边）；前景统一使用霜白缺口框（`#FFFFFF → #DCEBFF`）、冰玻居中方核（`#FFFFFF → #E4F3FF → #9BC9FF`）、冰蓝触点（`#F7FCFF → #C9E9FF → #85C5FA`）与 S1 下向浮影。
- `build/windows/icons/app.ico`（资源 ID 1）：9 帧（`16, 20, 24, 32, 40, 48, 64, 128, 256`），浅色海蓝宝石釉底；`≤24px` 光学加粗并去影以保证小尺寸锐度，`≥32px` 保留 S1 浮影。
- `build/windows/icons/app-dark.ico`（资源 ID 5）：8 帧（`16, 20, 24, 32, 40, 48, 64, 128`），炭墨夜底，与 ID 1 随 `SystemUsesLightTheme` 与窗口 DPI 通过 `WM_SETICON` 热切换。
- `build/windows/icons/tray-dark.ico`（ID 3，浅色任务栏 `#111622`）与 `tray-light.ico`（ID 4，深色任务栏 `#EEF1F6`）：各 8 帧（`16, 20, 24, 28, 32, 40, 48, 64`，覆盖 100%–300% 含 175% 缩放），透明底单色剪影，`16×16` 按 `1+2+3+4+3+2+1=16px` 整像素落格。
- 应用内矢量直绘（`widgets/graphics.rs::draw_brand_logo`）：用于左导轨顶部（`24×24`）、开源许可抽屉品牌卡（`30×30`）与设置页底部版权行（`16×16`），随 `theme_t` 实时插值过渡。

---

## 6. 动效、反馈与双态更新弹窗

### 6.1 无回弹 `Decelerate` 动效体系

全应用统一使用无回弹减速曲线 `cubic-bezier(0.0, 0.0, 0.2, 1.0)`；当 Windows「减弱动画」（`SPI_GETCLIENTAREAANIMATION == 0`）开启时，所有 `cpui` 与自定义过渡时长自动归零：

| 场景 | 时长 | 说明 |
|---|---|---|
| 基础悬停 / 开关 / 页头分割线 | `120ms` | `Theme::motion = 0.12s` |
| 禁用文本渐暗 / 图标点亮 / 列表切换 | `140–150ms` | 首页状态条、抽屉子视图切换、行禁用态 |
| 左导轨滑块 / 暂停提示条展开 | `165ms` / `160ms`（收起 `120ms`） | 暂停条采用后半段内容淡入避免文字裁切闪烁 |
| 主窗深浅色切换 | `170ms` | `CandyPalette::lerp` 全色板逐分量同步插值 |
| 抽屉 / 弹窗 / 分段器 / 折叠面板 | `200ms` | `cpui` 内置 `motion × 5/3` |
| 太阳时间轴与微进度条指针 | `320ms` | 日出/日落与当前时刻平滑滑移 |
| 锁定键 / 按键浮卡 | 锁定键进 `120ms`（上浮 `6px`）/ 停 `1450ms` / 出 `150ms`；按键浮卡可配置停留 `0.8–4.0s` 与 3 种进出动效 | Win32 `UpdateLayeredWindow` 分层动画，双浮卡纵向 `8px` 自动避让 |
| 查找鼠标聚光灯 | 进 `240ms`（`3.4× → 1.0×` 四次缓出）/ 停 `2.5s` / 出 `160ms`（`1.0× → 1.35×` 三次缓出）；减弱动画下零缩放直显/直隐 | 独立 `DwmFlush` VSync 线程 + `UpdateLayeredWindowIndirect` 脏矩形 + 硬件 `SourceConstantAlpha`，支持中断平滑接续与跨屏 DPI 阻尼，闲置零内存 |
| 倒计时进度条 | 30fps（`33ms` 步进，减弱动画降为 1Hz） | 关闭内建插值，直接由剩余毫秒驱动 |
| 托盘右键菜单 | `0ms` | 匹配原生系统菜单的零拖影焦点切换 |

### 6.2 克制语义 Toast

- 位置固定为 `ToastPosition::BottomRight` + `set_toast_insets(left: 176, top: 48)`，采用 `cpui` 原生固定宽度（`272px`）卡片式 Toast（支持叠放与悬停展开）。
- 仅在四类事件触发：互斥自动停用提醒（`Warning`，`2.6s`）、可撤销删除（`Info` +「撤销」按钮，停留 `4.5s`，支持 `Ctrl+Z` 6 秒内撤销，栈深上限 8）、异步任务结果（定位/更新/修复/恢复，`2.6s`）与校验/保存错误（`Error`，`2.6s`）。
- 普通开关、下拉选择、限时胶囊与添加分隔线不弹 Toast。

### 6.3 正式版 / 测试版统一骨架更新弹窗

- 共享 4 段骨架：标题 + 版本徽章 → 副文案 → 说明与下载进度卡（`R_MENU`、`L0` 浅 / `L1` 深）→ 底栏（左侧「查看发布说明」幽灵链接 + 右侧「稍后再说 / 后台下载」与主按钮）。
- 仅保留 3 处差异：正式版主色蓝 / 测试版琥珀徽章、测试版稳定性提示文案、主按钮文案。关闭测试版弹窗后不在顶栏显示常驻更新胶囊。

---

## 7. 设计红线与禁忌（Do's & Don'ts）

### Do
- **Do** 在新增控件或页面时直接复用 `ui/tokens.rs` 与 `ui/widgets/` 的原生封装，保证深浅色、高对比度与中英文长度一致。
- **Do** 严格遵守 `L0` 上用 `.outline()`、`L1`/`L3` 内用 `Secondary` 的次级按钮表面分工。
- **Do** 对编辑抽屉的未保存草稿提供关闭/切页拦截确认（`ConfirmModal::Discard*Drawer`），防止误丢配置。
- **Do** 在所有计时器、电量、版本号和时刻文本上启用 `tabular_nums(true)`。

### Don't
- **Don't** 重新引入已移除的「锁屏 / 关闭显示器 / 睡眠」首页快捷按钮。
- **Don't** 在 `setting_row` 等禁用行上同时对父容器和子控件设置禁用透明度（会导致双重变暗）。
- **Don't** 在页签、胶囊或导轨的默认/悬停/选中态之间切换字重（须恒定 `500` 防抖）。
- **Don't** 把 `Tooltip` 绑在左侧静态文字上（应直接绑在右侧交互控件上，避免键盘聚焦错位或重复提示）。
- **Don't** 在普通即时生效的开关或下拉选择后弹出 Toast。
- **Don't** 在 `Alert`、提示条或副标题中留下仅 1–3 个字的孤字尾行，也不要把无空格长路径直接裸放进无裁剪的等宽盒中。
