// 3F-ZIP build script: embed app icon + version info into every executable
// via MinGW windres (available on this machine's x86_64-pc-windows-gnu toolchain).

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc = manifest.join("assets/app.rc");
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let obj = PathBuf::from(&out_dir).join("app_res.o");

    let status = std::process::Command::new("windres")
        .arg("--input")
        .arg(&rc)
        .arg("--output-format=coff")
        .arg("--output")
        .arg(&obj)
        .status()
        .expect("failed to run windres; ensure MinGW windres is on PATH");
    assert!(status.success(), "windres failed to compile assets/app.rc");

    println!("cargo:rustc-link-arg={}", obj.display());
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
}
