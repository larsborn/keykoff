#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod focus;
mod hotkey;
mod launcher;
mod logfile;
mod tray;
mod ui;

use eframe::egui;
use std::sync::mpsc;

/// Holds a named mutex for the life of the process. Returns false if another
/// keykoff already holds it. Two instances would each show a tray icon, fight
/// over the hotkey, and overwrite each other's config.json (each saves its own
/// whole in-memory copy).
#[cfg(target_os = "windows")]
fn acquire_single_instance() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attributes: *const core::ffi::c_void, initial_owner: i32, name: *const u16) -> isize;
        fn GetLastError() -> u32;
    }
    const ERROR_ALREADY_EXISTS: u32 = 183;
    // Debug and release builds use different names so `cargo run` still works
    // while an installed keykoff is running.
    let name = if cfg!(debug_assertions) {
        "Local\\keykoff-single-instance-debug"
    } else {
        "Local\\keykoff-single-instance"
    };
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 string that outlives the
    // call. The handle is deliberately never closed: it must live as long as
    // the process, and the OS releases it on exit.
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
        // If the mutex can't be created at all, don't block startup over it.
        handle == 0 || GetLastError() != ERROR_ALREADY_EXISTS
    }
}

#[cfg(not(target_os = "windows"))]
fn acquire_single_instance() -> bool {
    true
}

fn main() -> eframe::Result<()> {
    logfile::install_panic_hook();
    if !acquire_single_instance() {
        logfile::log("another keykoff instance is already running; exiting");
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1.0, 1.0])
            .with_position([-10000.0, -10000.0])
            .with_decorations(false)
            .with_taskbar(false),
        ..Default::default()
    };

    // Channels to forward events from handlers (set_event_handler steals from receiver())
    let (menu_tx, menu_rx) = mpsc::channel::<tray_icon::menu::MenuEvent>();
    let (hotkey_tx, hotkey_rx) = mpsc::channel::<global_hotkey::GlobalHotKeyEvent>();

    let result = eframe::run_native(
        "keykoff",
        options,
        Box::new(move |cc| {
            let (tray_icon, tray_state) = tray::create_tray_icon();
            let (loaded_config, load_notice) = config::load_config();
            let (hotkey_manager, hotkey_binding, hotkey_registered) =
                hotkey::create_hotkey_manager(&loaded_config);

            let ctx1 = cc.egui_ctx.clone();
            tray_icon::menu::MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
                let _ = menu_tx.send(event);
                ctx1.request_repaint();
            }));

            // Clicks and mouse moves on the tray icon are not used. Without a
            // handler tray-icon queues every one of them in a channel nobody
            // drains.
            tray_icon::TrayIconEvent::set_event_handler(Some(|_event: tray_icon::TrayIconEvent| {}));

            let ctx2 = cc.egui_ctx.clone();
            global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(move |event: global_hotkey::GlobalHotKeyEvent| {
                let _ = hotkey_tx.send(event);
                ctx2.request_repaint();
            }));

            Ok(Box::new(app::KeykoffApp::new(
                loaded_config,
                load_notice,
                tray_icon,
                tray_state,
                hotkey_manager,
                hotkey_binding,
                hotkey_registered,
                menu_rx,
                hotkey_rx,
            )))
        }),
    );
    // No console in release: without this a window/GL setup failure (e.g.
    // over RDP or in a VM) is an invisible startup death.
    if let Err(e) = &result {
        logfile::log(&format!("eframe failed: {}", e));
    }
    result
}
