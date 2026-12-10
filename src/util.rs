//! Small shared helpers: wide strings, atomic writes, logging and text cleanup.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GetLastError, SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT,
};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const WM_APP_PROGRESS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_APP_SUCCESS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;
pub const WM_APP_ERROR: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
pub const WM_APP_LOG: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;
pub const WM_APP_CANCELLED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;
pub const WM_APP_TRAY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 6;
pub const WM_APP_CHECK: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 7;
pub const WM_APP_PING: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 8;

pub const TIMER_POLL: usize = 1;

pub const LOG_ROTATE_BYTES: u64 = 1_000_000;

/// Encodes a `&str` as a NUL terminated UTF-16 buffer.
pub fn to_wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(std::iter::once(0)).collect()
}

/// Encodes an `OsStr` as a NUL terminated UTF-16 buffer.
pub fn to_wide_os(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

/// Builds a `PCWSTR` from a NUL terminated slice. The slice must outlive the call.
pub fn pcwstr(buffer: &[u16]) -> PCWSTR {
    PCWSTR(buffer.as_ptr())
}

/// Returns the number of seconds since the Unix epoch. Saturates on clock errors.
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Formats the local time as an ISO 8601 timestamp without a UTC offset.
pub fn timestamp_local() -> String {
    // SAFETY: GetLocalTime writes a plain SYSTEMTIME value and has no preconditions.
    let local = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    )
}

/// Writes `data` to `path` by writing a sibling temporary file and replacing the
/// destination with MoveFileExW. This keeps readers from seeing partial files.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
    }

    let source = to_wide_os(temporary.as_os_str());
    let target = to_wide_os(path.as_os_str());
    // SAFETY: Both buffers are NUL terminated and alive for the duration of the call.
    let result = unsafe {
        MoveFileExW(
            pcwstr(&source),
            pcwstr(&target),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(err) = result {
        let _ = fs::remove_file(&temporary);
        return Err(io::Error::other(format!("{err} (Windows error {})", unsafe {
            GetLastError().0
        })));
    }
    Ok(())
}

/// Appends an event to the log file, rotating it once it grows past 1 MB.
pub fn log_event(log_path: &Path, level: &str, message: &str) {
    if let Some(parent) = log_path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }

    if let Ok(metadata) = fs::metadata(log_path) {
        if metadata.len() >= LOG_ROTATE_BYTES {
            let previous = log_path.with_extension("log.1");
            let source = to_wide_os(log_path.as_os_str());
            let target = to_wide_os(previous.as_os_str());
            // SAFETY: Both buffers are NUL terminated and valid for the call.
            let _ = unsafe {
                MoveFileExW(
                    pcwstr(&source),
                    pcwstr(&target),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            };
        }
    }

    let entry = format!("{} [{}] {}\r\n", timestamp_local(), level, message);
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = file.write_all(entry.as_bytes());
    }
}

/// Removes ANSI escape sequences and other control characters from CLI output.
pub fn sanitize_output(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' {
            // Skip CSI sequences, which is what spicetify emits when colour is forced.
            if matches!(chars.peek(), Some('[')) {
                let _ = chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if character == '\r' || character == '\n' || character == '\t' || !character.is_control() {
            output.push(character);
        }
    }
    output
}

/// Returns the first meaningful line of a captured stream, capped for the UI.
pub fn first_meaningful_line(input: &str) -> String {
    let cleaned = sanitize_output(input);
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            let mut result = String::new();
            for character in trimmed.chars().take(280) {
                result.push(character);
            }
            if trimmed.chars().count() > 280 {
                result.push('…');
            }
            return result;
        }
    }
    String::new()
}

/// Quotes an executable path for the Windows command line.
pub fn quote_path(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

/// Opens a file with the default handler, preferably Notepad for logs.
pub fn open_in_notepad(path: &Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let operation = to_wide("open");
    let file = to_wide("notepad.exe");
    let parameters = to_wide(&quote_path(path));
    // SAFETY: All strings are NUL terminated and remain alive during the call.
    unsafe {
        let _ = ShellExecuteW(
            None,
            pcwstr(&operation),
            pcwstr(&file),
            pcwstr(&parameters),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Opens a directory in Explorer.
pub fn open_directory(path: &Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let operation = to_wide("open");
    let directory = to_wide_os(path.as_os_str());
    // SAFETY: The strings are NUL terminated and remain alive during the call.
    unsafe {
        let _ = ShellExecuteW(
            None,
            pcwstr(&operation),
            pcwstr(&directory),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Marks a handle as non-inheritable and returns the resulting error text on failure.
pub fn make_non_inheritable(handle: HANDLE) -> Result<(), String> {
    // SAFETY: The handle is owned by the caller and the flags are valid.
    unsafe {
        SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))
            .map_err(|err| format!("SetHandleInformation failed: {err}"))
    }
}

/// Resolves the per-user application data directory.
pub fn data_directory() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|root| root.join("SpotifyGuard"))
}

/// Resolves the default classic Spotify executable path.
pub fn default_spotify_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|root| root.join("Spotify").join("Spotify.exe"))
}
