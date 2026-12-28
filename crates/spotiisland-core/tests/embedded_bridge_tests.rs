use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use spotiisland_core::embedded_bridge::{
    deploy_bridge_script, is_deployed_up_to_date, read_bridge_script, script_sha256,
    write_bridge_script,
};

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()))
}

#[test]
fn read_bridge_script_returns_script_matching_repository_source() {
    let embedded = read_bridge_script();
    assert!(embedded.contains("DEFAULT_PORT = 29741"));
    assert!(embedded.contains("ws://127.0.0.1:"));

    let repo_script_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spicetify-extension/spoti-island-bridge.js");
    let disk_content = fs::read_to_string(&repo_script_path)
        .expect("repository spoti-island-bridge.js should exist");

    assert_eq!(
        disk_content.replace("\r\n", "\n"),
        embedded.replace("\r\n", "\n")
    );
    assert_eq!(script_sha256().len(), 64);
}

#[test]
fn write_bridge_script_creates_directories_and_writes_utf8_without_bom() {
    let temp_root = unique_temp_dir("spotiisland-bridge-test");
    let destination = temp_root
        .join("nested")
        .join("Extensions")
        .join("spoti-island-bridge.js");

    write_bridge_script(&destination).expect("write should succeed");
    assert!(destination.is_file());

    let bytes = fs::read(&destination).unwrap();
    let has_bom = bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
    assert!(!has_bom);

    let actual = String::from_utf8(bytes).unwrap();
    assert_eq!(actual, read_bridge_script());
    assert!(is_deployed_up_to_date(&destination));

    // Prepending a UTF-8 BOM should cause is_deployed_up_to_date to return false.
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(read_bridge_script().as_bytes());
    fs::write(&destination, with_bom).unwrap();
    assert!(!is_deployed_up_to_date(&destination));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn deploy_bridge_script_prefers_embedded_resource_over_stale_disk_file() {
    let temp_root = unique_temp_dir("spotiisland-deploy-test");
    let stale_file = temp_root.join("stale.js");
    let destination = temp_root.join("Extensions").join("spoti-island-bridge.js");

    fs::create_dir_all(&temp_root).unwrap();
    fs::write(&stale_file, "// stale bridge copy").unwrap();

    let deployed = deploy_bridge_script(&destination, Some(&stale_file)).unwrap();
    assert!(deployed);
    assert!(destination.is_file());

    let deployed_text = fs::read_to_string(&destination).unwrap();
    assert!(!deployed_text.contains("// stale bridge copy"));
    assert_eq!(deployed_text, read_bridge_script());
    assert!(is_deployed_up_to_date(&destination));

    let _ = fs::remove_dir_all(&temp_root);
}
