use std::fs;
use std::io;
use std::path::Path;

use sha2::{Digest, Sha256};

const RAW_BRIDGE_SCRIPT: &str = include_str!("../../../spicetify-extension/spoti-island-bridge.js");
const UTF8_BOM: &[u8; 3] = &[0xEF, 0xBB, 0xBF];

/// Returns the embedded `spoti-island-bridge.js` source (UTF-8, without any leading BOM).
pub fn read_bridge_script() -> &'static str {
    RAW_BRIDGE_SCRIPT
        .strip_prefix('\u{feff}')
        .unwrap_or(RAW_BRIDGE_SCRIPT)
}

/// Computes the lowercase hex SHA-256 digest of the embedded bridge script.
pub fn script_sha256() -> String {
    sha256_hex(read_bridge_script().as_bytes())
}

/// Returns `true` when `dest` exists, contains no UTF-8 BOM prefix, and its SHA-256 digest
/// matches the embedded bridge script.
pub fn is_deployed_up_to_date(dest: &Path) -> bool {
    let Ok(bytes) = fs::read(dest) else {
        return false;
    };
    if bytes.starts_with(UTF8_BOM) {
        return false;
    }
    sha256_hex(&bytes) == script_sha256()
}

/// Writes the embedded bridge script to `dest` as UTF-8 without BOM, creating parent directories.
pub fn write_bridge_script(dest: &Path) -> io::Result<()> {
    let content = read_bridge_script();
    if content.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Embedded spoti-island-bridge.js is empty",
        ));
    }

    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    fs::write(dest, content.as_bytes())
}

/// Deploys the Spicetify bridge extension to `dest` as UTF-8 without BOM.
///
/// Always prefers the compiled-in embedded script over any stale copy on disk; `fallback_disk_path`
/// is only used if the embedded payload were unavailable.
pub fn deploy_bridge_script(dest: &Path, fallback_disk_path: Option<&Path>) -> io::Result<bool> {
    if dest.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Destination path must not be empty",
        ));
    }

    if write_bridge_script(dest).is_ok() {
        return Ok(true);
    }

    if let Some(fallback) = fallback_disk_path {
        if fallback.is_file() {
            if let Some(parent) = dest.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            let raw = fs::read(fallback)?;
            let stripped = raw.strip_prefix(UTF8_BOM).unwrap_or(&raw);
            fs::write(dest, stripped)?;
            return Ok(true);
        }
    }

    Ok(false)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
