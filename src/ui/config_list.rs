use eframe::egui;
use winreg::enums::*;
use winreg::RegKey;

use crate::app::{AppMode, ConfigTab, KeykoffApp};
use crate::config;
use crate::hotkey;

const AUTOSTART_REG_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_VALUE_NAME: &str = "keykoff";

enum ListAction {
    NewProgram,
    NewGroup,
    Edit(usize),
    /// First click on Delete: ask for a second one.
    ArmDelete(usize),
    Delete(usize),
}

pub fn show(app: &mut KeykoffApp, ctx: &egui::Context) {
    // Escape first belongs to whatever is open or being edited (the key
    // dropdown, a value being typed); only a bare Escape closes the window.
    // Sampled before the UI runs, because the widgets react to the same key.
    let escape_is_taken = ctx.memory(|m| m.any_popup_open() || m.focused().is_some());

    egui::CentralPanel::default().show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut app.config_tab, ConfigTab::Commands, "Commands");
            ui.selectable_value(&mut app.config_tab, ConfigTab::Positioning, "Positioning");
            ui.selectable_value(&mut app.config_tab, ConfigTab::Hotkey, "Hotkey");
            ui.selectable_value(&mut app.config_tab, ConfigTab::Autostart, "Autostart");
        });
        ui.separator();

        let mut dismiss = false;
        if let Some(notice) = &app.notice {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(egui::Color32::RED, notice);
                if ui.small_button("Dismiss").clicked() {
                    dismiss = true;
                }
            });
            ui.separator();
        }
        if dismiss {
            app.notice = None;
        }

        match app.config_tab {
            ConfigTab::Commands => show_commands_tab(app, ui),
            ConfigTab::Positioning => show_positioning_tab(app, ui),
            ConfigTab::Hotkey => show_hotkey_tab(app, ui),
            ConfigTab::Autostart => show_autostart_tab(app, ui),
        }
    });

    if !escape_is_taken && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.set_mode(AppMode::Idle);
    }
}

fn show_commands_tab(app: &mut KeykoffApp, ui: &mut egui::Ui) {
    let mut action: Option<ListAction> = None;

    ui.add_space(5.0);
    ui.horizontal(|ui| {
        if ui.button("+ New Program").clicked() {
            action = Some(ListAction::NewProgram);
        }
        if ui.button("+ New Group").clicked() {
            action = Some(ListAction::NewGroup);
        }
    });

    ui.add_space(10.0);
    ui.separator();

    // Calculate the widest command name for alignment
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let max_name_width = app
        .config
        .entries
        .iter()
        .map(|e| ui.fonts(|f| f.layout_no_wrap(crate::config::entry_name(e).to_string(), font_id.clone(), egui::Color32::WHITE).size().x))
        .fold(0.0_f32, f32::max)
        + 8.0; // small padding

    egui::ScrollArea::vertical().show(ui, |ui| {
        for (i, entry) in app.config.entries.iter().enumerate() {
            let (name, summary): (&str, String) = match entry {
                crate::config::Entry::Program(p) => (p.name.as_str(), format!("-> {}", p.executable)),
                crate::config::Entry::Group(g) => {
                    let summary = if g.members.is_empty() {
                        "-> (empty)".to_string()
                    } else {
                        format!("-> {} member{}", g.members.len(), if g.members.len() == 1 { "" } else { "s" })
                    };
                    (g.name.as_str(), summary)
                }
            };

            ui.horizontal(|ui| {
                // Right-to-left: buttons get space first, text fills the rest
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Deleting can't be undone (and cascades out of groups),
                    // so it takes two clicks.
                    let armed = app.delete_armed == Some(i);
                    if ui.button(if armed { "Really delete?" } else { "Delete" }).clicked() {
                        action = Some(if armed { ListAction::Delete(i) } else { ListAction::ArmDelete(i) });
                    }
                    if ui.button("Edit").clicked() {
                        action = Some(ListAction::Edit(i));
                    }
                    // Fill remaining space left-to-right with truncation
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add_sized(
                            [max_name_width, ui.spacing().interact_size.y],
                            egui::Label::new(egui::RichText::new(name).strong()),
                        );
                        ui.add(egui::Label::new(summary).truncate());
                    });
                });
            });
            ui.separator();
        }

        if app.config.entries.is_empty() {
            ui.add_space(20.0);
            ui.label("No configurations yet. Click '+ New Program' or '+ New Group' to add one.");
        }
    });

    match action {
        Some(ListAction::NewProgram) => {
            app.clear_dialog_fields();
            app.set_mode(AppMode::NewConfig);
        }
        Some(ListAction::NewGroup) => {
            app.clear_group_dialog_fields();
            app.set_mode(AppMode::NewGroup);
        }
        Some(ListAction::Edit(i)) => match app.config.entries.get(i) {
            Some(crate::config::Entry::Program(_)) => {
                app.populate_program_dialog_from_index(i);
                app.set_mode(AppMode::EditConfig { index: i });
            }
            Some(crate::config::Entry::Group(_)) => {
                app.populate_group_dialog_from_index(i);
                app.set_mode(AppMode::EditGroup { index: i });
            }
            None => {}
        },
        Some(ListAction::ArmDelete(i)) => {
            app.delete_armed = Some(i);
        }
        Some(ListAction::Delete(i)) => {
            app.delete_armed = None;
            // Only on failure: a success must not wipe an unrelated notice
            // (e.g. the startup "config was unusable, backup at ..." one).
            if let Err(e) = app.delete_entry(i) {
                app.notice = Some(e);
            }
        }
        None => {}
    }
}

/// Persist a settings-tab change, reporting a failure in the notice line.
/// Returns whether it was saved; on false the caller undoes its change so
/// memory keeps matching config.json.
fn save_or_report(app: &mut KeykoffApp) -> bool {
    match config::save_config(&app.config) {
        Ok(()) => true,
        Err(e) => {
            app.notice = Some(format!("Failed to save: {}", e));
            false
        }
    }
}

fn show_positioning_tab(app: &mut KeykoffApp, ui: &mut egui::Ui) {
    ui.add_space(10.0);
    ui.label("Set the screen position where the input overlay appears.");
    ui.add_space(10.0);

    let mut changed = false;
    let before = (app.config.overlay_x, app.config.overlay_y, app.config.overlay_width);
    let pos_range = -config::OVERLAY_POS_LIMIT..=config::OVERLAY_POS_LIMIT;

    egui::Grid::new("positioning_grid")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            // Negative values are valid: a monitor left of or above the
            // primary one has negative screen coordinates.
            ui.label("X (pixels from left):");
            if ui
                .add(egui::DragValue::new(&mut app.config.overlay_x).range(pos_range.clone()).speed(1.0))
                .changed()
            {
                changed = true;
            }
            ui.end_row();

            ui.label("Y (pixels from top):");
            if ui
                .add(egui::DragValue::new(&mut app.config.overlay_y).range(pos_range.clone()).speed(1.0))
                .changed()
            {
                changed = true;
            }
            ui.end_row();

            ui.label("Width:");
            if ui
                .add(
                    egui::DragValue::new(&mut app.config.overlay_width)
                        .range(config::OVERLAY_WIDTH_MIN..=config::OVERLAY_WIDTH_MAX)
                        .speed(1.0),
                )
                .changed()
            {
                changed = true;
            }
            ui.end_row();
        });

    ui.add_space(10.0);
    // The way back when the overlay ended up off-screen (e.g. a monitor was
    // unplugged after positioning it there).
    if ui.button("Reset to default position").clicked() {
        let defaults = config::AppConfig::default();
        app.config.overlay_x = defaults.overlay_x;
        app.config.overlay_y = defaults.overlay_y;
        app.config.overlay_width = defaults.overlay_width;
        changed = true;
    }

    if changed && app.positioning_before.is_none() {
        app.positioning_before = Some(before);
    }
    // A drag reports a change on every pointer move; write once it ends
    // instead of rewriting the file dozens of times.
    if !ui.input(|i| i.pointer.any_down()) {
        if let Some(saved) = app.positioning_before.take() {
            if !save_or_report(app) {
                (app.config.overlay_x, app.config.overlay_y, app.config.overlay_width) = saved;
            }
        }
    }
}

fn show_hotkey_tab(app: &mut KeykoffApp, ui: &mut egui::Ui) {
    ui.add_space(10.0);
    ui.label("Configure the global hotkey that opens the input overlay.");
    ui.add_space(10.0);

    let previous = (
        app.config.hotkey_key.clone(),
        app.config.hotkey_alt,
        app.config.hotkey_ctrl,
    );

    egui::Grid::new("hotkey_grid")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            ui.label("Key:");
            egui::ComboBox::from_id_salt("hotkey_key")
                .selected_text(&app.config.hotkey_key)
                .show_ui(ui, |ui| {
                    for &key in hotkey::AVAILABLE_KEYS {
                        ui.selectable_value(&mut app.config.hotkey_key, key.to_string(), key);
                    }
                });
            ui.end_row();

            ui.label("Modifiers:");
            ui.horizontal(|ui| {
                ui.checkbox(&mut app.config.hotkey_alt, "ALT");
                ui.checkbox(&mut app.config.hotkey_ctrl, "CTRL");
            });
            ui.end_row();
        });

    // At least one modifier: unticking the only one is refused (the box goes
    // back) rather than silently switching to the other modifier.
    if !app.config.hotkey_alt && !app.config.hotkey_ctrl {
        app.config.hotkey_alt = previous.1;
        app.config.hotkey_ctrl = previous.2;
        if !app.config.hotkey_alt && !app.config.hotkey_ctrl {
            app.config.hotkey_alt = true;
        }
    }

    let changed = app.config.hotkey_key != previous.0
        || app.config.hotkey_alt != previous.1
        || app.config.hotkey_ctrl != previous.2;

    if changed {
        match app.reregister_hotkey() {
            Ok(()) => {
                if !save_or_report(app) {
                    // Not saved: go back to the previous binding so memory,
                    // the live registration and config.json stay in step.
                    let attempted = (
                        app.config.hotkey_key.clone(),
                        app.config.hotkey_alt,
                        app.config.hotkey_ctrl,
                    );
                    (app.config.hotkey_key, app.config.hotkey_alt, app.config.hotkey_ctrl) = previous;
                    if let Err(e) = app.reregister_hotkey() {
                        // The previous binding can't be had back (it was not
                        // active to begin with). The new one is what is live,
                        // so that is what the tab must show.
                        (app.config.hotkey_key, app.config.hotkey_alt, app.config.hotkey_ctrl) = attempted;
                        crate::logfile::log(&format!("could not restore the previous hotkey: {}", e));
                        app.notice = Some(format!(
                            "{} is active but could not be saved; it will be lost when keykoff restarts.",
                            hotkey::describe(&app.config)
                        ));
                    }
                }
            }
            Err(e) => {
                // The old binding is still registered; put the settings back
                // so the tab and config.json keep describing what is active.
                let rejected = hotkey::describe(&app.config);
                (app.config.hotkey_key, app.config.hotkey_alt, app.config.hotkey_ctrl) = previous;
                app.notice = Some(format!(
                    "Could not register {} ({}). It is probably used by another program; keeping {}.",
                    rejected,
                    e,
                    hotkey::describe(&app.config)
                ));
            }
        }
    }

    ui.add_space(15.0);
    ui.label(format!("Current hotkey: {}", hotkey::describe(&app.config)));
    if !app.hotkey_registered {
        ui.colored_label(
            egui::Color32::RED,
            "This hotkey is not active - another program is probably using it. Pick a different one.",
        );
    }
}

/// The Run-key command line for this executable: its real path, quoted.
fn autostart_command() -> Result<String, String> {
    let exe_path = std::env::current_exe()
        .map_err(|e| format!("Failed to get executable path: {}", e))?;
    // Canonicalize to resolve subst drives and junctions to real paths
    // (subst mappings don't persist across reboots)
    let exe_path = std::fs::canonicalize(&exe_path).unwrap_or(exe_path);
    Ok(format!("\"{}\"", strip_verbatim_prefix(&exe_path.to_string_lossy())))
}

/// Undo the extended-length prefix `canonicalize` adds; the Run key wants a
/// plain path. `\\?\UNC\server\share` is `\\server\share`, not `UNC\server\share`.
fn strip_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
    }
}

/// The Run-key value currently registered for keykoff, if any.
fn registered_autostart_command() -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(AUTOSTART_REG_KEY)
        .ok()?
        .get_value::<String, _>(AUTOSTART_VALUE_NAME)
        .ok()
}

/// Compares Run-key commands ignoring quoting and case, so an entry written
/// unquoted by an older keykoff still counts as pointing here.
fn same_command(a: &str, b: &str) -> bool {
    a.trim().trim_matches('"').eq_ignore_ascii_case(b.trim().trim_matches('"'))
}

fn set_autostart(enabled: bool) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_key = hkcu
        .open_subkey_with_flags(AUTOSTART_REG_KEY, KEY_SET_VALUE)
        .map_err(|e| format!("Failed to open registry key: {}", e))?;

    if enabled {
        run_key
            .set_value(AUTOSTART_VALUE_NAME, &autostart_command()?)
            .map_err(|e| format!("Failed to set registry value: {}", e))?;
    } else {
        run_key
            .delete_value(AUTOSTART_VALUE_NAME)
            .map_err(|e| format!("Failed to remove registry value: {}", e))?;
    }
    Ok(())
}

fn show_autostart_tab(app: &mut KeykoffApp, ui: &mut egui::Ui) {
    ui.add_space(10.0);
    ui.label("Start keykoff automatically when Windows starts.");
    ui.add_space(10.0);

    let registered = registered_autostart_command();
    let mut enabled = registered.is_some();
    if ui.checkbox(&mut enabled, "Start with Windows").changed() {
        if let Err(e) = set_autostart(enabled) {
            app.notice = Some(format!("Autostart: {}", e));
        }
    }

    // The entry may point at a keykoff.exe that has since moved (or at a
    // debug build): it exists, so the box is ticked, but it starts the wrong
    // thing or nothing.
    if let (Some(registered), Ok(expected)) = (registered, autostart_command()) {
        if !same_command(&registered, &expected) {
            ui.add_space(10.0);
            ui.label(format!("Autostart currently points at: {}", registered));
            if ui.button("Point it at this keykoff.exe").clicked() {
                if let Err(e) = set_autostart(true) {
                    app.notice = Some(format!("Autostart: {}", e));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_prefixes_are_stripped() {
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\Tools\keykoff.exe"), r"C:\Tools\keykoff.exe");
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\keykoff.exe"),
            r"\\server\share\keykoff.exe"
        );
        assert_eq!(strip_verbatim_prefix(r"C:\plain.exe"), r"C:\plain.exe");
    }

    #[test]
    fn commands_compare_ignoring_quotes_and_case() {
        assert!(same_command(r#""C:\Tools\Keykoff.exe""#, r"c:\tools\keykoff.exe"));
        assert!(!same_command(r"C:\old\keykoff.exe", r"C:\new\keykoff.exe"));
    }
}
