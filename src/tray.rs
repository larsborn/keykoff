use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub struct TrayState {
    pub open_id: tray_icon::menu::MenuId,
    pub edit_id: tray_icon::menu::MenuId,
    pub quit_id: tray_icon::menu::MenuId,
}

/// Resource ordinal `winresource::set_icon` gives the exe icon in `build.rs`.
const EXE_ICON_ORDINAL: u16 = 1;

/// 32x32 RGBA copy of `assets/keykoff.ico`, used when the resource can't be loaded.
const FALLBACK_RGBA: &[u8] = include_bytes!("../assets/tray_32.rgba");

/// Size of a notification-area icon at the current DPI (16px at 100%).
fn small_icon_size() -> Option<(u32, u32)> {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
    (w > 0 && h > 0).then_some((w as u32, h as u32))
}

/// The tray shows the same icon as the exe. Asking for the small-icon size
/// lets Windows pick the matching image from the .ico instead of shrinking
/// the 32px one.
fn load_icon() -> Icon {
    match Icon::from_resource(EXE_ICON_ORDINAL, small_icon_size()) {
        Ok(icon) => icon,
        Err(e) => {
            crate::logfile::log(&format!("tray icon resource not loaded, using fallback: {e}"));
            Icon::from_rgba(FALLBACK_RGBA.to_vec(), 32, 32).unwrap()
        }
    }
}

pub fn create_tray_icon() -> (TrayIcon, TrayState) {
    let icon = load_icon();

    let open_item = MenuItem::new("Open Input", true, None);
    let edit_item = MenuItem::new("Edit Configurations", true, None);
    let quit_item = MenuItem::new("Quit", true, None);

    let open_id = open_item.id().clone();
    let edit_id = edit_item.id().clone();
    let quit_id = quit_item.id().clone();

    let menu = Menu::new();
    menu.append_items(&[&open_item, &edit_item, &quit_item])
        .unwrap();

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("keykoff")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
        .unwrap();

    (tray, TrayState { open_id, edit_id, quit_id })
}
