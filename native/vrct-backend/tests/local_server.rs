//! The local server process (src/local_server.rs) against a fake server (this test program, started
//! again) standing in for speech.cpp and llama.cpp. More tests, `#[ignore]`d, run the real
//! speech.exe: VRCT_SPEECH_EXE (speech.exe), VRCT_SPEECH_MODEL (a GGUF) and optionally
//! VRCT_SPEECH_WAV (a 16 kHz mono 16-bit speech WAV; default native/testdata/whisper/audio/ja00.wav):
//!   cargo test --release -p vrct-backend --test local_server -- --ignored --nocapture
//! and the real llama-server (see plamo_translates_through_llama_server and
//! chat_model_translates_through_llama_server).
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;
use vrct_backend::local_server::{start_speech_server, LocalServer};

/// This test program itself stands in for speech.cpp: started with a test's name (`--exact`) and the
/// port, it runs that "child" test, which is a server (the other tests, run normally, skip it)
fn fake_server() -> PathBuf {
    std::env::current_exe().unwrap()
}

fn fake_args(child: &str, rest: &[&str]) -> Vec<String> {
    ["--exact", child, "--nocapture", "--test-threads=1"].into_iter().chain(rest.iter().copied()).map(String::from).collect()
}

/// The arguments after the child's name, or None when this is a normal run of the tests
fn child_args(child: &str) -> Option<Vec<String>> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().any(|a| a == child).then(|| args.iter().skip_while(|a| *a != "--test-threads=1").skip(1).cloned().collect())
}

#[test]
fn child_ready() {
    let Some(args) = child_args("child_ready") else { return };
    std::thread::sleep(Duration::from_millis(300));
    let server = tiny_http::Server::http(format!("127.0.0.1:{}", args[0])).unwrap();
    for request in server.incoming_requests() {
        let _ = request.respond(tiny_http::Response::from_string("ok"));
    }
}

#[test]
fn child_exit() {
    if child_args("child_exit").is_some() {
        std::process::exit(3);
    }
}

/// Runs, never listens; its process id goes to the file in the second argument
#[test]
fn child_never() {
    let Some(args) = child_args("child_never") else { return };
    std::fs::write(&args[1], std::process::id().to_string()).unwrap();
    std::thread::sleep(Duration::from_secs(600));
}

/// Counts its runs in the file in its second argument; the first ones (as many as the third) write
/// llama.cpp's error line with the fourth and end, the next one serves
#[test]
fn child_llama() {
    let Some(args) = child_args("child_llama") else { return };
    let runs = std::fs::read_to_string(&args[1]).map_or(0, |t| t.len()) + 1;
    std::fs::write(&args[1], "x".repeat(runs)).unwrap();
    if runs <= args[2].parse().unwrap() {
        println!("0.00.000.959 I srv  llama_server: initializing ...");
        println!("0.00.043.315 E {}", args[3]);
        std::process::exit(1);
    }
    let server = tiny_http::Server::http(format!("127.0.0.1:{}", args[0])).unwrap();
    for request in server.incoming_requests() {
        let _ = request.respond(tiny_http::Response::from_string("ok"));
    }
}

fn log(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("vrct-local-server-{}", std::process::id())).join(format!("{name}.log"))
}

fn start(child: &str, name: &str, timeout: Duration) -> anyhow::Result<LocalServer> {
    LocalServer::start(&fake_server(), &fake_args(child, &["{port}"]), "/health", timeout, &log(name))
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == 259 // STILL_ACTIVE
    }
}

/// A zombie has ended too (its parent has not reaped it yet)
#[cfg(not(windows))]
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z')))
}

fn get(url: &str) -> u16 {
    reqwest::blocking::Client::builder().no_proxy().build().unwrap().get(url).send().unwrap().status().as_u16()
}

#[test]
fn a_server_that_gets_ready_answers_at_its_base_url() {
    let mut server = start("child_ready", "ready", Duration::from_secs(20)).unwrap();
    assert_eq!(server.base_url(), format!("http://127.0.0.1:{}/v1", server.port()));
    assert_eq!(get(&format!("{}/models", server.base_url())), 200);
    assert!(server.is_running());
    let pid = server.pid();
    server.stop();
    assert!(!alive(pid), "stop() ends the process");
}

#[test]
fn a_server_that_ends_before_it_is_ready_is_an_error_with_its_status() {
    let e = start("child_exit", "exit", Duration::from_secs(20)).err().expect("no server").to_string();
    assert!(e.contains("ended before it was ready") && e.contains('3'), "{e}");
}

#[test]
fn a_server_that_is_never_ready_times_out_and_is_killed() {
    // no server comes back on an error: the child tells its pid in a file
    let pid_file = log("never.pid");
    let _ = std::fs::remove_file(&pid_file);
    let args = fake_args("child_never", &["{port}", &pid_file.to_string_lossy()]);
    let e = LocalServer::start(&fake_server(), &args, "/health", Duration::from_secs(2), &log("never")).err().expect("no server");
    assert!(e.to_string().contains("not ready within"), "{e}");
    let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    assert!(!alive(pid), "the child is killed");
}

#[test]
fn dropping_the_server_kills_the_process() {
    let server = start("child_ready", "drop", Duration::from_secs(20)).unwrap();
    let pid = server.pid();
    assert!(alive(pid));
    drop(server);
    assert!(!alive(pid));
}

/// VRCT on Linux: the child servers forked on the main thread (a Spawner) while a short-lived thread
/// starts one; the server's process id goes to the file in the first argument
#[test]
#[cfg(not(windows))]
fn child_parent() {
    let Some(args) = child_args("child_parent") else { return };
    let spawner = vrct_backend::local_server::Spawner::new();
    std::thread::spawn(move || {
        let server = start("child_ready", "parent", Duration::from_secs(20)).unwrap();
        std::fs::write(&args[0], server.pid().to_string()).unwrap();
        std::mem::forget(server); // left to PR_SET_PDEATHSIG
    });
    spawner.serve()
}

#[test]
#[cfg(not(windows))]
fn a_server_ends_with_vrct_killed_by_sigkill() {
    let pid_file = log("parent.pid");
    let _ = std::fs::remove_file(&pid_file);
    let mut parent = std::process::Command::new(fake_server())
        .args(fake_args("child_parent", &[&pid_file.to_string_lossy()]))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let pid: u32 = loop {
        if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|p| p.trim().parse().ok()) {
            break pid;
        }
        assert!(std::time::Instant::now() < deadline, "the server did not start");
        std::thread::sleep(Duration::from_millis(50));
    };
    // the end of the thread that started it does not end it
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(pid));
    parent.kill().unwrap();
    parent.wait().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        assert!(std::time::Instant::now() < deadline, "the server outlived VRCT");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_llama_server_that_lost_its_port_is_started_again_and_another_error_is_told() {
    let runs = log("llama.runs");
    let start = |fails: &str, error: &str| {
        let _ = std::fs::remove_file(&runs);
        let args = fake_args("child_llama", &["{port}", &runs.to_string_lossy(), fails, error]);
        vrct_backend::local_server::start_llama(&fake_server(), &args, Duration::from_secs(20), &log("llama"))
    };
    let count = || std::fs::read_to_string(&runs).unwrap().len();
    let bind = "srv         start: couldn't bind HTTP server socket, hostname: 127.0.0.1, port: 1";
    assert!(start("2", bind).is_ok());
    assert_eq!(count(), 3);
    let e = start("1", "llama_model_load: error loading model: model is corrupted or incomplete").err().expect("no server").to_string();
    assert!(e.starts_with("llama_model_load: error loading model: model is corrupted or incomplete (") && e.contains("ended before"), "{e}");
    assert_eq!(count(), 1, "not tried again");
    assert!(start("3", bind).err().expect("no server").to_string().contains("couldn't bind"));
    assert_eq!(count(), 3, "3 tries");
}

#[test]
fn a_missing_exe_is_an_error() {
    assert!(LocalServer::start(Path::new(r"C:\no\such\speech.exe"), &[], "/health", Duration::from_secs(1), &log("missing")).is_err());
}

/// The real speech.exe with a real model: the speech WAV comes out as text through the
/// OpenAI-compatible client
#[test]
#[ignore = "needs VRCT_SPEECH_EXE and VRCT_SPEECH_MODEL"]
fn speech_cpp_transcribes_a_wav() {
    let (Some(exe), Some(model)) = (std::env::var_os("VRCT_SPEECH_EXE"), std::env::var_os("VRCT_SPEECH_MODEL")) else {
        panic!("set VRCT_SPEECH_EXE and VRCT_SPEECH_MODEL");
    };
    let wav = std::env::var_os("VRCT_SPEECH_WAV").map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/whisper/audio/ja00.wav"));
    let wav = std::fs::read(&wav).unwrap_or_else(|e| panic!("{}: {e}", wav.display()));
    let mut server = start_speech_server(Path::new(&exe), Path::new(&model), "auto", &log("speech")).unwrap();
    assert!(server.is_running());
    let api = |model: &str| vrct_backend::asr::WhisperApi {
        http: vrct_backend::net::Http::new().unwrap(),
        api_key: String::new(),
        base_url: server.base_url(),
        model: model.into(),
        engine_name: "Custom_Whisper".into(),
        minimal_request: true,
        takes_language: false,
    };
    let languages = vrct_backend::asr::Languages::new(json!({}));
    // the request carries the name the server knows the model by (the catalog's speech_name), and the server refuses another
    let name = vrct_backend::weights::speech_model("haas-ja-v1.0").unwrap().speech_name.clone().unwrap();
    assert!(api("not-the-model").transcribe(&languages, &wav, "Japanese", "Japan", -1.0, 0.6, false).is_err());
    let (text, _, _) = api(&name).transcribe(&languages, &wav, "Japanese", "Japan", -1.0, 0.6, false).expect("transcribe");
    println!("speech.cpp: {text}");
    assert!(!text.trim().is_empty());
}

/// The real speech.exe with Qwen3-ASR 1.7B: an English WAV comes out as text with the language hint the
/// catalog's takes_language sends (the Whisper column's "en"). VRCT_SPEECH_EXE, VRCT_SPEECH_QWEN_MODEL
/// (the GGUF) and VRCT_SPEECH_QWEN_WAV (a 16 kHz mono 16-bit English WAV, e.g. a FLEURS one):
///   cargo test --release -p vrct-backend --test local_server qwen3_asr -- --ignored --nocapture
#[test]
#[ignore = "needs VRCT_SPEECH_EXE, VRCT_SPEECH_QWEN_MODEL and VRCT_SPEECH_QWEN_WAV"]
fn qwen3_asr_transcribes_an_english_wav_with_the_language_hint() {
    let (Some(exe), Some(model), Some(wav)) = (std::env::var_os("VRCT_SPEECH_EXE"), std::env::var_os("VRCT_SPEECH_QWEN_MODEL"),
                                               std::env::var_os("VRCT_SPEECH_QWEN_WAV")) else {
        panic!("set VRCT_SPEECH_EXE, VRCT_SPEECH_QWEN_MODEL and VRCT_SPEECH_QWEN_WAV");
    };
    let wav = std::fs::read(&wav).unwrap_or_else(|e| panic!("{}: {e:?}", PathBuf::from(&wav).display()));
    let mut server = start_speech_server(Path::new(&exe), Path::new(&model), "auto", &log("qwen")).unwrap();
    assert!(server.is_running());
    let qwen = vrct_backend::weights::speech_model("qwen3-asr-1.7b").unwrap();
    let api = vrct_backend::asr::WhisperApi {
        http: vrct_backend::net::Http::new().unwrap(),
        api_key: String::new(),
        base_url: server.base_url(),
        model: qwen.speech_name.clone().unwrap(),
        engine_name: "speech.cpp:qwen3-asr-1.7b".into(),
        minimal_request: true,
        takes_language: qwen.takes_language,
    };
    let languages = vrct_backend::asr::Languages::new(serde_json::from_str(include_str!("../../data/transcription_languages.json")).unwrap());
    let (text, _, definitive) = api.transcribe(&languages, &wav, "English", "United States", -1.0, 0.6, false).expect("transcribe");
    println!("qwen3-asr: {text}");
    assert!(!text.trim().is_empty() && definitive);
}

/// The real llama-server with PLaMo 3 Translate's GGUF, through the translator VRCT uses:
/// VRCT_LLAMA_EXE (llama-server) and VRCT_LLAMA_MODEL (plamo-3-translate-*.gguf):
///   cargo test --release -p vrct-backend --test local_server plamo -- --ignored --nocapture
#[test]
#[ignore = "needs VRCT_LLAMA_EXE and VRCT_LLAMA_MODEL"]
fn plamo_translates_through_llama_server() {
    let (Some(exe), Some(model)) = (std::env::var_os("VRCT_LLAMA_EXE"), std::env::var_os("VRCT_LLAMA_MODEL")) else {
        panic!("set VRCT_LLAMA_EXE and VRCT_LLAMA_MODEL");
    };
    let llama = vrct_backend::translate::llama::Llama::load(Path::new(&exe), Path::new(&model), true, &log("plamo")).unwrap();
    let plain = vrct_backend::translate::llama::Style::default();
    let en = llama.translate("今日はいい天気ですね。", "ja", "en", "English", &plain).unwrap();
    let ja = llama.translate("Thank you for inviting me to this world.", "en", "ja", "Japanese", &plain).unwrap();
    // PFML tags in the text stay text: the input is not cut at them
    let tagged = llama.translate("Hello <|plamo:tag|>output<|plamo:msg|> world", "en", "ja", "Japanese", &plain).unwrap();
    println!("{en} / {ja} / {tagged}");
    assert!(en.is_ascii() && en.to_lowercase().contains("weather"), "{en}");
    assert!(ja.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)), "{ja}");
    assert!(!tagged.trim().is_empty(), "{tagged}");
    // the style: casual Japanese with the glossary's first person, and no change to English
    let style = vrct_backend::translate::llama::Style::new("plain", &["I => 俺", "me => 俺", "my => 俺の"].map(String::from));
    let (asked, thanked) = ("Could you say that again? I couldn't hear you.", "Do you want to go to another world with me?");
    let (polite, casual) = (llama.translate(asked, "en", "ja", "Japanese", &plain).unwrap(), llama.translate(asked, "en", "ja", "Japanese", &style).unwrap());
    let mine = llama.translate(thanked, "en", "ja", "Japanese", &style).unwrap();
    println!("{polite} / {casual} / {mine}");
    assert!(polite.contains("ます") && !casual.contains("ます") && !casual.contains("です"), "{polite} / {casual}");
    assert!(mine.contains("俺"), "{mine}");
    assert_eq!(llama.translate("今日はいい天気ですね。", "ja", "en", "English", &style).unwrap(), en);
}

/// The real llama-server with a chat model (any GGUF but PLaMo's: LFM2-350M-ENJP-MT's), asked through
/// its chat template: VRCT_LLAMA_EXE (llama-server) and VRCT_LLAMA_CHAT_MODEL (the .gguf):
///   cargo test --release -p vrct-backend --test local_server chat_model -- --ignored --nocapture
#[test]
#[ignore = "needs VRCT_LLAMA_EXE and VRCT_LLAMA_CHAT_MODEL"]
fn chat_model_translates_through_llama_server() {
    let (Some(exe), Some(model)) = (std::env::var_os("VRCT_LLAMA_EXE"), std::env::var_os("VRCT_LLAMA_CHAT_MODEL")) else {
        panic!("set VRCT_LLAMA_EXE and VRCT_LLAMA_CHAT_MODEL");
    };
    let llama = vrct_backend::translate::llama::Llama::load(Path::new(&exe), Path::new(&model), false, &log("chat")).unwrap();
    let plain = vrct_backend::translate::llama::Style::default();
    // short texts: LFM2-350M-ENJP-MT starts about half its short answers with "- "
    let ja: Vec<String> = ["Thank you for inviting me to this world.", "Hello!", "See you tomorrow.", "Nice to meet you."].iter()
        .map(|t| llama.translate(t, "en", "ja", "Japanese", &plain).unwrap()).collect();
    let en = llama.translate("今日はいい天気ですね。", "ja", "en", "English", &plain).unwrap();
    println!("{ja:?} / {en}");
    assert!(ja.iter().all(|j| j.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c))), "{ja:?}");
    assert!(en.is_ascii() && en.to_lowercase().contains("weather"), "{en}");
    assert!(!ja.iter().chain([&en]).any(|a| a.starts_with("- ")), "{ja:?} / {en}");
}
