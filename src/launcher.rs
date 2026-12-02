use crate::config::RunConfig;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

const ERROR_ELEVATION_REQUIRED: i32 = 740;

pub fn launch(entry: &RunConfig) -> Result<(), String> {
    if has_extension(&entry.executable, &["ps1"]) {
        // CreateProcess can't run a script; say how to do it instead of
        // surfacing "not a valid Win32 application".
        return Err(
            "PowerShell scripts can't be started directly. Set Executable to powershell.exe \
             and Parameters to: -File \"<path to script>\""
                .into(),
        );
    }

    let mut cmd = Command::new(&entry.executable);

    let args = split_args(&entry.parameters);
    if !args.is_empty() {
        cmd.args(&args);
    }

    if !entry.working_directory.is_empty() {
        let wd = std::path::Path::new(&entry.working_directory);
        if !wd.is_dir() {
            return Err(format!(
                "Working directory does not exist or is not a directory: {}",
                entry.working_directory
            ));
        }
        cmd.current_dir(wd);
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NEW_CONSOLE: u32 = 0x00000010;
        // Keykoff has no console of its own. A detached child gets none
        // either, which is right for GUI programs but makes console programs
        // (file managers, shells, anything built for a terminal) exit at once
        // because their standard handles are missing. Those get a console
        // window of their own instead.
        let console = if wants_console(&entry.executable) {
            CREATE_NEW_CONSOLE
        } else {
            DETACHED_PROCESS
        };
        // CREATE_NEW_PROCESS_GROUP is ignored together with CREATE_NEW_CONSOLE,
        // so Ctrl+C keeps working in the new console.
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | console);
    }

    cmd.spawn().map_err(|e| {
        if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) {
            format!(
                "Failed to launch '{}': it requires administrator rights, which keykoff can't request.",
                entry.executable
            )
        } else {
            format!("Failed to launch '{}': {}", entry.executable, e)
        }
    })?;
    Ok(())
}

/// Splits a parameter string on whitespace, keeping double-quoted stretches
/// together and dropping the quotes: `"C:\My Docs\a.txt" --x` is two
/// arguments. Backslashes are literal (they are path separators far more often
/// than escapes here). `Command` re-quotes each argument as needed.
pub fn split_args(parameters: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    // Distinguishes an explicit empty argument (`""`) from no argument.
    let mut has_token = false;
    for c in parameters.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
            has_token = true;
        } else if c.is_whitespace() && !in_quotes {
            if has_token {
                args.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(c);
            has_token = true;
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

fn has_extension(path: &str, extensions: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

/// Whether the program needs a console window of its own.
pub fn wants_console(executable: &str) -> bool {
    // Batch files run under cmd.exe, a console program.
    if has_extension(executable, &["bat", "cmd"]) {
        return true;
    }
    resolve_executable(executable)
        .map(|path| is_console_program(&path))
        .unwrap_or(false)
}

/// Finds the file `Command` will start for `executable`, so its header can be
/// inspected. This mirrors std's own lookup (`resolve_exe` in
/// `std::sys::process::windows`), because inspecting a different file than
/// the one that gets started picks the wrong console mode:
/// - a path ending in `.exe` is taken as given; any other path is tried with
///   `.exe` appended first, then as given;
/// - a bare name is looked up next to keykoff, in the Windows directories and
///   on `PATH` - as `name.exe` if it has no extension, else exactly as given.
///   An extensionless file of that name (a shell shim, say) is never a match.
fn resolve_executable(executable: &str) -> Option<PathBuf> {
    let given = Path::new(executable);
    let with_exe = PathBuf::from(format!("{}.exe", executable));

    if given.is_absolute() || executable.contains(['\\', '/']) {
        if has_extension(executable, &["exe"]) {
            return given.is_file().then(|| given.to_path_buf());
        }
        return [with_exe.as_path(), given]
            .into_iter()
            .find(|candidate| candidate.is_file())
            .map(Path::to_path_buf);
    }

    let file_name = if executable.contains('.') { given } else { with_exe.as_path() };

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(own_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(own_dir);
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        let root = PathBuf::from(root);
        dirs.push(root.join("System32"));
        dirs.push(root);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.iter()
        .map(|dir| dir.join(file_name))
        .find(|candidate| candidate.is_file())
}

/// True for console-subsystem executables. Anything unreadable or not a PE
/// file counts as GUI.
pub fn is_console_program(path: &Path) -> bool {
    const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;
    std::fs::File::open(path)
        .ok()
        .and_then(|mut file| pe_subsystem(&mut file))
        == Some(IMAGE_SUBSYSTEM_WINDOWS_CUI)
}

/// Reads the Subsystem field from a PE image, touching only the two headers
/// (an executable can be hundreds of megabytes; this runs on the UI thread).
fn pe_subsystem<R: Read + Seek>(image: &mut R) -> Option<u16> {
    let mut dos_header = [0u8; 0x40];
    image.read_exact(&mut dos_header).ok()?;
    if &dos_header[0..2] != b"MZ" {
        return None;
    }
    let pe_offset = u32::from_le_bytes([
        dos_header[0x3c],
        dos_header[0x3d],
        dos_header[0x3e],
        dos_header[0x3f],
    ]);
    // "PE\0\0", 20-byte COFF header, then the optional header; Subsystem sits
    // at offset 68 of the optional header for both PE32 and PE32+.
    const SUBSYSTEM_AT: usize = 4 + 20 + 68;
    let mut pe_header = [0u8; SUBSYSTEM_AT + 2];
    image.seek(SeekFrom::Start(pe_offset as u64)).ok()?;
    image.read_exact(&mut pe_header).ok()?;
    if &pe_header[0..4] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes([pe_header[SUBSYSTEM_AT], pe_header[SUBSYSTEM_AT + 1]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A minimal image: DOS header pointing at a PE header at 0x80.
    fn fake_pe(subsystem: u16) -> Vec<u8> {
        let mut data = vec![0u8; 0x200];
        data[0..2].copy_from_slice(b"MZ");
        data[0x3c] = 0x80;
        data[0x80..0x84].copy_from_slice(b"PE\0\0");
        let at = 0x80 + 4 + 20 + 68;
        data[at..at + 2].copy_from_slice(&subsystem.to_le_bytes());
        data
    }

    #[test]
    fn subsystem_is_read_from_the_optional_header() {
        assert_eq!(pe_subsystem(&mut Cursor::new(fake_pe(3))), Some(3));
        assert_eq!(pe_subsystem(&mut Cursor::new(fake_pe(2))), Some(2));
    }

    #[test]
    fn malformed_images_have_no_subsystem() {
        // Too short for a DOS header.
        assert_eq!(pe_subsystem(&mut Cursor::new(b"MZ".to_vec())), None);
        // Not an MZ file.
        assert_eq!(pe_subsystem(&mut Cursor::new(vec![0u8; 0x200])), None);
        // Truncated before the subsystem field.
        let mut truncated = fake_pe(3);
        truncated.truncate(0x90);
        assert_eq!(pe_subsystem(&mut Cursor::new(truncated)), None);
        // e_lfanew pointing far past the end.
        let mut wild = fake_pe(3);
        wild[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(pe_subsystem(&mut Cursor::new(wild)), None);
        // Missing PE signature.
        let mut unsigned = fake_pe(3);
        unsigned[0x80] = b'X';
        assert_eq!(pe_subsystem(&mut Cursor::new(unsigned)), None);
    }

    #[test]
    fn test_binary_is_a_console_program() {
        // The test harness itself is a console-subsystem executable.
        let me = std::env::current_exe().unwrap();
        assert!(is_console_program(&me));
        assert!(wants_console(me.to_str().unwrap()));
    }

    #[test]
    fn missing_or_non_pe_files_count_as_gui() {
        assert!(!wants_console(r"C:\definitely\not\there.exe"));
        let dir = std::env::temp_dir().join(format!("keykoff-launcher-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("not-a-pe.exe");
        std::fs::write(&p, b"hello").unwrap();
        assert!(!is_console_program(&p));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_files_want_a_console() {
        assert!(wants_console(r"C:\scripts\build.bat"));
        assert!(wants_console(r"C:\scripts\BUILD.CMD"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn bare_names_are_resolved_before_inspection() {
        // `cmd` is not a file in the working directory; it has to be found
        // in System32 for its header to be read.
        assert!(wants_console("cmd"));
        assert!(wants_console("cmd.exe"));
        assert!(!wants_console("no-such-program-keykoff-test"));
    }

    #[test]
    fn resolution_picks_the_file_command_would_start() {
        let dir = std::env::temp_dir().join(format!("keykoff-resolve-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shim = dir.join("tool");
        let exe = dir.join("tool.exe");
        std::fs::write(&shim, b"#!/bin/sh").unwrap();
        std::fs::write(&exe, b"MZ").unwrap();
        // A path without `.exe`: `tool.exe` is tried before `tool`.
        assert_eq!(resolve_executable(shim.to_str().unwrap()), Some(exe.clone()));
        std::fs::remove_file(&exe).unwrap();
        assert_eq!(resolve_executable(shim.to_str().unwrap()), Some(shim.clone()));
        // A path with `.exe` is never swapped for something else.
        assert_eq!(resolve_executable(exe.to_str().unwrap()), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn an_extensionless_bare_name_resolves_to_its_exe() {
        let found = resolve_executable("cmd").unwrap();
        assert!(found.to_string_lossy().to_ascii_lowercase().ends_with("cmd.exe"));
    }

    #[test]
    fn powershell_scripts_are_rejected_with_a_hint() {
        let entry = RunConfig {
            name: "s".into(),
            caption: String::new(),
            executable: r"C:\scripts\x.ps1".into(),
            parameters: String::new(),
            working_directory: String::new(),
        };
        assert!(launch(&entry).unwrap_err().contains("powershell.exe"));
    }

    #[test]
    fn split_args_plain_whitespace() {
        assert_eq!(split_args("  -a   --bee\tc "), ["-a", "--bee", "c"]);
        assert!(split_args("").is_empty());
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn split_args_keeps_quoted_stretches_together() {
        assert_eq!(
            split_args(r#""C:\My Docs\a.txt" --x"#),
            [r"C:\My Docs\a.txt", "--x"]
        );
        assert_eq!(split_args(r#"--title="My App" -v"#), ["--title=My App", "-v"]);
        assert_eq!(split_args(r#"a "" b"#), ["a", "", "b"]);
        // An unterminated quote runs to the end.
        assert_eq!(split_args(r#"a "b c"#), ["a", "b c"]);
    }
}
