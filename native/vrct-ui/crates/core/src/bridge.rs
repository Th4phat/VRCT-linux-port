//! The sidecar process and its wire format (the same as the React UI's: useStdoutToPython.js and
//! StartPythonController.jsx; backend side native/vrct-backend/src/ipc.rs).
//!
//! Request: one line `{"endpoint": path, "data": base64(JSON)}` (`data` left out when there is none).
//! Response / push: one line `{"status", "endpoint", "result"}`; status 348 lines are logs and dropped here.
use base64::Engine as _;
use iced::futures::channel::mpsc;
use iced::futures::Stream;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often `/run/feed_watchdog` is sent (StartPythonController.jsx: 20 s).
const WATCHDOG_FEED: Duration = Duration::from_secs(20);

/// One answer or push from the backend.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: i64,
    pub endpoint: String,
    pub result: Value,
}

/// What the sidecar's reader threads hand to the UI.
#[derive(Debug, Clone)]
pub enum Event {
    Response(Response),
    /// A stderr line that is not a warning: the React UI shows it as a fatal error.
    Stderr(String),
    /// stdout closed: the process ended (or is ending).
    Closed,
}

/// The request line for `endpoint` (no trailing newline).
pub fn encode_request(endpoint: &str, data: Option<&Value>) -> String {
    let mut line = json!({ "endpoint": endpoint });
    if let Some(data) = data {
        line["data"] = base64::engine::general_purpose::STANDARD.encode(data.to_string()).into();
    }
    line.to_string()
}

/// A stdout line as a [`Response`]; `None` for logs (348), blank lines and lines that are not JSON.
pub fn decode_line(line: &str) -> Option<Response> {
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    let status = value.get("status")?.as_i64()?;
    if status == 348 {
        return None;
    }
    Some(Response {
        status,
        endpoint: value.get("endpoint")?.as_str()?.to_string(),
        result: value.get("result").cloned().unwrap_or(Value::Null),
    })
}

/// Python's `warnings.warn()` lines on stderr are benign (StartPythonController.jsx).
fn is_warning(line: &str) -> bool {
    line.split_whitespace().any(|word| word.ends_with("Warning:") && word[..word.len() - 8].chars().all(|c| c.is_ascii_alphabetic()))
}

/// Writes request lines to the sidecar's stdin. Cheap to clone.
#[derive(Clone)]
pub struct Writer(Arc<Mutex<ChildStdin>>);

impl Writer {
    /// false: the pipe is closed (the backend is gone).
    pub fn send(&self, endpoint: &str, data: Option<&Value>) -> bool {
        let mut line = encode_request(endpoint, data);
        line.push('\n');
        let mut stdin = self.0.lock().unwrap_or_else(|e| e.into_inner());
        stdin.write_all(line.as_bytes()).and_then(|()| stdin.flush()).is_ok()
    }
}

/// The running backend. Dropping it kills the process.
pub struct Sidecar {
    child: Child,
    pub writer: Writer,
}

/// `$VRCT_SIDECAR`, else `VRCT-sidecar` beside this executable (the AppImage's /usr/bin), else the name
/// `scripts/build-linux.sh sidecar` stages it under (src-tauri/bin/VRCT-sidecar-<triple>).
pub fn sidecar_path() -> PathBuf {
    if let Some(path) = std::env::var_os("VRCT_SIDECAR").filter(|p| !p.is_empty()) {
        return path.into();
    }
    let dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from)).unwrap_or_default();
    let plain = dir.join("VRCT-sidecar");
    if plain.exists() {
        return plain;
    }
    dir.join("VRCT-sidecar-x86_64-unknown-linux-gnu")
}

impl Sidecar {
    /// Starts the backend, its stdout / stderr readers and the watchdog feeder. The stream ends with
    /// [`Event::Closed`] when the process closes its stdout.
    pub fn spawn(path: PathBuf) -> std::io::Result<(Self, impl Stream<Item = Event>)> {
        // Linux: the backend links through its rpath, and what it starts needs the host's libraries
        // (StartPythonController.jsx empties LD_LIBRARY_PATH the same way).
        let mut child = Command::new(path)
            .env("LD_LIBRARY_PATH", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let writer = Writer(Arc::new(Mutex::new(child.stdin.take().expect("piped stdin"))));
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let (sender, receiver) = mpsc::unbounded();

        let out = sender.clone();
        std::thread::Builder::new().name("sidecar-stdout".into()).spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(response) = decode_line(&line) {
                    if out.unbounded_send(Event::Response(response)).is_err() {
                        return;
                    }
                }
            }
            let _ = out.unbounded_send(Event::Closed);
        })?;
        std::thread::Builder::new().name("sidecar-stderr".into()).spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if !line.trim().is_empty() && !is_warning(&line) && sender.unbounded_send(Event::Stderr(line)).is_err() {
                    return;
                }
            }
        })?;
        // A thread, not a UI timer: feeding the watchdog never wakes the UI.
        let feeder = writer.clone();
        std::thread::Builder::new().name("watchdog-feed".into()).spawn(move || loop {
            std::thread::sleep(WATCHDOG_FEED);
            if !feeder.send("/run/feed_watchdog", None) {
                return;
            }
        })?;
        Ok((Self { child, writer }, receiver))
    }

    /// The exit status once the process has ended: (code, signal). Called after [`Event::Closed`];
    /// waits at most 0.5 s for the process to go (None: still running).
    pub fn exit_status(&mut self) -> Option<(Option<i32>, Option<i32>)> {
        use std::os::unix::process::ExitStatusExt;
        for _ in 0..10 {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Some((status.code(), status.signal()));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_lines_match_the_react_ui() {
        assert_eq!(encode_request("/run/feed_watchdog", None), r#"{"endpoint":"/run/feed_watchdog"}"#);
        // JSON.stringify(true) = "true", js-base64 → "dHJ1ZQ=="
        let line: Value = serde_json::from_str(&encode_request("/set/data/x", Some(&json!(true)))).unwrap();
        assert_eq!(line["data"], "dHJ1ZQ==");
        let line: Value = serde_json::from_str(&encode_request("/set/data/y", Some(&json!({"a": "日本"})))).unwrap();
        let raw = base64::engine::general_purpose::STANDARD.decode(line["data"].as_str().unwrap()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), json!({"a": "日本"}));
    }

    #[test]
    fn lines_decode_and_logs_are_dropped() {
        let r = decode_line(r#"{"status": 200, "endpoint": "/get/data/ui_scaling", "result": 120}"#).unwrap();
        assert_eq!((r.status, r.endpoint.as_str(), r.result), (200, "/get/data/ui_scaling", json!(120)));
        assert_eq!(decode_line(r#"{"status": 348, "log": "x", "data": "y"}"#), None);
        assert_eq!(decode_line(""), None);
        assert_eq!(decode_line("not json"), None);
    }

    #[test]
    fn python_warnings_are_not_fatal() {
        assert!(is_warning("/x.py:3: FutureWarning: soon"));
        assert!(is_warning("UserWarning: y"));
        assert!(!is_warning("thread 'main' panicked at src/main.rs"));
    }
}
