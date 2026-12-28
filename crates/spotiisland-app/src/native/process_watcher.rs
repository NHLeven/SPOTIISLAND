#![cfg_attr(not(windows), allow(dead_code))]
//! Process detection, single-instance synchronization primitives, Spotify window activation,
//! visibility/fullscreen occlusion evaluation, and multi-monitor physical-pixel DPI queries.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use spotiisland_core::layout::PixelRect;

pub const UI_MUTEX_NAME: &str = "SpotiIsland_UI_Mutex";
pub const WATCHER_MUTEX_NAME: &str = "SpotiIsland_Watcher_Mutex";
pub const SHUTDOWN_EVENT_NAME: &str = "SpotiIsland_ShutdownAll_Event";

/// Physical pixel rectangle on the virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenRectPx {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRectPx {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub const fn as_pixel_rect(&self) -> PixelRect {
        PixelRect::new(self.left, self.top, self.right, self.bottom)
    }
}

impl From<PixelRect> for ScreenRectPx {
    fn from(r: PixelRect) -> Self {
        Self::new(r.left, r.top, r.right, r.bottom)
    }
}

impl From<ScreenRectPx> for PixelRect {
    fn from(r: ScreenRectPx) -> Self {
        r.as_pixel_rect()
    }
}

/// Physical pixel bounds and effective DPI of a Windows monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub dpi_x: u32,
    pub dpi_y: u32,
}

impl Default for MonitorRect {
    fn default() -> Self {
        Self {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
            dpi_x: 96,
            dpi_y: 96,
        }
    }
}

impl MonitorRect {
    #[allow(dead_code)]
    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    #[allow(dead_code)]
    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn scale_x(&self) -> f64 {
        (self.dpi_x.max(96) as f64) / 96.0
    }

    pub fn scale_y(&self) -> f64 {
        (self.dpi_y.max(96) as f64) / 96.0
    }

    #[allow(dead_code)]
    pub const fn as_screen_rect(&self) -> ScreenRectPx {
        ScreenRectPx::new(self.left, self.top, self.right, self.bottom)
    }

    pub const fn as_pixel_rect(&self) -> PixelRect {
        PixelRect::new(self.left, self.top, self.right, self.bottom)
    }
}

/// Display visibility mode computed from Spotify window state and fullscreen apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandDisplayMode {
    Normal,
    HiddenBySpotify,
    FullscreenTucked,
    FullscreenHoverVisible,
}

/// Named Win32 mutex guard for single-instance enforcement (`--ui` and `--watch`).
pub struct NamedMutex {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    _stub: (),
}

unsafe impl Send for NamedMutex {}

impl NamedMutex {
    /// Attempts to acquire a named single-instance mutex. Returns `None` if another process
    /// already owns it.
    pub fn try_acquire(name: &str) -> Option<Self> {
        #[cfg(windows)]
        {
            win_impl::try_acquire_mutex(name).map(|handle| Self { handle })
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            Some(Self { _stub: () })
        }
    }

    /// Returns `true` if any process currently holds the named mutex.
    pub fn is_held(name: &str) -> bool {
        #[cfg(windows)]
        {
            win_impl::is_mutex_held(name)
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            false
        }
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            win_impl::release_and_close_mutex(self.handle);
        }
    }
}

/// Named Win32 manual-reset event used to coordinate `"Thoát hoàn toàn"` across `--ui` and `--watch`.
pub struct ShutdownEvent {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    signaled: std::sync::atomic::AtomicBool,
}

unsafe impl Send for ShutdownEvent {}
unsafe impl Sync for ShutdownEvent {}

impl ShutdownEvent {
    pub fn create_or_open(name: &str) -> Option<Self> {
        #[cfg(windows)]
        {
            win_impl::create_or_open_event(name).map(|handle| Self { handle })
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            Some(Self {
                signaled: std::sync::atomic::AtomicBool::new(false),
            })
        }
    }

    pub fn reset(&self) {
        #[cfg(windows)]
        {
            win_impl::reset_event(self.handle);
        }
        #[cfg(not(windows))]
        {
            self.signaled
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn signal(&self) {
        #[cfg(windows)]
        {
            win_impl::signal_event(self.handle);
        }
        #[cfg(not(windows))]
        {
            self.signaled
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn is_signaled(&self) -> bool {
        #[cfg(windows)]
        {
            win_impl::wait_event_ms(self.handle, 0)
        }
        #[cfg(not(windows))]
        {
            self.signaled.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    /// Blocks up to `timeout_ms` waiting for the event to be signaled.
    /// Returns `true` if signaled, `false` if the timeout elapsed.
    pub fn wait_timeout_ms(&self, timeout_ms: u32) -> bool {
        #[cfg(windows)]
        {
            win_impl::wait_event_ms(self.handle, timeout_ms)
        }
        #[cfg(not(windows))]
        {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms as u64));
            self.is_signaled()
        }
    }
}

impl Drop for ShutdownEvent {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            win_impl::close_handle(self.handle);
        }
    }
}

/// Signals `SpotiIsland_ShutdownAll_Event` so both `--ui` and `--watch` exit cleanly.
pub fn signal_shutdown_all() {
    if let Some(ev) = ShutdownEvent::create_or_open(SHUTDOWN_EVENT_NAME) {
        ev.signal();
    }
}

/// Enables Per-Monitor V2 DPI awareness programmatically (in addition to `app.manifest`).
pub fn enable_per_monitor_dpi_awareness() {
    #[cfg(windows)]
    {
        win_impl::enable_per_monitor_dpi_awareness();
    }
}

/// Returns all active PIDs whose executable name is `Spotify.exe` (case-insensitive).
pub fn find_spotify_pids() -> Vec<u32> {
    #[cfg(windows)]
    {
        win_impl::find_spotify_pids()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Returns `true` if at least one `Spotify.exe` process is running.
pub fn is_spotify_running() -> bool {
    !find_spotify_pids().is_empty()
}

/// Spawns a detached copy of the current executable with the provided arguments
/// (e.g. `["--watch"]` or `["--ui", "--auto-launched"]`).
pub fn spawn_detached_self(args: &[&str]) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };

    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }

    cmd.spawn().is_ok()
}

/// Brings the main Spotify window to the foreground, restoring it if minimized,
/// or launches Spotify (`%APPDATA%\Spotify\Spotify.exe` or `spotify:`) if closed/in tray.
pub fn activate_spotify_window() -> bool {
    #[cfg(windows)]
    {
        win_impl::activate_spotify_window()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Queries the work-area rectangle (in physical pixels) and effective DPI of the target monitor.
pub fn get_monitor_work_rect_px(hwnd: isize, use_primary: bool) -> MonitorRect {
    #[cfg(windows)]
    {
        win_impl::get_monitor_work_rect_px(hwnd, use_primary)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, use_primary);
        MonitorRect::default()
    }
}

/// Queries the work-area rectangle and DPI of the monitor nearest to physical screen point `(x, y)`.
#[allow(dead_code)]
pub fn get_monitor_work_rect_at_point_px(x: i32, y: i32) -> MonitorRect {
    #[cfg(windows)]
    {
        win_impl::get_monitor_work_rect_at_point_px(x, y)
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y);
        MonitorRect::default()
    }
}

/// Queries the full monitor bounds and DPI of the monitor nearest to physical screen point `(x, y)`.
#[allow(dead_code)]
pub fn get_monitor_bounds_at_point_px(x: i32, y: i32) -> MonitorRect {
    #[cfg(windows)]
    {
        win_impl::get_monitor_bounds_at_point_px(x, y)
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y);
        MonitorRect::default()
    }
}

/// Returns `(dpi_x, dpi_y)` for the given window handle (falling back to `(96, 96)`).
pub fn get_dpi_for_window(hwnd: isize) -> (u32, u32) {
    #[cfg(windows)]
    {
        win_impl::get_dpi_for_window(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        (96, 96)
    }
}

/// Returns the current physical-pixel window rectangle of `hwnd`.
pub fn get_window_rect_px(hwnd: isize) -> Option<ScreenRectPx> {
    #[cfg(windows)]
    {
        win_impl::get_window_rect_px(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// Returns the current cursor position in physical screen pixels.
pub fn get_cursor_pos_px() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        win_impl::get_cursor_pos_px()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Moves `hwnd` to `(left_px, top_px)` without resizing, changing z-order, or activating.
pub fn move_window_px(hwnd: isize, left_px: i32, top_px: i32) -> bool {
    #[cfg(windows)]
    {
        win_impl::move_window_px(hwnd, left_px, top_px)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, left_px, top_px);
        false
    }
}

/// Stateful visibility monitor caching Spotify PIDs and fullscreen hover hysteresis.
pub struct VisibilityMonitor {
    last_hover_active_ms: i64,
    last_process_query_ms: i64,
    cached_spotify_pids: HashSet<u32>,
}

impl Default for VisibilityMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl VisibilityMonitor {
    pub fn new() -> Self {
        Self {
            last_hover_active_ms: 0,
            last_process_query_ms: 0,
            cached_spotify_pids: HashSet::new(),
        }
    }

    pub fn evaluate_display_mode(
        &mut self,
        self_hwnd: isize,
        island_rect_px: ScreenRectPx,
        hide_when_spotify_visible: bool,
        hide_in_fullscreen: bool,
        is_expanded: bool,
        was_fullscreen_hover_visible: bool,
    ) -> IslandDisplayMode {
        #[cfg(windows)]
        {
            if hide_when_spotify_visible && self.is_spotify_visible_on_screen(self_hwnd) {
                return IslandDisplayMode::HiddenBySpotify;
            }

            if hide_in_fullscreen {
                if let Some(monitor_rect) =
                    win_impl::is_foreground_fullscreen_on_same_monitor(self_hwnd, island_rect_px)
                {
                    let now = utc_now_ms();
                    if is_expanded {
                        self.last_hover_active_ms = now;
                        return IslandDisplayMode::FullscreenHoverVisible;
                    }

                    if let Some((cx, cy)) = win_impl::get_cursor_pos_px() {
                        let island_center_x =
                            island_rect_px.left + (island_rect_px.width() / 2);
                        let in_top_edge_trigger = cy <= monitor_rect.top + 6
                            && cx >= island_center_x - 135
                            && cx <= island_center_x + 135;

                        let in_visible_island = was_fullscreen_hover_visible
                            && cx >= island_rect_px.left - 18
                            && cx <= island_rect_px.right + 18
                            && cy >= monitor_rect.top
                            && cy <= island_rect_px.bottom + 18;

                        if in_top_edge_trigger || in_visible_island {
                            self.last_hover_active_ms = now;
                            return IslandDisplayMode::FullscreenHoverVisible;
                        }

                        if was_fullscreen_hover_visible && (now - self.last_hover_active_ms) < 650 {
                            return IslandDisplayMode::FullscreenHoverVisible;
                        }
                    }

                    return IslandDisplayMode::FullscreenTucked;
                }
            }

            IslandDisplayMode::Normal
        }

        #[cfg(not(windows))]
        {
            let _ = (
                self_hwnd,
                island_rect_px,
                hide_when_spotify_visible,
                hide_in_fullscreen,
                is_expanded,
                was_fullscreen_hover_visible,
            );
            IslandDisplayMode::Normal
        }
    }

    pub fn is_spotify_visible_on_screen(&mut self, self_hwnd: isize) -> bool {
        #[cfg(windows)]
        {
            let now = utc_now_ms();
            if now - self.last_process_query_ms >= 600 {
                self.cached_spotify_pids = find_spotify_pids().into_iter().collect();
                self.last_process_query_ms = now;
            }

            if self.cached_spotify_pids.is_empty() {
                return false;
            }

            win_impl::is_spotify_visible_on_screen(self_hwnd, &self.cached_spotify_pids)
        }
        #[cfg(not(windows))]
        {
            let _ = self_hwnd;
            false
        }
    }
}

/// Convenience wrapper around a process-wide [`VisibilityMonitor`].
#[allow(dead_code)]
pub fn evaluate_display_mode(
    self_hwnd: isize,
    island_rect_px: ScreenRectPx,
    hide_when_spotify_visible: bool,
    hide_in_fullscreen: bool,
    is_expanded: bool,
    was_fullscreen_hover_visible: bool,
) -> IslandDisplayMode {
    static MONITOR: OnceLock<Mutex<VisibilityMonitor>> = OnceLock::new();
    let monitor = MONITOR.get_or_init(|| Mutex::new(VisibilityMonitor::new()));
    match monitor.lock() {
        Ok(mut guard) => guard.evaluate_display_mode(
            self_hwnd,
            island_rect_px,
            hide_when_spotify_visible,
            hide_in_fullscreen,
            is_expanded,
            was_fullscreen_hover_visible,
        ),
        Err(_) => IslandDisplayMode::Normal,
    }
}

pub(crate) fn utc_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(windows)]
mod win_impl {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::path::PathBuf;

    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, POINT, RECT,
        WAIT_OBJECT_0,
    };
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTOPRIMARY, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        AttachThreadInput, CreateEventW, CreateMutexW, GetCurrentThreadId, OpenMutexW,
        ReleaseMutex, ResetEvent, SetEvent, WaitForSingleObject, SYNCHRONIZATION_ACCESS_RIGHTS,
    };
    use windows::Win32::UI::HiDpi::{
        GetDpiForMonitor, GetDpiForWindow, SetProcessDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
    };
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, ShellExecuteW, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow,
        GetWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow, GWL_EXSTYLE, GW_HWNDPREV,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
        WS_EX_TOOLWINDOW,
    };

    use super::{MonitorRect, ScreenRectPx};

    fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    pub fn enable_per_monitor_dpi_awareness() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    pub fn find_spotify_pids() -> Vec<u32> {
        let mut pids = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return pids;
            };
            if snapshot.is_invalid() {
                return pids;
            }

            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            if Process32FirstW(snapshot, &mut entry).is_ok() {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if exe_name.eq_ignore_ascii_case("Spotify.exe") {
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

    pub fn try_acquire_mutex(name: &str) -> Option<HANDLE> {
        let wide = HSTRING::from(name);
        unsafe {
            let Ok(handle) = CreateMutexW(None, true, &wide) else {
                return None;
            };
            if handle.is_invalid() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(handle)
        }
    }

    pub fn is_mutex_held(name: &str) -> bool {
        let wide = HSTRING::from(name);
        // SYNCHRONIZE = 0x00100000
        let access = SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000);
        unsafe {
            match OpenMutexW(access, false, &wide) {
                Ok(handle) if !handle.is_invalid() => {
                    let _ = CloseHandle(handle);
                    true
                }
                _ => false,
            }
        }
    }

    pub fn release_and_close_mutex(handle: HANDLE) {
        if !handle.is_invalid() {
            unsafe {
                let _ = ReleaseMutex(handle);
                let _ = CloseHandle(handle);
            }
        }
    }

    pub fn create_or_open_event(name: &str) -> Option<HANDLE> {
        let wide = HSTRING::from(name);
        unsafe {
            let Ok(handle) = CreateEventW(None, true, false, &wide) else {
                return None;
            };
            if handle.is_invalid() {
                return None;
            }
            Some(handle)
        }
    }

    pub fn reset_event(handle: HANDLE) {
        if !handle.is_invalid() {
            unsafe {
                let _ = ResetEvent(handle);
            }
        }
    }

    pub fn signal_event(handle: HANDLE) {
        if !handle.is_invalid() {
            unsafe {
                let _ = SetEvent(handle);
            }
        }
    }

    pub fn wait_event_ms(handle: HANDLE, timeout_ms: u32) -> bool {
        if handle.is_invalid() {
            return false;
        }
        unsafe { WaitForSingleObject(handle, timeout_ms) == WAIT_OBJECT_0 }
    }

    pub fn close_handle(handle: HANDLE) {
        if !handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }

    pub fn activate_spotify_window() -> bool {
        let pids: HashSet<u32> = find_spotify_pids().into_iter().collect();
        if !pids.is_empty() {
            if let Some(hwnd) = find_spotify_main_window(&pids) {
                bring_window_to_foreground(hwnd);
                return true;
            }
        }

        // Fallback: Spotify is closed or minimized to tray with no top-level window.
        if let Ok(appdata) = std::env::var("APPDATA") {
            let exe = PathBuf::from(appdata).join("Spotify").join("Spotify.exe");
            if exe.exists() {
                if shell_open(&exe.to_string_lossy()) {
                    return true;
                }
            }
        }

        shell_open("spotify:")
    }

    fn shell_open(target: &str) -> bool {
        let verb = HSTRING::from("open");
        let file = HSTRING::from(target);
        unsafe {
            let res = ShellExecuteW(
                HWND::default(),
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            (res.0 as isize) > 32
        }
    }

    struct FindSpotifyCtx<'a> {
        pids: &'a HashSet<u32>,
        best_visible: HWND,
        best_iconic: HWND,
    }

    unsafe extern "system" fn enum_find_spotify(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindSpotifyCtx<'_>);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.pids.contains(&pid) {
            return BOOL(1);
        }

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }

        if IsIconic(hwnd).as_bool() {
            if ctx.best_iconic.0.is_null() {
                ctx.best_iconic = hwnd;
            }
            return BOOL(1);
        }

        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }

        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w >= 200 && h >= 200 {
                ctx.best_visible = hwnd;
                return BOOL(0);
            }
        }

        BOOL(1)
    }

    fn find_spotify_main_window(pids: &HashSet<u32>) -> Option<HWND> {
        let mut ctx = FindSpotifyCtx {
            pids,
            best_visible: HWND::default(),
            best_iconic: HWND::default(),
        };
        unsafe {
            let _ = EnumWindows(
                Some(enum_find_spotify),
                LPARAM(&mut ctx as *mut FindSpotifyCtx<'_> as isize),
            );
        }
        if !ctx.best_visible.0.is_null() {
            Some(ctx.best_visible)
        } else if !ctx.best_iconic.0.is_null() {
            Some(ctx.best_iconic)
        } else {
            None
        }
    }

    fn bring_window_to_foreground(hwnd: HWND) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }

            let fg_hwnd = GetForegroundWindow();
            let current_thread = GetCurrentThreadId();
            let fg_thread = if !fg_hwnd.0.is_null() {
                GetWindowThreadProcessId(fg_hwnd, None)
            } else {
                0
            };
            let target_thread = GetWindowThreadProcessId(hwnd, None);

            let attached_fg = fg_thread != 0
                && fg_thread != current_thread
                && AttachThreadInput(current_thread, fg_thread, true).as_bool();
            let attached_target = target_thread != 0
                && target_thread != current_thread
                && AttachThreadInput(current_thread, target_thread, true).as_bool();

            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);

            if attached_target {
                let _ = AttachThreadInput(current_thread, target_thread, false);
            }
            if attached_fg {
                let _ = AttachThreadInput(current_thread, fg_thread, false);
            }
        }
    }

    pub fn get_monitor_work_rect_px(hwnd_raw: isize, use_primary: bool) -> MonitorRect {
        unsafe {
            let hmon = if use_primary || hwnd_raw == 0 {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            } else {
                MonitorFromWindow(hwnd_from_isize(hwnd_raw), MONITOR_DEFAULTTONEAREST)
            };
            monitor_info_to_rect(hmon, true)
        }
    }

    #[allow(dead_code)]
    pub fn get_monitor_work_rect_at_point_px(x: i32, y: i32) -> MonitorRect {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            monitor_info_to_rect(hmon, true)
        }
    }

    #[allow(dead_code)]
    pub fn get_monitor_bounds_at_point_px(x: i32, y: i32) -> MonitorRect {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            monitor_info_to_rect(hmon, false)
        }
    }

    fn monitor_info_to_rect(hmon: HMONITOR, use_work_area: bool) -> MonitorRect {
        if hmon.is_invalid() {
            return MonitorRect::default();
        }
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut info).as_bool() {
                return MonitorRect::default();
            }
            let (dpi_x, dpi_y) = get_monitor_dpi(hmon);
            let rc = if use_work_area {
                info.rcWork
            } else {
                info.rcMonitor
            };
            MonitorRect {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
                dpi_x,
                dpi_y,
            }
        }
    }

    fn get_monitor_dpi(hmon: HMONITOR) -> (u32, u32) {
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        unsafe {
            if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x > 0
                && dpi_y > 0
            {
                return (dpi_x, dpi_y);
            }
        }
        (96, 96)
    }

    pub fn get_dpi_for_window(hwnd_raw: isize) -> (u32, u32) {
        if hwnd_raw == 0 {
            return (96, 96);
        }
        unsafe {
            let hwnd = hwnd_from_isize(hwnd_raw);
            let dpi = GetDpiForWindow(hwnd);
            if dpi > 0 {
                return (dpi, dpi);
            }
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            get_monitor_dpi(hmon)
        }
    }

    pub fn get_window_rect_px(hwnd_raw: isize) -> Option<ScreenRectPx> {
        if hwnd_raw == 0 {
            return None;
        }
        let mut rc = RECT::default();
        unsafe {
            if GetWindowRect(hwnd_from_isize(hwnd_raw), &mut rc).is_ok() {
                Some(ScreenRectPx::new(rc.left, rc.top, rc.right, rc.bottom))
            } else {
                None
            }
        }
    }

    pub fn get_cursor_pos_px() -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_ok() {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
    }

    pub fn move_window_px(hwnd_raw: isize, left_px: i32, top_px: i32) -> bool {
        if hwnd_raw == 0 {
            return false;
        }
        unsafe {
            SetWindowPos(
                hwnd_from_isize(hwnd_raw),
                HWND::default(),
                left_px,
                top_px,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .is_ok()
        }
    }

    struct VisibilityCtx<'a> {
        self_hwnd: HWND,
        pids: &'a HashSet<u32>,
        found_unoccluded: bool,
    }

    unsafe extern "system" fn enum_spotify_visible(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut VisibilityCtx<'_>);
        if hwnd == ctx.self_hwnd
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || is_cloaked(hwnd)
        {
            return BOOL(1);
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.pids.contains(&pid) {
            return BOOL(1);
        }

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }

        let Some(rect) = try_get_bounds(hwnd) else {
            return BOOL(1);
        };
        if rect.width() < 300 || rect.height() < 200 {
            return BOOL(1);
        }

        let center_x = rect.left + (rect.width() / 2);
        let center_y = rect.top + (rect.height() / 2);
        let top_bar_y = rect.top + (rect.height() / 4).min(48);

        if !is_point_occluded_above(hwnd, ctx.self_hwnd, center_x, center_y)
            || !is_point_occluded_above(hwnd, ctx.self_hwnd, center_x, top_bar_y)
        {
            ctx.found_unoccluded = true;
            return BOOL(0);
        }

        BOOL(1)
    }

    pub fn is_spotify_visible_on_screen(self_hwnd_raw: isize, pids: &HashSet<u32>) -> bool {
        let self_hwnd = hwnd_from_isize(self_hwnd_raw);
        unsafe {
            let fg = GetForegroundWindow();
            if !fg.0.is_null()
                && !IsIconic(fg).as_bool()
                && IsWindowVisible(fg).as_bool()
                && !is_cloaked(fg)
            {
                let mut fg_pid: u32 = 0;
                GetWindowThreadProcessId(fg, Some(&mut fg_pid));
                if pids.contains(&fg_pid) {
                    return true;
                }
            }

            let mut ctx = VisibilityCtx {
                self_hwnd,
                pids,
                found_unoccluded: false,
            };
            let _ = EnumWindows(
                Some(enum_spotify_visible),
                LPARAM(&mut ctx as *mut VisibilityCtx<'_> as isize),
            );
            ctx.found_unoccluded
        }
    }

    pub fn is_foreground_fullscreen_on_same_monitor(
        self_hwnd_raw: isize,
        island_rect_px: ScreenRectPx,
    ) -> Option<ScreenRectPx> {
        let self_hwnd = hwnd_from_isize(self_hwnd_raw);
        unsafe {
            let island_center = POINT {
                x: island_rect_px.left + (island_rect_px.width() / 2),
                y: island_rect_px.top + 16,
            };
            let island_mon = MonitorFromPoint(island_center, MONITOR_DEFAULTTONEAREST);
            if island_mon.is_invalid() {
                return None;
            }

            let mut mon_info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(island_mon, &mut mon_info).as_bool() {
                return None;
            }
            let monitor_rect = ScreenRectPx::new(
                mon_info.rcMonitor.left,
                mon_info.rcMonitor.top,
                mon_info.rcMonitor.right,
                mon_info.rcMonitor.bottom,
            );

            let fg = GetForegroundWindow();
            if fg.0.is_null()
                || fg == self_hwnd
                || IsIconic(fg).as_bool()
                || !IsWindowVisible(fg).as_bool()
                || is_cloaked(fg)
            {
                return None;
            }

            let class_name = get_window_class_name(fg);
            if matches!(
                class_name.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return None;
            }

            let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            if fg_mon != island_mon {
                return None;
            }

            if let Ok(qstate) = SHQueryUserNotificationState() {
                if qstate == QUNS_RUNNING_D3D_FULL_SCREEN {
                    return Some(monitor_rect);
                }
            }

            let fg_rect = try_get_bounds(fg)?;
            let covers_monitor = fg_rect.left <= monitor_rect.left + 2
                && fg_rect.top <= monitor_rect.top + 2
                && fg_rect.right >= monitor_rect.right - 2
                && fg_rect.bottom >= monitor_rect.bottom - 2;
            if covers_monitor {
                Some(monitor_rect)
            } else {
                None
            }
        }
    }

    unsafe fn is_point_occluded_above(target: HWND, self_hwnd: HWND, x: i32, y: i32) -> bool {
        let mut cursor = GetWindow(target, GW_HWNDPREV).unwrap_or_default();
        while !cursor.0.is_null() {
            if cursor != self_hwnd
                && IsWindowVisible(cursor).as_bool()
                && !IsIconic(cursor).as_bool()
                && !is_cloaked(cursor)
            {
                let ex_style = GetWindowLongW(cursor, GWL_EXSTYLE) as u32;
                if (ex_style & WS_EX_TOOLWINDOW.0) == 0 {
                    if let Some(r) = try_get_bounds(cursor) {
                        if r.width() > 0 && r.height() > 0 && r.contains(x, y) {
                            return true;
                        }
                    }
                }
            }
            cursor = GetWindow(cursor, GW_HWNDPREV).unwrap_or_default();
        }
        false
    }

    unsafe fn try_get_bounds(hwnd: HWND) -> Option<ScreenRectPx> {
        let mut rc = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            return Some(ScreenRectPx::new(rc.left, rc.top, rc.right, rc.bottom));
        }

        if GetWindowRect(hwnd, &mut rc).is_ok() {
            Some(ScreenRectPx::new(rc.left, rc.top, rc.right, rc.bottom))
        } else {
            None
        }
    }

    unsafe fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: i32 = 0;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut i32 as *mut c_void,
            size_of::<i32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }

    unsafe fn get_window_class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}
