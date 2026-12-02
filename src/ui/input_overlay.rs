use eframe::egui;

use crate::app::{AppMode, KeykoffApp};

const NUMBER_KEYS: [egui::Key; 9] = [
    egui::Key::Num1,
    egui::Key::Num2,
    egui::Key::Num3,
    egui::Key::Num4,
    egui::Key::Num5,
    egui::Key::Num6,
    egui::Key::Num7,
    egui::Key::Num8,
    egui::Key::Num9,
];

fn row_text(entry: &crate::config::Entry, display_idx: usize) -> String {
    let name = crate::config::entry_name(entry);
    let caption = crate::config::entry_caption(entry);
    if caption.is_empty() {
        format!("{}  {}", display_idx + 1, name)
    } else {
        format!("{}  {} - {}", display_idx + 1, name, caption)
    }
}

fn open_edit(app: &mut KeykoffApp, config_idx: usize) {
    match app.config.entries.get(config_idx) {
        Some(crate::config::Entry::Program(_)) => {
            app.populate_program_dialog_from_index(config_idx);
            app.dialog_return_to_idle = true;
            app.set_mode(AppMode::EditConfig { index: config_idx });
        }
        Some(crate::config::Entry::Group(_)) => {
            app.populate_group_dialog_from_index(config_idx);
            app.dialog_return_to_idle = true;
            app.set_mode(AppMode::EditGroup { index: config_idx });
        }
        None => {}
    }
}

pub fn show(app: &mut KeykoffApp, ctx: &egui::Context) {
    app.update_filtered_results();
    let text_before = app.search_text.clone();

    // Collect key events before UI rendering
    let enter_pressed = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let ctrl_enter = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
    let escape_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let down_pressed = ctx.input(|i| i.key_pressed(egui::Key::ArrowDown));
    let up_pressed = ctx.input(|i| i.key_pressed(egui::Key::ArrowUp));

    // Check number keys 1-9. Only a plain digit is a shortcut: with Shift or
    // AltGr (reported as Ctrl+Alt) the same key types a symbol.
    let unmodified = ctx.input(|i| !i.modifiers.shift && !i.modifiers.ctrl && !i.modifiers.alt);
    let mut number_pressed: Option<usize> = None;
    if unmodified {
        for (i, key) in NUMBER_KEYS.iter().enumerate() {
            if ctx.input(|inp| inp.key_pressed(*key)) {
                number_pressed = Some(i);
                break;
            }
        }
    }

    let mut launch_index: Option<usize> = None;
    let mut edit_index: Option<usize> = None;

    let visible_count = app.filtered_indices.len().min(9);

    // Measure widest result row to determine window width
    let min_width = app.config.overlay_width;
    // The font the rows are actually drawn with (SelectableLabel uses Button).
    let font = egui::TextStyle::Button.resolve(&ctx.style());
    let content_width = ctx.fonts(|f| {
        let mut max_w = 0.0_f32;
        for (display_idx, &config_idx) in app.filtered_indices.iter().enumerate().take(9) {
            let text = row_text(&app.config.entries[config_idx], display_idx);
            let w = f.layout_no_wrap(text, font.clone(), egui::Color32::WHITE).size().x;
            max_w = max_w.max(w);
        }
        max_w + 16.0 // padding for SelectableLabel margins
    });
    let mut width = min_width.max(content_width);
    // A long caption widens the overlay, but not past the screen.
    if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
        if monitor.x >= crate::config::OVERLAY_WIDTH_MIN {
            width = width.min(monitor.x);
        }
    }

    egui::CentralPanel::default()
        .frame(
            egui::Frame::default()
                .fill(egui::Color32::from_rgb(30, 30, 30))
                .inner_margin(0.0),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            let response = ui.add(
                egui::TextEdit::singleline(&mut app.search_text)
                    .desired_width(f32::INFINITY)
                    .hint_text("Type to filter...")
                    .font(egui::TextStyle::Body)
                    .margin(egui::Margin::symmetric(4.0, 4.0)),
            );

            if app.needs_focus {
                response.request_focus();
                app.needs_focus = false;
            }

            ui.add_space(2.0);

            for (display_idx, &config_idx) in
                app.filtered_indices.iter().enumerate().take(9)
            {
                let is_selected = display_idx == app.selected_index;
                let text = row_text(&app.config.entries[config_idx], display_idx);
                let label = egui::SelectableLabel::new(is_selected, text);
                let resp = ui.add(label);
                if resp.clicked() {
                    launch_index = Some(config_idx);
                }
                if resp.secondary_clicked() {
                    edit_index = Some(config_idx);
                }
            }
        });

    // Dynamic window resize
    let row_height = 18.0;
    let height = if visible_count > 0 {
        24.0 + visible_count as f32 * row_height
    } else {
        22.0
    };
    // Only on change: every viewport command requests a repaint, so sending
    // this each frame kept the overlay rendering at the display refresh rate.
    let size = egui::vec2(width, height);
    if app.overlay_size_sent != Some(size) {
        app.overlay_size_sent = Some(size);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    }

    // Handle keyboard
    if escape_pressed {
        app.set_mode(AppMode::Idle);
        return;
    }

    // The rows drawn this frame (what the user was looking at when they
    // pressed a key) versus the list for the text as it is now. They differ
    // when the text field consumed a character this frame.
    let shown = app.filtered_indices.clone();
    let text_changed = app.search_text != text_before;
    if text_changed {
        app.selected_index = 0;
        app.update_filtered_results();
    }
    let current_count = app.filtered_indices.len().min(9);

    if down_pressed && app.selected_index + 1 < current_count {
        app.selected_index += 1;
    }
    if up_pressed && app.selected_index > 0 {
        app.selected_index -= 1;
    }

    // Number key launches the numbered row directly - unless the digit that
    // was just typed still matches an entry, in which case it is part of a
    // name ("vs2022", "7zip") and keeps filtering. The text field does not
    // consume the key event, so both arrive in the same frame.
    if let Some(n) = number_pressed {
        let typing_a_name = text_changed && !app.filtered_indices.is_empty();
        if !typing_a_name {
            if let Some(&config_idx) = shown.get(n) {
                launch_index = Some(config_idx);
            }
        }
    }

    // Ctrl+Enter opens edit for the selected result
    if ctrl_enter {
        if let Some(&config_idx) = app.filtered_indices.get(app.selected_index) {
            edit_index = Some(config_idx);
        }
    } else if enter_pressed {
        if let Some(&config_idx) = app.filtered_indices.get(app.selected_index) {
            launch_index = Some(config_idx);
        } else if !app.search_text.trim().is_empty() {
            app.clear_dialog_fields();
            app.dialog_name = app.search_text.trim().to_string();
            app.dialog_return_to_idle = true;
            app.set_mode(AppMode::NewConfig);
            return;
        }
    }

    // Process edit before launch (edit takes priority if both somehow set)
    if let Some(idx) = edit_index {
        open_edit(app, idx);
    } else if let Some(idx) = launch_index {
        app.do_launch(idx);
    } else if enter_pressed {
        // Enter that did nothing (empty input, Ctrl+Enter without a match):
        // the text field gave focus up on it, so take it back or the overlay
        // stays open but deaf.
        app.needs_focus = true;
        ctx.request_repaint();
    }
}
