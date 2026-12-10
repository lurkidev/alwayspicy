//! Application controller: single instance, polling, the silence rule and UI flow.

use std::collections::HashSet;
use std::ffi::c_void;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
    ERROR_ALREADY_EXISTS, ERROR_CLASS_ALREADY_EXISTS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    FindWindowW, GetWindowThreadProcessId,
    GetWindowLongPtrW, LoadCursorW, MessageBoxW, MESSAGEBOX_STYLE, PostMessageW, PostQuitMessage,
    RegisterClassExW, SetTimer, SetWindowLongPtrW, CREATESTRUCTW, GWLP_USERDATA, HICON, HMENU,
    IDC_ARROW, IDYES, KillTimer, MB_DEFBUTTON1, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO,
    SW_SHOWNORMAL, WINDOW_EX_STYLE, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_ENDSESSION,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NCCREATE, WM_NCDESTROY, WM_QUERYENDSESSION,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_OVERLAPPED,
};

use crate::config::{Config, Paths, State};
use crate::spicetify::{self, Outcome, RunRequest};
use crate::spotify;
use crate::tray::{self, Tray, TrayAction};
use crate::ui::{self, Mode, Popup};
use crate::util::{
    first_meaningful_line, log_event, now_unix, open_directory, open_in_notepad, pcwstr, to_wide,
    to_wide_os, TIMER_POLL, WM_APP_CANCELLED, WM_APP_CHECK, WM_APP_ERROR, WM_APP_LOG, WM_APP_PING,
    WM_APP_PROGRESS, WM_APP_SUCCESS, WM_APP_TRAY,
};

pub const MESSAGE_CLASS: &str = "SpotifyGuard.MessageWindow";
const WINDOW_TITLE: &str = "Always Spicy";
const MUTEX_NAME: &str = "Local\\SpotifyGuard.SingleInstance";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    Manual,
    Launch,
}

pub struct Worker {
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Option<Outcome>>>,
    status: Arc<Mutex<String>>,
}

pub struct App {
    pub mode: RunMode,
    pub hwnd: HWND,
    pub paths: Paths,
    pub config: Config,
    pub state: State,
    pub state_exists: bool,
    pub spotify_path: PathBuf,
    pub spicetify_path: Option<PathBuf>,
    pub popup: Option<Popup>,
    worker: Option<Worker>,
    notified: HashSet<String>,
    spotify_running: bool,
    running_version: Option<String>,
    tray: Option<Tray>,
    icon_large: HICON,
    icon_small: HICON,
    shutting_down: bool,
    elevation_attempted: bool,
}

impl App {
    pub fn new(mode: RunMode, icon_large: HICON, icon_small: HICON) -> Option<Self> {
        let paths = match Paths::discover() {
            Some(paths) => paths,
            None => {
                show_message(
                    None,
                    ui::tr("No se ha podido determinar la carpeta de datos del usuario (%APPDATA%).", "Could not determine the user's data folder (%APPDATA%)."),
                    MB_OK | MB_ICONWARNING,
                );
                return None;
            }
        };
        if std::fs::create_dir_all(&paths.data_dir).is_err() {
            show_message(
                None,
                    ui::tr("No se ha podido crear la carpeta de datos de Always Spicy.", "Could not create the Always Spicy data folder."),
                MB_OK | MB_ICONWARNING,
            );
            return None;
        }

        let (mut config, _) = Config::load(&paths.config_file);
        let spotify_path = resolve_spotify_path(&config);
        let spotify_path = match spotify_path {
            Some(path) => path,
            None => crate::util::default_spotify_path().unwrap_or_else(|| PathBuf::from("%APPDATA%\\Spotify\\Spotify.exe")),
        };

        let spicetify_path = spicetify::resolve_spicetify(&config.spicetify_path);
        if let Some(path) = &spicetify_path {
            let resolved = path.display().to_string();
            if config.spicetify_path != resolved {
                config.spicetify_path = resolved;
                if let Err(err) = config.save(&paths.config_file) {
                    log_event(
                        &paths.log_file,
                        "WARN",
                        &format!("Could not save resolved spicetify path: {err}"),
                    );
                }
            }
        }

        let (state, state_exists) = State::load(&paths.state_file);

        Some(Self {
            mode,
            hwnd: HWND::default(),
            paths,
            config,
            state,
            state_exists,
            spotify_path,
            spicetify_path,
            popup: None,
            worker: None,
            notified: HashSet::new(),
            spotify_running: false,
            running_version: None,
            tray: None,
            icon_large,
            icon_small,
            shutting_down: false,
            elevation_attempted: false,
        })
    }

    pub fn start(&mut self) {
        log_event(
            &self.paths.log_file,
            "INFO",
            &format!(
                "SpotifyGuard started in {} mode (Spotify {}, spicetify {})",
                match self.mode {
                    RunMode::Manual => "manual",
                    RunMode::Launch => "launch",
                },
                self.spotify_path.display(),
                self.spicetify_path
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "not found".to_string())
            ),
        );

        if self.spicetify_path.is_none() {
            log_event(
                &self.paths.log_file,
                "WARN",
                "spicetify.exe was not found with `where spicetify`; updates will fail until it is available",
            );
        }

        unsafe {
            let _ = SetTimer(
                Some(self.hwnd),
                TIMER_POLL,
                self.config.poll_interval_ms as u32,
                None,
            );
        }

        if self.mode != RunMode::Manual {
            self.tray = Some(Tray::add(self.hwnd, self.icon_small));
        }

        match self.mode {
            RunMode::Manual => self.launch_action(),
            RunMode::Launch => self.launch_action(),
        }
    }

    fn launch_action(&mut self) {
        let exists = self.spotify_path.is_file();
        let running = spotify::is_running();
        log_event(&self.paths.log_file, "INFO", &format!("Invocation: Spotify path='{}', exists={}, running={}", self.spotify_path.display(), exists, running));
        if !exists {
            let message = if ui::tr("es", "en") == "es" {
                format!("No se encuentra Spotify clásico.\n\nRuta esperada:\n{}\n\nComprueba la instalación o corrige spotify_path en config.json. La versión de Microsoft Store no está soportada.", self.spotify_path.display())
            } else {
                format!("Spotify Classic was not found.\n\nExpected path:\n{}\n\nCheck the installation or correct spotify_path in config.json. The Microsoft Store version is not supported.", self.spotify_path.display())
            };
            log_event(&self.paths.log_file, "ERROR", &format!("Launch decision: missing Spotify executable at {}", self.spotify_path.display()));
            show_message(Some(self.hwnd), &message, MB_OK | MB_ICONWARNING);
            return;
        }
        if running {
            let focused = spotify::focus_spotify();
            log_event(&self.paths.log_file, "INFO", &format!("Launch decision: Spotify already running; foreground request={focused}"));
        } else {
            match spotify::launch_spotify(&self.spotify_path) {
                Ok(()) => log_event(&self.paths.log_file, "INFO", "Launch decision: Spotify launch requested successfully"),
                Err(err) => {
                    log_event(&self.paths.log_file, "ERROR", &format!("Launch decision: Spotify launch failed: {err}"));
                    let message = if ui::tr("es", "en") == "es" {
                        format!("No se ha podido iniciar Spotify.\n\nRuta:\n{}\n\nMotivo: {}", self.spotify_path.display(), err)
                    } else {
                        format!("Could not start Spotify.\n\nPath:\n{}\n\nReason: {}", self.spotify_path.display(), err)
                    };
                    show_message(Some(self.hwnd), &message, MB_OK | MB_ICONWARNING);
                    return;
                }
            }
        }
        if let Some(version) = spotify::read_file_version(&self.spotify_path) {
            self.evaluate_version(version, true);
        } else {
            log_event(&self.paths.log_file, "ERROR", "Spotify executable exists but its PE version could not be read");
            show_message(
                Some(self.hwnd),
                &if ui::tr("es", "en") == "es" {
                    format!("Spotify se ha iniciado, pero no se pudo leer su versión.\n\nRuta:\n{}", self.spotify_path.display())
                } else {
                    format!("Spotify started, but its version could not be read.\n\nPath:\n{}", self.spotify_path.display())
                },
                MB_OK | MB_ICONWARNING,
            );
        }
        self.spotify_running = true;
    }

    fn poll_once(&mut self) {
        let running = spotify::is_running();
        if !running {
            if self.spotify_running {
                log_event(&self.paths.log_file, "INFO", "Spotify is no longer running");
            }
            self.spotify_running = false;
            self.running_version = None;
            return;
        }

        if !self.spotify_running {
            self.spotify_running = true;
            self.running_version = spotify::read_file_version(&self.spotify_path);
            match &self.running_version {
                Some(version) => log_event(
                    &self.paths.log_file,
                    "INFO",
                    &format!("Spotify is running (version {version})"),
                ),
                None => log_event(
                    &self.paths.log_file,
                    "WARN",
                    "Spotify is running but its version resource could not be read",
                ),
            }
        }

        if self.popup.is_some() || self.worker.is_some() {
            return;
        }

        if let Some(version) = self.running_version.clone() {
            self.evaluate_version(version, false);
        }
    }

    fn run_manual_check(&mut self) {
        self.launch_action();
    }

    fn evaluate_version(&mut self, version: String, manual: bool) {
        if !self.state_exists || self.state.is_first_run() {
            self.state.last_seen_version = Some(version.clone());
            if self.open_popup(&version, manual, true) {
                self.state_exists = true;
                if self.save_state() {
                    log_event(
                        &self.paths.log_file,
                        "INFO",
                        &format!("First run: recorded Spotify version {version}"),
                    );
                }
                log_event(
                    &self.paths.log_file,
                    "INFO",
                    &format!("Launch decision: first run; showing initial Spicetify confirmation for Spotify {version}"),
                );
            } else {
                log_event(
                    &self.paths.log_file,
                    "ERROR",
                    &format!("Launch decision: first run for Spotify {version}, but initial confirmation popup could not be shown"),
                );
            }
            return;
        }

        if self.state.last_seen_version.as_deref() == Some(version.as_str()) {
            log_event(&self.paths.log_file, "INFO", &format!("Launch decision: version {version} unchanged; no popup"));
            return;
        }

        let now = now_unix();
        let snooze_seconds = self.config.snooze_hours.saturating_mul(3600);
        let dismissed_same = self.state.last_dismissed_version.as_deref()
            == Some(version.as_str());
        let snooze_active = dismissed_same
            && self
                .state
                .last_dismissed_at
                .map(|at| now.saturating_sub(at) < snooze_seconds)
                .unwrap_or(false);

        if !manual && snooze_active {
            log_event(
                &self.paths.log_file,
                "INFO",
                &format!("Version {version} is snoozed; no popup shown"),
            );
            return;
        }

        if !manual && self.notified.contains(&version) {
            // A dismissal that has expired may be shown again. Errors and
            // cancellations stay quiet for the rest of this session.
            let dismissed_expired = dismissed_same && !snooze_active;
            if !dismissed_expired {
                return;
            }
        }

        if self.open_popup(&version, manual, false) {
            log_event(
                &self.paths.log_file,
                "INFO",
                &format!("Spotify version changed to {version}; popup shown"),
            );
        } else {
            log_event(&self.paths.log_file, "ERROR", &format!("Launch decision: version {version} changed but popup could not be shown"));
        }
    }

    fn open_popup(&mut self, version: &str, manual: bool, first_run: bool) -> bool {
        if self.popup.is_some() {
            return false;
        }
        let owner = self as *mut App;
        let Some(popup) = Popup::create(owner, version, manual, first_run) else {
            log_event(
                &self.paths.log_file,
                "ERROR",
                "Could not create the popup window",
            );
            show_message(
                Some(self.hwnd),
                ui::tr("Spotify se ha iniciado, pero no se pudo mostrar el aviso para reaplicar Spicetify.", "Spotify started, but the Spicetify reapply notice could not be displayed."),
                MB_OK | MB_ICONWARNING,
            );
            return false;
        };
        self.popup = Some(popup);
        if let Some(popup) = self.popup.as_mut() {
            popup.show();
        }
        self.notified.insert(version.to_string());
        true
    }

    pub fn popup_hwnd(&self) -> HWND {
        self.popup
            .as_ref()
            .map(|popup| popup.hwnd_value())
            .unwrap_or_default()
    }

    pub fn popup_primary(&mut self) {
        let Some(mode) = self.popup.as_ref().map(|popup| popup.mode) else {
            return;
        };
        match mode {
            Mode::Notice => self.start_update(),
            Mode::Success => self.close_popup(),
            Mode::Error => open_in_notepad(&self.paths.log_file),
            Mode::Progress => {}
        }
    }

    pub fn popup_secondary(&mut self) {
        let Some(mode) = self.popup.as_ref().map(|popup| popup.mode) else {
            return;
        };
        match mode {
            Mode::Notice => self.dismiss(),
            Mode::Progress => self.cancel_update(),
            Mode::Success => {}
            Mode::Error => self.close_popup(),
        }
    }

    pub fn popup_close(&mut self) {
        let Some(mode) = self.popup.as_ref().map(|popup| popup.mode) else {
            return;
        };
        match mode {
            Mode::Notice => self.dismiss(),
            Mode::Progress => self.cancel_update(),
            Mode::Success | Mode::Error => self.close_popup(),
        }
    }

    pub fn popup_auto_close(&mut self) {
        if self
            .popup
            .as_ref()
            .map(|popup| popup.mode == Mode::Success)
            .unwrap_or(false)
        {
            self.close_popup();
        }
    }

    fn dismiss(&mut self) {
        if let Some(popup) = &self.popup {
            let version = popup.version.clone();
            self.state.last_dismissed_version = Some(version.clone());
            self.state.last_dismissed_at = Some(now_unix());
            if self.save_state() {
                log_event(
                    &self.paths.log_file,
                    "INFO",
                    &format!("User postponed version {version}"),
                );
            }
        }
        self.close_popup();
    }

    fn close_popup(&mut self) {
        if let Some(popup) = self.popup.take() {
            let exit_after = popup.manual && self.mode == RunMode::Manual;
            popup.destroy();
            if exit_after {
                unsafe { PostQuitMessage(0) };
            }
        }
    }

    fn start_update(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let Some(popup) = self.popup.as_ref() else {
            return;
        };
        if popup.mode != Mode::Notice {
            return;
        }
        let version = popup.version.clone();

        let Some(spicetify_path) = self.spicetify_path.clone() else {
            self.show_error("Spicetify no está instalado o no se encuentra en el PATH.");
            return;
        };

        let mut close_spotify = false;
        if spotify::is_running() {
            let question = to_wide(
                "Spotify está abierto. ¿Desea cerrarlo para aplicar Spicetify?",
            );
            let caption = to_wide(WINDOW_TITLE);
            // SAFETY: The parent window and both NUL terminated strings are valid.
            let answer = unsafe {
                MessageBoxW(
                    Some(self.popup_hwnd()),
                    PCWSTR(question.as_ptr()),
                    PCWSTR(caption.as_ptr()),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON1,
                )
            };
            if answer.0 != IDYES.0 {
                log_event(
                    &self.paths.log_file,
                    "INFO",
                    "User declined to close Spotify; update cancelled",
                );
                return;
            }
            close_spotify = true;
        }

        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(String::from("Iniciando la actualización…")));
        let working_directory = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| spotify::executable_directory(&self.spotify_path));

        let request = RunRequest {
            window: self.hwnd.0 as isize,
            version,
            commands: self.config.commands.clone(),
            spicetify_path,
            spotify_path: self.spotify_path.clone(),
            working_directory,
            log_path: self.paths.log_file.clone(),
            close_spotify,
            cancel: cancel.clone(),
            outcome: outcome.clone(),
            status: status.clone(),
        };

        // Spotify is closed by the worker thread so the UI keeps pumping messages
        // while the process tree winds down and the marquee animates.
        if let Some(popup) = self.popup.as_mut() {
            popup.set_mode(Mode::Progress, "");
        }
        self.worker = Some(Worker {
            cancel,
            outcome,
            status,
        });

        if let Err(err) = spicetify::spawn_run(request) {
            log_event(
                &self.paths.log_file,
                "ERROR",
                &format!("Could not spawn the update worker: {err}"),
            );
            self.worker = None;
            self.show_error(&format!("No se pudo iniciar la actualización: {err}"));
        }
    }

    fn cancel_update(&mut self) {
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        if worker.cancel.swap(true, Ordering::SeqCst) {
            return;
        }
        log_event(&self.paths.log_file, "INFO", "Update cancellation requested");
        if let Some(popup) = self.popup.as_mut() {
            popup.show_cancelling();
        }
    }

    pub fn handle_progress(&mut self) {
        if let Some(popup) = self.popup.as_mut() {
            popup.resume_progress();
        }
    }

    pub fn handle_log(&mut self) {
        let text = self
            .worker
            .as_ref()
            .and_then(|worker| worker.status.lock().ok().map(|slot| slot.clone()))
            .unwrap_or_default();
        if !text.is_empty() {
            if let Some(popup) = self.popup.as_mut() {
                popup.set_status(&text);
            }
        }
    }

    fn take_outcome(&mut self) -> Option<Outcome> {
        let worker = self.worker.take()?;
        worker
            .outcome
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    pub fn handle_success(&mut self) {
        let Some(Outcome::Success { version }) = self.take_outcome() else {
            return;
        };
        self.state.last_seen_version = Some(version.clone());
        self.state.last_patched_version = Some(version.clone());
        self.state.last_dismissed_version = None;
        self.state.last_dismissed_at = None;
        let saved = self.save_state();
        log_event(
            &self.paths.log_file,
            "INFO",
            &format!(
                "Spicetify applied successfully for Spotify {version} (state saved: {saved})"
            ),
        );

        if self.config.relaunch_spotify_after_patch && !spotify::is_running() {
            match spotify::launch_spotify(&self.spotify_path) {
                Ok(()) => log_event(
                    &self.paths.log_file,
                    "INFO",
                    "Spotify relaunched after patching",
                ),
                Err(err) => log_event(
                    &self.paths.log_file,
                    "WARN",
                    &format!("Could not relaunch Spotify: {err}"),
                ),
            }
        }

        if let Some(popup) = self.popup.as_mut() {
            popup.set_mode(Mode::Success, "");
        }
    }

    pub fn handle_error(&mut self) {
        let Some(Outcome::Failure { message }) = self.take_outcome() else {
            return;
        };
        log_event(
            &self.paths.log_file,
            "ERROR",
            &format!("Spicetify update failed: {message}"),
        );
        if let Some(popup) = self.popup.as_mut() {
            popup.set_mode(Mode::Error, &message);
        }
    }

    pub fn handle_cancelled(&mut self) {
        let _ = self.take_outcome();
        log_event(&self.paths.log_file, "INFO", "Spicetify update cancelled");
        if let Some(popup) = self.popup.as_mut() {
            popup.set_mode(Mode::Notice, "");
        }
    }

    fn show_error(&mut self, message: &str) {
        log_event(
            &self.paths.log_file,
            "ERROR",
            &format!("Update could not start: {message}"),
        );
        if let Some(popup) = self.popup.as_mut() {
            popup.set_mode(Mode::Error, &first_meaningful_line(message));
        }
    }

    fn save_state(&mut self) -> bool {
        match self.state.save(&self.paths.state_file) {
            Ok(()) => true,
            Err(err) => {
                log_event(
                    &self.paths.log_file,
                    "ERROR",
                    &format!("Could not save state.json: {err}"),
                );
                self.notify_write_failure(&err);
                false
            }
        }
    }

    fn notify_write_failure(&mut self, err: &io::Error) {
        let text = format!(
            "{}\n\n{err}\n\n{}",
            ui::tr("No se ha podido guardar el estado de SpotifyGuard.", "Could not save SpotifyGuard state."),
            ui::tr("Se solicitará una ejecución con permisos de administrador.", "An administrator-level retry will be requested.")
        );
        let wide = to_wide(&text);
        let caption = to_wide(WINDOW_TITLE);
        // SAFETY: Parent and strings are valid.
        unsafe {
            let _ = MessageBoxW(
                Some(self.popup_hwnd()),
                PCWSTR(wide.as_ptr()),
                PCWSTR(caption.as_ptr()),
                MB_OK | MB_ICONWARNING,
            );
        }
        if self.elevation_attempted {
            return;
        }
        self.elevation_attempted = true;
        match std::env::current_exe() {
            Ok(exe) => {
                let operation = to_wide("runas");
                let file = to_wide_os(exe.as_os_str());
                let parameters = to_wide("--check");
                let directory = exe
                    .parent()
                    .map(|path| to_wide_os(path.as_os_str()))
                    .unwrap_or_else(|| to_wide("."));
                // SAFETY: All strings are NUL terminated and valid for the call.
                let result = unsafe {
                    ShellExecuteW(
                        Some(self.hwnd),
                        pcwstr(&operation),
                        pcwstr(&file),
                        pcwstr(&parameters),
                        pcwstr(&directory),
                        SW_SHOWNORMAL,
                    )
                };
                log_event(
                    &self.paths.log_file,
                    "INFO",
                    &format!(
                        "Retried elevated with --check (ShellExecuteW result {})",
                        result.0 as isize
                    ),
                );
            }
            Err(err) => log_event(
                &self.paths.log_file,
                "ERROR",
                &format!("Could not resolve the current executable for elevation: {err}"),
            ),
        }
    }

    pub fn handle_tray(&mut self, lparam: LPARAM) {
        let event = lparam.0 as u32 & 0xffff;
        match event {
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                if let Some(action) = tray::show_menu(self.hwnd) {
                    self.perform_tray_action(action);
                }
            }
            WM_LBUTTONDBLCLK => self.launch_action(),
            WM_LBUTTONUP => {},
            _ => {}
        }
    }

    fn perform_tray_action(&mut self, action: TrayAction) {
        match action {
            TrayAction::CheckNow => self.run_manual_check(),
            TrayAction::OpenLog => open_in_notepad(&self.paths.log_file),
            TrayAction::OpenData => open_directory(&self.paths.data_dir),
            TrayAction::Exit => self.request_exit(),
        }
    }

    fn request_exit(&mut self) {
        if let Some(worker) = self.worker.as_ref() {
            worker.cancel.store(true, Ordering::SeqCst);
        }
        unsafe { PostQuitMessage(0) };
    }

    pub fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;

        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_POLL);
        }
        if let Some(worker) = self.worker.as_ref() {
            worker.cancel.store(true, Ordering::SeqCst);
        }
        self.tray.take();
        if let Some(popup) = self.popup.take() {
            popup.destroy();
        }
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
        if !self.icon_large.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.icon_large);
            }
        }
        if !self.icon_small.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.icon_small);
            }
        }
        unregister_classes();
        log_event(&self.paths.log_file, "INFO", "SpotifyGuard stopped");
    }
}

fn resolve_spotify_path(config: &Config) -> Option<PathBuf> {
    let configured = PathBuf::from(&config.spotify_path);
    if configured.is_file() {
        return Some(configured);
    }
    let fallback = crate::util::default_spotify_path()?;
    fallback.is_file().then_some(fallback)
}

fn show_message(
    parent: Option<HWND>,
    text: &str,
    flags: MESSAGEBOX_STYLE,
) {
    let text = to_wide(text);
    let caption = to_wide(WINDOW_TITLE);
    // SAFETY: Parent (if any) and strings are valid for the duration of the call.
    unsafe {
        let _ = MessageBoxW(
            parent,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            flags,
        );
    }
}

/// Owns the named mutex for the lifetime of the process.
pub struct InstanceGuard {
    handle: HANDLE,
}

pub fn acquire_instance() -> (Option<InstanceGuard>, bool) {
    let name = to_wide(MUTEX_NAME);
    // SAFETY: The name is NUL terminated; the returned handle is kept alive.
    let result = unsafe { CreateMutexW(None, false, pcwstr(&name)) };
    match result {
        Ok(handle) => {
            let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            (Some(InstanceGuard { handle }), already_running)
        }
        Err(_) => (None, false),
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: This guard owns the mutex handle.
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Signals an existing resident instance, retrying while it creates its window.
pub fn signal_existing_instance(manual: bool) -> bool {
    let class = to_wide(MESSAGE_CLASS);
    for _ in 0..30 {
        // SAFETY: The class name is NUL terminated.
        if let Ok(window) = unsafe { FindWindowW(pcwstr(&class), PCWSTR::null()) } {
            if !window.is_invalid() {
                let mut process_id = 0u32;
                unsafe { GetWindowThreadProcessId(window, Some(&mut process_id)); }
                if process_id != 0 {
                    let _ = unsafe { AllowSetForegroundWindow(process_id) };
                }
                let message = if manual { WM_APP_CHECK } else { WM_APP_PING };
                // SAFETY: Posting to another window in the same session is safe.
                let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
                return true;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

pub fn register_message_class(icon_large: HICON, icon_small: HICON) -> bool {
    let instance = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => HINSTANCE(module.0),
        Err(_) => return false,
    };
    let class_name = to_wide(MESSAGE_CLASS);
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
        lpfnWndProc: Some(message_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: icon_large,
        hCursor: cursor,
        hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(std::ptr::null_mut()),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        hIconSm: icon_small,
    };
    let atom = unsafe { RegisterClassExW(&class) };
    atom != 0 || unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS
}

pub fn create_message_window(owner: *mut App) -> Option<HWND> {
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }.ok()?.0);
    let class = to_wide(MESSAGE_CLASS);
    let title = to_wide(WINDOW_TITLE);
    // SAFETY: The class is registered and the owner pointer is valid.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            Some(HMENU(std::ptr::null_mut())),
            Some(instance),
            Some(owner as *const c_void),
        )
    }
    .ok()
}

fn unregister_classes() {
    let instance = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => HINSTANCE(module.0),
        Err(_) => return,
    };
    let message = to_wide(MESSAGE_CLASS);
    let popup = to_wide(ui::POPUP_CLASS);
    // SAFETY: Both classes belong to this module and the process is exiting.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::UnregisterClassW(
            pcwstr(&message),
            Some(instance),
        );
        let _ = windows::Win32::UI::WindowsAndMessaging::UnregisterClassW(
            pcwstr(&popup),
            Some(instance),
        );
    }
}

unsafe extern "system" fn message_proc(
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
        WM_TIMER => {
            if wparam.0 == TIMER_POLL {
                unsafe { (*owner).poll_once() };
            }
            LRESULT(0)
        }
        WM_APP_CHECK => {
            unsafe { (*owner).run_manual_check() };
            LRESULT(0)
        }
        WM_APP_PING => {
            unsafe { (*owner).launch_action() };
            LRESULT(0)
        }
        WM_APP_PROGRESS => {
            unsafe { (*owner).handle_progress() };
            LRESULT(0)
        }
        WM_APP_LOG => {
            unsafe { (*owner).handle_log() };
            LRESULT(0)
        }
        WM_APP_SUCCESS => {
            unsafe { (*owner).handle_success() };
            LRESULT(0)
        }
        WM_APP_ERROR => {
            unsafe { (*owner).handle_error() };
            LRESULT(0)
        }
        WM_APP_CANCELLED => {
            unsafe { (*owner).handle_cancelled() };
            LRESULT(0)
        }
        WM_APP_TRAY => {
            unsafe { (*owner).handle_tray(lparam) };
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
