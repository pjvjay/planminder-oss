use std::path::Path;
use std::process::Command;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_helper();
    }
    tauri_build::build();
}

/// Compiles helper/helper.swift into binaries/planminder-helper-<target>, where
/// Tauri picks it up as a bundled program (see tauri.macos.conf.json).
fn build_helper() {
    println!("cargo:rerun-if-changed=helper/helper.swift");
    let target = std::env::var("TARGET").expect("cargo sets TARGET");
    let arch = match target.split('-').next() {
        Some("aarch64") => "arm64",
        Some(other) => other,
        None => "x86_64",
    };
    let source = Path::new("helper/helper.swift");
    let output = Path::new("binaries").join(format!("planminder-helper-{target}"));
    std::fs::create_dir_all("binaries").expect("create binaries/");

    let newer = |a: &Path, b: &Path| match (a.metadata().and_then(|m| m.modified()), b.metadata().and_then(|m| m.modified())) {
        (Ok(a), Ok(b)) => a >= b,
        _ => false,
    };
    if newer(&output, source) {
        return;
    }
    // The same oldest macOS as the app itself (tauri.macos.conf.json).
    let status = Command::new("xcrun")
        .args(["swiftc", "-O", "-parse-as-library", "-target"])
        .arg(format!("{arch}-apple-macos14.0"))
        .arg("-o")
        .arg(&output)
        .arg(source)
        .status()
        .expect("xcrun swiftc could not be started; install the Xcode command line tools");
    assert!(status.success(), "helper/helper.swift did not compile");
}
