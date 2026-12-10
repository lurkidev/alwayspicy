//! Native Win32 popup window built from STATIC, BUTTON and PROGRESS_CLASS controls.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM, ERROR_CLASS_ALREADY_EXISTS,
};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateFontW, DeleteObject, GetSysColorBrush, InvalidateRect, SetBkMode,
    COLOR_BTNFACE, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    FW_NORMAL, FW_SEMIBOLD, HBRUSH, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, PBM_SETMARQUEE, PBS_MARQUEE, PBS_SMOOTH, PROGRESS_CLASSW,
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetWindowLongPtrW, HICON, IsDialogMessageW,
    KillTimer, LoadCursorW, LoadImageW, MoveWindow, RegisterClassExW,
    SendMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, TranslateMessage,
    CREATESTRUCTW, GWLP_USERDATA, HMENU, IDC_ARROW, IDCANCEL, IMAGE_ICON, MSG,
    NONCLIENTMETRICSW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNORMAL,
    SPI_GETNONCLIENTMETRICS, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOW_EX_STYLE,
    WINDOW_STYLE, WNDCLASSEXW, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN,
    WM_NCCREATE, WM_NCDESTROY, WM_TIMER, WS_CAPTION, WS_CHILD, WS_EX_CONTROLPARENT,
    WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, BS_DEFPUSHBUTTON,
    BS_PUSHBUTTON, HWND_TOPMOST, LR_DEFAULTCOLOR,
};

use crate::app::App;
use crate::util::to_wide;

/// Uses the Windows user-interface language, not the keyboard layout or region.
/// Romance-language UI locales use Spanish; all other locales use English.
pub fn tr<'a>(spanish: &'a str, english: &'a str) -> &'a str {
    if spanish_or_related_language() { spanish } else { english }
}

fn spanish_or_related_language() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }

    // LANGID's low 10 bits identify the primary language.
    let language = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
    matches!(language, 0x0a | 0x03 | 0x56 | 0x16 | 0x0c | 0x10 | 0x18)
}

pub const POPUP_CLASS: &str = "AlwaysSpicy.PopupWindow";
pub const PRIMARY_ID: i32 = 1001;
pub const SECONDARY_ID: i32 = 1002;
const TIMER_AUTO_CLOSE: usize = 7;
const ICON_RESOURCE_ID: usize = 1;

const SS_NOPREFIX: u32 = 0x0080;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;

const BASE_WIDTH: i32 = 460;
const BASE_HEIGHT: i32 = 232;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Notice,
    Progress,
    Success,
    Error,
}

pub struct Popup {
    pub hwnd: HWND,
    pub version: String,
    pub mode: Mode,
    pub manual: bool,
    first_run: bool,
    normal_font: HFONT,
    title_font: HFONT,
    title_control: HWND,
    body_control: HWND,
    progress_control: HWND,
    primary_button: HWND,
    secondary_button: HWND,
}

impl Popup {
    /// Creates the window and all controls. `owner` is the boxed App pointer.
    pub fn create(owner: *mut App, version: &str, manual: bool, first_run: bool) -> Option<Self> {
        let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }.ok()?.0);
        let dpi = unsafe { GetDpiForSystem() }.max(96);
        let width = scale(BASE_WIDTH, dpi);
        let height = scale(BASE_HEIGHT, dpi);

        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let extended_style = WS_EX_CONTROLPARENT | WS_EX_TOPMOST;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        if unsafe { AdjustWindowRectExForDpi(&mut rect, style, false, extended_style, dpi) }.is_err()
        {
            rect.right = width + 16;
            rect.bottom = height + 40;
        }
        let window_width = rect.right - rect.left;
        let window_height = rect.bottom - rect.top;

        let mut work_area = RECT::default();
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work_area as *mut _ as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        let x = work_area.left + ((work_area.right - work_area.left) - window_width) / 2;
        let y = work_area.top + ((work_area.bottom - work_area.top) - window_height) / 2;

        let class = to_wide(POPUP_CLASS);
        let title = to_wide("Always Spicy");
        // SAFETY: The class is registered and all strings live for the call.
        let hwnd = unsafe {
            CreateWindowExW(
                extended_style,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                style,
                x,
                y,
                window_width,
                window_height,
                None,
                None,
                Some(instance),
                Some(owner as *const c_void),
            )
        }
        .ok()?;

        let normal_font = create_message_font();
        let title_font = create_title_font(dpi);
        let title_control = create_static(hwnd);
        let body_control = create_static(hwnd);
        let progress_control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PROGRESS_CLASSW,
                PCWSTR::null(),
                WS_CHILD | WINDOW_STYLE(PBS_SMOOTH | PBS_MARQUEE),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(std::ptr::null_mut())),
                None,
                None,
            )
        }
        .ok()?;
        let primary_button = create_button(hwnd, PRIMARY_ID, BS_DEFPUSHBUTTON)?;
        let secondary_button = create_button(hwnd, SECONDARY_ID, BS_PUSHBUTTON)?;

        let mut popup = Self {
            hwnd,
            version: version.to_string(),
            mode: Mode::Notice,
            manual,
            first_run,
            normal_font,
            title_font,
            title_control,
            body_control,
            progress_control,
            primary_button,
            secondary_button,
        };

        popup.apply_fonts();
        unsafe {
            SendMessageW(
                popup.title_control,
                windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                Some(WPARAM(popup.title_font.0 as usize)),
                Some(LPARAM(1)),
            );
            // The marquee timer is armed right after the control exists; it only
            // paints while the control is visible.
            SendMessageW(
                popup.progress_control,
                PBM_SETMARQUEE,
                Some(WPARAM(1)),
                Some(LPARAM(30)),
            );
        }
        popup.show_control(popup.progress_control, false);
        popup.set_mode(Mode::Notice, "");
        popup.layout();
        Some(popup)
    }

    pub fn hwnd_value(&self) -> HWND {
        self.hwnd
    }

    pub fn set_mode(&mut self, mode: Mode, detail: &str) {
        self.mode = mode;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_AUTO_CLOSE);
            // Every state change stops the animation; only Progress restarts it.
            SendMessageW(
                self.progress_control,
                PBM_SETMARQUEE,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            );
        }
        match mode {
            Mode::Notice => {
                if self.first_run {
                    self.set_text(self.title_control, tr("Verificar Spicetify", "Verify Spicetify"));
                    self.set_text(
                        self.body_control,
                        &format!(
                            "{}",
                            if spanish_or_related_language() {
                                format!("Always Spicy está listo. Comprueba y aplica Spicetify para verificar que funciona correctamente con Spotify {}.", self.version)
                            } else {
                                format!("Always Spicy is ready. Check and apply Spicetify to verify that it works correctly with Spotify {}.", self.version)
                            }
                        ),
                    );
                    self.set_text(self.primary_button, tr("Verificar Spicetify", "Verify Spicetify"));
                    self.set_text(self.secondary_button, tr("Ahora no", "Not now"));
                } else {
                    self.set_text(self.title_control, tr("Spotify se ha actualizado", "Spotify has been updated"));
                    self.set_text(
                        self.body_control,
                        &format!(
                            "{}",
                            if spanish_or_related_language() {
                                format!("Spotify se ha actualizado a la versión {}. Spicetify necesita reaplicarse para seguir funcionando.", self.version)
                            } else {
                                format!("Spotify has been updated to version {}. Spicetify needs to be reapplied to keep working.", self.version)
                            }
                        ),
                    );
                    self.set_text(self.primary_button, tr("Actualizar Spicetify", "Update Spicetify"));
                    self.set_text(self.secondary_button, tr("Más tarde", "Later"));
                }
                self.show_control(self.progress_control, false);
                self.show_control(self.primary_button, true);
                self.show_control(self.secondary_button, true);
                unsafe {
                    let _ = EnableWindow(self.secondary_button, true);
                    let _ = SetFocus(Some(self.primary_button));
                }
            }
            Mode::Progress => {
                self.set_text(self.title_control, tr("Actualizando Spicetify…", "Updating Spicetify…"));
                self.set_text(self.body_control, tr("Iniciando la actualización…", "Starting update…"));
                self.set_text(self.secondary_button, tr("Cancelar", "Cancel"));
                self.show_control(self.progress_control, true);
                self.show_control(self.primary_button, false);
                self.show_control(self.secondary_button, true);
                unsafe {
                    SendMessageW(
                        self.progress_control,
                        PBM_SETMARQUEE,
                        Some(WPARAM(1)),
                        Some(LPARAM(30)),
                    );
                    let _ = EnableWindow(self.secondary_button, true);
                    let _ = SetFocus(Some(self.secondary_button));
                }
            }
            Mode::Success => {
                self.set_text(self.title_control, tr("Actualización completada", "Update complete"));
                self.set_text(
                    self.body_control,
                    tr("Spicetify se ha actualizado correctamente.", "Spicetify was successfully updated."),
                );
                self.set_text(self.primary_button, tr("Cerrar", "Close"));
                self.show_control(self.progress_control, false);
                self.show_control(self.primary_button, true);
                self.show_control(self.secondary_button, false);
                unsafe {
                    let _ = SetTimer(Some(self.hwnd), TIMER_AUTO_CLOSE, 8000, None);
                    let _ = SetFocus(Some(self.primary_button));
                }
            }
            Mode::Error => {
                self.set_text(self.title_control, tr("No se ha podido actualizar Spicetify.", "Spicetify could not be updated."));
                let body = if detail.trim().is_empty() {
                    tr("Consulte el registro para obtener más información.", "Check the log for more information.").to_string()
                } else {
                    detail.to_string()
                };
                self.set_text(self.body_control, &body);
                self.set_text(self.primary_button, tr("Ver registro", "View log"));
                self.set_text(self.secondary_button, tr("Cerrar", "Close"));
                self.show_control(self.progress_control, false);
                self.show_control(self.primary_button, true);
                self.show_control(self.secondary_button, true);
                unsafe {
                    let _ = SetFocus(Some(self.primary_button));
                }
            }
        }
        self.layout();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    pub fn set_status(&mut self, text: &str) {
        if self.mode != Mode::Progress {
            return;
        }
        self.set_text(self.body_control, text);
    }

    /// Keeps the marquee timer armed while the progress window is showing.
    pub fn resume_progress(&mut self) {
        if self.mode != Mode::Progress {
            return;
        }
        // SAFETY: The control belongs to this popup and the style includes PBS_MARQUEE.
        unsafe {
            SendMessageW(
                self.progress_control,
                PBM_SETMARQUEE,
                Some(WPARAM(1)),
                Some(LPARAM(30)),
            );
        }
    }

    pub fn show_cancelling(&mut self) {
        if self.mode != Mode::Progress {
            return;
        }
        self.set_text(self.body_control, tr("Cancelando…", "Cancelling…"));
        // SAFETY: The button belongs to this popup.
        unsafe {
            let _ = EnableWindow(self.secondary_button, false);
        }
    }

    pub fn show(&mut self) {
        // SAFETY: The window is fully created.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = BringWindowToTop(self.hwnd);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.primary_button));
        }
    }

    pub fn handle_dpi_changed(&mut self, suggested: &RECT) {
        // SAFETY: Windows supplies the suggested screen rectangle with WM_DPICHANGED.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }

        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let replacement = create_title_font(dpi);
        if !replacement.is_invalid() {
            unsafe {
                SendMessageW(
                    self.title_control,
                    windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                    Some(WPARAM(replacement.0 as usize)),
                    Some(LPARAM(1)),
                );
                if !self.title_font.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.title_font.0));
                }
            }
            self.title_font = replacement;
        }
        self.layout();
    }

    pub fn destroy(self) {
        // SAFETY: Timers, the window and GDI objects are owned by this popup.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_AUTO_CLOSE);
            let _ = DestroyWindow(self.hwnd);
            if !self.normal_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.normal_font.0));
            }
            if !self.title_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.title_font.0));
            }
        }
    }

    fn apply_fonts(&self) {
        for control in [
            self.body_control,
            self.primary_button,
            self.secondary_button,
        ] {
            // SAFETY: Handles are valid and the font lives until destroy.
            unsafe {
                SendMessageW(
                    control,
                    windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                    Some(WPARAM(self.normal_font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
        }
    }

    fn set_text(&self, control: HWND, text: &str) {
        let wide = to_wide(text);
        // SAFETY: The control handle is valid and the string is NUL terminated.
        unsafe {
            let _ = SetWindowTextW(control, PCWSTR(wide.as_ptr()));
        }
    }

    fn show_control(&self, control: HWND, visible: bool) {
        // SAFETY: The control handle is valid.
        unsafe {
            let _ = ShowWindow(control, if visible { SW_SHOW } else { SW_HIDE });
        }
    }

    fn layout(&self) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let mut client = RECT::default();
        // SAFETY: The window handle is valid.
        if unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return;
        }
        let client_width = client.right - client.left;
        let margin = scale(20, dpi);
        let content_width = client_width - 2 * margin;
        let title_height = scale(28, dpi);
        let body_height = scale(72, dpi);
        let progress_height = scale(18, dpi);
        let button_height = scale(30, dpi);

        self.move_control(
            self.title_control,
            margin,
            scale(16, dpi),
            content_width,
            title_height,
        );
        self.move_control(
            self.body_control,
            margin,
            scale(50, dpi),
            content_width,
            body_height,
        );
        self.move_control(
            self.progress_control,
            margin,
            scale(130, dpi),
            content_width,
            progress_height,
        );

        let button_y = scale(176, dpi);
        let primary_width = if self.mode == Mode::Notice {
            scale(170, dpi)
        } else {
            scale(122, dpi)
        };
        let secondary_width = scale(110, dpi);
        let gap = scale(10, dpi);

        // IsWindowVisible returns false while the parent popup is still hidden.
        // Determine the layout from the active mode so the buttons are positioned
        // before the first ShowWindow call.
        let (primary_visible, secondary_visible) = match self.mode {
            Mode::Notice | Mode::Error => (true, true),
            Mode::Progress => (false, true),
            Mode::Success => (true, false),
        };

        if primary_visible && secondary_visible {
            let total = primary_width + gap + secondary_width;
            let left = client_width - margin - total;
            self.move_control(
                self.primary_button,
                left,
                button_y,
                primary_width,
                button_height,
            );
            self.move_control(
                self.secondary_button,
                left + primary_width + gap,
                button_y,
                secondary_width,
                button_height,
            );
        } else if primary_visible {
            self.move_control(
                self.primary_button,
                client_width - margin - primary_width,
                button_y,
                primary_width,
                button_height,
            );
        } else if secondary_visible {
            self.move_control(
                self.secondary_button,
                client_width - margin - secondary_width,
                button_y,
                secondary_width,
                button_height,
            );
        }
    }

    fn move_control(&self, control: HWND, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: The control belongs to this window.
        unsafe {
            let _ = MoveWindow(control, x, y, width, height, true);
        }
    }
}

fn scale(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

fn create_static(parent: HWND) -> HWND {
    // SAFETY: The parent is valid and STATIC is a system class.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_NOPREFIX),
            0,
            0,
            10,
            10,
            Some(parent),
            Some(HMENU(std::ptr::null_mut())),
            None,
            None,
        )
    }
    .unwrap_or_default()
}

fn create_button(parent: HWND, id: i32, style: i32) -> Option<HWND> {
    // SAFETY: The parent is valid and the control id is unique.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style as u32),
            0,
            0,
            10,
            10,
            Some(parent),
            Some(HMENU(id as isize as *mut c_void)),
            None,
            None,
        )
    }
    .ok()
}

fn create_message_font() -> HFONT {
    if let Some(metrics) = non_client_metrics() {
        let font = unsafe { CreateFontIndirectW(&metrics.lfMessageFont) };
        if !font.is_invalid() {
            return font;
        }
    }
    create_fallback_font(false)
}

fn create_title_font(dpi: u32) -> HFONT {
    if let Some(metrics) = non_client_metrics() {
        let mut log_font = metrics.lfMessageFont;
        log_font.lfHeight = -(((11 * dpi as i32) + 36) / 72);
        log_font.lfWeight = FW_SEMIBOLD.0 as i32;
        let font = unsafe { CreateFontIndirectW(&log_font) };
        if !font.is_invalid() {
            return font;
        }
    }
    create_fallback_font(true)
}

fn non_client_metrics() -> Option<NONCLIENTMETRICSW> {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: The struct is correctly sized and filled by the API on success.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    ok.then_some(metrics)
}

fn create_fallback_font(bold: bool) -> HFONT {
    // SAFETY: The face name is NUL terminated and all arguments are valid.
    unsafe {
        CreateFontW(
            -12,
            0,
            0,
            0,
            if bold { FW_SEMIBOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        )
    }
}

/// Registers the popup class once per process.
pub fn register_popup_class(icon_large: HICON, icon_small: HICON) -> bool {
    let instance = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => HINSTANCE(module.0),
        Err(_) => return false,
    };
    let class_name = to_wide(POPUP_CLASS);
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let background = system_brush();
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: windows::Win32::UI::WindowsAndMessaging::CS_HREDRAW
            | windows::Win32::UI::WindowsAndMessaging::CS_VREDRAW,
        lpfnWndProc: Some(popup_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: icon_large,
        hCursor: cursor,
        hbrBackground: background,
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        hIconSm: icon_small,
    };
    let atom = unsafe { RegisterClassExW(&class) };
    atom != 0 || unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS
}

fn system_brush() -> HBRUSH {
    // SAFETY: System colour brushes are process-wide pseudo handles and must
    // never be deleted.
    unsafe { GetSysColorBrush(COLOR_BTNFACE) }
}

/// Loads the executable icon at the requested pixel size.
pub fn load_app_icon(size: i32) -> HICON {
    let instance = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => HINSTANCE(module.0),
        Err(_) => return HICON::default(),
    };
    // SAFETY: Resource id 1 is embedded by winres. The returned handle is owned
    // by the caller and destroyed on shutdown.
    unsafe {
        LoadImageW(
            Some(instance),
            PCWSTR(ICON_RESOURCE_ID as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
    .map(|handle| HICON(handle.0))
    .unwrap_or_default()
}

pub fn init_common_controls() {
    let controls = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_PROGRESS_CLASS,
    };
    // SAFETY: The struct is correctly sized.
    unsafe {
        let _ = InitCommonControlsEx(&controls);
    }
}

pub fn enable_per_monitor_dpi_awareness() {
    // SAFETY: Called once, before any window is created.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Message loop that also gives the popup dialog-style keyboard behaviour.
pub fn run_message_loop(app: *mut App) -> i32 {
    let mut message = MSG::default();
    loop {
        // SAFETY: Standard Win32 message loop; all handles are checked.
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 <= 0 {
            break;
        }
        let popup = unsafe { (*app).popup_hwnd() };
        if !popup.is_invalid() && unsafe { IsDialogMessageW(popup, &message).as_bool() } {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    0
}

pub unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: lparam points to a CREATESTRUCTW for WM_NCCREATE.
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    }

    let owner = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut App;
    if owner.is_null() {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    }

    match message {
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            if id == PRIMARY_ID {
                unsafe { (*owner).popup_primary() };
            } else if id == SECONDARY_ID || id == IDCANCEL.0 {
                unsafe { (*owner).popup_secondary() };
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe { (*owner).popup_close() };
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_AUTO_CLOSE {
                unsafe { (*owner).popup_auto_close() };
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if !lparam.0.is_negative() && lparam.0 != 0 {
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                if let Some(popup) = unsafe { (*owner).popup.as_mut() } {
                    popup.handle_dpi_changed(suggested);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_RETURN {
                unsafe { (*owner).popup_primary() };
                LRESULT(0)
            } else if wparam.0 == VK_ESCAPE {
                unsafe { (*owner).popup_close() };
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_CTLCOLORSTATIC => {
            // SAFETY: wparam is an HDC provided by the system for this control.
            unsafe {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut c_void);
                SetBkMode(hdc, TRANSPARENT);
            }
            LRESULT(system_brush().0 as isize)
        }
        WM_DESTROY => LRESULT(0),
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
