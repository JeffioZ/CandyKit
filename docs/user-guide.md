# User Guide

[简体中文](user-guide.zh-CN.md) · [Documentation Index](README.md) · [Screenshots](screenshots.md)

## Contents

- [Start and Exit](#start-and-exit)
- [Power Management](#power-management)
- [Automatic Tasks](#automatic-tasks)
- [Explorer Context Menu](#explorer-context-menu)
- [Day / Night Themes and Screen HUD](#day--night-themes-and-screen-hud)
- [Self-Update](#self-update)
- [Files and Saves](#files-and-saves)
- [Command Line](#command-line)

---

## Start and Exit

1. Place `CandyKit-x64.exe` (or `CandyKit-x86.exe`) in a writable folder you intend to keep (required for in-place self-updates) and run it.
2. **Left-click** the tray icon to open or hide the main window.
3. **Right-click** the tray icon for quick controls: **Open CandyKit**, **Stay Awake**, one-click **Timed Stay Awake** preset pills (`30m` / `1h` / `2h`), **Idle Monitoring**, **Switch dark/light**, **Settings**, **Check for Updates**, and **Exit** (supports `↑` / `↓` / `←` / `→` / `Enter` / `Space` / `Esc` keyboard navigation).

- **Window & pin**: the main window uses a compact layout (`700 × 540`) with a topbar **Pin** button to keep it on top (remembered across restarts). Clicking **×** hides CandyKit to the tray.
- Only one GUI instance runs per Windows session, even if launched from another copy of the EXE (including legacy IdleTrigger copies).
- Enable **Start at sign-in** in **Settings** if needed. If you later move the EXE, running it from the new location automatically repairs its startup path.
- Startup flags: `--minimized` starts hidden in the tray; `--delay=N` delays initialization by up to 60 seconds.
- **Left navigation rail**: switch directly between **Home**, **Power**, **Theme**, **Tasks**, **Menu**, **HUD**, and **Settings**.

---

## Power Management

- **Stay Awake** prevents automatic system sleep. **Keep screen on** is a separate toggle.
  - Battery restrictions pause the effective state without changing your saved switch.
  - Optional **Pause while the screen is locked** suspends Stay Awake during screen lock and resumes it on unlock.
- **Timed Stay Awake** presets on **Home** (and in the tray right-click menu) keep the PC awake for **30 minutes**, **1 hour**, or **2 hours** (if permanent Stay Awake is currently on, it automatically switches to timed mode so Stay Awake stops when the countdown expires).
  - It expires automatically, clears on restart, and ends early when you click the armed preset again, click **End timer** (`×`), or toggle Stay Awake.
  - The topbar status pill and tray tooltip show the active state and remaining countdown.
- **Idle Monitoring** tracks real Windows keyboard and mouse inactivity and starts a fresh countdown when enabled.
  - Any input, cancellation, or action change cancels an active countdown. Countdowns run for at least 10 seconds and can always be canceled.
  - **Enhanced idle detection** (off by default) handles machines where Windows' idle counter is periodically reset; ordinary input still resets the timer.
- When both Stay Awake and Idle Monitoring are requested, **Stay Awake takes precedence**.

---

## Automatic Tasks

Open the **Tasks** page and click **New Task** to pick from grouped built-in templates:

- Blank task
- Keep awake while a process runs / work-hour wakefulness
- Nightly shutdown / low-battery hibernation
- Sleep in 30 minutes / shutdown in 30 minutes or 1 hour

Templates open in a slide-over right drawer and only take effect after you save.

- **State tasks** temporarily request Stay Awake or Idle Monitoring.
- **Event tasks** trigger built-in Windows actions (lock, sleep, hibernate, shutdown, restart, turn off display, log off) on schedules, process events, lock/unlock, resume from sleep, or battery thresholds, always with a cancellable countdown of at least 10 seconds.
- **Inline Process Picker**: list entries match all instances by executable name; **Browse…** matches an exact path. The picker reads only names, counts, and file descriptions—it never launches files, saves PIDs, or inspects process memory.
- Deleting a task shows a brief **Undo** toast so accidental removals can be reversed with one click.

<details>
<summary>Scheduling, scanning, and edge-case behavior</summary>

- **Delayed templates** store a concrete date and time (rounded up to the next minute) as a one-time task rather than restarting the delay on every launch. New or re-enabled one-time tasks must be in the future.
- **Process scanning** runs roughly every 5 seconds, so very short-lived processes may be missed. Process-start triggers establish a baseline (already-running processes do not fire). Process-exit triggers apply a 5-second grace period; failed scans do not imply all processes exited.
- **Search** in the process picker preserves checked targets, including items hidden by the current filter.
- **Scheduled process conditions** can either skip a blocked occurrence or wait until a deadline (repeated scans never extend the original deadline).
- **Time windows** crossing midnight use their starting weekday; equal start and end times cover the full selected day.
- **Battery rules** fire once when the percentage drops below the threshold and become ready again after charging back above it (`+2%` hysteresis). Renaming a rule or changing its action does not reset that state.
- **Due window & checkpoints**: schedules stay due during the scheduled minute and the following minute (including after startup or resume); older misses are skipped. A scheduled action queues only after its occurrence checkpoint saves successfully; save failures skip that occurrence and show an error without retrying in the same session.
- **Disabling or editing a rule** cancels any outdated pending action. Tasks require CandyKit to be running and are not registered in Windows Task Scheduler.

</details>

---

## Explorer Context Menu

The **Context Menu** page is organized into five tabs: **Manage**, **New Menu**, **Send To**, **Enhanced**, and **Custom**, plus a right-side **Options** drawer opened from the top-right gear button.

### Manage

Scans Windows Explorer context-menu entries in the background as strictly read-only data—covering Win11 Modern items, classic verbs, and shell extensions—without loading third-party COM DLLs or listing CandyKit's own entries:

- Automatically resolves localized display names and crisp app icons (monochrome light/dark glyphs get a contrasting backdrop so they stay legible in both themes).
- Filter by 8 general locations (All scenes / Files / Folders / Folder area / Desktop / All objects / Drives / This PC/Bin), or pick **By extension…** to scan any file type on demand (includes `.pdf`, `.zip`, `.jpg`, `.mp4`, `.txt`, and `.docx` presets; editing a shared `ProgID` or `PerceivedType` shows a scope warning in the detail drawer).
- Narrow results further with source/status chips (All items / 3rd-party / Win11 Modern on Win11 / Disabled / Broken) and keyword search.
- Click any row to open the right detail drawer to change visibility (**Normal** / **Shift+Click** / **Disabled**), customize the display title, open the target file location or jump straight to its registry key, or restore defaults.
- Current-user (HKCU) and shell-extension block changes apply immediately without UAC; system-wide (HKLM) edits queue for a single elevated batch write, with a refresh banner when File Explorer needs to reload. **Restore (N)** appears in the toolbar whenever session changes exist.
- Third-party classic items and shell-extension references also support permanent **Delete** behind a confirmation dialog; built-in Windows items and Win11 Modern items remain protected and can only be disabled non-destructively.

### New Menu

Manages Explorer's **New** submenu (`ShellNew`) in a dedicated tab, scanning registered formats (including nested entries) and resolving localized display names ("Folder" is always kept by Windows):

- Toggle existing formats on or off non-destructively; system-wide (`HKLM`) edits queue for a single elevated batch write and show an Explorer refresh banner afterward.
- Filter by All / System / Third-party / Custom / Disabled, or search by display name and extension.
- Click **Add format** to add custom blank-file or template-file formats under the current user (`HKCU\Software\Classes\<ext>\ShellNew`)—immediate, zero UAC, and removable anytime.
- Click **Restore defaults** to preview and restore Windows defaults (Windows 11 24H2+ omits `.rtf`; earlier builds include it) while disabling third-party items non-destructively (with a **Keep custom formats** option when custom entries exist), and clearing empty shadowing user keys and Explorer's `ShellNew` cache.

### Send To

Manages the current user's `%APPDATA%\Microsoft\Windows\SendTo` folder—all changes take effect immediately with zero UAC:

- Toggle entries on or off non-destructively via the hidden file attribute, search by name or target path, and filter by All / System / Third-party / Custom / Disabled / Broken (shown when `.lnk` targets are missing).
- Click **Add target** to create custom application, script, or folder shortcuts from the right drawer (with quick presets); custom shortcuts can be removed with confirmation.
- Click **Restore defaults** to preview and restore missing or disabled Windows defaults (identified by system target type so localized filenames work across languages, including optional built-ins such as Bluetooth or Fax) while hiding third-party items non-destructively (with a **Keep custom targets** option when custom entries exist).

### Enhanced Rules

Controlled by **Enable CandyKit context menu** under **Options** (independent of Manage, New Menu, and Send To). Provides eleven built-in native enhancements grouped into three cards:

- **Files & Text**:
  - **Copy Path** — 6 formats (full path, `.lnk` target, parent folder, file name, stem, extension); preserves Explorer order with configurable quote & separator options right below.
  - **Copy file content** — auto-detects UTF-8 / UTF-16 / ANSI text (2 MB limit) and blocks binary files.
  - **Compute file hash** — calculates SHA-256 and MD5 checksums, displays them in a dialog, and copies them to the clipboard.
  - **Unblock file** — clears the downloaded-file `Zone.Identifier` security mark on files, or recursively on folders (skips symlinks/junctions; 50,000-file safety cap).
  - **Permanently delete** — bypasses the Recycle Bin after a confirmation prompt.
- **Folders & Terminal**:
  - **Copy folder tree** — copies a Unicode directory tree to the clipboard, with configurable scope (folders & files / folders only), max depth (`2` / `3` / `4` / `6` / unlimited; 5,000-item safety cap), and skip hidden/cache folders (`.git`, `node_modules`, `target`, etc.) right below.
  - **Open Terminal here** — opens Windows Terminal (falls back to PowerShell).
  - **Open Admin Terminal here** — opens an elevated terminal via UAC.
- **System & Permissions**:
  - **Take ownership (Admin)** — grants Administrators full control (works on any Windows display language).
  - **Toggle hidden files** — flips Explorer hidden-file visibility from folder backgrounds.
  - **Register / Unregister DLL, OCX** — elevated `regsvr32` register and unregister commands for `.dll` and `.ocx` files.

By default, everything lives inside one **CandyKit** submenu; turn off **Group in a CandyKit submenu** under **Options** to place entries directly in the top-level context menu.

### Custom Rules

Create rules from the **New Rule** preset menu with a title, target program, scope, extension filter, arguments, icon, working folder, enabled state, and multi-selection mode:

- **Show for one item only** — hides the rule when multiple items are selected.
- **Run once per item** — launches once per item (Explorer normally caps this at 15 items).
- **Run once for all items** — launches the program once with the full selection (requires standalone `%*` in arguments; the target program must accept multiple path arguments).

Use `"%1"` (equivalent to `%L` / `%V`) for one path, or `%*` for all paths with automatic quoting. The editor drawer displays live expanded command preview without running anything.

### Editor Drawer & Menu Options

- Click any rule row to edit it in the right drawer; closing with unsaved changes asks for confirmation. Deleting a rule offers a one-click **Undo** toast.
- Working folder (with native folder browse), icon (with file browse), and hidden-console toggle live under collapsible **Advanced options**.
- **Options** (opened from the top-right gear button) saves immediately and controls **Enable CandyKit context menu**, **Group in a CandyKit submenu**, **Rewrite menu entries** (re-registers paths if the EXE moved or entries are missing), **Restart File Explorer**, and—on Windows 11—the classic context-menu switch (confirming restarts Explorer; turning it off removes the current-user classic-menu override, including one set by another tool; editing `ctx_win11_classic` in the file alone has no effect).

<details>
<summary>Rule validation, limits, and relocation details</summary>

- **Extension filters** accept simple extensions such as `*.txt;*.dll`, `.txt`, or `txt` (empty = all types). Compound extensions (`*.tar.gz`) and other wildcards are rejected. Batch launches check scope, filters, and expanded command-line length before starting; any incompatible item aborts the batch.
- **Empty working folder** defaults to the first selected folder or the parent of the first selected file.
- **Ordering & separators**: Up/Down buttons reorder rules; adding a separator saves immediately. Enabled separators require a submenu and appear only between rules.
- **Limits & safety**: up to 32 rules are registered (oversized external files remain intact; invalid rules stay disabled and preserved). Same-title rules remain distinct.
- **Moving or removing the EXE**: turn off **Enable CandyKit context menu** under **Options** before moving or deleting the EXE. If you move an enabled copy, exit the old instance and launch the new one to repair registered paths.

</details>

---

## Day / Night Themes and Screen HUD

### Theme Scheduling

- Switch between **Schedule** and **Appearance** sub-tabs on the **Day/Night** page; the top sub-toolbar provides one-click **Theme Repair** and **Switch dark/light** actions.
- Supports **Sunrise / Sunset** and **Fixed time** modes with a read-only 24-hour solar timeline showing the current time needle.
- Optional IP location (off by default) queries `ipwho.is`, caching coordinates in memory for 24 hours and retrying failures after 30 minutes. Fallbacks: Windows timezone → UTC offset → built-in default location. Polar day/night falls back to your fixed times.
- **Pauses & overrides**:
  - Fullscreen apps, presentations, and foreground game activity can pause automatic switching.
  - **Battery dark mode** overrides the schedule while on battery.
  - **Manual switch** (`Win+Shift+D` when global hotkeys are enabled, or via the button/tray menu) holds until the next scheduled transition and takes priority over battery dark mode.
  - **Snooze** chips postpone the next scheduled switch by **30 minutes**, **1 hour**, or **To morning** (until the next scheduled switch to light) without canceling manual choices or battery dark mode. Click the armed chip again to clear it.

### Appearance Linkage

- Optional **Appearance** linkage applies a per-side wallpaper and installed cursor scheme with each theme switch. Theme switching is never blocked by an appearance failure (failures are logged).
- **Theme repair** can be run on demand from the Day/Night toolbar; automatic switching also coalesces display/resume events and waits for a stable display configuration.

### Screen HUD (Keyboard & Mouse)

The **Screen HUD** page is split into two sub-tabs — **Keyboard** and **Mouse** — with a topbar **Test on desktop** button tied to the active tab:

- **Keyboard**:
  - **Lock Key Notice**: toggle non-activating desktop pill notices independently for **Caps Lock**, **Num Lock**, and **Scroll Lock**.
  - **Keystroke HUD (off by default)**: listens for keystrokes only while enabled (and unregisters immediately when off), with trigger scope (shortcuts only by default), modifier accent, key symbols, modifier+mouse combos, history stack size, linger duration, automatic silence in password fields and common password managers, and an optional global toggle hotkey (unbound by default).
  - **Appearance & General**: both keyboard notices share 4 card styles (CandyKit Pill / Elevated Keycap / Minimal Flat / Mechanical), 3 animations, 3 sizes, 9-grid screen placement, multi-monitor targeting, and fullscreen hiding; they stack cleanly without overlapping when triggered together, with a live preview at the top of the page.
- **Mouse**:
  - **Find My Mouse (off by default)**: multi-monitor spotlight across all displays that dims the surroundings and softly highlights the area around the cursor (clearly visible even on dark desktops), centered on the cursor body.
  - Trigger via **double-tap Left Ctrl** (cancels automatically if another key is pressed in between or if Ctrl is held longer than 0.5 seconds, avoiding conflicts with shortcuts like `Ctrl+C`) and/or **shake mouse**; choose Small / Medium / Large spotlight size (scales automatically per monitor DPI); dismisses on click, keypress, or after 2.5 seconds; respects fullscreen auto-hide.

<details>
<summary>Snapshot and restore details</summary>

- The first linked wallpaper or cursor change requires a saved snapshot of your original state; if capture or saving fails, that item stays unchanged.
- Saving unrelated settings or editing only the wallpaper library does not reapply appearance. Light/dark wallpaper and cursor changes apply independently for the active side.
- Restore reports wallpaper and cursor outcomes separately; temporarily unavailable files or schemes stay selected until you change them.
- Incomplete monitor or pointer reads are never saved as the original snapshot (mixed picture/solid-color multi-monitor setups are left unchanged if they cannot be captured completely).
- Normal exit waits for any active theme repair or Explorer restart to finish restoring the system (the tray tooltip shows that CandyKit is exiting).

</details>

---

## Self-Update

- When enabled in **Settings**, opening the window checks GitHub Releases quietly in the background (**up-to-date results cache for 12 hours; failed checks retry after 10 minutes**).
- **Check for Updates** in the tray menu and **Settings → About & Updates** runs an explicit check and opens the update confirmation dialog when a newer version is available.
- After confirmation, the update downloads, verifies with SHA-256, installs, and restarts the app. The `update/` staging folder beside the EXE is reclaimed automatically after a successful upgrade (any non-updater files inside are left untouched).

<details>
<summary>Caching and version-safety guarantees</summary>

- Checking again reuses an already verified download and supports offline installation; a newer remote release always takes priority over a cached package.
- Only stable releases newer than the running EXE are offered automatically; leftover packages from before a manual upgrade can never trigger a downgrade.
- Confirmation binds strictly to the version shown in the dialog; if the offer changes before installation starts, you are asked to check again.

</details>

---

## Files and Saves

All user data lives in **`%LOCALAPPDATA%\CandyKit`** (first launch automatically migrates any pre-v3.0 `%LOCALAPPDATA%\IdleTrigger` folder or legacy files beside the EXE). Only the temporary `update/` staging folder stays beside the EXE.

| File | Purpose |
| --- | --- |
| `config.toml` | Settings and rules |
| `state.json` | Runtime task checkpoints and window pin state |
| `app.log`, `app.log.1` | Optional rotating diagnostic logs (only when logging is enabled) |
| `update/` *(beside the EXE)* | Self-update staging, cleaned up automatically after upgrade |

<details>
<summary>Saving, external edits, and recovery files</summary>

- Loading never rewrites `config.toml`. App saves preserve comments, unknown keys, and unchanged rule blocks.
- **External edits**: valid edits reload automatically. Syntax errors, mistyped settings, or malformed rule lists retain the last valid runtime config and menu registrations until you fix and re-save. Individual invalid rules stay disabled and preserved. A mistyped field falls back to its default with a startup notice.
- **Recovery files**: `state.json.corrupt-*` preserves unparseable state files; `panic.txt` records fatal-error details when available. Back up both `config.toml` and `state.json` before restoring a setup.

</details>

---

## Command Line

Run from a terminal (`help` lists all options). Tray-state commands require a running instance and return a nonzero exit code on error. Direct system actions run immediately without an automatic-task countdown.

| Command | Effect |
| --- | --- |
| `help`, `version` | Print usage or version |
| `status` | Show effective runtime status |
| `nosleep on\|off\|toggle\|status` | Control Stay Awake; add `--screen` to also keep the display on; `on --for <n>[m\|h\|s]` arms timed Stay Awake (bare numbers = minutes) |
| `monitor on\|off\|toggle\|status` | Control Idle Monitoring |
| `config:reload` | Reload `config.toml` |
| `autostart enable\|disable\|status` | Manage login startup |
| `lock`, `sleep`, `hibernate`, `shutdown`, `restart`, `logoff` | Run a Windows action immediately |
| `screen off` | Turn off the display |

---

When reporting an issue, include your Windows and CandyKit versions, UI language, display scaling, steps to reproduce, and screenshots. Review logs and config files for private paths before sharing.
