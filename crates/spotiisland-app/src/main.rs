#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_controller;
mod native;
mod settings;
mod ui;

use crate::app_controller::AppController;
use crate::native::process_watcher::{
    enable_per_monitor_dpi_awareness, is_spotify_running, spawn_detached_self, NamedMutex,
    ShutdownEvent, SHUTDOWN_EVENT_NAME, UI_MUTEX_NAME, WATCHER_MUTEX_NAME,
};
use crate::native::startup::refresh_startup_path_if_enabled;
use crate::settings::SettingsService;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct CliMode {
    watch: bool,
    ui: bool,
    auto_launched: bool,
}

impl CliMode {
    fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut mode = Self::default();
        for arg in args.into_iter().skip(1) {
            match arg.as_ref() {
                "--watch" => mode.watch = true,
                "--ui" => mode.ui = true,
                "--auto-launched" => mode.auto_launched = true,
                _ => {}
            }
        }
        mode
    }
}

fn main() {
    let cli = CliMode::parse(std::env::args());

    if cli.watch && !cli.ui {
        run_watcher_mode();
        return;
    }

    run_ui_mode(cli.auto_launched);
}

/// Lightweight background watcher (`--watch`): 0 GPU, 0 window, ~1-2 MB RAM.
/// Automatically spawns `SpotiIsland.exe --ui --auto-launched` whenever Spotify starts
/// while the UI is not running, and exits cleanly when `SpotiIsland_ShutdownAll_Event` is signaled.
fn run_watcher_mode() {
    let Some(_watcher_mutex) = NamedMutex::try_acquire(WATCHER_MUTEX_NAME) else {
        return;
    };

    let shutdown_event = ShutdownEvent::create_or_open(SHUTDOWN_EVENT_NAME);
    if let Some(ref ev) = shutdown_event {
        // Clear any stale shutdown signal from a previous "Thoát hoàn toàn" session
        // only when no UI is currently exiting.
        if !NamedMutex::is_held(UI_MUTEX_NAME) {
            ev.reset();
        }
    }

    let settings_service = SettingsService::new();

    loop {
        if let Some(ref ev) = shutdown_event {
            if ev.is_signaled() {
                break;
            }
        }

        let settings = settings_service.load();
        if settings.auto_follow_spotify
            && is_spotify_running()
            && !NamedMutex::is_held(UI_MUTEX_NAME)
        {
            let _ = spawn_detached_self(&["--ui", "--auto-launched"]);
            // Give the newly spawned UI process time to acquire SpotiIsland_UI_Mutex
            if wait_or_shutdown(shutdown_event.as_ref(), 2_500) {
                break;
            }
            continue;
        }

        if wait_or_shutdown(shutdown_event.as_ref(), 1_200) {
            break;
        }
    }
}

fn wait_or_shutdown(shutdown_event: Option<&ShutdownEvent>, timeout_ms: u32) -> bool {
    match shutdown_event {
        Some(ev) => ev.wait_timeout_ms(timeout_ms),
        None => {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms as u64));
            false
        }
    }
}

/// Interactive Dynamic Island UI mode (default or `--ui`).
fn run_ui_mode(auto_launched: bool) {
    enable_per_monitor_dpi_awareness();

    let Some(_ui_mutex) = NamedMutex::try_acquire(UI_MUTEX_NAME) else {
        return;
    };

    // Reset shutdown event on fresh launch so newly started UI + watcher run normally
    if let Some(ev) = ShutdownEvent::create_or_open(SHUTDOWN_EVENT_NAME) {
        ev.reset();
    }

    let settings_service = SettingsService::new();
    let settings = settings_service.load();

    // Sync Windows Startup registry path if startup is enabled
    refresh_startup_path_if_enabled(settings.auto_follow_spotify);

    // Ensure the lightweight --watch companion is running whenever auto_follow_spotify is enabled
    if settings.auto_follow_spotify && !NamedMutex::is_held(WATCHER_MUTEX_NAME) {
        let _ = spawn_detached_self(&["--watch"]);
    }

    let controller = AppController::start(settings.clone(), auto_launched);
    ui::window::run_island_window(settings_service, settings, controller);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_mode_parses_flags_correctly() {
        let default_mode = CliMode::parse(["SpotiIsland.exe"]);
        assert!(!default_mode.watch);
        assert!(!default_mode.ui);
        assert!(!default_mode.auto_launched);

        let watch_mode = CliMode::parse(["SpotiIsland.exe", "--watch"]);
        assert!(watch_mode.watch);
        assert!(!watch_mode.ui);

        let auto_ui = CliMode::parse(["SpotiIsland.exe", "--ui", "--auto-launched"]);
        assert!(!auto_ui.watch);
        assert!(auto_ui.ui);
        assert!(auto_ui.auto_launched);
    }
}
