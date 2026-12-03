use std::sync::mpsc;

use eframe::egui;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::MenuEvent;
use tray_icon::TrayIcon;

use crate::config::{self, AppConfig, RunConfig};
use crate::tray::TrayState;
use crate::ui;

#[derive(Debug, Clone, PartialEq)]
pub enum AppMode {
    Idle,
    Input,
    NewConfig,
    EditConfig { index: usize },
    NewGroup,
    EditGroup { index: usize },
    ConfigList,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ConfigTab {
    #[default]
    Commands,
    Positioning,
    Hotkey,
    Autostart,
}

pub struct KeykoffApp {
    pub mode: AppMode,
    mode_changed: bool,
    pub needs_focus: bool,
    focus_requested: bool,
    quit_requested: bool,

    pub config: AppConfig,

    // Input overlay state
    pub search_text: String,
    pub filtered_indices: Vec<usize>,
    pub selected_index: usize,

    // Config dialog state
    pub dialog_name: String,
    pub dialog_caption: String,
    pub dialog_executable: String,
    pub dialog_parameters: String,
    pub dialog_working_directory: String,
    pub dialog_error: Option<String>,
    pub dialog_return_to_idle: bool,

    // Group dialog state
    pub dialog_members: Vec<String>,
    pub dialog_member_input: String,
    pub dialog_suggestion_index: usize,
    /// Put keyboard focus back into the member box on the next frame (a
    /// single-line TextEdit gives focus up on Enter).
    pub focus_member_input: bool,

    /// Enter was already held when a dialog opened (it is the key that opened
    /// it) or when a file picker closed. Until it is physically released it
    /// must not count as "Save". See `fresh_enter`.
    pub swallow_enter: bool,

    /// Entry whose Delete button was clicked once; a second click deletes.
    /// Cleared on every mode change.
    pub delete_armed: Option<usize>,

    /// Last overlay size sent to the window, so it is only sent on change
    /// (every viewport command forces a repaint).
    pub overlay_size_sent: Option<egui::Vec2>,

    // Config list tab state
    pub config_tab: ConfigTab,
    /// Problem report shown at the top of the settings window (failed save,
    /// rejected hotkey, unusable config file at startup). The release build
    /// has no console, so this is the only place the user can see these.
    pub notice: Option<String>,
    /// Set while Positioning values are changed but not yet written (saved
    /// once the drag ends): the (x, y, width) to go back to if the save fails.
    pub positioning_before: Option<(f32, f32, f32)>,

    // System integration (kept alive by being stored)
    _tray_icon: TrayIcon,
    tray_state: TrayState,
    hotkey_manager: GlobalHotKeyManager,
    hotkey: HotKey,
    /// False when `hotkey` could not be registered (another app owns it).
    pub hotkey_registered: bool,

    // Event receivers (forwarded from set_event_handler callbacks)
    menu_rx: mpsc::Receiver<MenuEvent>,
    hotkey_rx: mpsc::Receiver<GlobalHotKeyEvent>,
}

impl KeykoffApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: AppConfig,
        notice: Option<String>,
        tray_icon: TrayIcon,
        tray_state: TrayState,
        hotkey_manager: GlobalHotKeyManager,
        hotkey: HotKey,
        hotkey_registered: bool,
        menu_rx: mpsc::Receiver<MenuEvent>,
        hotkey_rx: mpsc::Receiver<GlobalHotKeyEvent>,
    ) -> Self {
        Self {
            // A startup problem (unusable config.json) is only shown in the
            // settings window, so open it: otherwise the user would meet an
            // empty launcher with no explanation.
            mode: if notice.is_some() { AppMode::ConfigList } else { AppMode::Idle },
            mode_changed: true,
            needs_focus: false,
            focus_requested: false,
            quit_requested: false,
            config,
            search_text: String::new(),
            filtered_indices: Vec::new(),
            selected_index: 0,
            dialog_name: String::new(),
            dialog_caption: String::new(),
            dialog_executable: String::new(),
            dialog_parameters: String::new(),
            dialog_working_directory: String::new(),
            dialog_error: None,
            dialog_return_to_idle: false,
            dialog_members: Vec::new(),
            dialog_member_input: String::new(),
            dialog_suggestion_index: 0,
            focus_member_input: false,
            swallow_enter: false,
            delete_armed: None,
            overlay_size_sent: None,
            config_tab: ConfigTab::default(),
            notice,
            positioning_before: None,
            _tray_icon: tray_icon,
            tray_state,
            hotkey_manager,
            hotkey,
            hotkey_registered,
            menu_rx,
            hotkey_rx,
        }
    }

    pub fn set_mode(&mut self, mode: AppMode) {
        match &mode {
            AppMode::Input => {
                self.search_text.clear();
                self.filtered_indices.clear();
                self.selected_index = 0;
                self.needs_focus = true;
                self.overlay_size_sent = None;
            }
            AppMode::NewConfig | AppMode::EditConfig { .. }
            | AppMode::NewGroup | AppMode::EditGroup { .. } => {
                self.needs_focus = true;
                self.swallow_enter = crate::focus::enter_physically_down();
            }
            _ => {}
        }
        // Leaving the settings window mid-drag (Escape, tray menu): write the
        // pending Positioning change now instead of leaving memory ahead of
        // the file until the tab is next shown.
        if self.mode == AppMode::ConfigList {
            if let Some(saved) = self.positioning_before.take() {
                if let Err(e) = config::save_config(&self.config) {
                    (self.config.overlay_x, self.config.overlay_y, self.config.overlay_width) = saved;
                    crate::logfile::log(&format!("positioning change not saved: {}", e));
                }
            }
        }
        // Closing the settings window acknowledges whatever it was showing.
        if self.mode == AppMode::ConfigList && mode == AppMode::Idle {
            self.notice = None;
        }
        self.delete_armed = None;
        self.mode = mode;
        self.mode_changed = true;
    }

    /// Enter as "confirm this dialog": a press that is not the tail of the
    /// Enter that opened the dialog. A held key keeps sending presses, and
    /// one of those would save and close an error dialog before it is read.
    pub fn fresh_enter(&mut self, ctx: &egui::Context) -> bool {
        if self.swallow_enter {
            if crate::focus::enter_physically_down() {
                return false;
            }
            self.swallow_enter = false;
        }
        ctx.input(|i| i.key_pressed(egui::Key::Enter))
    }

    pub fn update_filtered_results(&mut self) {
        let query = self.search_text.trim().to_lowercase();
        if query.is_empty() {
            self.filtered_indices.clear();
        } else {
            self.filtered_indices = self
                .config
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| crate::config::entry_name(e).to_lowercase().contains(&query))
                .map(|(i, _)| i)
                .collect();
        }
        if self.selected_index >= self.filtered_indices.len() {
            self.selected_index = 0;
        }
    }

    pub fn do_launch(&mut self, config_index: usize) {
        use crate::config::{flatten_group_to_programs, Entry};
        // Clone the entry so we can subsequently call &mut self methods
        // (e.g. populate_program_dialog_from_index) without a borrow conflict.
        let entry = self.config.entries.get(config_index).cloned();
        match entry {
            Some(Entry::Program(program)) => {
                if let Err(e) = crate::launcher::launch(&program) {
                    self.populate_program_dialog_from_index(config_index);
                    self.dialog_error = Some(e);
                    self.dialog_return_to_idle = true;
                    self.set_mode(AppMode::EditConfig { index: config_index });
                } else {
                    self.set_mode(AppMode::Idle);
                }
            }
            Some(Entry::Group(_)) => {
                let program_indices = flatten_group_to_programs(&self.config.entries, config_index);
                // One failing member must not stop the rest, but it must not
                // vanish either: collect the failures and report them.
                let mut failures: Vec<(usize, String, String)> = Vec::new();
                for idx in program_indices {
                    if let Some(Entry::Program(p)) = self.config.entries.get(idx) {
                        if let Err(e) = crate::launcher::launch(p) {
                            crate::logfile::log(&format!("group launch: '{}' failed: {}", p.name, e));
                            failures.push((idx, p.name.clone(), e));
                        }
                    }
                }
                if failures.is_empty() {
                    self.set_mode(AppMode::Idle);
                } else {
                    // Same treatment as a single failed launch: open the first
                    // failing member for editing, and name any others.
                    let (index, _, mut message) = failures.remove(0);
                    if !failures.is_empty() {
                        let others: Vec<&str> = failures.iter().map(|(_, n, _)| n.as_str()).collect();
                        message.push_str(&format!(" (also failed: {})", others.join(", ")));
                    }
                    self.populate_program_dialog_from_index(index);
                    self.dialog_error = Some(message);
                    self.dialog_return_to_idle = true;
                    self.set_mode(AppMode::EditConfig { index });
                }
            }
            None => {
                self.set_mode(AppMode::Idle);
            }
        }
    }

    // All four dialog-open helpers reset dialog_return_to_idle so a Cancel/Escape
    // can't leak a stale `true` into a dialog later opened from the config list.
    // Callers that want return-to-Idle set the flag *after* calling these.
    pub fn populate_program_dialog_from_index(&mut self, index: usize) {
        if let Some(crate::config::Entry::Program(p)) = self.config.entries.get(index) {
            self.dialog_name = p.name.clone();
            self.dialog_caption = p.caption.clone();
            self.dialog_executable = p.executable.clone();
            self.dialog_parameters = p.parameters.clone();
            self.dialog_working_directory = p.working_directory.clone();
            self.dialog_error = None;
            self.dialog_return_to_idle = false;
        }
    }

    pub fn clear_dialog_fields(&mut self) {
        self.dialog_name.clear();
        self.dialog_caption.clear();
        self.dialog_executable.clear();
        self.dialog_parameters.clear();
        self.dialog_working_directory.clear();
        self.dialog_error = None;
        self.dialog_return_to_idle = false;
    }

    pub fn clear_group_dialog_fields(&mut self) {
        self.dialog_name.clear();
        self.dialog_caption.clear();
        self.dialog_members.clear();
        self.dialog_member_input.clear();
        self.dialog_suggestion_index = 0;
        self.focus_member_input = false;
        self.dialog_error = None;
        self.dialog_return_to_idle = false;
    }

    pub fn populate_group_dialog_from_index(&mut self, index: usize) {
        if let Some(crate::config::Entry::Group(g)) = self.config.entries.get(index) {
            self.dialog_name = g.name.clone();
            self.dialog_caption = g.caption.clone();
            self.dialog_members = g.members.clone();
            self.dialog_member_input.clear();
            self.dialog_suggestion_index = 0;
            self.focus_member_input = false;
            self.dialog_error = None;
            self.dialog_return_to_idle = false;
        }
    }

    pub fn save_dialog_entry(&mut self) -> bool {
        if self.dialog_name.trim().is_empty() {
            self.dialog_error = Some("Name is required.".into());
            return false;
        }
        if self.dialog_executable.trim().is_empty() {
            self.dialog_error = Some("Executable path is required.".into());
            return false;
        }

        let program = RunConfig {
            name: self.dialog_name.trim().to_string(),
            caption: self.dialog_caption.trim().to_string(),
            executable: self.dialog_executable.trim().trim_matches('"').to_string(),
            parameters: self.dialog_parameters.trim().to_string(),
            working_directory: self.dialog_working_directory.trim().to_string(),
        };
        let edit_index = match self.mode {
            AppMode::EditConfig { index } => Some(index),
            _ => None,
        };
        self.commit_entry(crate::config::Entry::Program(program), edit_index)
    }

    pub fn save_group_dialog(&mut self) -> bool {
        if self.dialog_name.trim().is_empty() {
            self.dialog_error = Some("Name is required.".into());
            return false;
        }
        if self.dialog_members.is_empty() {
            self.dialog_error = Some("At least one member is required.".into());
            return false;
        }

        let group = crate::config::RunGroup {
            name: self.dialog_name.trim().to_string(),
            caption: self.dialog_caption.trim().to_string(),
            members: self.dialog_members.clone(),
        };
        let edit_index = match self.mode {
            AppMode::EditGroup { index } => Some(index),
            _ => None,
        };
        self.commit_entry(crate::config::Entry::Group(group), edit_index)
    }

    /// Shared tail of both dialog saves: uniqueness check, insert/replace,
    /// cascade-rename of group member references, and persist to disk.
    /// On failure, sets `dialog_error` and returns false.
    fn commit_entry(&mut self, entry: crate::config::Entry, edit_index: Option<usize>) -> bool {
        let new_name = crate::config::entry_name(&entry).to_string();

        // Case-insensitive, like the overlay's filter: "Foo" next to "foo"
        // could not be told apart when typing.
        // An edit that keeps its name is never a collision: a config from
        // before this rule may hold "Foo" and "foo", and both must stay
        // editable.
        let prev_name = edit_index
            .and_then(|i| self.config.entries.get(i))
            .map(|e| crate::config::entry_name(e).to_string());
        let name_kept = prev_name.as_deref() == Some(new_name.as_str());
        let new_name_lower = new_name.to_lowercase();
        let collides = !name_kept
            && self.config.entries.iter().enumerate().any(|(i, e)| {
                edit_index != Some(i) && crate::config::entry_name(e).to_lowercase() == new_name_lower
            });
        if collides {
            self.dialog_error = Some("Name already used by another entry.".into());
            return false;
        }

        // Keep the old list so a failed save leaves memory matching the disk;
        // otherwise a retry would collide with the entry it just added.
        let before = self.config.entries.clone();

        match edit_index {
            Some(index) if index < self.config.entries.len() => self.config.entries[index] = entry,
            Some(_) => {
                self.dialog_error = Some("The entry being edited no longer exists.".into());
                return false;
            }
            None => self.config.entries.push(entry),
        }

        if let Some(prev) = prev_name {
            crate::config::cascade_rename(&mut self.config.entries, &prev, &new_name);
        }

        if let Err(e) = config::save_config(&self.config) {
            self.config.entries = before;
            self.dialog_error = Some(format!("Failed to save: {}", e));
            return false;
        }
        true
    }

    /// Remove the entry at `index`, cascade-remove references to it from
    /// groups, and persist the config. If the save fails nothing is removed.
    pub fn delete_entry(&mut self, index: usize) -> Result<(), String> {
        let deleted_name = self
            .config
            .entries
            .get(index)
            .map(|e| crate::config::entry_name(e).to_string());
        let Some(name) = deleted_name else {
            return Ok(());
        };
        let before = self.config.entries.clone();
        self.config.entries.remove(index);
        crate::config::cascade_delete(&mut self.config.entries, &name);
        if let Err(e) = config::save_config(&self.config) {
            self.config.entries = before;
            return Err(format!("Failed to save: {}", e));
        }
        Ok(())
    }

    /// Switch the global hotkey to what the config says. The new binding is
    /// registered *before* the old one is released, so a binding that another
    /// program owns leaves the working one in place.
    pub fn reregister_hotkey(&mut self) -> Result<(), String> {
        let new = crate::hotkey::hotkey_from_config(&self.config);
        if new.id() == self.hotkey.id() {
            if !self.hotkey_registered {
                self.hotkey_manager.register(new).map_err(|e| e.to_string())?;
                self.hotkey_registered = true;
            }
            return Ok(());
        }
        self.hotkey_manager.register(new).map_err(|e| e.to_string())?;
        if self.hotkey_registered {
            // Not fatal (the new binding is live), but the old key then stays
            // swallowed system-wide - leave a trace.
            if let Err(e) = self.hotkey_manager.unregister(self.hotkey) {
                crate::logfile::log(&format!("failed to unregister the previous hotkey: {}", e));
            }
        }
        self.hotkey = new;
        self.hotkey_registered = true;
        Ok(())
    }

    fn apply_mode_viewport_commands(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.mode_changed {
            return;
        }
        self.mode_changed = false;

        // The dialogs set a minimum size; it stays in force until cleared and
        // would otherwise clamp the 22px overlay (and the 1x1 idle window).
        // Vec2::ZERO is egui-winit's "no minimum".
        if !matches!(
            self.mode,
            AppMode::NewConfig | AppMode::EditConfig { .. } | AppMode::NewGroup | AppMode::EditGroup { .. }
        ) {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::Vec2::ZERO));
        }

        match &self.mode {
            AppMode::Idle => {
                // Don't use Visible(false) — it freezes the event loop on Windows.
                // Instead, park the window off-screen so events keep processing.
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1.0, 1.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    -10000.0, -10000.0,
                )));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::Normal,
                ));
            }
            AppMode::Input => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(self.config.overlay_width, 22.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    self.config.overlay_x, self.config.overlay_y,
                )));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                // Focus alone is denied when another process (e.g. the open
                // Start menu) holds the Windows foreground lock — keystrokes
                // would keep going to that window instead of the overlay.
                crate::focus::force_foreground(frame);
            }
            AppMode::NewConfig | AppMode::EditConfig { .. }
            | AppMode::NewGroup | AppMode::EditGroup { .. } => {
                // The group dialog needs room for its dropdown and member list.
                let height = if matches!(self.mode, AppMode::NewGroup | AppMode::EditGroup { .. }) {
                    400.0
                } else {
                    300.0
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(500.0, height)));
                ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(350.0, 250.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::Normal,
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    400.0, 300.0,
                )));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            AppMode::ConfigList => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(600.0, 400.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::Normal,
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    350.0, 250.0,
                )));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }

    fn handle_events(&mut self) {
        // Drain all queued tray menu events
        while let Ok(event) = self.menu_rx.try_recv() {
            if event.id == self.tray_state.open_id {
                self.set_mode(AppMode::Input);
            } else if event.id == self.tray_state.edit_id {
                self.set_mode(AppMode::ConfigList);
            } else if event.id == self.tray_state.quit_id {
                self.quit_requested = true;
            }
        }

        // Drain all queued hotkey events (only act on Pressed, ignore Released)
        while let Ok(event) = self.hotkey_rx.try_recv() {
            if event.id == self.hotkey.id() && event.state == HotKeyState::Pressed {
                match self.mode {
                    AppMode::Idle => self.set_mode(AppMode::Input),
                    AppMode::Input => {
                        // Re-pressing the hotkey while the overlay is visible must not hide it.
                        // Raise the window and re-focus the text input; preserve typed text.
                        self.focus_requested = true;
                        self.needs_focus = true;
                    }
                    _ => self.focus_requested = true,
                }
            }
        }
    }
}

impl eframe::App for KeykoffApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Drain events before applying viewport commands so a hotkey-triggered
        // mode change takes effect in this same frame: the foreground-forcing
        // in apply_mode_viewport_commands works best while the user's hotkey
        // input is fresh (Windows' foreground-lock heuristics are time-based).
        self.handle_events();
        self.apply_mode_viewport_commands(ctx, frame);

        if self.focus_requested {
            self.focus_requested = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            crate::focus::force_foreground(frame);
        }

        // Intercept window close: hide instead of quit, unless quit was requested
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.quit_requested {
                // Let the close proceed — don't cancel
                return;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.set_mode(AppMode::Idle);
            return;
        }

        // Handle quit from tray
        if self.quit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let mode = self.mode.clone();
        match mode {
            AppMode::Idle => {
                // Keep polling events while hidden
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
            AppMode::Input => {
                ui::input_overlay::show(self, ctx);
            }
            AppMode::NewConfig | AppMode::EditConfig { .. } => {
                ui::config_dialog::show(self, ctx);
            }
            AppMode::NewGroup | AppMode::EditGroup { .. } => {
                ui::group_dialog::show(self, ctx);
            }
            AppMode::ConfigList => {
                ui::config_list::show(self, ctx);
            }
        }
    }
}
