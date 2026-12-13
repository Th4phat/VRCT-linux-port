//! A stand-in backend for UI tests: replays the start-up from native/vrct-contract/baseline.json and
//! answers requests the way the real one does for settings. Never touches audio, network or files.
//!
//! `VRCT_SIDECAR=target/debug/examples/mock_sidecar cargo run`; MOCK_DELAY_MS slows every answer down,
//! MOCK_LOG=<file> appends each request to that file, MOCK_INIT='{"/get/data/hotkeys": {..}}' replaces
//! start-up values.
use base64::Engine as _;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::time::Duration;

fn main() {
    let baseline: Value = serde_json::from_str(include_str!("../../../../vrct-contract/baseline.json")).expect("baseline.json");
    let mut data: HashMap<String, Value> =
        baseline["init"].as_object().expect("init").iter().map(|(k, v)| (k.rsplit('/').next().unwrap().to_string(), v.clone())).collect();
    data.insert("version".into(), json!("0.0.0-mock"));
    let delay = Duration::from_millis(std::env::var("MOCK_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    let mut log = std::env::var_os("MOCK_LOG").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
    let stdout = std::io::stdout();
    let send = |status: i64, endpoint: &str, result: Value| {
        let mut out = stdout.lock();
        let _ = writeln!(out, "{}", json!({"status": status, "endpoint": endpoint, "result": result}));
        let _ = out.flush();
    };

    send(348, "/run/log", json!("mock sidecar starting"));
    for step in 1..=4 {
        std::thread::sleep(Duration::from_millis(150));
        send(200, "/run/initialization_progress", json!(step));
    }
    send(200, "/run/connected_network", json!(true));
    send(200, "/run/enable_ai_models", json!(true));
    let mut init = baseline["init"].clone();
    init["/get/data/version"] = json!("0.0.0-mock");
    // MOCK_GEOMETRY='{"x_pos":..}' replaces the saved window place
    if let Some(geometry) = std::env::var("MOCK_GEOMETRY").ok().and_then(|g| serde_json::from_str::<Value>(&g).ok()) {
        init["/get/data/main_window_geometry"] = geometry;
    }
    if let Some(Value::Object(values)) = std::env::var("MOCK_INIT").ok().and_then(|v| serde_json::from_str::<Value>(&v).ok()) {
        for (endpoint, value) in values {
            data.insert(endpoint.rsplit('/').next().unwrap_or("").to_string(), value.clone());
            init[endpoint] = value;
        }
    }
    send(200, "/run/initialization_complete", init);

    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let endpoint = request["endpoint"].as_str().unwrap_or("").to_string();
        let value: Value = request["data"]
            .as_str()
            .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        // not stderr: the UI shows every stderr line as an error
        if let Some(log) = &mut log {
            let _ = writeln!(log, "{endpoint} {value}");
        }
        std::thread::sleep(delay);
        let key = endpoint.rsplit('/').next().unwrap_or("").to_string();
        let result = match endpoint.rsplit_once('/').map(|x| x.0).unwrap_or("") {
            "/run" if key == "shutdown" => return,
            "/run" if key == "feed_watchdog" => continue,
            "/set/enable" => json!(true),
            "/set/disable" => json!(false),
            "/set/data" => {
                data.insert(key, value.clone());
                value
            }
            "/get/data" => data.get(&key).cloned().unwrap_or(Value::Null),
            "/delete/data" => {
                data.insert(key, Value::Null);
                Value::Null
            }
            _ => Value::Null,
        };
        send(200, &endpoint, result);
    }
}
