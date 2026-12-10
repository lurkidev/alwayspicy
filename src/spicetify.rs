//! Spicetify discovery and the background command runner.

use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JobObjectExtendedLimitInformation,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, CREATE_NEW_PROCESS_GROUP,
    CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::util::{
    first_meaningful_line, log_event, make_non_inheritable, pcwstr, sanitize_output, to_wide,
    to_wide_os, WM_APP_CANCELLED, WM_APP_ERROR, WM_APP_LOG, WM_APP_PROGRESS, WM_APP_SUCCESS,
};
use std::io;

#[derive(Debug, Clone)]
pub enum Outcome {
    Success {
        version: String,
    },
    Failure {
        message: String,
    },
    Cancelled,
}

pub struct RunRequest {
    /// Raw HWND value; stored as isize so the request can cross thread boundaries.
    pub window: isize,
    pub version: String,
    pub commands: Vec<String>,
    pub spicetify_path: PathBuf,
    pub spotify_path: PathBuf,
    pub working_directory: PathBuf,
    pub log_path: PathBuf,
    pub close_spotify: bool,
    pub cancel: Arc<AtomicBool>,
    pub outcome: Arc<Mutex<Option<Outcome>>>,
    /// Latest user-facing status line, shared with the UI thread.
    pub status: Arc<Mutex<String>>,
}

/// Resolves spicetify using the configured path, `where spicetify`, and common
/// per-user installation folders. The returned path is absolute.
pub fn resolve_spicetify(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let candidate = PathBuf::from(configured);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(from_where) = where_spicetify() {
        return Some(from_where);
    }

    let mut fallbacks = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        fallbacks.push(PathBuf::from(local).join("spicetify").join("spicetify.exe"));
    }
    if let Some(roaming) = std::env::var_os("APPDATA") {
        fallbacks.push(PathBuf::from(roaming).join("spicetify").join("spicetify.exe"));
    }
    fallbacks.into_iter().find(|path| path.is_file())
}

fn where_spicetify() -> Option<PathBuf> {
    let output = Command::new("where.exe")
        .arg("spicetify")
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

/// Starts the sequence on a worker thread and posts progress/success/error/log
/// messages back. The UI thread never waits for the child process.
pub fn spawn_run(request: RunRequest) -> io::Result<()> {
    let window = request.window;
    let outcome = request.outcome.clone();
    thread::Builder::new()
        .name("spicetify-runner".to_string())
        .spawn(move || {
            let result = execute(&request);
            let message = match &result {
                Outcome::Success { .. } => WM_APP_SUCCESS,
                Outcome::Failure { .. } => WM_APP_ERROR,
                Outcome::Cancelled => WM_APP_CANCELLED,
            };
            if let Ok(mut slot) = request.outcome.lock() {
                *slot = Some(result);
            }
            // SAFETY: The window handle belongs to the UI thread and posting a
            // message does not dereference it.
            post_message(window, message);
        })
        .map(|_| ())
        .map_err(|err| {
            if let Ok(mut slot) = outcome.lock() {
                *slot = Some(Outcome::Failure {
                    message: format!("No se pudo iniciar el proceso en segundo plano: {err}"),
                });
            }
            post_message(window, WM_APP_ERROR);
            err
        })
}

fn execute(request: &RunRequest) -> Outcome {
    if request.close_spotify {
        publish_status(request, crate::ui::tr("Cerrando Spotify…", "Closing Spotify…"));
        log_event(
            &request.log_path,
            "INFO",
            "Closing Spotify before patching",
        );
        if !crate::spotify::close_spotify() {
            return Outcome::Failure {
                message: crate::ui::tr(
                    "No se ha podido cerrar Spotify. Ciérrelo manualmente e inténtelo de nuevo.",
                    "Could not close Spotify. Close it manually and try again.",
                ).to_string(),
            };
        }
    }

    let total = request.commands.len();
    for (index, command) in request.commands.iter().enumerate() {
        if request.cancel.load(Ordering::Relaxed) {
            return Outcome::Cancelled;
        }

        post_message(request.window, WM_APP_PROGRESS);
        publish_status(
            request,
            &if crate::ui::tr("es", "en") == "es" {
                format!("Ejecutando {}/{}: {command}", index + 1, total)
            } else {
                format!("Running {}/{}: {command}", index + 1, total)
            },
        );

        log_event(
            &request.log_path,
            "INFO",
            &format!("Running command {}/{}: {}", index + 1, total, command),
        );

        let command_line = build_command_line(command, &request.spicetify_path);
        let result = run_single(
            &command_line,
            &request.working_directory,
            request.cancel.as_ref(),
        );

        if !result.stdout.is_empty() {
            log_event(
                &request.log_path,
                "INFO",
                &format!("stdout:\r\n{}", sanitize_output(&result.stdout).trim_end()),
            );
        }
        if !result.stderr.is_empty() {
            log_event(
                &request.log_path,
                "WARN",
                &format!("stderr:\r\n{}", sanitize_output(&result.stderr).trim_end()),
            );
        }

        if result.cancelled {
            log_event(&request.log_path, "WARN", "Update cancelled by the user");
            return Outcome::Cancelled;
        }

        if let Some(spawn_error) = result.spawn_error {
            log_event(
                &request.log_path,
                "ERROR",
                &format!("Could not start command: {spawn_error}"),
            );
            return Outcome::Failure {
                message: format!("{}: {spawn_error}", crate::ui::tr("No se pudo iniciar Spicetify", "Could not start Spicetify")),
            };
        }

        if result.exit_code != 0 {
            let detail = first_meaningful_line(&result.stderr);
            let message = if detail.is_empty() {
                if crate::ui::tr("es", "en") == "es" {
                    format!("Spicetify terminó con el código de salida {}.", result.exit_code)
                } else {
                    format!("Spicetify exited with code {}.", result.exit_code)
                }
            } else {
                detail
            };
            log_event(
                &request.log_path,
                "ERROR",
                &format!(
                    "Command failed with exit code {}: {}",
                    result.exit_code, message
                ),
            );
            return Outcome::Failure { message };
        }
    }

    post_message(request.window, WM_APP_PROGRESS);
    publish_status(request, crate::ui::tr("Verificando la instalación de Spotify…", "Verifying Spotify installation…"));
    log_event(&request.log_path, "INFO", "Verifying installed Spotify version");
    let final_version = crate::spotify::read_file_version(&request.spotify_path)
        .unwrap_or_else(|| request.version.clone());
    log_event(
        &request.log_path,
        "INFO",
        &format!("Spicetify sequence completed successfully (version {final_version})"),
    );
    Outcome::Success {
        version: final_version,
    }
}

/// Publishes the latest status line to the progress window.
fn publish_status(request: &RunRequest, text: &str) {
    if let Ok(mut slot) = request.status.lock() {
        *slot = text.to_string();
    }
    post_message(request.window, WM_APP_LOG);
}

fn post_message(window: isize, message: u32) {
    // SAFETY: Posting to a window owned by the UI thread is safe from any thread.
    unsafe {
        let _ = PostMessageW(
            Some(HWND(window as *mut c_void)),
            message,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

fn build_command_line(command: &str, spicetify_path: &Path) -> String {
    let trimmed = command.trim();
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let program = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim_start();

    if program.eq_ignore_ascii_case("spicetify") || program.eq_ignore_ascii_case("spicetify.exe") {
        if rest.is_empty() {
            format!("\"{}\"", spicetify_path.display())
        } else {
            format!("\"{}\" {}", spicetify_path.display(), rest)
        }
    } else {
        trimmed.to_string()
    }
}

struct CommandResult {
    exit_code: u32,
    stdout: String,
    stderr: String,
    spawn_error: Option<String>,
    cancelled: bool,
}

struct PipePair {
    read: HANDLE,
    write: HANDLE,
}

fn run_single(
    command_line: &str,
    working_directory: &Path,
    cancel: &AtomicBool,
) -> CommandResult {
    let mut result = CommandResult {
        exit_code: 0,
        stdout: String::new(),
        stderr: String::new(),
        spawn_error: None,
        cancelled: false,
    };

    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: true.into(),
    };

    let stdout_pipe = match create_pipe(&attributes) {
        Ok(pipe) => pipe,
        Err(err) => {
            result.spawn_error = Some(err);
            return result;
        }
    };
    let stderr_pipe = match create_pipe(&attributes) {
        Ok(pipe) => pipe,
        Err(err) => {
            close_handle(stdout_pipe.read);
            close_handle(stdout_pipe.write);
            result.spawn_error = Some(err);
            return result;
        }
    };

    if let Err(err) = make_non_inheritable(stdout_pipe.read) {
        close_handle(stdout_pipe.read);
        close_handle(stdout_pipe.write);
        close_handle(stderr_pipe.read);
        close_handle(stderr_pipe.write);
        result.spawn_error = Some(err);
        return result;
    }
    if let Err(err) = make_non_inheritable(stderr_pipe.read) {
        close_handle(stdout_pipe.read);
        close_handle(stdout_pipe.write);
        close_handle(stderr_pipe.read);
        close_handle(stderr_pipe.write);
        result.spawn_error = Some(err);
        return result;
    }

    let nul_name = to_wide("NUL");
    // SAFETY: The NUL device path is NUL terminated and the attributes are valid.
    let nul_handle = unsafe {
        CreateFileW(
            pcwstr(&nul_name),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            Some(&attributes),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let nul_handle = match nul_handle {
        Ok(handle) => handle,
        Err(err) => {
            close_handle(stdout_pipe.read);
            close_handle(stdout_pipe.write);
            close_handle(stderr_pipe.read);
            close_handle(stderr_pipe.write);
            result.spawn_error = Some(format!("could not open NUL device: {err}"));
            return result;
        }
    };

    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESTDHANDLES,
        hStdInput: nul_handle,
        hStdOutput: stdout_pipe.write,
        hStdError: stderr_pipe.write,
        ..Default::default()
    };
    let mut process_info = PROCESS_INFORMATION::default();
    let mut command = to_wide(command_line);
    let directory = to_wide_os(working_directory.as_os_str());

    // SAFETY: All buffers and handles are valid for the duration of the call.
    let spawned = unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
            None,
            pcwstr(&directory),
            &startup as *const STARTUPINFOW,
            &mut process_info,
        )
    };

    if let Err(err) = spawned {
        close_handle(stdout_pipe.read);
        close_handle(stdout_pipe.write);
        close_handle(stderr_pipe.read);
        close_handle(stderr_pipe.write);
        close_handle(nul_handle);
        result.spawn_error = Some(format!(
            "CreateProcessW failed for '{}': {err}",
            command_line
        ));
        return result;
    }

    close_handle(stdout_pipe.write);
    close_handle(stderr_pipe.write);
    close_handle(nul_handle);
    let _ = unsafe { CloseHandle(process_info.hThread) };

    let job = create_kill_on_close_job(process_info.hProcess);

    let stdout_buffer = Arc::new(Mutex::new(Vec::<u8>::new()));
    let stderr_buffer = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let _stdout_reader = spawn_reader(stdout_pipe.read, stdout_buffer.clone(), done_tx.clone());
    let _stderr_reader = spawn_reader(stderr_pipe.read, stderr_buffer.clone(), done_tx);

    // Wait for the child while honouring cancellation requests every 100 ms.
    let mut exit_code = 0u32;
    loop {
        let wait = unsafe { WaitForSingleObject(process_info.hProcess, 100) };
        if wait == WAIT_OBJECT_0 {
            // SAFETY: The process handle is valid.
            let _ = unsafe { GetExitCodeProcess(process_info.hProcess, &mut exit_code) };
            break;
        }
        if cancel.load(Ordering::Relaxed) {
            result.cancelled = true;
            if let Some(job_handle) = job {
                // SAFETY: The job handle is valid until it is closed below.
                let _ = unsafe { TerminateJobObject(job_handle, 1) };
            }
            // SAFETY: Killing the direct child is a fallback when job assignment failed.
            let _ = unsafe { TerminateProcess(process_info.hProcess, 1) };
            let _ = unsafe { WaitForSingleObject(process_info.hProcess, 5000) };
            let _ = unsafe { GetExitCodeProcess(process_info.hProcess, &mut exit_code) };
            break;
        }
    }

    let mut received = 0;
    for _ in 0..2 {
        if done_rx.recv_timeout(Duration::from_millis(1200)).is_ok() {
            received += 1;
        } else {
            break;
        }
    }

    if let Some(job_handle) = job {
        // Closing the job terminates any descendant that still holds a pipe.
        let _ = unsafe { CloseHandle(job_handle) };
    }

    for _ in received..2 {
        let _ = done_rx.recv_timeout(Duration::from_millis(1200));
    }

    result.exit_code = exit_code;
    result.stdout = String::from_utf8_lossy(&stdout_buffer.lock().map(|b| b.clone()).unwrap_or_default())
        .into_owned();
    result.stderr = String::from_utf8_lossy(&stderr_buffer.lock().map(|b| b.clone()).unwrap_or_default())
        .into_owned();

    let _ = unsafe { CloseHandle(process_info.hProcess) };

    result
}

fn create_pipe(attributes: &SECURITY_ATTRIBUTES) -> Result<PipePair, String> {
    let mut read = HANDLE::default();
    let mut write = HANDLE::default();
    // SAFETY: Both out pointers are valid and the attributes live for the call.
    unsafe {
        CreatePipe(&mut read, &mut write, Some(attributes as *const _), 0)
            .map_err(|err| format!("CreatePipe failed: {err}"))?;
    }
    Ok(PipePair { read, write })
}

fn create_kill_on_close_job(process: HANDLE) -> Option<HANDLE> {
    // SAFETY: The job is created without a name, configured, and assigned to the
    // freshly created process. On any failure the handle is closed.
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut information = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        information.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &information as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_err()
        {
            let _ = CloseHandle(job);
            return None;
        }
        if AssignProcessToJobObject(job, process).is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(job)
    }
}

fn spawn_reader(
    handle: HANDLE,
    buffer: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Sender<()>,
) -> thread::JoinHandle<()> {
    let raw = handle.0 as isize;
    thread::spawn(move || {
        // SAFETY: Ownership of the pipe read handle is transferred to this thread.
        let mut file = unsafe { File::from_raw_handle(raw as RawHandle) };
        let mut chunk = [0u8; 4096];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => {
                    if let Ok(mut sink) = buffer.lock() {
                        sink.extend_from_slice(&chunk[..count]);
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = done.send(());
    })
}

fn close_handle(handle: HANDLE) {
    if !handle.is_invalid() {
        // SAFETY: The caller transfers ownership of a valid handle.
        let _ = unsafe { CloseHandle(handle) };
    }
}
