//! One differential run against HCIPy, an independent optics library (MIT), at test time only: phase screens
//! written by `waffle export`, recomputed by tools/hcipy_check.py through `uv run`. Asked for, because uv
//! fetches Python packages on first use: `cargo test --release -- --ignored`. CI asks.

use std::process::Command;

#[test]
#[ignore = "uv fetches HCIPy on first use: cargo test --release -- --ignored"]
fn exported_phase_screens_agree_with_hcipy() {
    let dir = std::env::temp_dir().join(format!("waffle-hcipy-{}", std::process::id()));
    let export = Command::new(env!("CARGO_BIN_EXE_waffle")).arg("export").arg(&dir).status().unwrap();
    assert!(export.success(), "waffle export failed");
    let check = Command::new("uv")
        .args(["run", "--quiet", "tools/hcipy_check.py"])
        .arg(dir.join("export.json"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status();
    std::fs::remove_dir_all(&dir).ok();
    let check = check.expect("the comparison needs uv (https://docs.astral.sh/uv/)");
    assert!(check.success(), "HCIPy disagrees with the export, or the comparison could not run");
}
