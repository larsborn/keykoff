use eframe::egui;

use crate::app::{AppMode, KeykoffApp};

pub fn show(app: &mut KeykoffApp, ctx: &egui::Context) {
    let is_edit = matches!(app.mode, AppMode::EditConfig { .. });
    let title = if is_edit {
        "Edit Configuration"
    } else {
        "New Configuration"
    };

    let mut save_requested = false;
    let mut cancel_requested = false;
    let mut delete_requested = false;
    // Enter on a Tab-focused button already *is* that button's click (egui
    // turns it into one); it must not also count as "Save".
    let mut button_activated = false;

    // Error line and buttons live in a bottom panel so a long (wrapping)
    // error can never push them out of the window.
    egui::TopBottomPanel::bottom("config_dialog_buttons").show(ctx, |ui| {
        if let Some(ref error) = app.dialog_error {
            ui.add_space(5.0);
            ui.colored_label(egui::Color32::RED, error);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    cancel_requested = true;
                }
                ui.add_space(10.0);
                if ui.button("  Save  ").clicked() {
                    save_requested = true;
                }
                if let AppMode::EditConfig { index } = app.mode {
                    ui.add_space(10.0);
                    // Two clicks: deleting can't be undone.
                    let armed = app.delete_armed == Some(index);
                    if ui.button(if armed { "Really delete?" } else { "Delete" }).clicked() {
                        button_activated = true;
                        if armed {
                            delete_requested = true;
                        } else {
                            app.delete_armed = Some(index);
                        }
                    }
                }
            });
        });
        ui.add_space(6.0);
    });

    egui::CentralPanel::default().show(ctx, |ui| {
        ui.heading(title);
        ui.add_space(10.0);

        let font_id = egui::TextStyle::Body.resolve(ui.style());
        let spacing = ui.spacing().item_spacing.x;
        let row_height = ui.spacing().interact_size.y;
        let row_spacing = 8.0;

        let label_width = ["Name:", "Caption:", "Executable:", "Parameters:", "Working Dir:"]
            .iter()
            .map(|t| {
                ui.fonts(|f| {
                    f.layout_no_wrap(t.to_string(), font_id.clone(), egui::Color32::WHITE)
                        .size()
                        .x
                })
            })
            .fold(0.0f32, f32::max)
            + spacing;

        let panel_width = ui.available_width();

        // Name
        ui.horizontal(|ui| {
            ui.set_width(panel_width);
            ui.add_sized([label_width, row_height], egui::Label::new("Name:"));
            let name_resp = ui.add(
                egui::TextEdit::singleline(&mut app.dialog_name)
                    .desired_width(ui.available_width()),
            );
            if app.needs_focus {
                name_resp.request_focus();
                app.needs_focus = false;
            }
        });
        ui.add_space(row_spacing);

        // Caption
        ui.horizontal(|ui| {
            ui.set_width(panel_width);
            ui.add_sized([label_width, row_height], egui::Label::new("Caption:"));
            ui.add(
                egui::TextEdit::singleline(&mut app.dialog_caption)
                    .desired_width(ui.available_width())
                    .hint_text("Optional description"),
            );
        });
        ui.add_space(row_spacing);

        // Executable
        ui.horizontal(|ui| {
            ui.set_width(panel_width);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Browse...").clicked() {
                    button_activated = true;
                    if let Some(path) = rfd::FileDialog::new()
                        // No .ps1: CreateProcess can't start a script (see launcher::launch).
                        .add_filter("Executables", &["exe", "com", "bat", "cmd"])
                        .pick_file()
                    {
                        app.dialog_executable = path.display().to_string();
                    }
                    // The Enter that confirmed the picker may still be held.
                    app.swallow_enter = crate::focus::enter_physically_down();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_sized([label_width, row_height], egui::Label::new("Executable:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.dialog_executable)
                            .desired_width(ui.available_width()),
                    );
                });
            });
        });
        ui.add_space(row_spacing);

        // Parameters
        ui.horizontal(|ui| {
            ui.set_width(panel_width);
            ui.add_sized([label_width, row_height], egui::Label::new("Parameters:"));
            ui.add(
                egui::TextEdit::singleline(&mut app.dialog_parameters)
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(row_spacing);

        // Working Dir
        ui.horizontal(|ui| {
            ui.set_width(panel_width);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Browse...").clicked() {
                    button_activated = true;
                    if let Some(path) = rfd::FileDialog::new().pick_folder() {
                        app.dialog_working_directory = path.display().to_string();
                    }
                    app.swallow_enter = crate::focus::enter_physically_down();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_sized([label_width, row_height], egui::Label::new("Working Dir:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.dialog_working_directory)
                            .desired_width(ui.available_width()),
                    );
                });
            });
        });
    });

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        cancel_requested = true;
    }
    // Not the tail of the Enter that opened this dialog (no match in the
    // overlay, or a failed launch): still held, it would save and close the
    // dialog before the error could be read.
    if app.fresh_enter(ctx) && !button_activated {
        save_requested = true;
    }

    if delete_requested {
        if let AppMode::EditConfig { index } = app.mode {
            match app.delete_entry(index) {
                Ok(()) => app.set_mode(if app.dialog_return_to_idle {
                    AppMode::Idle
                } else {
                    AppMode::ConfigList
                }),
                // Nothing was removed; stay here and say why.
                Err(e) => app.dialog_error = Some(e),
            }
        }
        return;
    }
    if cancel_requested {
        app.set_mode(AppMode::Idle);
        return;
    }
    if save_requested {
        if app.save_dialog_entry() {
            app.set_mode(if app.dialog_return_to_idle {
                AppMode::Idle
            } else {
                AppMode::ConfigList
            });
        } else {
            // The text field gave focus up on Enter; without this the dialog
            // shows its error and ignores the keyboard.
            app.needs_focus = true;
            ctx.request_repaint();
        }
    }
}
