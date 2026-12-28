#![cfg_attr(not(windows), allow(dead_code))]
//! Spicetify CLI discovery, silent bridge deployment, `config-xpui.ini` verification,
//! background auto-healing (`ensure_bridge_installed_async`), and one-click installer launcher.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use spotiisland_core::embedded_bridge::{deploy_bridge_script, is_deployed_up_to_date};

const BRIDGE_FILENAME: &str = "spoti-island-bridge.js";
static REPAIR_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpicetifyRepairResult {
    pub success: bool,
    pub missing_spicetify_cli: bool,
    pub message: String,
}

impl SpicetifyRepairResult {
    fn ok(message: impl Into<String>) -> Self {
        Self {
            success: true,
            missing_spicetify_cli: false,
            message: message.into(),
        }
    }

    fn err(missing_cli: bool, message: impl Into<String>) -> Self {
        Self {
            success: false,
            missing_spicetify_cli: missing_cli,
            message: message.into(),
        }
    }
}

/// Returns `true` if `spicetify.exe` (or `spicetify` on non-Windows) can be located.
pub fn is_spicetify_installed() -> bool {
    resolve_spicetify_executable().is_some()
}

/// Locates `spicetify.exe` in standard Windows install directories and `PATH`.
pub fn resolve_spicetify_executable() -> Option<PathBuf> {
    #[cfg(windows)]
    const EXE_NAME: &str = "spicetify.exe";
    #[cfg(not(windows))]
    const EXE_NAME: &str = "spicetify";

    let mut candidates = Vec::new();

    if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
        if !local_appdata.trim().is_empty() {
            candidates.push(PathBuf::from(&local_appdata).join("spicetify").join(EXE_NAME));
        }
    }
    if let Ok(user_profile) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        if !user_profile.trim().is_empty() {
            let base = PathBuf::from(&user_profile);
            candidates.push(base.join("spicetify-cli").join(EXE_NAME));
            candidates.push(base.join(".spicetify").join(EXE_NAME));
        }
    }

    for path in candidates {
        if path.is_file() {
            return Some(path);
        }
    }

    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join(EXE_NAME);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Launches an interactive PowerShell terminal to install Spicetify CLI if the user chooses to.
pub fn launch_spicetify_installer_terminal() -> bool {
    #[cfg(windows)]
    {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "Write-Host '=== Cài đặt Spicetify CLI cho SpotiIsland ===' -ForegroundColor Cyan; ",
            "iwr -useb https://raw.githubusercontent.com/spicetify/cli/main/install.ps1 | iex; ",
            "Write-Host ''; ",
            "Write-Host 'Sau khi cài xong, hãy quay lại SpotiIsland -> Chuột phải -> Cài / Sửa kết nối Spotify (Spicetify).' -ForegroundColor Green"
        );

        let args = format!("-NoExit -ExecutionPolicy Bypass -Command \"{SCRIPT}\"");
        let verb = HSTRING::from("open");
        let file = HSTRING::from("powershell.exe");
        let params = HSTRING::from(args);

        unsafe {
            let res = ShellExecuteW(
                HWND::default(),
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR(params.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            (res.0 as isize) > 32
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Automatic silent bridge healing (called in the background when Spotify is running
/// without an active Spicetify WebSocket connection).
///
/// Deploys the embedded `spoti-island-bridge.js` if missing or outdated, ensures it is
/// registered in `config-xpui.ini`, and runs hidden `spicetify apply` (fallback `backup apply`).
pub async fn ensure_bridge_installed_async() -> SpicetifyRepairResult {
    run_repair_inner(false).await
}

/// Explicit user-triggered repair (`Cài / Sửa kết nối Spotify (Spicetify)`):
/// always deploys the latest embedded bridge, configures the extension, and applies Spicetify.
pub async fn repair_bridge_async() -> SpicetifyRepairResult {
    run_repair_inner(true).await
}

struct RepairGuard;

impl RepairGuard {
    fn try_acquire() -> Option<Self> {
        REPAIR_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for RepairGuard {
    fn drop(&mut self) {
        REPAIR_IN_PROGRESS.store(false, Ordering::Release);
    }
}

async fn run_repair_inner(force_config_cmd: bool) -> SpicetifyRepairResult {
    let Some(_guard) = RepairGuard::try_acquire() else {
        return SpicetifyRepairResult::err(false, "Đang tiến hành sửa kết nối Spicetify...");
    };

    let Some(spicetify_exe) = resolve_spicetify_executable() else {
        return SpicetifyRepairResult::err(
            true,
            "Chưa tìm thấy Spicetify CLI trên máy. Đang dùng chế độ đồng bộ SMTC tự động.",
        );
    };

    let config_dir = resolve_config_dir_async(&spicetify_exe).await;
    let dest_path = config_dir.join("Extensions").join(BRIDGE_FILENAME);

    let needs_deploy = force_config_cmd || !is_deployed_up_to_date(&dest_path);
    if needs_deploy {
        let fallback = find_bundled_bridge_file();
        match deploy_bridge_script(&dest_path, fallback.as_deref()) {
            Ok(true) => {}
            Ok(false) | Err(_) => {
                return SpicetifyRepairResult::err(
                    false,
                    "Không thể trích xuất spoti-island-bridge.js để cài vào Spicetify.",
                );
            }
        }
    }

    let ini_path = config_dir.join("config-xpui.ini");
    let already_configured = is_extension_listed_in_config(&ini_path, BRIDGE_FILENAME);

    if force_config_cmd || !already_configured {
        match run_hidden_command_async(
            &spicetify_exe,
            &["config", "extensions", BRIDGE_FILENAME],
            Duration::from_secs(15),
        )
        .await
        {
            Ok(0) => {}
            Ok(code) => {
                return SpicetifyRepairResult::err(
                    false,
                    format!("Lỗi 'spicetify config' (mã {code})."),
                );
            }
            Err(msg) => {
                return SpicetifyRepairResult::err(false, msg);
            }
        }
    }

    match run_hidden_command_async(&spicetify_exe, &["apply"], Duration::from_secs(35)).await {
        Ok(0) => {
            return SpicetifyRepairResult::ok("Đã cài & kích hoạt lại Spicetify Bridge!");
        }
        Ok(_) | Err(_) => {}
    }

    match run_hidden_command_async(
        &spicetify_exe,
        &["backup", "apply"],
        Duration::from_secs(45),
    )
    .await
    {
        Ok(0) => SpicetifyRepairResult::ok("Đã backup & kích hoạt lại Spicetify Bridge!"),
        Ok(_) => SpicetifyRepairResult::err(
            false,
            "Spicetify apply thất bại. Hãy chắc chắn bạn dùng Spotify bản từ spotify.com (không phải Microsoft Store) và thử chạy 'spicetify backup apply'.",
        ),
        Err(msg) => SpicetifyRepairResult::err(false, msg),
    }
}

/// Checks whether `config-xpui.ini` already enables `extension_name` under its `extensions = ...` entry.
pub fn is_extension_listed_in_config(config_ini_path: &Path, extension_name: &str) -> bool {
    let Ok(contents) = std::fs::read_to_string(config_ini_path) else {
        return false;
    };

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("extensions") {
                for token in value.split('|') {
                    if token.trim().eq_ignore_ascii_case(extension_name) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn find_bundled_bridge_file() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let base_dir = exe.parent()?;

    let candidates = [
        base_dir.join(BRIDGE_FILENAME),
        base_dir.join("spicetify-extension").join(BRIDGE_FILENAME),
        base_dir
            .join("..")
            .join("spicetify-extension")
            .join(BRIDGE_FILENAME),
        base_dir
            .join("..")
            .join("..")
            .join("spicetify-extension")
            .join(BRIDGE_FILENAME),
    ];

    candidates.into_iter().find(|p| p.is_file())
}

async fn resolve_config_dir_async(spicetify_exe: &Path) -> PathBuf {
    let mut cmd = tokio::process::Command::new(spicetify_exe);
    cmd.arg("config-dir")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    configure_hidden_window(&mut cmd);

    if let Ok(Ok(output)) = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !stdout.is_empty() {
                return PathBuf::from(stdout);
            }
        }
    }

    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("spicetify");
        }
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        return PathBuf::from(home).join(".config").join("spicetify");
    }
    PathBuf::from("spicetify")
}

async fn run_hidden_command_async(
    exe: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<i32, String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    configure_hidden_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Không thể chạy spicetify: {e}"))?;

    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => Ok(status.code().unwrap_or(-1)),
        Ok(Err(e)) => Err(format!("Lỗi chạy spicetify: {e}")),
        Err(_) => {
            let _ = child.kill().await;
            Err("Thao tác sửa kết nối quá thời gian chờ.".to_string())
        }
    }
}

fn configure_hidden_window(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_bridge_extension_in_config_xpui_ini() {
        let dir = std::env::temp_dir().join(format!(
            "spotiisland_spicetify_ini_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let ini = dir.join("config-xpui.ini");

        std::fs::write(
            &ini,
            "[AdditionalOptions]\nextensions = foo.js|spoti-island-bridge.js|bar.js\n",
        )
        .unwrap();
        assert!(is_extension_listed_in_config(&ini, BRIDGE_FILENAME));

        std::fs::write(&ini, "[AdditionalOptions]\nextensions = foo.js|bar.js\n").unwrap();
        assert!(!is_extension_listed_in_config(&ini, BRIDGE_FILENAME));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
