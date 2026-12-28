#![cfg_attr(not(windows), allow(dead_code))]
//! Win32 system tray icon (`Shell_NotifyIconW`) and shared popup context menu.

pub const WM_TRAYICON: u32 = 0x8000 + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMenuCommand {
    ToggleExpand,
    OpenSpotify,
    SnapTopCenter,
    RepairBridge,
    ToggleAutoFollowSpotify,
    ToggleTranslation,
    ToggleHideWhenSpotifyVisible,
    ToggleHideInFullscreen,
    ToggleAutoCollapse,
    ToggleStartup,
    ExitAll,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TrayMenuState {
    pub auto_follow_spotify: bool,
    pub translate_lyrics_vi: bool,
    pub hide_when_spotify_visible: bool,
    pub hide_in_fullscreen: bool,
    pub auto_collapse_on_deactivate: bool,
    pub startup_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    LeftClick,
    DoubleClick,
    MenuCommand(TrayMenuCommand),
}

/// Shows the SpotiIsland Win32 popup context menu at the current cursor position
/// (reused for both tray icon right-click and Dynamic Island right-click).
pub fn show_context_menu(owner_hwnd: isize, state: TrayMenuState) -> Option<TrayMenuCommand> {
    #[cfg(windows)]
    {
        win_impl::show_context_menu(owner_hwnd, state)
    }
    #[cfg(not(windows))]
    {
        let _ = (owner_hwnd, state);
        None
    }
}

/// System tray icon bound to a Win32 owner window (`owner_hwnd`).
pub struct TrayIcon {
    #[cfg(windows)]
    inner: win_impl::WinTrayIcon,
    #[cfg(not(windows))]
    _stub: (),
}

impl TrayIcon {
    pub fn new(owner_hwnd: isize, initial_tooltip: &str) -> Option<Self> {
        #[cfg(windows)]
        {
            win_impl::WinTrayIcon::new(owner_hwnd, initial_tooltip).map(|inner| Self { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = (owner_hwnd, initial_tooltip);
            Some(Self { _stub: () })
        }
    }

    pub fn update_tooltip(&self, text: &str) {
        #[cfg(windows)]
        {
            self.inner.update_tooltip(text);
        }
        #[cfg(not(windows))]
        {
            let _ = text;
        }
    }

    /// Processes a `WM_TRAYICON` message received by `owner_hwnd`.
    pub fn handle_tray_message(
        &self,
        lparam: isize,
        menu_state: TrayMenuState,
    ) -> Option<TrayEvent> {
        #[cfg(windows)]
        {
            self.inner.handle_tray_message(lparam, menu_state)
        }
        #[cfg(not(windows))]
        {
            let _ = (lparam, menu_state);
            None
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HANDLE, HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HDC, HGDIOBJ,
    };
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
        LoadIconW, PostMessageW, SetForegroundWindow, TrackPopupMenuEx, HICON, ICONINFO,
        IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
    };

    use super::{TrayEvent, TrayMenuCommand, TrayMenuState, WM_TRAYICON};

    const CMD_TOGGLE_EXPAND: usize = 1001;
    const CMD_OPEN_SPOTIFY: usize = 1002;
    const CMD_SNAP_CENTER: usize = 1003;
    const CMD_REPAIR_BRIDGE: usize = 1004;
    const CMD_TOGGLE_AUTO_FOLLOW: usize = 1005;
    const CMD_TOGGLE_TRANSLATION: usize = 1006;
    const CMD_TOGGLE_HIDE_SPOTIFY: usize = 1007;
    const CMD_TOGGLE_HIDE_FULLSCREEN: usize = 1008;
    const CMD_TOGGLE_AUTO_COLLAPSE: usize = 1009;
    const CMD_TOGGLE_STARTUP: usize = 1010;
    const CMD_EXIT_ALL: usize = 1011;

    fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    pub struct WinTrayIcon {
        owner_hwnd: HWND,
        hicon: HICON,
        owns_icon: bool,
    }

    impl WinTrayIcon {
        pub fn new(owner_hwnd_raw: isize, initial_tooltip: &str) -> Option<Self> {
            let owner_hwnd = hwnd_from_isize(owner_hwnd_raw);
            if owner_hwnd.0.is_null() {
                return None;
            }

            let (hicon, owns_icon) = match create_dynamic_island_tray_icon() {
                Some(icon) => (icon, true),
                None => {
                    let fallback =
                        unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() };
                    (fallback, false)
                }
            };

            let icon = Self {
                owner_hwnd,
                hicon,
                owns_icon,
            };

            let nid = icon.make_nid(initial_tooltip);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            }

            Some(icon)
        }

        pub fn update_tooltip(&self, text: &str) {
            let nid = self.make_nid(text);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

        pub fn handle_tray_message(
            &self,
            lparam: isize,
            menu_state: TrayMenuState,
        ) -> Option<TrayEvent> {
            let event_id = (lparam as u32) & 0xFFFF;
            match event_id {
                WM_LBUTTONUP => Some(TrayEvent::LeftClick),
                WM_LBUTTONDBLCLK => Some(TrayEvent::DoubleClick),
                WM_RBUTTONUP => show_context_menu(self.owner_hwnd.0 as isize, menu_state)
                    .map(TrayEvent::MenuCommand),
                _ => None,
            }
        }

        fn make_nid(&self, tooltip: &str) -> NOTIFYICONDATAW {
            let mut nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.owner_hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: self.hicon,
                ..Default::default()
            };

            let tip = if tooltip.is_empty() {
                "SpotiIsland"
            } else {
                tooltip
            };
            let wide: Vec<u16> = tip.encode_utf16().take(nid.szTip.len() - 1).collect();
            nid.szTip[..wide.len()].copy_from_slice(&wide);
            nid.szTip[wide.len()] = 0;
            nid
        }
    }

    impl Drop for WinTrayIcon {
        fn drop(&mut self) {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.owner_hwnd,
                uID: 1,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                if self.owns_icon && !self.hicon.is_invalid() {
                    let _ = DestroyIcon(self.hicon);
                }
            }
        }
    }

    pub fn show_context_menu(owner_hwnd_raw: isize, state: TrayMenuState) -> Option<TrayMenuCommand> {
        let owner_hwnd = hwnd_from_isize(owner_hwnd_raw);
        if owner_hwnd.0.is_null() {
            return None;
        }

        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return None;
            };
            if hmenu.is_invalid() {
                return None;
            }

            let append_item = |id: usize, text: &str, checked: Option<bool>| {
                let wide = HSTRING::from(text);
                let flags = match checked {
                    Some(true) => MF_STRING | MF_CHECKED,
                    Some(false) => MF_STRING | MF_UNCHECKED,
                    None => MF_STRING,
                };
                let _ = AppendMenuW(hmenu, flags, id, PCWSTR(wide.as_ptr()));
            };

            append_item(CMD_TOGGLE_EXPAND, "Mở rộng / Thu gọn Island", None);
            append_item(CMD_OPEN_SPOTIFY, "Mở Spotify", None);
            append_item(CMD_SNAP_CENTER, "Đưa về giữa đỉnh màn hình", None);
            append_item(
                CMD_REPAIR_BRIDGE,
                "Cài / Sửa kết nối Spotify (Spicetify)",
                None,
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            append_item(
                CMD_TOGGLE_AUTO_FOLLOW,
                "Tự bật/tắt theo Spotify",
                Some(state.auto_follow_spotify),
            );
            append_item(
                CMD_TOGGLE_TRANSLATION,
                "Dịch lời bài hát (Tiếng Việt)",
                Some(state.translate_lyrics_vi),
            );
            append_item(
                CMD_TOGGLE_HIDE_SPOTIFY,
                "Tự ẩn khi Spotify hiện trên màn hình",
                Some(state.hide_when_spotify_visible),
            );
            append_item(
                CMD_TOGGLE_HIDE_FULLSCREEN,
                "Ẩn lên trên khi mở app toàn màn hình",
                Some(state.hide_in_fullscreen),
            );
            append_item(
                CMD_TOGGLE_AUTO_COLLAPSE,
                "Tự thu gọn khi bấm ra ngoài",
                Some(state.auto_collapse_on_deactivate),
            );
            append_item(
                CMD_TOGGLE_STARTUP,
                "Khởi động cùng Windows",
                Some(state.startup_enabled),
            );

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_item(CMD_EXIT_ALL, "Thoát hoàn toàn", None);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(owner_hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
                pt.x,
                pt.y,
                owner_hwnd,
                None,
            );
            let _ = PostMessageW(owner_hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu);

            map_command(cmd.0 as usize)
        }
    }

    fn map_command(cmd_id: usize) -> Option<TrayMenuCommand> {
        match cmd_id {
            CMD_TOGGLE_EXPAND => Some(TrayMenuCommand::ToggleExpand),
            CMD_OPEN_SPOTIFY => Some(TrayMenuCommand::OpenSpotify),
            CMD_SNAP_CENTER => Some(TrayMenuCommand::SnapTopCenter),
            CMD_REPAIR_BRIDGE => Some(TrayMenuCommand::RepairBridge),
            CMD_TOGGLE_AUTO_FOLLOW => Some(TrayMenuCommand::ToggleAutoFollowSpotify),
            CMD_TOGGLE_TRANSLATION => Some(TrayMenuCommand::ToggleTranslation),
            CMD_TOGGLE_HIDE_SPOTIFY => Some(TrayMenuCommand::ToggleHideWhenSpotifyVisible),
            CMD_TOGGLE_HIDE_FULLSCREEN => Some(TrayMenuCommand::ToggleHideInFullscreen),
            CMD_TOGGLE_AUTO_COLLAPSE => Some(TrayMenuCommand::ToggleAutoCollapse),
            CMD_TOGGLE_STARTUP => Some(TrayMenuCommand::ToggleStartup),
            CMD_EXIT_ALL => Some(TrayMenuCommand::ExitAll),
            _ => None,
        }
    }

    fn create_dynamic_island_tray_icon() -> Option<HICON> {
        const SIZE: i32 = 32;
        unsafe {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: SIZE,
                    biHeight: -SIZE,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [Default::default(); 1],
            };

            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let color_bitmap = CreateDIBSection(
                HDC::default(),
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                HANDLE::default(),
                0,
            )
            .ok()?;
            if color_bitmap.is_invalid() || bits_ptr.is_null() {
                return None;
            }

            let mask_bitmap = CreateBitmap(SIZE, SIZE, 1, 1, None);
            if mask_bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(color_bitmap.0));
                return None;
            }

            let pixels =
                std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (SIZE * SIZE) as usize);
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let nx = ((x as f64) - 15.5) / 14.0;
                    let ny = ((y as f64) - 15.5) / 14.0;
                    let squircle = nx.abs().powi(4) + ny.abs().powi(4);
                    let idx = (y * SIZE + x) as usize;
                    if squircle > 1.0 {
                        pixels[idx] = 0x0000_0000;
                        continue;
                    }

                    let pill_dx = ((x as f64) - 15.5).abs();
                    let pill_dy = ((y as f64) - 15.5).abs();
                    if pill_dx <= 10.5 && pill_dy <= 5.5 {
                        let dx = (x as f64) - 10.5;
                        let dy = (y as f64) - 15.5;
                        let dist_dot = (dx * dx + dy * dy).sqrt();
                        if dist_dot <= 2.6 {
                            pixels[idx] = 0xFF1D_B954;
                        } else if (x == 16 || x == 17) && dy.abs() <= 2.5 {
                            pixels[idx] = 0xFF1D_B954;
                        } else if (x == 20 || x == 21) && dy.abs() <= 1.8 {
                            pixels[idx] = 0xFF28_E06B;
                        } else {
                            pixels[idx] = 0xFF0A_0A0E;
                        }
                    } else {
                        pixels[idx] = 0xFF1A_1B24;
                    }
                }
            }

            let icon_info = ICONINFO {
                fIcon: BOOL(1),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask_bitmap,
                hbmColor: color_bitmap,
            };

            let result = CreateIconIndirect(&icon_info).ok();
            let _ = DeleteObject(HGDIOBJ(color_bitmap.0));
            let _ = DeleteObject(HGDIOBJ(mask_bitmap.0));
            result.filter(|h| !h.is_invalid())
        }
    }
}
