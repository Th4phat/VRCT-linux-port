//! [`Env`]: what every page reads and acts through (the store, strings, shell state, the backend).
use crate::bridge::{Response, Writer};
use crate::errors::{self, Restore, Text};
use crate::i18n::I18n;
use crate::store::{key_of, State, Store};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Success,
    Warning,
    Error,
}

/// A snackbar message (useNotificationStatus.js). Shown bottom-left until `hide_after` passes
/// (None: until closed). A notice whose `category` is already shown is dropped (react-toastify's toastId).
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub message: String,
    pub category: Option<String>,
    pub hide_after: Option<Duration>,
    /// A web page the notice links to (shown as a button).
    pub link: Option<String>,
}

impl Notice {
    fn new(kind: NoticeKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), category: None, hide_after: Some(Duration::from_secs(5)), link: None }
    }
    pub fn success(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Success, message)
    }
    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Warning, message)
    }
    pub fn error(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Error, message)
    }
    /// Stays until the user closes it.
    pub fn sticky(mut self) -> Self {
        self.hide_after = None;
        self
    }
    pub fn hide_after(mut self, duration: Duration) -> Self {
        self.hide_after = Some(duration);
        self
    }
    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }
    pub fn link(mut self, url: impl Into<String>) -> Self {
        self.link = Some(url.into());
        self
    }
}

/// Generic messages for a value the backend keeps (the React UI's settings templates in
/// useSettingsLogics.js). The bound widgets (`switch_for`, `dropdown_for`, ...) produce these; a page
/// keeps one `Setting(Setting)` variant in its Message and hands it to [`Env::setting`].
#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    /// `/set/enable/<key>` or `/set/disable/<key>`, the opposite of the stored bool.
    Toggle(&'static str),
    /// `/set/data/<key>` with this value.
    Set(&'static str, Value),
    /// A local edit not sent yet (text being typed, a slider being dragged).
    Draft(&'static str, Value),
    /// `/set/data/<key>` with the draft (or the stored value when there is none).
    SaveDraft(&'static str),
    /// As SaveDraft, but an empty draft sends `/delete/data/<key>` (API keys: useSaveButtonLogic).
    SaveDraftOrDelete(&'static str),
    /// `/delete/data/<key>`.
    Delete(&'static str),
}

/// Shell state pages read (and some of it change: the config page, the modal).
#[derive(Debug, Clone, Default)]
pub struct Ui {
    /// `/run/initialization_complete` arrived: the splash is gone.
    pub backend_ready: bool,
    pub config_open: bool,
    /// The config tab shown ("device", "appearance", ... as in SidebarSection.jsx).
    pub config_tab: &'static str,
    /// A config tab shown as a modal over the pages (ModalController.jsx's quick settings).
    pub modal: Option<&'static str>,
    /// The window is at most 800 px wide (x UI scaling): layouts stack (useWindow.js).
    pub is_break_point: bool,
    /// The setting id the config search jumped to; its row is highlighted for a moment.
    pub highlight: Option<String>,
    /// The "updating the software" screen is up.
    pub software_updating: bool,
    /// Installed font families (the Appearance tab's font list), filled once the backend is ready.
    pub font_families: Vec<String>,
}

pub struct Env {
    pub store: Store,
    pub i18n: I18n,
    pub ui: Ui,
    writer: Option<Writer>,
    /// Requests made while there is no sidecar (tests read them).
    pub unsent: Vec<(String, Option<Value>)>,
    notices: Vec<Notice>,
    /// Endpoints whose 200 shows "saved" (the settings templates' setSuccess).
    save_notice: HashSet<String>,
}

impl Env {
    pub fn new(writer: Option<Writer>) -> Self {
        Self {
            store: Store::default(),
            i18n: I18n::default(),
            ui: Ui { config_tab: "device", ..Ui::default() },
            writer,
            unsent: Vec::new(),
            notices: Vec::new(),
            save_notice: HashSet::new(),
        }
    }

    pub fn set_writer(&mut self, writer: Option<Writer>) {
        self.writer = writer;
    }

    /// Sends a request as is. false: there is no backend to send to.
    pub fn send(&mut self, endpoint: &str, data: Option<Value>) -> bool {
        match &self.writer {
            Some(writer) => writer.send(endpoint, data.as_ref()),
            None => {
                self.unsent.push((endpoint.to_string(), data));
                false
            }
        }
    }

    /// `/get/data/<key>`, the key pending until the answer.
    pub fn get(&mut self, key: &str) {
        self.store.set_state(key, State::Pending);
        self.send(&format!("/get/data/{key}"), None);
    }

    /// Sends a change of a setting: its key is pending until the answer, and a 200 shows "saved".
    pub fn save(&mut self, endpoint: &str, data: Option<Value>) {
        self.store.set_state(key_of(endpoint), State::Pending);
        self.save_notice.insert(endpoint.to_string());
        self.send(endpoint, data);
    }

    /// Runs a [`Setting`] message.
    pub fn setting(&mut self, message: Setting) {
        match message {
            Setting::Toggle(key) => {
                if self.store.is_pending(key) {
                    return;
                }
                let verb = if self.store.bool(key) { "disable" } else { "enable" };
                self.save(&format!("/set/{verb}/{key}"), None);
            }
            Setting::Set(key, value) => self.save(&format!("/set/data/{key}"), Some(value)),
            Setting::Draft(key, value) => self.store.set_draft(key, value),
            Setting::SaveDraft(key) => {
                let value = self.store.draft_or_value(key).clone();
                self.save(&format!("/set/data/{key}"), Some(value));
            }
            Setting::SaveDraftOrDelete(key) => {
                let value = self.store.draft_or_value(key).clone();
                if value.is_null() || value == "" {
                    self.save(&format!("/delete/data/{key}"), None);
                } else {
                    self.save(&format!("/set/data/{key}"), Some(value));
                }
            }
            Setting::Delete(key) => self.save(&format!("/delete/data/{key}"), None),
        }
    }

    pub fn notify(&mut self, notice: Notice) {
        self.notices.push(notice);
    }

    /// The notices raised since the last call (the shell shows them).
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    pub fn t(&self, key: &str) -> String {
        self.i18n.t(key)
    }

    pub fn t_with(&self, key: &str, vars: &[(&str, &str)]) -> String {
        self.i18n.t_with(key, vars)
    }

    /// Opens the config page (on `tab`, or where it was).
    pub fn open_config(&mut self, tab: Option<&'static str>) {
        self.ui.config_open = true;
        if let Some(tab) = tab {
            self.ui.config_tab = tab;
        }
    }

    pub fn close_config(&mut self) {
        self.ui.config_open = false;
    }

    /// Shows the config tab `tab` in a modal over the pages.
    pub fn open_modal(&mut self, tab: &'static str) {
        self.ui.modal = Some(tab);
    }

    pub fn close_modal(&mut self) {
        self.ui.modal = None;
    }

    /// Opens a web page in the default browser (the React UI's `<a target=_blank>`).
    pub fn open_url(&self, url: &str) {
        if let Ok(mut child) = std::process::Command::new("xdg-open").arg(url).spawn() {
            std::thread::spawn(move || child.wait());
        }
    }

    /// Takes a backend answer or push into the store and raises its notices (useReceiveRoutes.js).
    /// Returns the responses the pages get in `on_response`: this one, or for
    /// `/run/initialization_complete` each of its values as a 200 of its own endpoint.
    pub fn receive(&mut self, response: Response) -> Vec<Response> {
        let Response { status, endpoint, result } = &response;
        if endpoint == "/run/initialization_complete" {
            let parts: Vec<Response> = result
                .as_object()
                .into_iter()
                .flatten()
                .map(|(endpoint, result)| Response { status: 200, endpoint: endpoint.clone(), result: result.clone() })
                .collect();
            for part in &parts {
                self.receive_ok(&part.endpoint, &part.result);
            }
            self.ui.backend_ready = true;
            return parts;
        }
        if errors::is_speech_connection(endpoint) && (*status == 200 || *status == 400) {
            self.send("/get/data/selectable_transcription_engines", None);
            self.send("/get/data/selected_transcription_engine", None);
        }
        match status {
            200 => self.receive_ok(endpoint, result),
            400 => self.receive_error(endpoint, result),
            500 => self.notify(
                Notice::error(format!("An error occurred. Please restart VRCT or contact the developers. {result}")).sticky(),
            ),
            _ => {} // 423 (busy / not ready) and 404 are only logged by the React UI
        }
        vec![response]
    }

    fn receive_ok(&mut self, endpoint: &str, result: &Value) {
        for next in self.store.apply(endpoint, result) {
            self.send(next, None);
        }
        match endpoint {
            "/get/data/ui_language" | "/set/data/ui_language" => self.i18n.set_language(result.as_str().unwrap_or("en")),
            "/get/data/font_family" | "/set/data/font_family" => crate::theme::set_font_family(result.as_str().unwrap_or("")),
            "/run/connected_network" if result == &json!(false) => self.notify(
                Notice::error("Network is not connected. Some of the function will not work.").hide_after(Duration::from_secs(8)),
            ),
            "/run/enable_ai_models" if result == &json!(false) => self.notify(
                Notice::error(
                    "AI models have not been detected. Check the network connection and restart VRCT (it will download automatically, normally).\nIf this error occurs frequently, try the following:",
                )
                .link("https://github.com/misyaguziya/VRCT/wiki/Manual-Installation-of-AI-Model-Weights")
                .sticky(),
            ),
            "/run/enable_osc_query" if result.get("data") == Some(&json!(false)) => {
                let disabled = result.get("disabled_functions").and_then(Value::as_array);
                if disabled.is_some_and(|d| d.iter().any(|f| f == "vrc_mic_mute_sync")) {
                    let message = format!(
                        "{}\n- {}",
                        self.t("common_warning.unable_to_use_osc_query"),
                        self.t("config_page.others.vrc_mic_mute_sync.label")
                    );
                    self.notify(Notice::warning(message).hide_after(Duration::from_secs(10)));
                }
            }
            _ => {}
        }
        // after the language switch above, so "saved" is in the new language
        if self.save_notice.remove(endpoint) {
            let saved = self.t("config_page.notifications.save_success");
            self.notify(Notice::success(saved).category("save_success").hide_after(Duration::from_secs(1)));
        }
    }

    fn receive_error(&mut self, endpoint: &str, result: &Value) {
        self.save_notice.remove(endpoint);
        let code = result.get("error_code").and_then(Value::as_str).unwrap_or("");
        let message = result.get("message").and_then(Value::as_str).unwrap_or("").to_string();
        let data = result.get("data").cloned().unwrap_or(Value::Null);
        let key = key_of(endpoint);

        if self.store.weight_failed(endpoint, result.get("details").unwrap_or(&Value::Null)) {
            self.send("/get/data/model_list", None);
        }
        if endpoint.starts_with("/run/download_") && endpoint.ends_with("_weight") {
            self.send("/get/data/model_list", None); // a rejected start has no worker to send a terminal push
        }
        if errors::is_shown_in_models_tab(endpoint, code) {
            self.resolve_pending(key);
            return;
        }
        if errors::is_speech_connection(endpoint) || errors::is_speech_model(endpoint) {
            self.store.set(key, data);
            self.notify(Notice::error(message).category(code));
            return;
        }
        let (restore, text) = errors::rule(code);
        match restore {
            Restore::None => {}
            Restore::Endpoint => self.store.set(key, data),
            Restore::Key(k) => self.store.set(k, data),
            Restore::SoftwareUpdating => self.ui.software_updating = false,
        }
        self.resolve_pending(key);
        let text = match text {
            Text::Backend => message,
            Text::Locale(k) => self.t(k),
            Text::Threshold => self.t_with("common_error.threshold_invalid_value", &[("min", "0"), ("max", "2000")]),
            Text::LocaleWithLabel(k, var, label) => self.t_with(k, &[(var, &self.t(label))]),
            Text::HexColor => self.t_with("common_error.invalid_hex_color", &[("brand_color_hex", crate::theme::BRAND_HEX)]),
            Text::SpeechUnavailable => match result.pointer("/details/reason").and_then(Value::as_str) {
                Some(reason @ ("model_missing" | "start_failed" | "crashed")) => self.t(&format!("common_error.speech_unavailable_{reason}")),
                _ => message,
            },
            Text::Unknown => {
                let detail = if message.is_empty() { result.to_string() } else { message };
                return self.notify(
                    Notice::error(format!("An error occurred. Please contact the developers and restart VRCT. Error: {code} - {detail}"))
                        .category(code)
                        .sticky(),
                );
            }
        };
        self.notify(Notice::error(text).category(code));
    }

    /// A pending key whose request failed without a value to restore shows the error state.
    fn resolve_pending(&mut self, key: &str) {
        if self.store.is_pending(key) {
            self.store.set_state(key, State::Error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: i64, endpoint: &str, result: Value) -> Response {
        Response { status, endpoint: endpoint.into(), result }
    }

    #[test]
    fn a_toggle_round_trips_with_a_saved_notice() {
        let mut env = Env::new(None);
        env.receive(response(200, "/get/data/auto_mic_select", json!(true)));
        env.setting(Setting::Toggle("auto_mic_select"));
        assert_eq!(env.unsent, [("/set/disable/auto_mic_select".to_string(), None)]);
        assert!(env.store.is_pending("auto_mic_select"));
        // a second click while pending sends nothing
        env.setting(Setting::Toggle("auto_mic_select"));
        assert_eq!(env.unsent.len(), 1);
        env.receive(response(200, "/set/disable/auto_mic_select", json!(false)));
        assert_eq!((env.store.bool("auto_mic_select"), env.store.state("auto_mic_select")), (false, State::Ok));
        let notices = env.take_notices();
        assert_eq!(notices.len(), 1);
        assert_eq!((notices[0].kind, notices[0].category.as_deref()), (NoticeKind::Success, Some("save_success")));
        // a push for the same endpoint (nobody saved) shows nothing
        env.receive(response(200, "/set/enable/auto_mic_select", json!(true)));
        assert!(env.take_notices().is_empty());
    }

    #[test]
    fn initialization_complete_fills_the_store() {
        let mut env = Env::new(None);
        let parts = env.receive(response(200, "/run/initialization_complete", json!({
            "/get/data/ui_language": "ja", "/get/data/osc_port": 9000
        })));
        assert_eq!(parts.len(), 2);
        assert!(env.ui.backend_ready);
        assert_eq!(env.i18n.language(), "ja");
        assert_eq!(env.store.f64("osc_port"), 9000.0);
    }

    #[test]
    fn errors_restore_and_notify() {
        let mut env = Env::new(None);
        env.setting(Setting::Draft("osc_port", json!("abc")));
        env.setting(Setting::SaveDraft("osc_port"));
        env.receive(response(400, "/set/data/osc_port", json!({
            "error_code": "VALIDATION_OSC_PORT_INVALID", "message": "OSC port must be a number", "data": 9000
        })));
        assert_eq!((env.store.get("osc_port"), env.store.state("osc_port")), (&json!(9000), State::Ok));
        assert_eq!(env.store.draft("osc_port"), None);
        let notice = env.take_notices().remove(0);
        assert_eq!((notice.kind, notice.message.as_str()), (NoticeKind::Error, "OSC port must be a number"));

        env.setting(Setting::Set("mic_threshold", json!(5000)));
        env.receive(response(400, "/set/data/mic_threshold", json!({"error_code": "VALIDATION_MIC_THRESHOLD", "data": 500})));
        assert_eq!(env.store.state("mic_threshold"), State::Error);
        assert_eq!(env.take_notices()[0].message, "You can set it with a value between 0 to 2000.");

        env.receive(response(400, "/set/data/x", json!({"error_code": "NEW_CODE", "message": "boom"})));
        let notice = env.take_notices().remove(0);
        assert_eq!(notice.hide_after, None);
        assert!(notice.message.ends_with("NEW_CODE - boom"));

        env.receive(response(400, "/run/inspect_hf_model", json!({"error_code": "WEIGHT_ADD_FAILED"})));
        assert!(env.take_notices().is_empty());
    }

    #[test]
    fn empty_api_keys_are_deleted() {
        let mut env = Env::new(None);
        env.setting(Setting::Draft("deepl_auth_key", json!("")));
        env.setting(Setting::SaveDraftOrDelete("deepl_auth_key"));
        assert_eq!(env.unsent.last().unwrap().0, "/delete/data/deepl_auth_key");
    }
}
