# CLAUDE.md

> **Keep this file up-to-date** as the project evolves — architecture, dependencies, conventions, and build instructions should always reflect the current state.

## Project

keykoff — A Windows quick-launcher that lives in the system tray. Global hotkey (default ALT-F10, configurable) opens a typeahead input overlay to launch programs via user-defined string-to-command mappings.

## Build & Run

```bash
cargo build          # debug build
cargo build --release
cargo run            # runs debug build (console visible)
cargo test           # unit tests
cargo test would_cycle   # run tests matching a name substring
```

Release builds hide the console window via `#![windows_subsystem = "windows"]`. That also discards `eprintln!` and panic messages, so diagnostics go through `logfile::log()` to `%APPDATA%/keykoff/keykoff.log` (a panic hook writes there too), and anything the user must see goes into `KeykoffApp::notice` (settings window) or `dialog_error` (dialogs).

`cargo build --release` fails with "Access is denied" on `target\release\keykoff.exe` while that exe is running (e.g. via autostart) — quit it from the tray first, or use `cargo check --release`.

Unit tests live next to the code they cover:

- `src/config.rs` — serialization back-compat (`kind` field, whole legacy documents, missing optional fields), `normalize()`, load/save against a temp dir (BOM, atomic save, non-clobbering backups), cascade rename/delete, cycle detection, group flattening
- `src/launcher.rs` — PE subsystem parsing on synthetic images, bare-name and path resolution, `.bat`/`.cmd`, parameter splitting
- `src/hotkey.rs` — key mapping, never-a-bare-key, `describe()`
- `src/focus.rs` — `INPUT` struct layout
- `src/ui/config_list.rs` — autostart path helpers

egui rendering and the Win32 calls themselves are untested — verify by running the app. `load_config_from` / `save_config_to` take a path so tests never touch the real `%APPDATA%` config.

## Release process

1. Bump `version` in `Cargo.toml`, update `CHANGELOG.md` (see Changelog section), commit.
2. Tag `vX.Y.Z` and push the tag — `.github/workflows/release.yml` builds `keykoff.exe` on `windows-latest` and creates a GitHub release with auto-generated notes.

## Tech Stack

| Crate | Version | Purpose |
|-------|---------|---------|
| eframe / egui | 0.30 | GUI framework |
| tray-icon | 0.19 | System tray icon + context menu |
| global-hotkey | 0.6 | Configurable hotkey registration |
| serde / serde_json | 1 | Config serialization |
| dirs | 6 | `%APPDATA%` path resolution |
| raw-window-handle | 0.6 | HWND access for Win32 foreground forcing |
| rfd | 0.15 | Native file/folder picker dialogs |
| winreg | 0.55 | Windows registry access (autostart) |
| winresource | 0.1 | (build dep) embeds VERSIONINFO + icon into the exe |

## Architecture

Single eframe window with mode-based UI switching:

- **Idle** — window parked off-screen (1x1 at -10000,-10000), tray icon + hotkey active
- **Input** — borderless always-on-top overlay at user-configured position, typeahead dropdown with numbered results (1-9)
- **NewConfig / EditConfig** — dialog with name/caption/exe/params/workdir fields; Enter in any field saves; Name field auto-focused on open
- **NewGroup / EditGroup** — dialog for creating or editing an execution group: name, caption, and a type-to-add member list with autocomplete suggestions filtered by substring, with self-reference and cycle prevention.
- **ConfigList** — tabbed settings window (Commands, Positioning, Hotkey, Autostart)

Mode transitions reconfigure window properties (size, position, decorations) via `ViewportCommand`.

### Critical Windows gotchas

- **Never use `Visible(false)`** — it freezes the eframe event loop on Windows. Idle mode parks the window off-screen instead.
- **`set_event_handler` steals from `receiver()`** — after calling `set_event_handler` on `MenuEvent` or `GlobalHotKeyEvent`, the built-in `receiver()` stops receiving events. Events must be forwarded through `mpsc` channels from the handler callbacks.
- **Hotkey fires on both Pressed and Released** — filter for `HotKeyState::Pressed` only to prevent instant toggle-back.
- **`.with_taskbar(false)`** on `ViewportBuilder` hides the app from the Windows taskbar (tray-only).
- **`SetForegroundWindow` is denied to background processes** — `ViewportCommand::Focus` silently fails when another process holds the foreground lock (e.g. the Start menu is open when the hotkey fires), leaving keystrokes in the old window. `focus::force_foreground()` handles this in escalating steps: it returns at once if keykoff already is the foreground window, then tries a plain activation (normally granted, because the hotkey press credits keykoff with the last input event). Only when that is denied does it synthesize input: release any held modifiers, dismiss shell flyouts (Start/Search/Action Center, detected by foreground process image name) with a simulated ESC, then ALT tap + `AttachThreadInput` + direct `SetForegroundWindow`, verified via `GetForegroundWindow` and retried. **Do not reintroduce unconditional input synthesis** — injecting keystrokes on every summon is what antivirus heuristics score against (removed in 1.2.1). All synthetic input goes through `SendInput`. Called whenever the overlay is summoned, and on a hotkey press in any other visible mode. `handle_events()` must run *before* `apply_mode_viewport_commands()` in `update()` so this happens in the same frame as the hotkey event.
- **`MinInnerSize` is sticky** — the dialog modes set a 350x250 minimum; it stays in force until explicitly cleared. `apply_mode_viewport_commands()` sends `MinInnerSize(Vec2::ZERO)` (egui-winit's "no minimum") for every non-dialog mode, otherwise the 22px overlay and the 1x1 idle window would be clamped after the first dialog.
- **Single instance** — `main()` takes a named mutex and exits quietly if another keykoff holds it (two instances would fight over the hotkey and overwrite each other's `config.json`). Debug and release builds use different mutex names, so `cargo run` works while the installed copy is running — its hotkey registration then fails non-fatally if both use the same binding.

### Event handling

`tray-icon` and `global-hotkey` `set_event_handler` callbacks forward events through `mpsc` channels and call `ctx.request_repaint()` to wake the UI thread. The `update()` method drains both channels with `while let Ok`. A `request_repaint_after(500ms)` in Idle mode serves as a safety fallback.

### Hotkey behavior by mode

| Current mode | Hotkey action |
|---|---|
| Idle | Switch to Input mode |
| Input | Re-focus overlay (window + text field); never hides. Escape is the only keyboard dismissal. |
| Any other (config dialog, config list) | Bring window to front (`ViewportCommand::Focus` + `force_foreground`) |

### Navigation flow

- **Input overlay -> Escape** -> return to Idle (only keyboard way to dismiss without launching; the hotkey itself never hides the overlay)
- **Input overlay -> Enter on match** -> launch program or group, return to Idle
- **Input overlay -> Enter on no match** -> open NewConfig dialog (returns to Idle after save, not ConfigList)
- **Input overlay -> Ctrl+Enter or right-click** -> open EditConfig/EditGroup for selected result (returns to Idle after save)
- **Input overlay -> number key 1-9** -> launch corresponding result directly, *unless* the digit just typed still matches an entry (then it is part of a name like `vs2022` and keeps filtering; Enter launches). Only unmodified digits count — Shift/AltGr + digit types a symbol.
- **Launch failure** -> open EditConfig with error message (returns to Idle after save). For a group, the remaining members are still launched, then EditConfig opens for the first member that failed, naming any others.
- **Config dialog -> Save (or Enter in any field)** -> returns to Idle if opened from overlay/launch-error, ConfigList if opened from config list
- **Config dialog -> Cancel or Escape** -> returns to Idle
- **Edit dialog (program or group) -> Delete** -> first click turns the button into "Really delete?", the second removes the entry (with cascade delete from groups) and returns to Idle or ConfigList following the same rule as Save; button only shown in edit mode. The Commands list's Delete works the same way. `KeykoffApp::delete_armed` holds the armed index and is cleared by every `set_mode`.
- **Config list -> opened from tray** -> Escape returns to Idle
- **Commands tab -> "+ New Group" button** -> open NewGroup dialog (returns to Idle after save)
- **Commands tab -> Edit on Group entry** -> open EditGroup dialog (returns to Idle after save)
- **Group launch** -> walks members depth-first, deduplicates programs, launches each independently of keykoff; member names with no matching entry are silently skipped; cycles are guarded by visited-set
- **Group dialog -> Enter** -> adds the highlighted suggestion if the dropdown is open (and puts focus back into the member box via `focus_member_input`, so several members can be added in a row); otherwise saves. Saving - by Enter or the Save button - is refused with an error while the member box still holds text. The error line and the buttons sit in a bottom panel; suggestions and members scroll above it.
- **Enter as "Save" goes through `KeykoffApp::fresh_enter`** — an Enter still held from the overlay (or from confirming a file picker) must not save the dialog it just opened. `set_mode` records in `swallow_enter` whether Enter is *physically* down (`focus::enter_physically_down`, `GetAsyncKeyState`) and Enter is ignored until it has been released. Do not use egui's `repeat` flag for this: egui derives it from its own key-down set, which is reset whenever the window loses focus. Enter that activated a Tab-focused button (Browse, Delete, a member's `x`) is that button's click and is not also a Save (`button_activated`).
- **A single-line `TextEdit` surrenders focus on Enter, and Escape clears focus** — so any Enter/Escape that leaves a mode open has to re-request focus: the overlay and a failed dialog save set `needs_focus`, the group dialog's member box uses `focus_member_input`.
- **Settings window -> Escape** closes it only when no popup is open and no widget has keyboard focus; otherwise Escape belongs to that popup/field.
- **Both edit dialogs** keep the error line and the buttons in a `TopBottomPanel::bottom`, so a wrapping error or a long list can't push them out of the window. Program dialog is 500x300, group dialog 500x400.
- **Startup with a notice** (unusable `config.json`) opens the settings window instead of starting in Idle, because that is the only place the notice is visible.

The `dialog_return_to_idle` flag on `KeykoffApp` tracks whether the config dialog should return to Idle (true) or ConfigList (false) after save. The `clear_*_dialog_fields` / `populate_*_dialog_from_index` helpers reset it to false; entry points that want return-to-Idle (overlay, launch-error) set it to true *after* calling them, so a Cancel/Escape can never leak a stale flag into a dialog opened later from the config list.

## Project Structure

```
build.rs               # Embeds Windows VERSIONINFO + icon (winresource)
assets/keykoff.png     # Icon master (512px); the two files below are derived from it
assets/keykoff.ico     # Application icon compiled into the exe, also shown in the tray
assets/tray_32.rgba    # Raw 32x32 RGBA fallback for the tray icon
src/
  main.rs              # Entry point, eframe launch, tray + hotkey wiring, mpsc channels
  app.rs               # AppMode/ConfigTab enums, KeykoffApp struct, eframe::App impl
  config.rs            # RunConfig/AppConfig structs, JSON load/save
  focus.rs             # Win32 foreground forcing (Start-menu-open case)
  tray.rs              # Tray icon + menu creation (icon from the exe resource)
  hotkey.rs            # Hotkey registration, key/modifier mapping (F1-F12), re-registration
  launcher.rs          # Process spawning: console detection, parameter splitting
  logfile.rs           # keykoff.log + panic hook (release builds have no console)
  ui/
    mod.rs             # Re-exports
    input_overlay.rs   # Typeahead search overlay with numbered results (1-9)
    config_dialog.rs   # New/edit configuration form (name, caption, exe, params, workdir)
    config_list.rs     # Tabbed settings: Commands list, Positioning tab, Hotkey tab, Autostart tab
    group_dialog.rs    # New/edit execution group form (name, caption, type-to-add member list)
```

Design docs and implementation plans for past features live in `docs/superpowers/` (specs + plans, e.g. execution groups).

## Data

Configurations are stored as JSON at `%APPDATA%/keykoff/config.json`.

- **Load** — if the file exists but can't be read or parsed, it is copied to `config.json.bak` before defaults are used, so a later save can't silently destroy the user's entries. If that name is taken by a *different* file the copy goes to `config.json.bak.1`, `.2`, ... (an identical existing backup is reused). The user is told via `KeykoffApp::notice` in the settings window. A UTF-8 BOM is tolerated. A read that fails with a sharing/lock violation is retried for half a second (the file may be held by a scanner at login). If the file is unusable *and* the backup fails too, `save_config` refuses to write over it: it retries the backup before the first save and returns an error until that succeeds or the file is gone (`ORIGINAL_NOT_BACKED_UP`). Parsing is all-or-nothing: one entry with an unknown `kind` or a missing `name`/`executable` fails the whole file.
- **Normalize** — `AppConfig::normalize()` runs after a successful load and repairs what only a hand-edited file can contain: non-finite overlay geometry, out-of-range width or position (x/y are clamped to +/-`OVERLAY_POS_LIMIT`), an unknown `hotkey_key` (falls back to F10; lowercase is accepted), and no hotkey modifier at all (ALT is forced — a bare F-key must never be registered globally).
- **Save** — `save_config` writes `config.json.tmp` and renames it over the target, so a crash mid-write can't truncate the config. Callers that mutate `entries` (`commit_entry`, `delete_entry`) restore the previous list if the save fails, keeping memory and disk in step.

The `entries` list is polymorphic: each entry has a `kind` field (`program` or `group`) that determines the variant. Backwards compatibility is maintained — entries lacking a `kind` field deserialize as programs.

```json
{
  "entries": [
    {
      "kind": "program",
      "name": "mumble",
      "caption": "Mumble Voice Comms",
      "executable": "C:\\Program Files\\Mumble\\mumble.exe",
      "parameters": "",
      "working_directory": ""
    },
    {
      "kind": "group",
      "name": "comms-suite",
      "caption": "Communications Apps",
      "members": ["mumble", "discord"]
    }
  ],
  "overlay_x": 100.0,
  "overlay_y": 100.0,
  "overlay_width": 400.0,
  "hotkey_key": "F10",
  "hotkey_alt": true,
  "hotkey_ctrl": false
}
```

All fields added after the initial version use `#[serde(default)]` so existing config files load without error. So do `entries`, `parameters` and `working_directory`, so a hand-written entry may leave them out.

### Data model

- **`RunConfig`** — `name`, `caption` (optional), `executable`, `parameters`, `working_directory`
- **`RunGroup`** — `name`, `caption` (optional), `members: Vec<String>` (list of entry names)
- **`Entry`** — enum with variants `Program(RunConfig)` and `Group(RunGroup)`, distinguished by `kind` field in JSON
- **`AppConfig`** — `entries: Vec<Entry>`, `overlay_x`, `overlay_y`, `overlay_width`, `hotkey_key`, `hotkey_alt`, `hotkey_ctrl`

## Key implementation details

### Input overlay sizing

- The overlay width is the **maximum** of the configured `overlay_width` (minimum/default) and the measured text width of the widest visible result row, capped at the monitor width. This means long captions expand the overlay rather than being clipped.
- Height is computed dynamically: 22px for the text input alone; with results, 24px (the 22px input plus a 2px gap) plus `row_height * visible_count`. The `row_height` is 18px — tuned to match egui's `SelectableLabel` actual rendered height with `Body` font and zero item spacing.
- Results are only shown after the user starts typing (empty input = no results).
- Results are capped at 9 (matching the 1-9 keyboard shortcuts).
- The `InnerSize` command is only sent when the size changes (`overlay_size_sent`) — every viewport command requests a repaint, so sending it per frame makes the overlay render continuously.
- Text is measured with the style's own font (`TextStyle::Button`/`Body`.resolve), not a hard-coded size.

### Focus management

- `needs_focus` flag is set on mode entry (Input, NewConfig, EditConfig, NewGroup, EditGroup). UI code calls `response.request_focus()` on the first text field and clears the flag.
- `focus_requested` flag is set when the hotkey is pressed while a dialog is open. The `update()` method sends `ViewportCommand::Focus` and clears the flag.

### Hotkey re-registration

The Hotkey tab in ConfigList allows changing the key (F1-F12) and modifiers (ALT, CTRL). On change, `app.reregister_hotkey()` registers the new binding *first* and only then releases the old one. If the new one is rejected (another app owns it) the old binding stays active, the tab's settings are put back, nothing is saved, and the reason is shown in `notice`. At least one modifier is enforced (in the tab, in `normalize()` on load, and in `modifiers_from_config`). Initial registration failure at startup is non-fatal: the app logs and continues so the tray menu stays usable; `hotkey_registered` is false and the Hotkey tab says the binding is not active.

### Process spawning

`launcher.rs` uses `std::process::Command`. Launched processes are never children keykoff waits on, and they outlive it:

- **GUI programs** get `CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS`.
- **Console programs** get `CREATE_NEW_CONSOLE` instead of `DETACHED_PROCESS` — keykoff has no console to inherit, and a detached console program has no standard handles and exits at once. (`CREATE_NEW_PROCESS_GROUP` is ignored together with `CREATE_NEW_CONSOLE`, so Ctrl+C works in the new window.)
- **Detection** (`wants_console`): `.bat`/`.cmd` always count as console (they run under `cmd.exe`). Otherwise the executable is located the way `Command` finds it (`resolve_executable` mirrors std's `resolve_exe`): a path ending in `.exe` as given, any other path with `.exe` appended first and then as given; a bare name (`cmd`, `python`) next to keykoff, in `%SystemRoot%\System32`, `%SystemRoot%`, then `PATH` — as `name.exe` when it has no extension, never as an extensionless file of that name — and the Subsystem field of its PE header is read. Only the two headers are read, never the whole file (this runs on the UI thread). Anything unresolvable, unreadable or not a PE counts as GUI; that includes Store app-execution aliases under `WindowsApps`.
- **`.ps1`** can't be started by `CreateProcess`; `launch` returns an error explaining to use `powershell.exe` with `-File`. The Browse filter offers `exe`, `com`, `bat`, `cmd`.
- **Parameters** are split by `split_args`: whitespace separates, double quotes group and are dropped (`"C:\My Docs\a.txt" --x` is two arguments), backslashes are literal. `Command` re-quotes each argument.

### Settings window feedback

`KeykoffApp::notice` is a red line at the top of the settings window with a Dismiss button; it is cleared when the window closes. It carries failed saves from the list and the Positioning/Hotkey tabs, a rejected hotkey, autostart registry errors, and the "config file was unusable, backup at ..." message from startup. A Positioning or Hotkey change whose save fails is undone (values put back, previous hotkey re-registered), and a successful delete leaves an existing notice alone. Unticking the only hotkey modifier is refused rather than switched to the other one. The Positioning tab saves when the drag ends (not per frame), accepts negative coordinates (monitors left of / above the primary), and has a "Reset to default position" button for an overlay that ended up off-screen. The Autostart tab writes the exe path quoted, and when the registered entry points at a different path it shows that path with a button to repoint it.

### Commands list layout

In the Commands tab of ConfigList, each row uses a right-to-left outer layout so Edit/Delete buttons are always visible (allocated first). The remaining space shows the command name (fixed-width column sized to the widest name) and executable path (truncated via `Label::truncate()`).

### Group cascade updates

When a program or group is renamed or deleted, all groups that reference it are automatically updated:
- **Cascade rename** — all member references in other groups are updated to the new name
- **Cascade delete** — the entry is removed from all groups that reference it
- **Cycle prevention** — the group dialog prevents adding a group to itself and prevents adding an entry that would create a cycle (checked during member add via `would_cycle()`)
- **Missing members** — during group launch, missing members are silently skipped; the group still launches all reachable members

## Changelog

`CHANGELOG.md` follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). When preparing a new release, update the changelog based on the git diff and commit messages since the last release. Group changes under Added, Changed, Deprecated, Removed, Fixed, or Security headings as appropriate.

## Conventions

- Rust 2021 edition
- One icon everywhere: `assets/keykoff.png` (512px, transparent corners) is the master; `assets/keykoff.ico` (16-256px) and `assets/tray_32.rgba` (raw 32x32 RGBA) are derived from it and must be regenerated together. The tray loads the exe's icon resource (ordinal 1, at the small-icon size) via `Icon::from_resource` and falls back to the embedded `tray_32.rgba` if that fails (logged). The *executable's* icon and VERSIONINFO resource are embedded at build time by `build.rs` (winresource) from `assets/keykoff.ico` and `Cargo.toml` metadata — added to reduce antivirus false positives (unsigned + metadata-less binaries score worse with Defender ML heuristics)
- Launched processes are started independently (detached, or in a console of their own) so they outlive keykoff
- Entry names are unique ignoring case (`commit_entry`), matching the overlay's case-insensitive filter; an edit that keeps its name is exempt, so older configs holding `Foo` and `foo` stay editable
- `tray_icon::TrayIconEvent` gets a no-op handler in `main()`; without one tray-icon queues every click/mouse-move in a channel nobody drains
- Never discard a `save_config` error with `let _ =` — report it (`notice` / `dialog_error`) and undo the in-memory change
- Window close button (X) hides to tray; only "Quit" from the tray menu actually exits
- egui's default font lacks many Unicode symbols — use ASCII alternatives (e.g. `->` not arrow characters)
