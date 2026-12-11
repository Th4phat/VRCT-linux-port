/// package.json's "version" (tauri.conf.json points at package.json too)
fn app_version() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../package.json");
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(path).expect("package.json");
    let after = text.split("\"version\"").nth(1).expect("no version in package.json");
    after.split('"').nth(1).expect("version").to_string()
}

fn main() {
    println!("cargo:rustc-env=VRCT_VERSION={}", app_version());
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // VRCT-sidecar loads ctranslate2.dll at its first use, after main() put `_internal` (where the
        // installed DLLs are) on the DLL search path
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:ctranslate2.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    } else if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // The shared libraries are in `_internal` beside the installed sidecar, and beside the dev
        // binaries and tests (target/<profile>/ and deps/, where the library crates' build scripts
        // copy them). DT_RPATH rather than DT_RUNPATH: it also covers the libraries' own
        // dependencies, such as the libgfortran of the OpenBLAS that mel.rs opens with dlopen.
        println!("cargo:rustc-link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/_internal:$ORIGIN");
    }
}
