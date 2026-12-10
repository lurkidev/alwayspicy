//! Spotify process discovery, PE version reading and process lifecycle helpers.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::thread;
use std::time::Duration;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, TerminateProcess, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE,
};

use crate::util::{pcwstr, to_wide, to_wide_os};

/// Returns the process identifiers of every running `Spotify.exe`.
pub fn running_pids() -> Vec<u32> {
    let mut pids = Vec::new();
    // SAFETY: The snapshot API is used with correctly sized structures and the
    // snapshot handle is always closed.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };

        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                if wide_name_equals_spotify(&entry.szExeFile) {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    pids
}

fn wide_name_equals_spotify(name: &[u16]) -> bool {
    let end = name.iter().position(|&value| value == 0).unwrap_or(name.len());
    let candidate: String = name[..end]
        .iter()
        .map(|&value| char::from_u32(value as u32).unwrap_or('\u{fffd}'))
        .collect();
    candidate.eq_ignore_ascii_case("Spotify.exe")
}

pub fn is_running() -> bool {
    !running_pids().is_empty()
}

/// Restores and foregrounds the first visible top-level Spotify window.
pub fn focus_spotify() -> bool {
    let pids = running_pids();
    if pids.is_empty() { return false; }
    let foreground = unsafe { GetForegroundWindow() };
    if !foreground.is_invalid() {
        let mut foreground_pid = 0u32;
        unsafe { GetWindowThreadProcessId(foreground, Some(&mut foreground_pid)); }
        if pids.contains(&foreground_pid) { return true; }
    }
    let mut windows = Vec::new();
    unsafe { let _ = EnumWindows(Some(collect_spotify_windows), LPARAM(&mut windows as *mut _ as isize)); }
    for window in windows {
        let mut process_id = 0u32;
        let target_thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process_id)) };
        let current_thread = unsafe { GetCurrentThreadId() };
        let foreground_thread = if foreground.is_invalid() { 0 } else { unsafe { GetWindowThreadProcessId(foreground, None) } };
        let attached = foreground_thread != 0 && unsafe { AttachThreadInput(current_thread, foreground_thread, true) }.as_bool();
        unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = BringWindowToTop(window);
            let _ = SetActiveWindow(window);
            let focused = SetForegroundWindow(window).as_bool();
            if attached { let _ = AttachThreadInput(current_thread, foreground_thread, false); }
            if focused { return true; }
        }
        let _ = target_thread;
    }
    false
}

unsafe extern "system" fn collect_spotify_windows(window: HWND, lparam: LPARAM) -> BOOL {
    let windows = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)); }
    if pid != 0 && running_pids().contains(&pid) && unsafe { IsWindowVisible(window) }.as_bool() {
        windows.push(window);
    }
    BOOL(1)
}

/// Reads the `FileVersion` string from the executable's version resource.
pub fn read_file_version(path: &Path) -> Option<String> {
    let wide = to_wide_os(path.as_os_str());
    // SAFETY: The path is NUL terminated; the version buffer is sized by the API
    // itself and every returned pointer is bounds checked before dereferencing.
    unsafe {
        let size = GetFileVersionInfoSizeW(pcwstr(&wide), None);
        if size == 0 {
            return None;
        }

        let mut buffer = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            pcwstr(&wide),
            None,
            size,
            buffer.as_mut_ptr() as *mut c_void,
        )
        .is_err()
        {
            return None;
        }

        let mut value: *mut c_void = ptr::null_mut();
        let mut length: u32 = 0;
        let translation_key = to_wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(
            buffer.as_ptr() as *const c_void,
            pcwstr(&translation_key),
            &mut value,
            &mut length,
        )
        .as_bool()
            && length >= 4
            && !value.is_null()
        {
            let language = ptr::read_unaligned(value as *const u16);
            let code_page = ptr::read_unaligned((value as *const u16).add(1));
            let key = to_wide(&format!(
                "\\StringFileInfo\\{language:04x}{code_page:04x}\\FileVersion"
            ));
            if VerQueryValueW(
                buffer.as_ptr() as *const c_void,
                pcwstr(&key),
                &mut value,
                &mut length,
            )
            .as_bool()
                && !value.is_null()
                && length > 0
            {
                let text = wide_slice_to_string(value as *const u16, length as usize);
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }

        fixed_file_version(&buffer)
    }
}

fn wide_slice_to_string(pointer: *const u16, length: usize) -> String {
    // SAFETY: The caller obtained the pointer and length from VerQueryValueW.
    let slice = unsafe { std::slice::from_raw_parts(pointer, length) };
    let end = slice.iter().position(|&value| value == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end]).trim().to_string()
}

fn fixed_file_version(buffer: &[u8]) -> Option<String> {
    let mut value: *mut c_void = ptr::null_mut();
    let mut length: u32 = 0;
    let root = to_wide("\\");
    // SAFETY: Buffer and key are valid; the returned struct is checked for size
    // and signature before it is read.
    unsafe {
        if !VerQueryValueW(
            buffer.as_ptr() as *const c_void,
            pcwstr(&root),
            &mut value,
            &mut length,
        )
        .as_bool()
            || value.is_null()
            || (length as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = &*(value as *const VS_FIXEDFILEINFO);
        if info.dwSignature != 0xFEEF_04BD {
            return None;
        }
        let major = (info.dwFileVersionMS >> 16) & 0xffff;
        let minor = info.dwFileVersionMS & 0xffff;
        let build = (info.dwFileVersionLS >> 16) & 0xffff;
        let revision = info.dwFileVersionLS & 0xffff;
        Some(format!("{major}.{minor}.{build}.{revision}"))
    }
}

/// Sends WM_CLOSE to Spotify's top-level windows, then terminates leftovers.
/// Returns `true` when no Spotify.exe process remains.
pub fn close_spotify() -> bool {
    let pids = running_pids();
    if pids.is_empty() {
        return true;
    }

    // SAFETY: The PID vector stays alive for the duration of EnumWindows and the
    // callback only reads it.
    unsafe {
        let _ = EnumWindows(Some(close_window_callback), LPARAM(&pids as *const _ as isize));
    }

    for _ in 0..60 {
        if !is_running() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }

    for pid in running_pids() {
        // SAFETY: PID comes from a fresh snapshot; the handle is closed afterwards.
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                let _ = TerminateProcess(handle, 1);
                let _ = CloseHandle(handle);
            }
        }
    }

    for _ in 0..30 {
        if !is_running() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    !is_running()
}

unsafe extern "system" fn close_window_callback(window: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam is the `Vec<u32>` pointer supplied by close_spotify.
    let pids = unsafe { &*(lparam.0 as *const Vec<u32>) };
    let mut pid = 0u32;
    // SAFETY: window is provided by EnumWindows and pid points to a local.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    if pids.contains(&pid) && unsafe { IsWindowVisible(window).as_bool() } {
        let owner = unsafe { GetWindow(window, GW_OWNER) };
        if owner.is_err() {
            // SAFETY: window is a real top-level window; WM_CLOSE is safe to post.
            let _ = unsafe {
                PostMessageW(
                    Some(window),
                    WM_CLOSE,
                    windows::Win32::Foundation::WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }
    BOOL(1)
}

/// Launches the classic Spotify executable in the background.
pub fn launch_spotify(path: &Path) -> Result<(), String> {
    let operation = to_wide("open");
    let file = to_wide_os(path.as_os_str());
    let directory: PathBuf = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    let directory = to_wide_os(directory.as_os_str());
    // SAFETY: All strings are NUL terminated and remain alive during the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            pcwstr(&operation),
            pcwstr(&file),
            PCWSTR::null(),
            pcwstr(&directory),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        Err(format!(
            "ShellExecuteW returned error code {}",
            result.0 as isize
        ))
    } else {
        Ok(())
    }
}

/// Returns the executable directory or `.` when the path has no parent.
pub fn executable_directory(path: &Path) -> PathBuf {
    path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
}
