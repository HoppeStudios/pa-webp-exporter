use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/app.ico");
    let rc = out.join("app.rc");
    fs::write(&rc,format!("1 ICON \"{}\"\n1 VERSIONINFO\nFILEVERSION 1,2,0,0\nPRODUCTVERSION 1,2,0,0\nFILEOS 0x40004\nFILETYPE 1\nBEGIN\nBLOCK \"StringFileInfo\" BEGIN BLOCK \"040904b0\" BEGIN\nVALUE \"ProductName\", \"PA WebP Exporter\\0\"\nVALUE \"FileDescription\", \"Native Rust price action replay exporter\\0\"\nVALUE \"FileVersion\", \"1.2.0\\0\"\nEND END\nBLOCK \"VarFileInfo\" BEGIN VALUE \"Translation\", 0x409, 1200 END\nEND\n",icon.display().to_string().replace('\\',"/"))).unwrap();
    let object = out.join("app-icon.o");
    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".into());
    assert!(
        Command::new(windres)
            .args(["-i"])
            .arg(rc)
            .args(["-o"])
            .arg(&object)
            .args(["-O", "coff"])
            .status()
            .unwrap()
            .success(),
        "Icon resource failed"
    );
    println!("cargo:rustc-link-arg={}", object.display());
}
