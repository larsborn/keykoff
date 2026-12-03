# Changelog

All notable changes to keykoff will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [1.3.0] - 2026-12-03

### Added

- Quoted parameters: `"C:\My Docs\a.txt" --x` is now passed as two arguments instead of being split at every space.
- A log file at `%APPDATA%\keykoff\keykoff.log`. The release build has no console, so until now diagnostics and panic messages were lost.
- Problems are shown in the settings window instead of being dropped: a failed save, a hotkey that could not be registered, autostart registry errors, and a `config.json` that could not be loaded at startup (with the path of the backup).
- Positioning tab: a "Reset to default position" button, for an overlay that ended up off-screen.
- Autostart tab: when the registered entry points at a different `keykoff.exe` (it was moved, or a debug build registered itself), the tab shows that path and offers to repoint it.

### Changed

- New application icon (a "K" keycap with a lightning badge). The tray shows the same icon instead of the plain teal square.
- A digit typed in the overlay is treated as part of the name when it still matches an entry, so names like `vs2022` can be typed while results are showing. A digit that matches nothing launches the numbered result as before. Shift/AltGr + digit never acts as a shortcut.
- Only one keykoff runs at a time; a second start exits quietly instead of adding a second tray icon and overwriting the first instance's configuration.
- Choosing a hotkey that another program owns now keeps the previous hotkey and says so, instead of silently leaving keykoff without any hotkey and saving the unusable choice.
- A group launch in which a member fails to start now opens that member for editing with the error, as a single failed launch does. The other members are still started.
- The Positioning tab accepts negative coordinates (monitors left of or above the primary one) and saves when the drag ends rather than on every movement.
- The Browse dialog no longer offers `.ps1`; launching one explains how to run it via `powershell.exe -File`.
- The autostart entry is written with quotes around the path.
- Delete (in the Commands list and in the edit dialogs) asks for a second click before removing an entry.
- Entry names must be unique regardless of case, matching the overlay's case-insensitive search.
- Unticking the only hotkey modifier is refused instead of silently switching to the other modifier.
- In both edit dialogs, the error line and the buttons stay at the bottom of the window; in the group dialog suggestions and members scroll above them, and the highlighted suggestion is scrolled into view. The group dialog is taller.
- When `config.json` could not be loaded at startup, the settings window opens with the explanation instead of keykoff starting silently with an empty list.
- Escape in the settings window first closes an open dropdown or leaves the field being edited; only a second Escape closes the window.
- Forced foreground activation (the only path that synthesizes input) and a failed startup of the window are written to `keykoff.log`.

### Fixed

- Console programs (a terminal file manager, a shell, anything built for a console) exited immediately when launched: every child was started detached, so a console-subsystem executable had no console and no standard handles. The launcher now reads the executable's PE header and gives console programs a console window of their own (`CREATE_NEW_CONSOLE`); GUI programs are started detached as before. This also covers programs given by bare name and found on `PATH` (`cmd`, `python`) and `.bat`/`.cmd` files. Only the header is read, not the whole executable.
- After a New/Edit dialog had been open, its minimum window size stayed in force for the overlay.
- A save that failed left the new entry in memory, so retrying reported "Name already used by another entry"; a delete that failed to save looked successful until the next start. Both now leave the list unchanged and show the error.
- `config.json` is written to a temporary file and renamed into place, so a crash mid-write can't truncate it.
- A `config.json` that exists but can't be read at all is now backed up like one that can't be parsed, and a later backup no longer overwrites an earlier one (`config.json.bak.1`, ...). A UTF-8 byte-order mark is accepted.
- An entry without `parameters` or `working_directory` no longer makes the whole configuration fail to load.
- A hand-edited configuration can no longer register a bare F-key as the global hotkey, and an unknown key name no longer shows one key while registering another.
- Autostart from a network share wrote an invalid `UNC\server\share\...` path.
- In the group dialog, Enter with text in the member box that matches nothing no longer saves the group and drops the text.
- A query consisting only of spaces no longer opens the New dialog; surrounding spaces are ignored when filtering.
- A very long caption can no longer make the overlay wider than the screen.
- In the group dialog, adding a member with Enter left the member box without focus, so typing the next member went nowhere and the following Enter saved the group. Focus now returns to the member box. The Save button no longer drops text still in that box.
- Enter in an empty overlay left it open but ignoring the keyboard until the hotkey was pressed again.
- An Enter held slightly too long no longer saves and closes the dialog it has just opened (which hid the error after a failed launch); the same after confirming a Browse dialog with Enter.
- Enter on a button reached with Tab (Browse, Delete, a member's `x`) no longer also saves the dialog.
- A dialog that rejected a save, and the group dialog after Escape closed its dropdown, kept ignoring the keyboard until clicked.
- Leaving the settings window while still dragging a Positioning value left the change unsaved.
- Deleting an entry in the Commands list cleared an unrelated message at the top of the settings window.
- A `config.json` that was locked for a moment at startup is retried; if it can neither be loaded nor backed up, keykoff no longer saves over it until a backup succeeds.
- A Positioning or Hotkey change that could not be saved is undone instead of staying active until the next start.
- A console program given by bare name could be started without a console when an extensionless file of the same name (a shell shim) came earlier on `PATH`; a path without `.exe` now prefers `name.exe` as Windows does.
- The overlay redrew continuously while open, and measured its rows with a larger font than they are drawn in (so it was wider than needed).
- A working directory that is a file is reported as such instead of failing with an unrelated launch error; out-of-range overlay coordinates in a hand-edited file are clamped.

## [1.2.1] - 2026-08-12

### Changed

- The overlay no longer synthesizes keystrokes on every summon. Taking the foreground is now attempted with a plain `SetForegroundWindow` first, and the ALT-tap/`AttachThreadInput` workaround only runs when that is denied (e.g. the Start menu holds the foreground lock). Injecting input on every hotkey press is a behaviour antivirus heuristics score against; this removes it from the common case.
- Replaced the superseded `keybd_event` API with `SendInput`, which also delivers each key sequence atomically so nothing can interleave between keydown and keyup.

## [1.2.0] - 2026-08-09

### Added

- The executable now carries a Windows version resource (product name, description, version, copyright) and an embedded application icon. Metadata-less unsigned binaries score badly with antivirus ML heuristics; this reduces false positives like `Behavior:Win32/Persistence.A!ml`.
- Delete button in the Edit Configuration and Edit Group dialogs, left of Save. Removes the entry (including cascade removal from any groups that reference it) and returns to wherever Save would have gone. Only shown when editing an existing entry, not when creating a new one.

## [1.1.2] - 2026-07-18

### Fixed

- Opening the overlay while another process holds the Windows foreground lock (e.g. the Start menu is open) now actually moves keyboard focus to the input box instead of leaving keystrokes in the previous window. Open shell flyouts (Start menu, Search, Action Center) are dismissed with a simulated ESC, then the overlay takes the foreground via the standard launcher tricks (ALT tap + `AttachThreadInput` + direct `SetForegroundWindow`, verified and retried).
- Cancelling a dialog that was opened from the input overlay (or from a launch error) no longer causes the *next* dialog opened from the config list to wrongly return to Idle instead of the config list after saving.

### Changed

- A corrupt `config.json` is now backed up to `config.json.bak` before defaults are used, instead of being silently overwritten on the next save.
- Failure to register the global hotkey at startup (e.g. the binding is owned by another app) no longer crashes the app; the tray menu remains usable so a different binding can be chosen in the Hotkey tab.

## [1.1.1] - 2026-05-24

### Fixed

- Pressing the hotkey while the input overlay is visible no longer hides it; it now re-focuses the overlay (window + text field) and preserves any typed text. Eliminates flaky "sometimes hides" behavior caused by Windows hotkey auto-repeat. Escape remains the keyboard way to dismiss the overlay.

## [1.1.0] - 2026-04-26

### Added

- Execution groups: bundle multiple programs (or other groups) under a single name. Launching a group launches every reachable program (deduped, depth-first, cycle-protected). Renaming or deleting a referenced entry automatically updates groups that use it. New "+ New Group" button in the Commands tab; group dialog supports type-to-add member autocomplete with self-reference and cycle prevention.
- Right-click (or Ctrl+Enter) on a group in the input overlay now opens the EditGroup dialog (previously a no-op for groups).

### Fixed

- Group dialog: pressing Tab to focus a suggestion and then Enter no longer adds the same member twice.

## [1.0.2] - 2026-04-25

### Fixed

- Config dialog layout: text fields now fill the available window width instead of using fixed sizes, Browse buttons stay right-aligned, and Save/Cancel buttons are right-aligned
- Config dialog is resizable and tracks window size changes properly
- Config dialog has a minimum window size (350x250) to prevent UI overflow

## [1.0.1] - 2026-04-11

### Added

- Autostart tab in settings to register/unregister keykoff in the Windows startup registry key

### Fixed

- Autostart now resolves subst drives and junctions to real filesystem paths so the executable can be found after reboot

## [1.0.0] - 2026-04-03

Initial release. Rewritten from Pascal to Rust.

### Added

- System tray icon with context menu (Configure, Quit)
- Global hotkey (default ALT+F10) to toggle typeahead input overlay
- Typeahead search with numbered results (1-9) for quick selection
- New/edit configuration dialogs with name, caption, executable, parameters, and working directory fields
- Tabbed settings window (Commands, Positioning, Hotkey)
- Configurable overlay position and width
- Configurable hotkey (F1-F12 with ALT/CTRL modifiers)
- Native file/folder picker dialogs for executable and working directory fields
- JSON configuration storage at `%APPDATA%/keykoff/config.json`
- Detached process spawning so launched programs survive keykoff exiting
- GitHub Actions release workflow for automated builds
