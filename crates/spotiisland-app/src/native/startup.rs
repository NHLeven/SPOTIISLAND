#![cfg_attr(not(windows), allow(dead_code))]
//! Windows startup registry integration (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`).
//!
//! When `auto_follow_spotify` is enabled, registers `"<exe>" --watch` so Windows starts
//! the lightweight watcher silently at login and automatically opens the Island UI whenever
//! Spotify starts.

/// Returns true if SpotiIsland is currently registered to run at Windows startup.
pub fn is_startup_enabled() -> bool {
    #[cfg(windows)]
    {
        win_impl::is_startup_enabled()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Enables or disables the Windows startup registry entry.
///
/// When `enabled` is true and `auto_follow_spotify` is true, registers `"<exe>" --watch`.
/// Otherwise registers `"<exe>"`.
pub fn set_startup_enabled(enabled: bool, auto_follow_spotify: bool) {
    #[cfg(windows)]
    {
        win_impl::set_startup_enabled(enabled, auto_follow_spotify);
    }
    #[cfg(not(windows))]
    {
        let _ = (enabled, auto_follow_spotify);
    }
}

/// If startup is currently enabled, updates the stored command line if the executable moved
/// or if `auto_follow_spotify` changed (switching between `"<exe>" --watch` and `"<exe>"`).
pub fn refresh_startup_path_if_enabled(auto_follow_spotify: bool) {
    #[cfg(windows)]
    {
        win_impl::refresh_startup_path_if_enabled(auto_follow_spotify);
    }
    #[cfg(not(windows))]
    {
        let _ = auto_follow_spotify;
    }
}

#[cfg(windows)]
mod win_impl {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE,
        REG_SZ, REG_VALUE_TYPE,
    };

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "SpotiIsland";

    fn build_desired_command(auto_follow_spotify: bool) -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        let exe_str = exe.to_string_lossy();
        if exe_str.trim().is_empty() {
            return None;
        }
        if auto_follow_spotify {
            Some(format!("\"{}\" --watch", exe_str))
        } else {
            Some(format!("\"{}\"", exe_str))
        }
    }

    fn read_existing_value(hkey: HKEY) -> Option<String> {
        let value_name = HSTRING::from(VALUE_NAME);
        let mut val_type = REG_VALUE_TYPE(0);
        let mut cb_data: u32 = 0;

        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                Some(&mut val_type),
                None,
                Some(&mut cb_data),
            )
        };
        if res != ERROR_SUCCESS || cb_data < 2 {
            return None;
        }

        let mut buf = vec![0u8; cb_data as usize];
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr()),
                Some(&mut cb_data),
            )
        };
        if res != ERROR_SUCCESS {
            return None;
        }

        let u16_len = (cb_data as usize) / 2;
        let mut wide = Vec::with_capacity(u16_len);
        for chunk in buf[..u16_len * 2].chunks_exact(2) {
            wide.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        while wide.last() == Some(&0) {
            wide.pop();
        }
        let s = String::from_utf16_lossy(&wide);
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn write_string_value(hkey: HKEY, value: &str) {
        let value_name = HSTRING::from(VALUE_NAME);
        let mut wide: Vec<u16> = value.encode_utf16().collect();
        wide.push(0);
        let bytes: &[u8] =
            unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        unsafe {
            let _ = RegSetValueExW(hkey, PCWSTR(value_name.as_ptr()), 0, REG_SZ, Some(bytes));
        }
    }

    pub fn is_startup_enabled() -> bool {
        let subkey = HSTRING::from(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        let res = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
        };
        if res != ERROR_SUCCESS {
            return false;
        }

        let enabled = read_existing_value(hkey).is_some();
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        enabled
    }

    pub fn set_startup_enabled(enabled: bool, auto_follow_spotify: bool) {
        let subkey = HSTRING::from(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        let res = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
        };
        if res != ERROR_SUCCESS {
            return;
        }

        if enabled {
            if let Some(desired) = build_desired_command(auto_follow_spotify) {
                write_string_value(hkey, &desired);
            }
        } else {
            let value_name = HSTRING::from(VALUE_NAME);
            unsafe {
                let _ = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            }
        }

        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }

    pub fn refresh_startup_path_if_enabled(auto_follow_spotify: bool) {
        let subkey = HSTRING::from(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        let res = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_READ | KEY_WRITE,
                &mut hkey,
            )
        };
        if res != ERROR_SUCCESS {
            return;
        }

        if let Some(existing) = read_existing_value(hkey) {
            if let Some(desired) = build_desired_command(auto_follow_spotify) {
                if !existing.trim().eq_ignore_ascii_case(&desired) {
                    write_string_value(hkey, &desired);
                }
            }
        }

        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
}
