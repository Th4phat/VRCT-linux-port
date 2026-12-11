//! cargo xtask fetch-native [--cuda | --amd]
//! cargo xtask stage-sidecar --out <dir> [--release] [--cuda | --amd] [--exe-name <name>] [--weights <weights folder>]
//!   (the installed layout; --weights makes a junction: the sidecar reads the weights from beside it)
//! cargo xtask release-zip --out <zip>
//!   (VRCT.exe, VRCT-sidecar.exe and _internal/ of src-tauri/target/release, for the updater: the layout of the installed folder)
//! cargo xtask model-catalog-files <repo> [--revision <branch or commit>] [--only a,b]
//!   (a repo's files with their sizes and SHA-256 at a commit, for native/data/model_catalog.json)
//!
//! native/third_party.toml の wheel (PyPI)・単体のファイル (`url`)・ヘッダー (GitHub のタグ) を取ってきて
//! SHA-256 を照合し、指定のファイルだけを native/third_party/<name>/ に取り出す。ダウンロードは
//! native/third_party/.cache/ に残し、次回は照合だけする。
//!
//! Linux: each entry's `[<name>.linux]` table (the manylinux wheel or the Linux archive) replaces its
//! wheel / url / sha256 / files; `windows_only`, CUDA and AMD entries are skipped. stage-sidecar puts
//! the .so files in _internal/ (the sidecar's rpath is $ORIGIN/_internal). `linux_only` entries
//! (llama.cpp's server, staged in _internal/llama/) are skipped on Windows.
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Entry {
    version: String,
    /// a wheel on PyPI and the files to take out of it ...
    #[serde(default)]
    wheel: String,
    #[serde(default)]
    files: Vec<String>,
    /// ... or one file to download as it is (`file` is its name in third_party/<name>/), or a zip
    /// archive to take `files` out of (no `file`)
    url: Option<String>,
    file: Option<String>,
    sha256: String,
    #[serde(default)]
    cuda: bool,
    #[serde(default)]
    amd: bool,
    /// A wheel inside the downloaded zip (ROCm CT2).
    nested_wheel: Option<String>,
    /// Keep file paths relative to this wheel directory (ROCm BLAS kernels).
    relative_to: Option<String>,
    headers_url: Option<String>,
    headers_sha256: Option<String>,
    headers_dir: Option<String>,
    /// license files to take out of the wheel / zip into third_party/<name>/licenses/ ...
    #[serde(default)]
    licenses: Vec<String>,
    /// ... or one license file to download (when the package has none)
    license_url: Option<String>,
    license_sha256: Option<String>,
    /// Component notices when a binary package omits the license texts.
    #[serde(default)]
    notices: Vec<Notice>,
    /// Not fetched or staged on Linux (VR, the VR keyboard)
    #[serde(default)]
    windows_only: bool,
    /// Not fetched or staged on Windows (llama.cpp's server: only its Linux build is wired and tested)
    #[serde(default)]
    linux_only: bool,
    linux: Option<Linux>,
}

/// `[<name>.linux]`: the Linux package (the rest of the entry is shared), and the notices of what
/// only the Linux build bundles
#[derive(Deserialize)]
struct Linux {
    #[serde(default)]
    wheel: String,
    url: Option<String>,
    sha256: String,
    files: Vec<String>,
    #[serde(default)]
    notices: Vec<Notice>,
}

impl Entry {
    /// The entry as fetched on Linux, or None for a Windows-only one
    fn for_linux(mut self) -> Option<Self> {
        if self.windows_only || self.cuda || self.amd {
            return None;
        }
        if let Some(l) = self.linux.take() {
            (self.wheel, self.url, self.sha256, self.files) = (l.wheel, l.url, l.sha256, l.files);
            self.notices.extend(l.notices);
        }
        Some(self)
    }
}

#[derive(Deserialize)]
struct Notice {
    name: String,
    url: String,
    sha256: String,
}

fn native_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Downloads `url` into the cache (once) and checks its SHA-256.
fn fetch(url: &str, name: &str, sha256: &str, cache: &Path) -> Result<PathBuf> {
    let path = cache.join(name);
    if path.exists() && sha256_file(&path)? == sha256 {
        return Ok(path);
    }
    println!("  download {url}");
    let tmp = cache.join(format!("{name}.part"));
    let mut reader = ureq::get(url).call().with_context(|| format!("GET {url}"))?.into_reader();
    let mut out = fs::File::create(&tmp)?;
    std::io::copy(&mut reader, &mut out)?;
    out.flush()?;
    drop(out);
    let actual = sha256_file(&tmp)?;
    if actual != sha256 {
        fs::remove_file(&tmp).ok();
        bail!("{name}: sha256 mismatch (expected {sha256}, got {actual})");
    }
    fs::rename(&tmp, &path)?;
    Ok(path)
}

/// PyPI's download URL for a wheel file of a project version.
fn wheel_url(project: &str, version: &str, wheel: &str) -> Result<String> {
    let meta: serde_json_lite::Value = ureq::get(&format!("https://pypi.org/pypi/{project}/{version}/json"))
        .call()?
        .into_json()?;
    meta.find_url(wheel).with_context(|| format!("{wheel} is not a file of {project} {version}"))
}

fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == pattern,
    }
}

fn extract_wheel(wheel: &Path, files: &[String], dest: &Path, relative_to: Option<&str>) -> Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(wheel)?)?;
    let mut found = vec![false; files.len()];
    for i in 0..zip.len() {
        let mut member = zip.by_index(i)?;
        if member.is_dir() {
            continue;
        }
        let name = member.name().to_string();
        let Some(k) = files.iter().position(|p| matches(p, &name)) else { continue };
        found[k] = true;
        let path = member.enclosed_name().context("invalid archive path")?;
        let out = match relative_to {
            Some(prefix) => dest.join(path.strip_prefix(prefix)?),
            None => dest.join(path.file_name().context("missing archive filename")?),
        };
        fs::create_dir_all(out.parent().unwrap())?;
        let mut f = fs::File::create(&out)?;
        std::io::copy(&mut member, &mut f)?;
        // an executable stays one (speech.cpp's Linux `speech`)
        #[cfg(unix)]
        if member.unix_mode().is_some_and(|m| m & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        println!("  {}", out.display());
    }
    if let Some(k) = found.iter().position(|f| !f) {
        bail!("{} has no {}", wheel.display(), files[k]);
    }
    Ok(())
}

/// The `files` of a 7z archive (librime's releases, by Windows' own tar: bsdtar reads 7z) or a .tar.gz
/// (llama.cpp's Linux releases) into `dest`. A file that is a symlink in the archive (a library's
/// soname) is copied as the file it points to.
fn extract_unpacked(archive: &Path, files: &[String], dest: &Path) -> Result<()> {
    let unpacked = archive.with_extension("d");
    if !unpacked.is_dir() {
        let tmp = archive.with_extension("d.part");
        if tmp.exists() {
            fs::remove_dir_all(&tmp)?;
        }
        fs::create_dir_all(&tmp)?;
        if archive.to_string_lossy().ends_with(".tar.gz") {
            // tar refuses paths outside `tmp` (`..`, symlinks that lead out)
            tar::Archive::new(flate2::read::GzDecoder::new(fs::File::open(archive)?)).unpack(&tmp)
                .with_context(|| format!("unpack {}", archive.display()))?;
        } else {
            let tar = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\tar.exe");
            let ok = std::process::Command::new(&tar).arg("-xf").arg(archive).arg("-C").arg(&tmp).status()
                .with_context(|| format!("run {}", tar.display()))?.success();
            if !ok {
                bail!("{} could not unpack {}", tar.display(), archive.display());
            }
        }
        fs::rename(&tmp, &unpacked)?;
    }
    for pattern in files {
        let (dir, name) = pattern.rsplit_once('/').unwrap_or(("", pattern));
        let mut found = false;
        for entry in fs::read_dir(unpacked.join(dir)).with_context(|| format!("{} has no {dir}", archive.display()))? {
            let path = entry?.path();
            let file = path.file_name().unwrap().to_string_lossy().to_string();
            if path.is_file() && matches(name, &file) {
                fs::copy(&path, dest.join(&file))?;
                println!("  {}", dest.join(&file).display());
                found = true;
            }
        }
        if !found {
            bail!("{} has no {pattern}", archive.display());
        }
    }
    Ok(())
}

fn extract_headers(tarball: &Path, dir: &str, dest: &Path) -> Result<()> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(fs::File::open(tarball)?));
    let include = dest.join("include");
    let mut count = 0;
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().replace('\\', "/");
        let Some(rel) = path.strip_prefix(dir) else { continue };
        if rel.is_empty() || entry.header().entry_type().is_dir() {
            continue;
        }
        let out = include.join(rel);
        fs::create_dir_all(out.parent().unwrap())?;
        entry.unpack(&out)?;
        count += 1;
    }
    if count == 0 {
        bail!("{} has nothing under {dir}", tarball.display());
    }
    println!("  {} headers -> {}", count, include.display());
    Ok(())
}

fn fetch_native(cuda: bool, amd: bool) -> Result<()> {
    let native = native_dir();
    let mut table: BTreeMap<String, Entry> = toml::from_str(&fs::read_to_string(native.join("third_party.toml"))?)?;
    if cfg!(not(windows)) {
        table = table.into_iter().filter_map(|(name, e)| Some((name, e.for_linux()?))).collect();
    } else {
        table.retain(|_, e| !e.linux_only);
    }
    let root = native.join("third_party");
    let cache = root.join(".cache");
    fs::create_dir_all(&cache)?;
    for (name, e) in &table {
        if (e.cuda && !cuda) || (e.amd && !amd) {
            continue;
        }
        println!("{name} {}", e.version);
        // A failed notice download must not leave a half-fetched AMD package available to stage.
        let installed = root.join(name);
        let dest = if e.amd { cache.join(format!("{name}.unpacking")) } else { installed.clone() };
        if dest.exists() {
            fs::remove_dir_all(&dest)?; // stale files of an older version must not stay
        }
        fs::create_dir_all(&dest)?;
        let archive = if let (Some(url), Some(file)) = (&e.url, &e.file) {
            let cached = fetch(url, &format!("{name}-{}-{file}", e.version), &e.sha256, &cache)?;
            fs::copy(&cached, dest.join(file))?;
            println!("  {}", dest.join(file).display());
            None
        } else if let Some(url) = &e.url {
            let archive = url.rsplit('/').next().unwrap_or("archive.zip");
            let mut cached = fetch(url, &format!("{name}-{}-{archive}", e.version), &e.sha256, &cache)?;
            if let Some(member) = &e.nested_wheel {
                let mut zip = zip::ZipArchive::new(fs::File::open(&cached)?)?;
                let mut wheel = zip.by_name(member)?;
                cached = cache.join(format!("{name}-{}.whl", e.version));
                std::io::copy(&mut wheel, &mut fs::File::create(&cached)?)?;
            }
            if archive.ends_with(".7z") || archive.ends_with(".tar.gz") {
                extract_unpacked(&cached, &e.files, &dest)?;
            } else {
                extract_wheel(&cached, &e.files, &dest, e.relative_to.as_deref())?;
            }
            Some(cached)
        } else {
            let url = wheel_url(name, &e.version, &e.wheel)?;
            let wheel = fetch(&url, &e.wheel, &e.sha256, &cache)?;
            extract_wheel(&wheel, &e.files, &dest, None)?;
            Some(wheel)
        };
        if !e.licenses.is_empty() || e.license_url.is_some() || !e.notices.is_empty() {
            fs::create_dir_all(dest.join("licenses"))?;
        }
        if !e.licenses.is_empty() {
            extract_wheel(archive.as_deref().context("licenses need a wheel or zip")?, &e.licenses, &dest.join("licenses"), None)?;
        }
        if let (Some(url), Some(sha)) = (&e.license_url, &e.license_sha256) {
            let cached = fetch(url, &format!("{name}-{}-LICENSE", e.version), sha, &cache)?;
            fs::copy(&cached, dest.join("licenses").join("LICENSE"))?;
        }
        for notice in &e.notices {
            let cached = fetch(&notice.url, &format!("{name}-{}-{}", e.version, notice.name), &notice.sha256, &cache)?;
            fs::copy(cached, dest.join("licenses").join(&notice.name))?;
        }
        if let (Some(url), Some(sha), Some(dir)) = (&e.headers_url, &e.headers_sha256, &e.headers_dir) {
            let tarball = fetch(url, &format!("{name}-{}-headers.tar.gz", e.version), sha, &cache)?;
            extract_headers(&tarball, dir, &dest)?;
        }
        if e.amd {
            if installed.exists() {
                fs::remove_dir_all(&installed)?;
            }
            fs::rename(dest, installed)?;
        }
    }
    Ok(())
}

/// The few lines of PyPI's JSON this needs, without a JSON dependency of its own.
mod serde_json_lite {
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct Value {
        urls: Vec<Url>,
    }

    #[derive(Deserialize)]
    struct Url {
        filename: String,
        url: String,
    }

    impl Value {
        pub fn find_url(&self, filename: &str) -> Option<String> {
            self.urls.iter().find(|u| u.filename == filename).map(|u| u.url.clone())
        }
    }
}

fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src).with_context(|| src.display().to_string())? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            if entry.file_name() != "__pycache__" {
                copy_dir(&entry.path(), &to)?;
            }
        } else {
            fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

/// A shared library of this platform: *.dll, or on Linux *.so / *.so.<version> (the wheels' names)
fn is_lib(path: &Path) -> bool {
    match cfg!(windows) {
        true => path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")),
        false => path.file_name().is_some_and(|n| n.to_str().is_some_and(|n| n.ends_with(".so") || n.contains(".so."))),
    }
}

/// Copies the DLLs of a third_party folder (fetch-native's) into `dest`
fn copy_dlls(from: &Path, dest: &Path) -> Result<()> {
    for entry in fs::read_dir(from).with_context(|| format!("{}: run `cargo xtask fetch-native` first", from.display()))? {
        let path = entry?.path();
        if is_lib(&path) {
            fs::copy(&path, dest.join(path.file_name().unwrap()))?;
        }
    }
    Ok(())
}

/// The sidecar as installed: `<exe_name>` and `_internal` (CUDA DLLs with --cuda, ct2-rocm/ with --amd),
/// the translators' settings, SudachiPy's resources and dictionary, the overlay's fonts, Silero VAD,
/// speech.cpp, llama.cpp's server (Linux) and the OCR models. Everything but the repository's files comes from fetch-native.
fn stage_sidecar(out: &Path, release: bool, cuda: bool, amd: bool, exe_name: &str, weights: Option<PathBuf>) -> Result<()> {
    let native = native_dir();
    let built = native.join("target").join(if release { "release" } else { "debug" });
    let third_party = native.join("third_party");
    let data = native.join("data");
    if cfg!(not(windows)) && weights.is_some() {
        bail!("--weights is for Windows: on Linux the sidecar reads weights/ from its data folder (set VRCT_DATA_DIR)");
    }
    if amd {
        for file in ["ctranslate2-rocm/ctranslate2.dll", "rocm-libraries/hipblas.dll", "rocm-libraries/rocsolver.dll",
                     "rocm-libraries/rocblas.dll", "rocm-libraries/libhipblaslt.dll"] {
            if !third_party.join(file).is_file() {
                bail!("missing {file}: run cargo xtask fetch-native --amd");
            }
        }
        for dir in ["rocm-libraries/rocblas/library", "rocm-libraries/hipblaslt/library"] {
            if !third_party.join(dir).is_dir() {
                bail!("missing {dir}: run cargo xtask fetch-native --amd");
            }
        }
    }
    fs::create_dir_all(out)?;
    // a fresh _internal; the files of the flat layout staged before go too (config.json, the logs
    // and the weights stay)
    let internal = out.join("_internal");
    for old in ["_internal", "translation_settings", "fonts", "sudachi", "silero", "ocr"] {
        let path = out.join(old);
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        }
    }
    for entry in fs::read_dir(out)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) {
            fs::remove_file(&path)?;
        }
    }
    fs::create_dir_all(&internal)?;
    fs::copy(built.join(format!("VRCT-sidecar{}", std::env::consts::EXE_SUFFIX)), out.join(exe_name)).context("build VRCT-sidecar first")?;
    let mut dll_dirs = vec!["ctranslate2", "numpy", "onnxruntime", "openvr", "librime"];
    if cfg!(not(windows)) {
        dll_dirs.retain(|d| !matches!(*d, "openvr" | "librime")); // VR and the VR keyboard are Windows-only
    }
    if cuda {
        dll_dirs.extend(["nvidia-cublas-cu12", "nvidia-cudnn-cu12"]);
    }
    for dir in dll_dirs {
        copy_dlls(&third_party.join(dir), &internal)?;
    }
    // speech.cpp (an optional local speech-recognition engine): speech.exe beside its speech.dll
    // (Linux: the Vulkan build's `speech` has speech.cpp and ggml linked in, so libspeech.so.4 is not needed)
    let speech = internal.join("speech");
    fs::create_dir_all(&speech)?;
    let speech_files: &[&str] = if cfg!(windows) { &["speech.exe", "speech.dll"] } else { &["speech"] };
    for name in speech_files {
        fs::copy(third_party.join("speech-cpp").join(name), speech.join(name)).context("speech-cpp: run fetch-native")?;
    }
    // llama.cpp's server (an optional local translation engine; Linux only for now): llama-server with
    // its libraries and the ggml backends (Vulkan, the CPU variants) it loads from its own folder
    // (RUNPATH $ORIGIN)
    if cfg!(not(windows)) {
        let llama = internal.join("llama");
        fs::create_dir_all(&llama)?;
        for entry in fs::read_dir(third_party.join("llama-cpp")).context("llama-cpp: run fetch-native")? {
            let path = entry?.path();
            if path.is_file() {
                fs::copy(&path, llama.join(path.file_name().unwrap()))?;
            }
        }
    }
    if amd {
        let rocm = internal.join("ct2-rocm");
        fs::create_dir_all(&rocm)?;
        let libraries = third_party.join("rocm-libraries");
        copy_dlls(&third_party.join("ctranslate2-rocm"), &rocm)?;
        copy_dlls(&libraries, &rocm)?;
        for dir in ["rocblas", "hipblaslt"] {
            copy_dir(&libraries.join(dir), &rocm.join(dir))?;
        }
    }
    // the web translators: a binary of the repository (its source is not in it; Windows-only)
    if cfg!(windows) {
        fs::copy(native.join("vrct-translator-engines/bin/translator_engines.dll"), internal.join("translator_engines.dll"))
            .context("vrct-translator-engines/bin/translator_engines.dll")?;
    }
    copy_dir(&data.join("translation_settings"), &internal.join("translation_settings"))?;
    copy_dir(&data.join("fonts"), &internal.join("fonts"))?;
    copy_dir(&data.join("sudachi"), &internal.join("sudachi"))?;
    fs::copy(third_party.join("sudachidict-full/system_full.dic"), internal.join("sudachi/system.dic"))
        .context("sudachidict-full: run fetch-native")?;
    fs::create_dir_all(internal.join("silero"))?;
    for name in ["silero_encoder_v5.onnx", "silero_decoder_v5.onnx"] {
        fs::copy(third_party.join("faster-whisper").join(name), internal.join("silero").join(name))?;
    }
    // the VR keyboard: OpenCC's data (Traditional / Simplified Chinese) beside rime.dll; the
    // dictionaries are downloaded when the VR UI is first on
    if cfg!(windows) {
        copy_dir(&third_party.join("librime-opencc"), &internal.join("rime").join("opencc")).context("librime-opencc: run fetch-native")?;
    }
    // OCR: the bubble detector (with its notices) and RapidOCR's models
    copy_dir(&data.join("ocr"), &internal.join("ocr"))?;
    let rapidocr = internal.join("ocr").join("rapidocr");
    fs::create_dir_all(&rapidocr)?;
    for dir in ["rapidocr", "rapidocr-ch-det-v5", "rapidocr-korean-rec-v5", "rapidocr-cyrillic-rec-v5", "rapidocr-th-rec-v5",
                "rapidocr-arabic-rec-v5", "rapidocr-devanagari-rec-v5"] {
        for entry in fs::read_dir(third_party.join(dir)).with_context(|| format!("{dir}: run fetch-native"))? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "onnx") {
                fs::copy(&path, rapidocr.join(path.file_name().unwrap()))?;
            }
        }
    }
    // the notices: each third_party entry's licenses, the Rust crates', and those of the code ported
    let licenses = internal.join("licenses");
    for entry in fs::read_dir(&third_party)? {
        let path = entry?.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if (!cuda && name.starts_with("nvidia-")) || (!amd && matches!(name.as_str(), "ctranslate2-rocm" | "rocm-libraries")) {
            continue;
        }
        if path.join("licenses").is_dir() {
            copy_dir(&path.join("licenses"), &licenses.join(&name))?;
        }
    }
    fs::create_dir_all(&licenses)?;
    for (from, to) in [("vrct-backend/THIRD_PARTY_LICENSES.txt", "rust-crates.txt"),
                       ("vrct-audio/SPEECH_RECOGNITION_LICENSE.txt", "speech_recognition.txt"),
                       ("vrct-backend/GOOGLE_SPEECH_LICENSE.txt", "google_speech.txt"),
                       ("vrct-ocr/LICENSE-APACHE-2.0", "rapidocr-port-apache-2.0.txt"),
                       ("vrct-ime/RIME_THIRD_PARTY_NOTICES.txt", "rime.txt"),
                       ("vrct-translator-engines/LICENSE", "translator_engines.txt"),
                       ("vrct-translator-engines/THIRD_PARTY_LICENSES.txt", "rust-crates-translator_engines.txt")] {
        if cfg!(not(windows)) && (from.starts_with("vrct-ime/") || from.starts_with("vrct-translator-engines/")) {
            continue; // not staged on Linux
        }
        fs::copy(native.join(from), licenses.join(to)).with_context(|| from.to_string())?;
    }
    if let Some(weights) = weights {
        let link = out.join("weights");
        if !link.exists() {
            let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link)
                .arg(if weights.is_absolute() { weights.clone() } else { std::env::current_dir()?.join(&weights) })
                .stdout(std::process::Stdio::null()).status()?.success();
            if !ok {
                bail!("mklink /J {} failed", link.display());
            }
        }
    }
    println!("staged {}", out.display());
    Ok(())
}

/// A release zip of src-tauri/target/release: the two exes at the top, _internal/ with its files (no directory entries).
fn release_zip(out: &Path) -> Result<()> {
    fn collect(dir: &Path, prefix: &str, files: &mut Vec<(PathBuf, String)>) -> Result<()> {
        let mut entries = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
            if e.file_type()?.is_dir() { collect(&e.path(), &name, files)?; } else { files.push((e.path(), name)); }
        }
        Ok(())
    }
    let release = native_dir().parent().context("repo root")?.join("src-tauri/target/release");
    let mut files = Vec::new();
    for exe in ["VRCT.exe", "VRCT-sidecar.exe"] {
        files.push((release.join(exe), exe.to_string()));
    }
    collect(&release.join("_internal"), "_internal", &mut files)?;
    let mut total = 0u64;
    for (p, _) in &files {
        total += fs::metadata(p).with_context(|| format!("{}", p.display()))?.len();
    }
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(fs::File::create(out)?));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let (mut done, mut shown, mut buf) = (0u64, u64::MAX, vec![0u8; 1 << 20]);
    for (path, name) in &files {
        let mut f = fs::File::open(path)?;
        zip.start_file(name.as_str(), opts.large_file(f.metadata()?.len() >= 1 << 32))?;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 { break; }
            zip.write_all(&buf[..n])?;
            done += n as u64;
            if done * 100 / total.max(1) != shown {
                shown = done * 100 / total.max(1);
                eprint!("\r{} {shown:3}% ({} / {} MB)", out.display(), done >> 20, total >> 20);
            }
        }
    }
    zip.finish()?;
    eprintln!("\n{} files -> {}", files.len(), out.display());
    Ok(())
}

#[derive(Deserialize)]
struct HfRevision {
    sha: String,
}

#[derive(Deserialize)]
struct HfTreeEntry {
    #[serde(rename = "type")]
    kind: String,
    path: String,
    size: u64,
    lfs: Option<HfLfs>,
}

#[derive(Deserialize)]
struct HfLfs {
    oid: String,
}

/// The files of a Hugging Face repo at a commit, for native/data/model_catalog.json: `revision`
/// (a branch or a commit) is resolved to its commit; a large file's SHA-256 is the LFS oid, a small
/// one is downloaded and hashed. `only`: those of these files the repo has, else every file but README.md,
/// .gitattributes and pickles. Printed as JSON.
/// ponytail: the tree's first page only (1000 entries), refused beyond it.
fn model_catalog_files(repo: &str, revision: &str, only: Option<Vec<String>>) -> Result<()> {
    let hf = "https://huggingface.co";
    let commit = ureq::get(&format!("{hf}/api/models/{repo}/revision/{revision}")).call()?.into_json::<HfRevision>()?.sha;
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        bail!("{repo}@{revision}: unexpected commit {commit}");
    }
    let tree: Vec<HfTreeEntry> = ureq::get(&format!("{hf}/api/models/{repo}/tree/{commit}?recursive=true")).call()?.into_json()?;
    if tree.len() >= 1000 {
        bail!("{repo}: 1000 entries or more, the tree is paged");
    }
    let pickle = |p: &str| {
        let ext = Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        ["pt", "pth", "pkl", "pickle", "ckpt"].contains(&ext.as_str()) || (ext == "bin" && p != "model.bin")
    };
    let mut files = vec![];
    for e in tree.iter().filter(|e| e.kind == "file") {
        let wanted = match &only {
            Some(only) => only.contains(&e.path),
            None => !matches!(e.path.as_str(), "README.md" | ".gitattributes") && !pickle(&e.path),
        };
        if !wanted {
            continue;
        }
        // written into JSON as it is
        if !e.path.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\') {
            bail!("{repo}: unexpected file name {:?}", e.path);
        }
        let sha256 = match &e.lfs {
            Some(lfs) => lfs.oid.clone(),
            None => {
                let mut body = vec![];
                ureq::get(&format!("{hf}/{repo}/resolve/{commit}/{}", e.path)).call()?.into_reader().read_to_end(&mut body)?;
                if body.len() as u64 != e.size {
                    bail!("{repo}/{}: {} bytes, the tree says {}", e.path, body.len(), e.size);
                }
                format!("{:x}", Sha256::digest(&body))
            }
        };
        files.push(format!("{{\"path\": \"{}\", \"size\": {}, \"sha256\": \"{sha256}\"}}", e.path, e.size));
    }
    println!("{{\"repo\": \"{repo}\", \"revision\": \"{commit}\", \"files\": [{}]}}", files.join(", "));
    Ok(())
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cuda = args.iter().any(|a| a == "--cuda");
    let amd = args.iter().any(|a| a == "--amd");
    if cuda && amd {
        bail!("--cuda and --amd are mutually exclusive");
    }
    if cfg!(not(windows)) && (cuda || amd) {
        bail!("--cuda and --amd are Windows editions (Linux runs CTranslate2 on the CPU)");
    }
    match args.first().map(String::as_str) {
        Some("fetch-native") => fetch_native(cuda, amd),
        Some("stage-sidecar") => stage_sidecar(&PathBuf::from(arg(&args, "--out").context("--out <dir>")?),
                                               args.iter().any(|a| a == "--release"),
                                               cuda, amd,
                                               &arg(&args, "--exe-name").unwrap_or_else(|| format!("VRCT-sidecar{}", std::env::consts::EXE_SUFFIX)),
                                               arg(&args, "--weights").map(PathBuf::from)),
        Some("release-zip") => {
            let out = PathBuf::from(arg(&args, "--out").context("--out <zip>")?);
            // a zip that stopped half way is not left behind (never shipped with files missing)
            release_zip(&out).inspect_err(|_| { let _ = fs::remove_file(&out); })
        }
        Some("model-catalog-files") => model_catalog_files(
            args.get(1).context("<repo>")?,
            &arg(&args, "--revision").unwrap_or_else(|| "main".into()),
            arg(&args, "--only").map(|o| o.split(',').map(String::from).collect())),
        _ => bail!("usage: cargo xtask fetch-native [--cuda | --amd] | stage-sidecar --out <dir> [--release] [--cuda | --amd] [--exe-name <name>] [--weights <dir>] | release-zip --out <zip> | model-catalog-files <repo> [--revision <rev>] [--only a,b]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// third_party.toml as Linux reads it: the Linux packages replace the Windows ones, data is shared
    /// and the Windows-only parts are left out
    #[test]
    fn linux_entries() {
        let table: BTreeMap<String, Entry> = toml::from_str(&fs::read_to_string(native_dir().join("third_party.toml")).unwrap()).unwrap();
        let linux: BTreeMap<String, Entry> = table.into_iter().filter_map(|(name, e)| Some((name, e.for_linux()?))).collect();
        for name in ["openvr", "librime", "librime-opencc", "ctranslate2-rocm", "rocm-libraries", "nvidia-cublas-cu12"] {
            assert!(!linux.contains_key(name), "{name}");
        }
        let ct2 = &linux["ctranslate2"];
        assert!(ct2.wheel.contains("manylinux") && ct2.url.is_none() && ct2.headers_url.is_some());
        assert_eq!(ct2.notices.len(), 2); // libgomp's
        let speech = &linux["speech-cpp"];
        assert!(speech.wheel.is_empty() && speech.url.as_deref().is_some_and(|u| u.ends_with("linux-x64-vulkan.zip")));
        assert_eq!((speech.files.as_slice(), speech.notices.len()), (&["speech".to_string()][..], 3));
        assert!(linux["numpy"].wheel.contains("manylinux") && linux["onnxruntime"].wheel.contains("manylinux"));
        assert!(linux["sudachidict-full"].url.is_some() && linux["faster-whisper"].wheel.ends_with("-none-any.whl"));
        let llama = &linux["llama-cpp"];
        assert!(llama.linux_only && llama.url.as_deref().is_some_and(|u| u.ends_with("-bin-ubuntu-vulkan-x64.tar.gz")));
        assert!(llama.files.iter().any(|f| f.ends_with("/llama-server")) && llama.notices.len() == 2);
    }

    /// A .tar.gz like llama.cpp's: a soname that is a symlink in the archive becomes a copy of its
    /// target, `*` takes the files with that prefix, the rest stays out, the executable bit stays
    #[test]
    fn tar_gz_files() {
        let dir = std::env::temp_dir().join(format!("xtask-tar-gz-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let out = dir.join("out");
        fs::create_dir_all(&out).unwrap();
        let archive = dir.join("llama.tar.gz");
        let gz = flate2::write::GzEncoder::new(fs::File::create(&archive).unwrap(), flate2::Compression::default());
        let mut tar = tar::Builder::new(gz);
        for path in ["r/llama-server", "r/libllama.so.1.1.1", "r/libggml-cpu-haswell.so", "r/llama-cli"] {
            let mut h = tar::Header::new_gnu();
            h.set_size(path.len() as u64);
            h.set_mode(0o755);
            tar.append_data(&mut h, path, path.as_bytes()).unwrap();
        }
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        tar.append_link(&mut h, "r/libllama.so.1", "libllama.so.1.1.1").unwrap();
        tar.into_inner().unwrap().finish().unwrap();

        extract_unpacked(&archive, &["r/llama-server", "r/libllama.so.1", "r/libggml-cpu-*"].map(String::from), &out).unwrap();
        let mut names: Vec<String> = fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["libggml-cpu-haswell.so", "libllama.so.1", "llama-server"]);
        let lib = out.join("libllama.so.1");
        assert!(!lib.symlink_metadata().unwrap().is_symlink());
        assert_eq!(fs::read(&lib).unwrap(), b"r/libllama.so.1.1.1");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(out.join("llama-server")).unwrap().permissions().mode() & 0o111, 0o111);
        }
        assert!(extract_unpacked(&archive, &["r/llama-quantize".to_string()], &out).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn libraries_by_platform() {
        let names = ["libgomp-e985bcbb.so.1.0.0", "libonnxruntime_providers_shared.so", "onnxruntime.dll", "LICENSE.source"];
        let libs: Vec<&str> = names.into_iter().filter(|n| is_lib(Path::new(n))).collect();
        assert_eq!(libs, if cfg!(windows) { vec!["onnxruntime.dll"] } else { vec!["libgomp-e985bcbb.so.1.0.0", "libonnxruntime_providers_shared.so"] });
    }
}
