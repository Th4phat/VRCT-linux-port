//! A speech model as a transcribe.cpp GGUF (e.g. SenseVoiceSmall of ghostwriter-app/SenseVoiceSmall-gguf),
//! run in-process by transcribe.cpp 0.6.0's C API: the transcribe-cpp-native wheel's libtranscribe.so
//! with its ggml libraries and CPU backends, staged in _internal/transcribe/ (RUNPATH $ORIGIN) and
//! opened once. CPU only: the Vulkan backend is not shipped.
use crate::Transcript;
use anyhow::{anyhow, bail, Context, Result};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// transcribe.h's structs of the 0.6.0 ABI (transcribe_cpp/_generated.py); their sizes are checked
// against the library's transcribe_abi_struct_size before any is used
#[repr(C)]
struct LoadParams { struct_size: u64, backend: c_int, device: *mut c_void, no_mmap: bool, metadata_only: bool }
#[repr(C)]
struct SessionParams { struct_size: u64, n_threads: c_int, kv_type: c_int, n_ctx: i32 }
#[repr(C)]
struct RunParams {
    struct_size: u64, task: c_int, timestamps: c_int, pnc: c_int, itn: c_int, diarize: c_int,
    language: *const c_char, target_language: *const c_char, keep_special_tags: bool, family: *mut c_void,
    spec_k_drafts: i32, vocabulary: *mut *const c_char, n_vocabulary: i32, prompt: *const c_char,
    prefix: *const c_char, transcript_style: c_int,
}
#[repr(C)]
struct Capabilities {
    struct_size: u64, native_sample_rate: i32, n_languages: c_int, languages: *const *const c_char,
    max_timestamp_kind: c_int, supports_language_detect: bool, supports_translate: bool,
    supports_streaming: bool, supports_spec_decode: bool, max_audio_ms: i64,
    n_translate_target_languages: c_int, translate_target_languages: *const *const c_char,
}

const ABI_MODEL_LOAD_PARAMS: c_int = 0;
const ABI_SESSION_PARAMS: c_int = 1;
const ABI_RUN_PARAMS: c_int = 2;
const ABI_CAPABILITIES: c_int = 4;
const BACKEND_CPU: c_int = 1;
const ITN_OFF: c_int = 1;
const ITN_ON: c_int = 2;

type Handle = *mut c_void;

struct Lib {
    _lib: libloading::Library,
    status_string: unsafe extern "C" fn(c_int) -> *const c_char,
    load_params_init: unsafe extern "C" fn(*mut LoadParams),
    model_load_file: unsafe extern "C" fn(*const c_char, *const LoadParams, *mut Handle) -> c_int,
    model_free: unsafe extern "C" fn(Handle),
    capabilities_init: unsafe extern "C" fn(*mut Capabilities),
    model_get_capabilities: unsafe extern "C" fn(Handle, *mut Capabilities) -> c_int,
    session_params_init: unsafe extern "C" fn(*mut SessionParams),
    session_init: unsafe extern "C" fn(Handle, *const SessionParams, *mut Handle) -> c_int,
    session_free: unsafe extern "C" fn(Handle),
    run_params_init: unsafe extern "C" fn(*mut RunParams),
    run: unsafe extern "C" fn(Handle, *const f32, c_int, *const RunParams) -> c_int,
    full_text: unsafe extern "C" fn(Handle) -> *const c_char,
    detected_language: unsafe extern "C" fn(Handle) -> *const c_char,
}

/// libtranscribe.so: $TRANSCRIBE_LIB_PATH (tests), else _internal/transcribe/ beside the executable
fn lib_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("TRANSCRIBE_LIB_PATH").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("no executable folder")?;
    Ok(dir.join("_internal").join("transcribe").join("libtranscribe.so"))
}

fn lib() -> Result<&'static Lib> {
    static LIB: OnceLock<std::result::Result<Lib, String>> = OnceLock::new();
    LIB.get_or_init(|| open().map_err(|e| format!("{e:#}"))).as_ref().map_err(|e| anyhow!("transcribe.cpp: {e}"))
}

fn open() -> Result<Lib> {
    let path = lib_path()?;
    // SAFETY: transcribe.cpp's own library, whose initialisers only set up ggml
    let lib = unsafe { libloading::Library::new(&path) }.with_context(|| path.display().to_string())?;
    unsafe {
        let struct_size: unsafe extern "C" fn(c_int) -> usize = sym(&lib, "transcribe_abi_struct_size")?;
        for (kind, size, name) in [(ABI_MODEL_LOAD_PARAMS, size_of::<LoadParams>(), "model_load_params"),
                                   (ABI_SESSION_PARAMS, size_of::<SessionParams>(), "session_params"),
                                   (ABI_RUN_PARAMS, size_of::<RunParams>(), "run_params"),
                                   (ABI_CAPABILITIES, size_of::<Capabilities>(), "capabilities")] {
            if struct_size(kind) != size {
                bail!("{}: transcribe_{name} is {} bytes, VRCT knows the 0.6.0 one of {size}", path.display(), struct_size(kind));
            }
        }
        // the ggml backends (the CPU variants) the library loads from its own folder
        let init_backends: unsafe extern "C" fn(*const c_char) -> c_int = sym(&lib, "transcribe_init_backends")?;
        let status_string: unsafe extern "C" fn(c_int) -> *const c_char = sym(&lib, "transcribe_status_string")?;
        let dir = CString::new(path.parent().context("no library folder")?.to_string_lossy().as_bytes())?;
        let st = init_backends(dir.as_ptr());
        if st != 0 {
            bail!("no compute backend in {}: {}", path.display(), text(status_string(st)));
        }
        Ok(Lib {
            status_string,
            load_params_init: sym(&lib, "transcribe_model_load_params_init")?,
            model_load_file: sym(&lib, "transcribe_model_load_file")?,
            model_free: sym(&lib, "transcribe_model_free")?,
            capabilities_init: sym(&lib, "transcribe_capabilities_init")?,
            model_get_capabilities: sym(&lib, "transcribe_model_get_capabilities")?,
            session_params_init: sym(&lib, "transcribe_session_params_init")?,
            session_init: sym(&lib, "transcribe_session_init")?,
            session_free: sym(&lib, "transcribe_session_free")?,
            run_params_init: sym(&lib, "transcribe_run_params_init")?,
            run: sym(&lib, "transcribe_run")?,
            full_text: sym(&lib, "transcribe_full_text")?,
            detected_language: sym(&lib, "transcribe_detected_language")?,
            _lib: lib,
        })
    }
}

/// The library's function `name`, as the field or binding it goes to types it
unsafe fn sym<T: Copy>(lib: &libloading::Library, name: &str) -> Result<T> {
    Ok(*lib.get::<T>(format!("{name}\0").as_bytes()).with_context(|| name.to_string())?)
}

/// A C string the library owns, copied ("" for null)
unsafe fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
}

fn check(lib: &Lib, st: c_int, what: &str) -> Result<()> {
    if st == 0 { Ok(()) } else { bail!("{what}: {}", unsafe { text((lib.status_string)(st)) }) }
}

pub struct Gguf {
    model: Handle,
    session: Handle,
    languages: Vec<String>,
    max_samples: Option<usize>,
}

// SAFETY: the handles are used by one thread at a time (the backend keeps a Model behind a Mutex)
unsafe impl Send for Gguf {}

impl Gguf {
    pub fn new(dir: &Path, file: &str, threads: usize) -> Result<Self> {
        let lib = lib()?;
        let path = CString::new(dir.join(file).to_string_lossy().as_bytes())?;
        unsafe {
            let mut load: LoadParams = std::mem::zeroed();
            (lib.load_params_init)(&mut load);
            load.backend = BACKEND_CPU;
            let mut model: Handle = std::ptr::null_mut();
            check(lib, (lib.model_load_file)(path.as_ptr(), &load, &mut model), "load")?;
            let mut this = Gguf { model, session: std::ptr::null_mut(), languages: vec![], max_samples: None };
            let mut caps: Capabilities = std::mem::zeroed();
            (lib.capabilities_init)(&mut caps);
            check(lib, (lib.model_get_capabilities)(model, &mut caps), "capabilities")?;
            if caps.native_sample_rate != 16000 {
                bail!("a {} Hz model: VRCT records 16 kHz", caps.native_sample_rate);
            }
            this.languages = (0..caps.n_languages.max(0) as usize).map(|i| text(*caps.languages.add(i))).collect();
            this.max_samples = (caps.max_audio_ms > 0).then(|| caps.max_audio_ms as usize * 16);
            let mut params: SessionParams = std::mem::zeroed();
            (lib.session_params_init)(&mut params);
            params.n_threads = threads as c_int;
            check(lib, (lib.session_init)(model, &params, &mut this.session), "session")?;
            Ok(this)
        }
    }

    /// The model's language codes (SenseVoice: zh en yue ja ko)
    pub fn languages(&self) -> Vec<&str> {
        self.languages.iter().map(String::as_str).collect()
    }

    /// The longest audio one run takes (SenseVoice: 30 s), None when the model has no limit
    pub fn max_samples(&self) -> Option<usize> {
        self.max_samples
    }

    /// `language`: None or "auto" to detect. No per-token log-probabilities: transcribe.cpp's
    /// result has none for SenseVoice, so `logprobs` stays empty.
    pub fn transcribe(&mut self, audio: &[f32], language: Option<&str>, use_itn: bool) -> Result<Transcript> {
        let lib = lib()?;
        let language = language.filter(|l| *l != "auto").map(CString::new).transpose()?;
        unsafe {
            let mut run: RunParams = std::mem::zeroed();
            (lib.run_params_init)(&mut run);
            run.language = language.as_ref().map_or(std::ptr::null(), |l| l.as_ptr());
            run.itn = if use_itn { ITN_ON } else { ITN_OFF };
            check(lib, (lib.run)(self.session, audio.as_ptr(), audio.len() as c_int, &run), "run")?;
            let detected = text((lib.detected_language)(self.session));
            Ok(Transcript {
                text: text((lib.full_text)(self.session)).trim().to_string(),
                language: (!detected.is_empty()).then_some(detected),
                tokens: vec![],
                logprobs: vec![],
            })
        }
    }
}

impl Drop for Gguf {
    fn drop(&mut self) {
        let Ok(lib) = lib() else { return };
        unsafe {
            if !self.session.is_null() {
                (lib.session_free)(self.session);
            }
            if !self.model.is_null() {
                (lib.model_free)(self.model);
            }
        }
    }
}
