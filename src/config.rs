use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const OVERLAY_WIDTH_MIN: f32 = 100.0;
pub const OVERLAY_WIDTH_MAX: f32 = 2000.0;
/// Overlay x/y are kept within +/- this many pixels (negative = a monitor
/// left of or above the primary one).
pub const OVERLAY_POS_LIMIT: f32 = 20000.0;

/// True when startup found a config.json it could neither use nor back up.
/// While set, `save_config` refuses to write over that file until a backup
/// succeeds: the notice alone would be the only thing between a transient
/// read failure (file locked at login) and the loss of every entry.
static ORIGINAL_NOT_BACKED_UP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunConfig {
    pub name: String,
    #[serde(default)]
    pub caption: String,
    pub executable: String,
    // Defaulted so a hand-edited entry that leaves these out doesn't fail the
    // whole file (deserialization of AppConfig is all-or-nothing).
    #[serde(default)]
    pub parameters: String,
    #[serde(default)]
    pub working_directory: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunGroup {
    pub name: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    Program(RunConfig),
    Group(RunGroup),
}

impl<'de> serde::Deserialize<'de> for Entry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let mut value = serde_json::Value::deserialize(deserializer)?;
        if let Some(obj) = value.as_object_mut() {
            if !obj.contains_key("kind") {
                obj.insert("kind".into(), serde_json::Value::String("program".into()));
            }
        }
        // Re-deserialize through a private helper enum that uses the standard tagged-enum derivation.
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "lowercase")]
        enum Helper {
            Program(RunConfig),
            Group(RunGroup),
        }
        let h: Helper = serde_json::from_value(value).map_err(serde::de::Error::custom)?;
        Ok(match h {
            Helper::Program(p) => Entry::Program(p),
            Helper::Group(g) => Entry::Group(g),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(default = "default_overlay_x")]
    pub overlay_x: f32,
    #[serde(default = "default_overlay_y")]
    pub overlay_y: f32,
    #[serde(default = "default_overlay_width")]
    pub overlay_width: f32,
    #[serde(default = "default_hotkey_key")]
    pub hotkey_key: String,
    #[serde(default = "default_true")]
    pub hotkey_alt: bool,
    #[serde(default)]
    pub hotkey_ctrl: bool,
}

fn default_overlay_x() -> f32 {
    100.0
}

fn default_overlay_y() -> f32 {
    100.0
}

fn default_overlay_width() -> f32 {
    400.0
}

fn default_hotkey_key() -> String {
    "F10".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            overlay_x: default_overlay_x(),
            overlay_y: default_overlay_y(),
            overlay_width: default_overlay_width(),
            hotkey_key: default_hotkey_key(),
            hotkey_alt: true,
            hotkey_ctrl: false,
        }
    }
}

impl AppConfig {
    /// Repair values that the UI would never write but a hand-edited file can
    /// contain, so the rest of the app can rely on them: finite overlay
    /// geometry, a known hotkey key, and at least one hotkey modifier (a bare
    /// F-key as a global hotkey would hijack that key system-wide).
    pub fn normalize(&mut self) {
        if !self.overlay_x.is_finite() {
            self.overlay_x = default_overlay_x();
        }
        if !self.overlay_y.is_finite() {
            self.overlay_y = default_overlay_y();
        }
        if !self.overlay_width.is_finite() {
            self.overlay_width = default_overlay_width();
        }
        self.overlay_width = self.overlay_width.clamp(OVERLAY_WIDTH_MIN, OVERLAY_WIDTH_MAX);
        self.overlay_x = self.overlay_x.clamp(-OVERLAY_POS_LIMIT, OVERLAY_POS_LIMIT);
        self.overlay_y = self.overlay_y.clamp(-OVERLAY_POS_LIMIT, OVERLAY_POS_LIMIT);

        let key = self.hotkey_key.trim().to_uppercase();
        self.hotkey_key = if crate::hotkey::AVAILABLE_KEYS.contains(&key.as_str()) {
            key
        } else {
            default_hotkey_key()
        };
        if !self.hotkey_alt && !self.hotkey_ctrl {
            self.hotkey_alt = true;
        }
    }
}

pub fn config_dir() -> PathBuf {
    let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    path.push("keykoff");
    path
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// Loads the config. The second value is a notice for the user when the file
/// existed but could not be used (shown in the settings window, since the
/// release build has no console).
pub fn load_config() -> (AppConfig, Option<String>) {
    let (config, notice, not_backed_up) = load_with_backup_state(&config_path());
    ORIGINAL_NOT_BACKED_UP.store(not_backed_up, std::sync::atomic::Ordering::Relaxed);
    if let Some(n) = &notice {
        crate::logfile::log(n);
    }
    (config, notice)
}

#[cfg(test)]
pub fn load_config_from(path: &Path) -> (AppConfig, Option<String>) {
    let (config, notice, _) = load_with_backup_state(path);
    (config, notice)
}

/// Reads the file, waiting out a short-lived lock. keykoff autostarts at
/// login, which is exactly when a virus scanner or sync client may hold the
/// file open exclusively for a moment.
fn read_retrying(path: &Path) -> std::io::Result<Vec<u8>> {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    let mut attempts_left = 5;
    loop {
        match std::fs::read(path) {
            Err(e)
                if attempts_left > 0
                    && matches!(
                        e.raw_os_error(),
                        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
                    ) =>
            {
                attempts_left -= 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

/// The third value is true when the file was unusable *and* could not be
/// backed up, i.e. the only copy of the user's entries is still in place.
fn load_with_backup_state(path: &Path) -> (AppConfig, Option<String>, bool) {
    if !path.exists() {
        return (AppConfig::default(), None, false);
    }
    let problem = match read_retrying(path) {
        Ok(bytes) => {
            // Tolerate a UTF-8 BOM (Notepad and PowerShell like to add one).
            let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
            match serde_json::from_slice::<AppConfig>(body) {
                Ok(mut config) => {
                    config.normalize();
                    return (config, None, false);
                }
                Err(e) => format!("could not be parsed ({})", e),
            }
        }
        Err(e) => format!("could not be read ({})", e),
    };
    // An unusable file must not be silently discarded: the next save would
    // overwrite it and lose all entries. Keep a backup, for read failures
    // (locked, access denied) as much as for parse failures.
    let backup = backup_unusable(path);
    let notice = match &backup {
        Some(backup) => format!(
            "{} {}. Defaults were loaded; the original was copied to {}.",
            path.display(),
            problem,
            backup.display()
        ),
        None => format!(
            "{} {}. Defaults were loaded and no backup could be made - nothing will be saved over the file until a backup succeeds.",
            path.display(),
            problem
        ),
    };
    (AppConfig::default(), Some(notice), backup.is_none())
}

/// Second chance for a backup that failed at startup, taken right before the
/// first save. Refuses (with a message for the user) if the original is still
/// there and still can't be copied.
fn ensure_original_backed_up(path: &Path) -> Result<Option<PathBuf>, String> {
    if !path.exists() {
        return Ok(None);
    }
    match backup_unusable(path) {
        Some(backup) => Ok(Some(backup)),
        None => Err(format!(
            "{} could not be loaded at startup and still can't be backed up, so it is not being overwritten. Move or delete that file, then try again.",
            path.display()
        )),
    }
}

/// Copies an unusable config to `config.json.bak`, or `config.json.bak.N` if
/// that name is taken by a *different* file, so a second bad start can't
/// replace an earlier (possibly better) backup. Returns the backup's path.
fn backup_unusable(path: &Path) -> Option<PathBuf> {
    let current = std::fs::read(path).ok();
    let candidates = std::iter::once(path.with_extension("json.bak"))
        .chain((1..100).map(|n| path.with_extension(format!("json.bak.{}", n))));
    for candidate in candidates {
        if candidate.exists() {
            // Already backed up on an earlier start: don't pile up copies.
            if current.is_some() && std::fs::read(&candidate).ok() == current {
                return Some(candidate);
            }
            continue;
        }
        return std::fs::copy(path, &candidate).ok().map(|_| candidate);
    }
    None
}

pub fn save_config(config: &AppConfig) -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::atomic::Ordering;
    let path = config_path();
    if ORIGINAL_NOT_BACKED_UP.load(Ordering::Relaxed) {
        // Logged here, not in the helper: tests call the helper and must not
        // write to the real keykoff.log.
        if let Some(backup) = ensure_original_backed_up(&path)? {
            crate::logfile::log(&format!(
                "{} backed up to {} before the first save",
                path.display(),
                backup.display()
            ));
        }
        ORIGINAL_NOT_BACKED_UP.store(false, Ordering::Relaxed);
    }
    save_config_to(&path, config)
}

/// Writes to a temp file and renames it over the target, so a crash or power
/// loss mid-write can't leave a truncated config behind.
pub fn save_config_to(path: &Path, config: &AppConfig) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(config)?;
    let tmp = path.with_extension("json.tmp");
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

pub fn entry_name(entry: &Entry) -> &str {
    match entry {
        Entry::Program(p) => &p.name,
        Entry::Group(g) => &g.name,
    }
}

pub fn entry_caption(entry: &Entry) -> &str {
    match entry {
        Entry::Program(p) => &p.caption,
        Entry::Group(g) => &g.caption,
    }
}

pub fn find_by_name(entries: &[Entry], name: &str) -> Option<usize> {
    entries.iter().position(|e| entry_name(e) == name)
}

pub fn cascade_rename(entries: &mut [Entry], old_name: &str, new_name: &str) {
    if old_name == new_name {
        return;
    }
    for entry in entries.iter_mut() {
        if let Entry::Group(g) = entry {
            for m in g.members.iter_mut() {
                if m == old_name {
                    *m = new_name.to_string();
                }
            }
        }
    }
}

pub fn cascade_delete(entries: &mut [Entry], name: &str) {
    for entry in entries.iter_mut() {
        if let Entry::Group(g) = entry {
            g.members.retain(|m| m != name);
        }
    }
}

/// Returns true iff adding `candidate` to `editing_group_name`'s members would
/// create a cycle (i.e., `candidate` is the group itself, or transitively
/// reaches it via group members).
pub fn would_cycle(entries: &[Entry], editing_group_name: &str, candidate: &str) -> bool {
    if candidate == editing_group_name {
        return true;
    }
    let mut stack = vec![candidate.to_string()];
    let mut visited = std::collections::HashSet::new();
    while let Some(name) = stack.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        if name == editing_group_name {
            return true;
        }
        if let Some(idx) = find_by_name(entries, &name) {
            if let Entry::Group(g) = &entries[idx] {
                for m in &g.members {
                    stack.push(m.clone());
                }
            }
        }
    }
    false
}

/// Walks the entry at `start_index` depth-first. If it's a `Program`, returns
/// `[start_index]`. If it's a `Group`, returns the deduped list of program
/// indices reachable transitively through its `members`. Cycles are skipped via
/// a visited-set; unknown member names are skipped silently.
pub fn flatten_group_to_programs(entries: &[Entry], start_index: usize) -> Vec<usize> {
    let mut result = Vec::new();
    let mut seen_indices = std::collections::HashSet::new();
    let mut visited_names = std::collections::HashSet::new();
    let mut stack: Vec<usize> = vec![start_index];

    while let Some(idx) = stack.pop() {
        if idx >= entries.len() {
            continue;
        }
        let name = entry_name(&entries[idx]).to_string();
        if !visited_names.insert(name) {
            continue;
        }
        match &entries[idx] {
            Entry::Program(_) => {
                if seen_indices.insert(idx) {
                    result.push(idx);
                }
            }
            Entry::Group(g) => {
                // Push members in reverse so that the first member is processed first.
                for member in g.members.iter().rev() {
                    if let Some(member_idx) = find_by_name(entries, member) {
                        stack.push(member_idx);
                    }
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_entry_without_kind_loads_as_program() {
        let json = r#"{"name":"foo","caption":"","executable":"x.exe","parameters":"","working_directory":""}"#;
        let entry: Entry = serde_json::from_str(json).unwrap();
        match entry {
            Entry::Program(p) => assert_eq!(p.name, "foo"),
            _ => panic!("expected Program, got {:?}", entry),
        }
    }

    #[test]
    fn entry_with_kind_program_loads_as_program() {
        let json = r#"{"kind":"program","name":"foo","caption":"","executable":"x.exe","parameters":"","working_directory":""}"#;
        let entry: Entry = serde_json::from_str(json).unwrap();
        assert!(matches!(entry, Entry::Program(_)));
    }

    #[test]
    fn entry_with_kind_group_loads_as_group() {
        let json = r#"{"kind":"group","name":"g","caption":"","members":["a","b"]}"#;
        let entry: Entry = serde_json::from_str(json).unwrap();
        match entry {
            Entry::Group(g) => {
                assert_eq!(g.name, "g");
                assert_eq!(g.members, vec!["a".to_string(), "b".to_string()]);
            }
            _ => panic!("expected Group, got {:?}", entry),
        }
    }

    #[test]
    fn group_round_trip() {
        let g = Entry::Group(RunGroup {
            name: "g".into(),
            caption: "c".into(),
            members: vec!["a".into()],
        });
        let s = serde_json::to_string(&g).unwrap();
        assert!(s.contains(r#""kind":"group""#));
        match serde_json::from_str::<Entry>(&s).unwrap() {
            Entry::Group(g) => {
                assert_eq!(g.name, "g");
                assert_eq!(g.caption, "c");
                assert_eq!(g.members, vec!["a".to_string()]);
            }
            other => panic!("expected Group, got {:?}", other),
        }
    }

    #[test]
    fn program_round_trip_writes_kind() {
        let p = Entry::Program(RunConfig {
            name: "p".into(),
            caption: "cap".into(),
            executable: "p.exe".into(),
            parameters: "-x".into(),
            working_directory: "C:\\w".into(),
        });
        let s = serde_json::to_string(&p).unwrap();
        assert!(s.contains(r#""kind":"program""#));
        match serde_json::from_str::<Entry>(&s).unwrap() {
            Entry::Program(p) => {
                assert_eq!(p.name, "p");
                assert_eq!(p.caption, "cap");
                assert_eq!(p.executable, "p.exe");
                assert_eq!(p.parameters, "-x");
                assert_eq!(p.working_directory, "C:\\w");
            }
            other => panic!("expected Program, got {:?}", other),
        }
    }

    #[test]
    fn program_missing_optional_fields_loads() {
        let entry: Entry = serde_json::from_str(r#"{"name":"x","executable":"x.exe"}"#).unwrap();
        match entry {
            Entry::Program(p) => {
                assert_eq!(p.parameters, "");
                assert_eq!(p.working_directory, "");
            }
            other => panic!("expected Program, got {:?}", other),
        }
    }

    #[test]
    fn legacy_whole_config_loads_with_defaults() {
        // The very first config format: entries without `kind`, and none of
        // the overlay_* / hotkey_* fields.
        let json = r#"{"entries":[{"name":"foo","executable":"x.exe","parameters":"","working_directory":""}]}"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.entries.len(), 1);
        assert!(matches!(c.entries[0], Entry::Program(_)));
        assert_eq!(c.overlay_x, 100.0);
        assert_eq!(c.overlay_y, 100.0);
        assert_eq!(c.overlay_width, 400.0);
        assert_eq!(c.hotkey_key, "F10");
        assert!(c.hotkey_alt);
        assert!(!c.hotkey_ctrl);
    }

    #[test]
    fn empty_object_loads_as_defaults() {
        let c: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(c.entries.is_empty());
        assert_eq!(c.hotkey_key, "F10");
    }

    #[test]
    fn normalize_repairs_hotkey_and_geometry() {
        let mut c = AppConfig::default();
        c.hotkey_key = "f5".into();
        c.hotkey_alt = false;
        c.hotkey_ctrl = false;
        c.overlay_x = f32::NAN;
        c.overlay_width = 5.0;
        c.normalize();
        assert_eq!(c.hotkey_key, "F5");
        assert!(c.hotkey_alt, "a bare key must never be registered");
        assert_eq!(c.overlay_x, 100.0);
        assert_eq!(c.overlay_width, OVERLAY_WIDTH_MIN);

        c.hotkey_key = "F13".into();
        c.hotkey_alt = false;
        c.hotkey_ctrl = true;
        c.normalize();
        assert_eq!(c.hotkey_key, "F10");
        assert!(!c.hotkey_alt && c.hotkey_ctrl, "a valid modifier choice is kept");
    }

    /// A fresh directory per test so parallel tests can't collide.
    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("keykoff-test-{}-{}", std::process::id(), test));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("save-load");
        let path = dir.join("config.json");
        let mut c = AppConfig::default();
        c.entries = vec![make_program("a"), make_group("g", &["a"])];
        c.overlay_x = -1920.0;
        c.hotkey_key = "F7".into();
        save_config_to(&path, &c).unwrap();
        assert!(!path.with_extension("json.tmp").exists(), "temp file is renamed away");

        let (loaded, notice) = load_config_from(&path);
        assert!(notice.is_none());
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.overlay_x, -1920.0);
        assert_eq!(loaded.hotkey_key, "F7");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_loads_defaults_without_notice() {
        let dir = temp_dir("missing");
        let (c, notice) = load_config_from(&dir.join("config.json"));
        assert!(c.entries.is_empty());
        assert!(notice.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn utf8_bom_is_tolerated() {
        let dir = temp_dir("bom");
        let path = dir.join("config.json");
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(br#"{"entries":[{"name":"a","executable":"a.exe"}]}"#);
        std::fs::write(&path, bytes).unwrap();
        let (c, notice) = load_config_from(&path);
        assert!(notice.is_none());
        assert_eq!(c.entries.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unusable_file_is_backed_up_without_clobbering() {
        let dir = temp_dir("backup");
        let path = dir.join("config.json");
        let bak = dir.join("config.json.bak");
        let bak1 = dir.join("config.json.bak.1");

        // Not UTF-8 at all (e.g. saved as UTF-16).
        std::fs::write(&path, [0xFF, 0xFE, b'{', 0x00]).unwrap();
        let (c, notice) = load_config_from(&path);
        assert!(c.entries.is_empty());
        assert!(notice.unwrap().contains("config.json.bak"));
        assert_eq!(std::fs::read(&bak).unwrap(), [0xFF, 0xFE, b'{', 0x00]);

        // Same broken file again: no second copy.
        let _ = load_config_from(&path);
        assert!(!bak1.exists());

        // A different broken file must not replace the first backup.
        std::fs::write(&path, b"{ not json").unwrap();
        let _ = load_config_from(&path);
        assert_eq!(std::fs::read(&bak).unwrap(), [0xFF, 0xFE, b'{', 0x00]);
        assert_eq!(std::fs::read(&bak1).unwrap(), b"{ not json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn original_that_cannot_be_backed_up_blocks_saving_over_it() {
        // A directory named config.json: exists, can't be read, can't be copied.
        let dir = temp_dir("unbacked");
        let path = dir.join("config.json");
        std::fs::create_dir_all(&path).unwrap();

        let (c, notice, not_backed_up) = load_with_backup_state(&path);
        assert!(c.entries.is_empty());
        assert!(not_backed_up);
        assert!(notice.unwrap().contains("no backup could be made"));
        assert!(ensure_original_backed_up(&path).is_err());

        // Once the user has moved it out of the way, saving is allowed again.
        std::fs::remove_dir_all(&path).unwrap();
        assert!(ensure_original_backed_up(&path).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_backup_is_retried_before_the_first_save() {
        let dir = temp_dir("late-backup");
        let path = dir.join("config.json");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(ensure_original_backed_up(&path).is_ok());
        assert_eq!(std::fs::read(dir.join("config.json.bak")).unwrap(), b"{ not json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_clamps_overlay_position() {
        let mut c = AppConfig { overlay_x: 1.0e30, overlay_y: -1.0e30, ..Default::default() };
        c.normalize();
        assert_eq!(c.overlay_x, OVERLAY_POS_LIMIT);
        assert_eq!(c.overlay_y, -OVERLAY_POS_LIMIT);
    }

    fn group_members(entry: &Entry) -> &[String] {
        match entry {
            Entry::Group(g) => &g.members,
            other => panic!("expected Group, got {:?}", other),
        }
    }

    fn make_program(name: &str) -> Entry {
        Entry::Program(RunConfig {
            name: name.into(),
            caption: String::new(),
            executable: format!("{}.exe", name),
            parameters: String::new(),
            working_directory: String::new(),
        })
    }

    fn make_group(name: &str, members: &[&str]) -> Entry {
        Entry::Group(RunGroup {
            name: name.into(),
            caption: String::new(),
            members: members.iter().map(|s| s.to_string()).collect(),
        })
    }

    #[test]
    fn find_by_name_returns_index_when_present() {
        let entries = vec![make_program("a"), make_group("g", &["a"]), make_program("b")];
        assert_eq!(find_by_name(&entries, "g"), Some(1));
        assert_eq!(find_by_name(&entries, "b"), Some(2));
    }

    #[test]
    fn find_by_name_returns_none_when_missing() {
        let entries = vec![make_program("a")];
        assert_eq!(find_by_name(&entries, "missing"), None);
    }

    #[test]
    fn cascade_rename_updates_group_members() {
        let mut entries = vec![
            make_program("a"),
            make_program("b"),
            make_group("g", &["a", "b"]),
        ];
        cascade_rename(&mut entries, "a", "a2");
        if let Entry::Group(g) = &entries[2] {
            assert_eq!(g.members, vec!["a2".to_string(), "b".to_string()]);
        } else {
            panic!("expected group at index 2");
        }
    }

    #[test]
    fn cascade_rename_no_op_when_name_not_referenced() {
        let mut entries = vec![make_program("a"), make_group("g", &["b"])];
        cascade_rename(&mut entries, "a", "a2");
        assert_eq!(group_members(&entries[1]), ["b"]);
        // The program entry itself is not touched by the cascade.
        assert_eq!(entry_name(&entries[0]), "a");
    }

    #[test]
    fn cascade_rename_same_name_is_a_no_op() {
        let mut entries = vec![make_program("a"), make_group("g", &["a", "b"])];
        cascade_rename(&mut entries, "a", "a");
        assert_eq!(group_members(&entries[1]), ["a", "b"]);
    }

    #[test]
    fn cascade_rename_of_a_group_updates_groups_referencing_it() {
        let mut entries = vec![make_group("inner", &[]), make_group("outer", &["inner", "inner"])];
        cascade_rename(&mut entries, "inner", "in2");
        assert_eq!(group_members(&entries[1]), ["in2", "in2"]);
    }

    #[test]
    fn cascade_rename_updates_multiple_groups() {
        let mut entries = vec![
            make_program("a"),
            make_group("g1", &["a"]),
            make_group("g2", &["a", "x"]),
        ];
        cascade_rename(&mut entries, "a", "a2");
        assert_eq!(group_members(&entries[1]), ["a2"]);
        assert_eq!(group_members(&entries[2]), ["a2", "x"]);
    }

    #[test]
    fn cascade_delete_removes_name_from_group_members() {
        let mut entries = vec![make_group("g", &["a", "b", "c"])];
        cascade_delete(&mut entries, "b");
        assert_eq!(group_members(&entries[0]), ["a", "c"]);
    }

    #[test]
    fn cascade_delete_removes_duplicate_members() {
        let mut entries = vec![make_group("g", &["a", "b", "a"])];
        cascade_delete(&mut entries, "a");
        assert_eq!(group_members(&entries[0]), ["b"]);
    }

    #[test]
    fn cascade_delete_can_leave_group_empty() {
        let mut entries = vec![make_group("g", &["a"])];
        cascade_delete(&mut entries, "a");
        assert!(group_members(&entries[0]).is_empty());
    }

    #[test]
    fn cascade_delete_no_op_when_name_absent() {
        let mut entries = vec![make_group("g", &["a"])];
        cascade_delete(&mut entries, "z");
        assert_eq!(group_members(&entries[0]), ["a"]);
    }

    #[test]
    fn would_cycle_diamond_is_not_a_cycle() {
        let entries = vec![
            make_program("c"),
            make_group("a", &["c"]),
            make_group("b", &["c"]),
            make_group("g", &["a", "b"]),
        ];
        assert!(!would_cycle(&entries, "g", "c"));
        assert!(!would_cycle(&entries, "g", "a"));
    }

    #[test]
    fn would_cycle_long_chain() {
        let entries = vec![
            make_group("g1", &["g2"]),
            make_group("g2", &["g3"]),
            make_group("g3", &["g4"]),
            make_group("g4", &[]),
        ];
        assert!(would_cycle(&entries, "g4", "g1"));
    }

    #[test]
    fn would_cycle_terminates_on_preexisting_cycle() {
        let entries = vec![make_group("x", &["y"]), make_group("y", &["x"]), make_group("g", &[])];
        assert!(!would_cycle(&entries, "g", "x"));
    }

    #[test]
    fn flatten_keeps_member_order_through_nested_groups() {
        let entries = vec![
            make_program("a"),
            make_program("b"),
            make_program("c"),
            make_group("g1", &["a"]),
            make_group("g", &["g1", "b", "c"]),
        ];
        assert_eq!(flatten_group_to_programs(&entries, 4), vec![0, 1, 2]);
    }

    #[test]
    fn flatten_out_of_range_index_is_empty() {
        assert!(flatten_group_to_programs(&[], 5).is_empty());
    }

    #[test]
    fn would_cycle_self_reference() {
        let entries = vec![make_group("g", &[])];
        // Adding "g" to its own members is a cycle.
        assert!(would_cycle(&entries, "g", "g"));
    }

    #[test]
    fn would_cycle_program_member_is_safe() {
        let entries = vec![make_program("a"), make_group("g", &[])];
        assert!(!would_cycle(&entries, "g", "a"));
    }

    #[test]
    fn would_cycle_indirect() {
        // g1 contains g2; adding g1 to g2's members would form a cycle.
        let entries = vec![make_group("g1", &["g2"]), make_group("g2", &[])];
        assert!(would_cycle(&entries, "g2", "g1"));
    }

    #[test]
    fn would_cycle_unrelated_group_is_safe() {
        let entries = vec![make_group("g1", &[]), make_group("g2", &[])];
        assert!(!would_cycle(&entries, "g1", "g2"));
    }

    #[test]
    fn would_cycle_unknown_candidate_is_safe() {
        let entries = vec![make_group("g", &[])];
        assert!(!would_cycle(&entries, "g", "missing"));
    }

    #[test]
    fn flatten_returns_indices_of_programs_only() {
        let entries = vec![
            make_program("a"),
            make_program("b"),
            make_group("g", &["a", "b"]),
        ];
        let result = flatten_group_to_programs(&entries, 2);
        assert_eq!(result, vec![0, 1]);
    }

    #[test]
    fn flatten_dedups_programs_reachable_via_multiple_paths() {
        // g1 -> [a, g2]; g2 -> [a]; flatten g1 should yield [a] once.
        let entries = vec![
            make_program("a"),
            make_group("g1", &["a", "g2"]),
            make_group("g2", &["a"]),
        ];
        let result = flatten_group_to_programs(&entries, 1);
        assert_eq!(result, vec![0]);
    }

    #[test]
    fn flatten_skips_unknown_member_names() {
        let entries = vec![make_program("a"), make_group("g", &["a", "missing"])];
        let result = flatten_group_to_programs(&entries, 1);
        assert_eq!(result, vec![0]);
    }

    #[test]
    fn flatten_handles_cycles_without_infinite_loop() {
        // Hand-crafted cycle: g1 -> g2 -> g1; should return no programs and not loop.
        let entries = vec![
            make_group("g1", &["g2"]),
            make_group("g2", &["g1"]),
        ];
        let result = flatten_group_to_programs(&entries, 0);
        assert_eq!(result, Vec::<usize>::new());
    }

    #[test]
    fn flatten_called_on_program_index_returns_just_that_index() {
        let entries = vec![make_program("a")];
        let result = flatten_group_to_programs(&entries, 0);
        assert_eq!(result, vec![0]);
    }
}
