use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::GlobalHotKeyManager;

use crate::config::AppConfig;

pub const AVAILABLE_KEYS: &[&str] = &[
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

pub fn code_from_name(name: &str) -> Code {
    match name {
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        _ => Code::F10,
    }
}

pub fn modifiers_from_config(config: &AppConfig) -> Modifiers {
    let mut mods = Modifiers::empty();
    if config.hotkey_alt {
        mods |= Modifiers::ALT;
    }
    if config.hotkey_ctrl {
        mods |= Modifiers::CONTROL;
    }
    // Never a bare key: as a global hotkey it would swallow that key in every
    // application. `AppConfig::normalize` already guarantees a modifier for
    // loaded configs; this covers any other path.
    if mods.is_empty() {
        mods = Modifiers::ALT;
    }
    mods
}

pub fn hotkey_from_config(config: &AppConfig) -> HotKey {
    HotKey::new(Some(modifiers_from_config(config)), code_from_name(&config.hotkey_key))
}

/// Human-readable form of the configured binding, e.g. `CTRL+ALT+F10`.
pub fn describe(config: &AppConfig) -> String {
    let mods = if config.hotkey_alt && config.hotkey_ctrl {
        "CTRL+ALT"
    } else if config.hotkey_ctrl {
        "CTRL"
    } else {
        "ALT"
    };
    format!("{}+{}", mods, config.hotkey_key)
}

/// Returns the manager, the configured binding, and whether registering it
/// succeeded.
pub fn create_hotkey_manager(config: &AppConfig) -> (GlobalHotKeyManager, HotKey, bool) {
    let manager = GlobalHotKeyManager::new().expect("failed to create global hotkey manager");
    let hotkey = hotkey_from_config(config);
    // Registration can fail if another app owns the binding. Don't panic —
    // the release build has no console, so a panic here is an invisible
    // startup death. The tray menu still works, and the user can pick a
    // different binding in the Hotkey tab (which re-registers and shows that
    // the current one is inactive).
    let registered = match manager.register(hotkey) {
        Ok(()) => true,
        Err(e) => {
            crate::logfile::log(&format!("failed to register hotkey {}: {}", describe(config), e));
            false
        }
    };
    (manager, hotkey, registered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_without_modifiers_never_yields_a_bare_key() {
        let mut config = AppConfig::default();
        config.hotkey_alt = false;
        config.hotkey_ctrl = false;
        assert_eq!(modifiers_from_config(&config), Modifiers::ALT);
        assert_eq!(hotkey_from_config(&config).mods, Modifiers::ALT);
    }

    #[test]
    fn every_offered_key_maps_to_its_own_code() {
        let codes: std::collections::HashSet<String> = AVAILABLE_KEYS
            .iter()
            .map(|k| format!("{:?}", code_from_name(k)))
            .collect();
        assert_eq!(codes.len(), AVAILABLE_KEYS.len());
        for key in AVAILABLE_KEYS {
            assert_eq!(format!("{:?}", code_from_name(key)), *key);
        }
    }

    #[test]
    fn describe_names_the_modifiers() {
        let mut config = AppConfig::default();
        assert_eq!(describe(&config), "ALT+F10");
        config.hotkey_ctrl = true;
        assert_eq!(describe(&config), "CTRL+ALT+F10");
        config.hotkey_alt = false;
        config.hotkey_key = "F3".into();
        assert_eq!(describe(&config), "CTRL+F3");
    }
}
