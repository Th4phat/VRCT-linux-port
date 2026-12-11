//! Links against the ctranslate2.dll of the Python wheel (`cargo xtask fetch-native` puts it and the
//! headers of the same version in native/third_party/ctranslate2/).
//!
//! CT2_DLL_DIR / CT2_INCLUDE_DIR override those folders.
//!
//! The wheel has no import library, so one is made from the DLL's export table (lib.exe /def). The
//! DLLs are copied next to the binaries (target/<profile>/ and deps/ for the tests) so they run
//! without PATH changes.
use std::env;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=shim/ct2_shim.cpp");
    println!("cargo:rerun-if-env-changed=CT2_DLL_DIR");
    println!("cargo:rerun-if-env-changed=CT2_INCLUDE_DIR");
    let third_party = Path::new(env!("CARGO_MANIFEST_DIR")).join("../third_party/ctranslate2");
    let dll_dir = env::var_os("CT2_DLL_DIR").map(PathBuf::from).unwrap_or_else(|| third_party.clone());
    let include_dir = env::var_os("CT2_INCLUDE_DIR").map(PathBuf::from).unwrap_or_else(|| third_party.join("include"));
    // whole folders: an added DLL or a changed header also reruns this
    println!("cargo:rerun-if-changed={}", dll_dir.display());
    println!("cargo:rerun-if-changed={}", include_dir.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        return linux(&dll_dir, &include_dir);
    }
    let dll_path = dll_dir.join("ctranslate2.dll");
    assert!(dll_path.is_file(), "{} not found: run `cargo xtask fetch-native` in native/", dll_path.display());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target = env::var("TARGET").unwrap();

    // ctranslate2.def from the export table, then ctranslate2.lib
    let dll = std::fs::read(&dll_path).expect("ctranslate2.dll");
    let pe = object::read::pe::PeFile64::parse(&*dll).expect("PE");
    let mut def = String::from("LIBRARY ctranslate2.dll\nEXPORTS\n");
    for export in pe.export_table().expect("exports").expect("no export table").exports().expect("exports") {
        if let Some(name) = export.name {
            writeln!(def, "    {}", String::from_utf8_lossy(name)).unwrap();
        }
    }
    std::fs::write(out.join("ctranslate2.def"), def).unwrap();
    let status = cc::windows_registry::find_tool(&target, "lib.exe")
        .expect("lib.exe")
        .to_command()
        .arg(format!("/def:{}", out.join("ctranslate2.def").display()))
        .arg("/machine:x64")
        .arg(format!("/out:{}", out.join("ctranslate2.lib").display()))
        .arg("/nologo")
        .status()
        .unwrap();
    assert!(status.success(), "lib.exe failed");

    // /MD (cc's default without +crt-static), C++17 as CTranslate2 requires
    cc::Build::new()
        .cpp(true)
        .file("shim/ct2_shim.cpp")
        .include(&include_dir)
        .flag("/std:c++17")
        .flag("/EHsc")
        .define("NDEBUG", None)
        .compile("ct2_shim");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=dylib=ctranslate2");

    // OUT_DIR = target/<profile>/build/vrct-ct2-<hash>/out (cargo 1.100: build/vrct-ct2/<hash>/out)
    let profile_dir = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(|p| p.parent()).unwrap();
    let dirs = [profile_dir.to_path_buf(), profile_dir.join("deps"), profile_dir.join("examples")];
    for dir in &dirs {
        std::fs::create_dir_all(dir).unwrap();
    }
    for entry in std::fs::read_dir(&dll_dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) {
            let source_len = entry.metadata().unwrap().len();
            let source = std::cell::LazyCell::new(|| std::fs::read(&path).unwrap());
            for dir in &dirs {
                let dest = dir.join(entry.file_name());
                let stale = std::fs::metadata(&dest).map_or(true, |d| {
                    d.len() != source_len || std::fs::read(&dest).unwrap() != *source
                });
                if stale {
                    std::fs::copy(&path, &dest).unwrap();
                }
            }
        }
    }
}

/// Linux: links the libctranslate2-<hash>.so.<version> of the manylinux wheel by its file name, which
/// is also its soname (what the binaries record and look up at run time; its own RPATH $ORIGIN finds
/// the libgomp beside it). Without the library and headers only `cargo check` works: this warns
/// instead of failing so the crates that depend on this one can still be checked.
fn linux(lib_dir: &Path, include_dir: &Path) {
    let lib = std::fs::read_dir(lib_dir)
        .ok()
        .and_then(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with("libctranslate2")));
    let Some(lib) = lib.filter(|_| include_dir.join("ctranslate2").is_dir()) else {
        println!("cargo:warning=no libctranslate2 and headers in {}: run `cargo xtask fetch-native` in native/ (linking needs them)",
                 lib_dir.display());
        return;
    };
    // The wheel is built with GCC's C++11 string ABI (std::__cxx11 in its exports), and std::string /
    // std::vector cross the shim boundary, so the shim must use the same ABI whatever the default is.
    cc::Build::new()
        .cpp(true)
        .file("shim/ct2_shim.cpp")
        .include(include_dir)
        .std("c++17")
        .define("NDEBUG", None)
        .define("_GLIBCXX_USE_CXX11_ABI", "1")
        .compile("ct2_shim");
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib:+verbatim={lib}");

    // Next to the binaries as on Windows (`cargo run` / `cargo test` put these folders on
    // LD_LIBRARY_PATH). Replaced by rename: a running test may have the old file mapped.
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let profile_dir = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(|p| p.parent()).unwrap();
    let dirs = [profile_dir.to_path_buf(), profile_dir.join("deps"), profile_dir.join("examples")];
    for entry in std::fs::read_dir(lib_dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        if !name.contains(".so") {
            continue;
        }
        let source_len = entry.metadata().unwrap().len();
        let source = std::cell::LazyCell::new(|| std::fs::read(&path).unwrap());
        for dir in &dirs {
            std::fs::create_dir_all(dir).unwrap();
            let dest = dir.join(&name);
            let stale = std::fs::metadata(&dest).map_or(true, |d| d.len() != source_len || std::fs::read(&dest).unwrap() != *source);
            if stale {
                // a hard link where it can be (77 MB in three folders per profile), else a copy
                let tmp = dir.join(format!("{name}.part"));
                let _ = std::fs::remove_file(&tmp);
                std::fs::hard_link(&path, &tmp).or_else(|_| std::fs::copy(&path, &tmp).map(drop)).unwrap();
                std::fs::rename(&tmp, &dest).unwrap();
            }
        }
    }
}
