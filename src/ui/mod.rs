pub mod config_dialog;
pub mod config_list;
pub mod group_dialog;
pub mod input_overlay;

/// True for a fresh press of `key`, ignoring auto-repeat. `key_pressed` counts
/// repeats, so an Enter held a moment too long in one mode would otherwise
/// also confirm the dialog it just opened.
pub fn pressed_no_repeat(ctx: &eframe::egui::Context, key: eframe::egui::Key) -> bool {
    use eframe::egui::Event;
    ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(e, Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key)
        })
    })
}
