//! Notification-area icon and its quiet context menu.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
    TrackPopupMenu, HICON, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_NULL,
};

use crate::ui::tr;
use crate::util::{to_wide, WM_APP_TRAY};

pub const TRAY_ID: u32 = 1;
pub const ACTION_CHECK_NOW: usize = 2001;
pub const ACTION_OPEN_LOG: usize = 2002;
pub const ACTION_OPEN_DATA: usize = 2003;
pub const ACTION_EXIT: usize = 2004;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    CheckNow,
    OpenLog,
    OpenData,
    Exit,
}

pub struct Tray {
    hwnd: HWND,
    added: bool,
}

impl Tray {
    /// Adds the icon. Failure is non-fatal: the guardian keeps watching.
    pub fn add(hwnd: HWND, icon: HICON) -> Self {
        let data = notify_data(hwnd, icon);
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() };
        Self { hwnd, added }
    }

    pub fn remove(&mut self) {
        if self.added {
            let mut data = notify_data(self.hwnd, HICON::default());
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
            self.added = false;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

fn notify_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip = to_wide("Always Spicy");
    let count = tip.len().min(data.szTip.len());
    data.szTip[..count].copy_from_slice(&tip[..count]);
    data
}

/// Shows the context menu at the cursor and returns the chosen action.
pub fn show_menu(hwnd: HWND) -> Option<TrayAction> {
    // SAFETY: Menu handles are created, used and destroyed in this function.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let check = to_wide(tr("Comprobar ahora", "Check now"));
        let log = to_wide(tr("Abrir registro", "Open log"));
        let data = to_wide(tr("Abrir carpeta de datos", "Open data folder"));
        let exit = to_wide(tr("Salir", "Exit"));
        let separator = PCWSTR::null();
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            ACTION_CHECK_NOW,
            PCWSTR(check.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, separator);
        let _ = AppendMenuW(menu, MF_STRING, ACTION_OPEN_LOG, PCWSTR(log.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, ACTION_OPEN_DATA, PCWSTR(data.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, separator);
        let _ = AppendMenuW(menu, MF_STRING, ACTION_EXIT, PCWSTR(exit.as_ptr()));

        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0;
        let _ = PostMessageW(Some(hwnd), WM_NULL, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
        let _ = DestroyMenu(menu);

        match command as usize {
            ACTION_CHECK_NOW => Some(TrayAction::CheckNow),
            ACTION_OPEN_LOG => Some(TrayAction::OpenLog),
            ACTION_OPEN_DATA => Some(TrayAction::OpenData),
            ACTION_EXIT => Some(TrayAction::Exit),
            _ => None,
        }
    }
}
