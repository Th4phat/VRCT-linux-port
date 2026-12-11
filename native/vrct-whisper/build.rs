//! Copies numpy's OpenBLAS (`cargo xtask fetch-native` puts it in native/third_party/numpy/) next to
//! the binaries (target/<profile>/ and deps/ for the tests); mel.rs loads it from the exe's folder.
use std::path::{Path, PathBuf};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../third_party/numpy");
    println!("cargo:rerun-if-changed={}", dir.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        return linux(&dir);
    }
    let dll = std::fs::read_dir(&dir)
        .ok()
        .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "dll")))
        .unwrap_or_else(|| panic!("no OpenBLAS DLL in {}: run `cargo xtask fetch-native` in native/", dir.display()));
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // OUT_DIR = target/<profile>/build/vrct-whisper-<hash>/out (cargo 1.100: build/vrct-whisper/<hash>/out)
    let profile_dir = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(|p| p.parent()).unwrap();
    for dest_dir in [profile_dir.to_path_buf(), profile_dir.join("deps")] {
        std::fs::create_dir_all(&dest_dir).unwrap();
        let dest = dest_dir.join(dll.file_name().unwrap());
        if !dest.is_file() {
            std::fs::copy(&dll, dest).unwrap();
        }
    }
}

/// Linux: the wheel's OpenBLAS needs the libgfortran / libquadmath of the same folder (by their
/// sonames), so every library there is copied. Without them only `cargo check` works: this warns
/// instead of failing so the crates that depend on this one can still be checked.
fn linux(dir: &Path) {
    let libs: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains(".so"))).collect())
        .unwrap_or_default();
    if libs.is_empty() {
        println!("cargo:warning=no OpenBLAS in {}: run `cargo xtask fetch-native` in native/ (the mel features need it)", dir.display());
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let profile_dir = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(|p| p.parent()).unwrap();
    for dest_dir in [profile_dir.to_path_buf(), profile_dir.join("deps")] {
        std::fs::create_dir_all(&dest_dir).unwrap();
        for lib in &libs {
            let dest = dest_dir.join(lib.file_name().unwrap());
            if !dest.is_file() {
                std::fs::copy(lib, dest).unwrap();
            }
        }
    }
}
