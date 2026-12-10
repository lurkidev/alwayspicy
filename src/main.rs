#![windows_subsystem = "windows"]
#![deny(warnings)]

mod app;
mod config;
mod spicetify;
mod spotify;
mod tray;
mod ui;
mod util;

use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, MessageBoxW, MB_ICONERROR, MB_OK, SM_CXICON, SM_CXSMICON};
use windows::core::PCWSTR;

fn main() {
    ui::enable_per_monitor_dpi_awareness();

    let manual = std::env::args().any(|argument| argument == "--check");
    let (guard, already_running) = app::acquire_instance();
    if already_running {
        if !manual {
            let _ = spotify::focus_spotify();
        }
        if !app::signal_existing_instance(manual) {
            show_startup_error("Always Spicy ya está ejecutándose, pero no se pudo contactar con su ventana. Comprueba el registro en %APPDATA%\\SpotifyGuard\\spotifyguard.log.");
        }
        drop(guard);
        return;
    }
    let _guard = guard;

    ui::init_common_controls();
    // SAFETY: Both metric lookups are read-only system queries.
    let large_size = unsafe { GetSystemMetrics(SM_CXICON) }.max(32);
    let small_size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let icon_large = ui::load_app_icon(large_size);
    let icon_small = ui::load_app_icon(small_size);

    if !app::register_message_class(icon_large, icon_small)
        || !ui::register_popup_class(icon_large, icon_small)
    {
        show_startup_error("No se pudieron registrar las ventanas nativas de Always Spicy.");
        return;
    }

    let mode = if manual { app::RunMode::Manual } else { app::RunMode::Launch };
    let Some(app) = app::App::new(mode, icon_large, icon_small) else {
        return;
    };

    let app = Box::into_raw(Box::new(app));
    let Some(window) = app::create_message_window(app) else {
        // SAFETY: `app` came from Box::into_raw and was never shared.
        drop(unsafe { Box::from_raw(app) });
        show_startup_error("No se pudo crear la ventana interna de Always Spicy.");
        return;
    };

    // SAFETY: `app` is a uniquely owned Box allocation and the window belongs to
    // this thread; the pointer stays valid until the message loop finishes.
    unsafe {
        (*app).hwnd = window;
        (*app).start();
    }

    ui::run_message_loop(app);

    // SAFETY: The App pointer is still valid and uniquely owned here.
    unsafe {
        (*app).shutdown();
        drop(Box::from_raw(app));
    }
}

fn show_startup_error(message: &str) {
    let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "Always Spicy".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { let _ = MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR); }
}
