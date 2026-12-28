use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let manifest_path = manifest_dir.join("app.manifest");
    if !manifest_path.exists() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
    } else if target_env == "gnu" {
        // Embed RT_MANIFEST via windres when cross-compiling or building with MinGW if windres is present.
        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
        let rc_path = out_dir.join("spotiisland_manifest.rc");
        let res_path = out_dir.join("spotiisland_manifest.o");
        let escaped_manifest = manifest_path.display().to_string().replace('\\', "\\\\");
        let rc_contents = format!("1 24 \"{}\"\n", escaped_manifest);
        if std::fs::write(&rc_path, rc_contents).is_ok() {
            let windres_candidates = ["x86_64-w64-mingw32-windres", "windres"];
            for tool in windres_candidates {
                let status = Command::new(tool)
                    .arg("-i")
                    .arg(&rc_path)
                    .arg("-o")
                    .arg(&res_path)
                    .arg("-O")
                    .arg("coff")
                    .status();
                if let Ok(s) = status {
                    if s.success() && res_path.exists() {
                        println!("cargo:rustc-link-arg-bins={}", res_path.display());
                        break;
                    }
                }
            }
        }
    }
}
