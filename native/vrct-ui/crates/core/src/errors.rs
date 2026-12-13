//! Status 400 answers as notifications (port of src-ui/logics/_useBackendErrorHandling.js; the codes
//! are native/data/error_codes.json). Most codes also send back the value to restore (`data`).

/// Which store key gets the 400's `data` back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Restore {
    /// Nothing is restored (the endpoint's key leaves the pending state as an error).
    None,
    /// The key named by the endpoint (`/set/data/osc_port` -> `osc_port`).
    Endpoint,
    Key(&'static str),
    /// The "updating the software" screen closes.
    SoftwareUpdating,
}

/// What the notification says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Text {
    /// The backend's `message`.
    Backend,
    /// A locale string.
    Locale(&'static str),
    /// `common_error.threshold_invalid_value` with the mic/speaker range (ui_configs.js: 0..2000).
    Threshold,
    /// A locale string naming another setting's label: (key, variable, label key).
    LocaleWithLabel(&'static str, &'static str, &'static str),
    /// `common_error.invalid_hex_color` with the brand colour.
    HexColor,
    /// `common_error.speech_unavailable_<reason>` for a known `details.reason`, else the message.
    SpeechUnavailable,
    /// The sticky "An error occurred. Please contact the developers ..." (unknown code).
    Unknown,
}

/// Restore + text for an error code, as _useBackendErrorHandling.js does it.
pub fn rule(code: &str) -> (Restore, Text) {
    use Restore::{Endpoint, Key};
    match code {
        "DEVICE_NO_MIC" => (Restore::None, Text::Locale("common_error.no_device_mic")),
        "DEVICE_NO_SPEAKER" => (Restore::None, Text::Locale("common_error.no_device_speaker")),
        "TRANSLATION_ENGINE_LIMIT" => (Restore::None, Text::Locale("common_error.translation_limit")),
        "TRANSLATION_VRAM_CHAT" | "TRANSLATION_VRAM_MIC" | "TRANSLATION_VRAM_SPEAKER" | "TRANSLATION_VRAM_ENABLE"
        | "TRANSCRIPTION_VRAM_MIC" | "TRANSCRIPTION_VRAM_SPEAKER" => (Restore::None, Text::Backend),
        "TRANSLATION_DISABLED_VRAM" | "TRANSLATION_MODEL_LOAD_FAILED" => (Key("translation"), Text::Backend),
        "TRANSLATION_MODEL_UNSUPPORTED" => (Key("selected_ctranslate2_weight_type"), Text::Backend),
        "TRANSCRIPTION_SPEECH_UNAVAILABLE" => (Restore::None, Text::SpeechUnavailable),
        "TRANSCRIPTION_SEND_DISABLED_VRAM" => (Key("transcription_send"), Text::Backend),
        "TRANSCRIPTION_RECEIVE_DISABLED_VRAM" => (Key("transcription_receive"), Text::Backend),
        "OCR_DISABLED_ENGINE_UNAVAILABLE" | "OCR_DISABLED_MODEL_LOAD_FAILED" | "OCR_DISABLED_UNSUPPORTED_LANGUAGE"
        | "OCR_DISABLED_UNKNOWN" => (Key("ocr_capture"), Text::Backend),
        "WEIGHT_CTRANSLATE2_DOWNLOAD" => (Restore::None, Text::Locale("common_error.failed_download_weight_ctranslate2")),
        "WEIGHT_WHISPER_DOWNLOAD" => (Restore::None, Text::Locale("common_error.failed_download_weight_whisper")),
        "WEIGHT_SPEECH_DOWNLOAD" => (Restore::None, Text::Locale("common_error.failed_download_weight_speech")),
        "UPDATE_SOFTWARE_DOWNLOAD" => (Restore::SoftwareUpdating, Text::Locale("common_error.failed_update_software")),
        "UPDATE_SOFTWARE_VERIFY" => (Restore::SoftwareUpdating, Text::Locale("common_error.failed_update_software_verify")),
        "VALIDATION_MIC_THRESHOLD" | "VALIDATION_SPEAKER_THRESHOLD" => (Restore::None, Text::Threshold),
        "VALIDATION_MIC_RECORD_TIMEOUT" => (Key("mic_record_timeout"), Text::LocaleWithLabel(
            "common_error.invalid_value_mic_record_timeout", "mic_phrase_timeout_label", "config_page.transcription.mic_phrase_timeout.label")),
        "VALIDATION_MIC_PHRASE_TIMEOUT" => (Key("mic_phrase_timeout"), Text::LocaleWithLabel(
            "common_error.invalid_value_mic_phrase_timeout", "mic_record_timeout_label", "config_page.transcription.mic_record_timeout.label")),
        "VALIDATION_MIC_MAX_PHRASES" => (Key("mic_max_phrases"), Text::Locale("common_error.invalid_value_mic_max_phrase")),
        "VALIDATION_SPEAKER_RECORD_TIMEOUT" => (Key("speaker_record_timeout"), Text::LocaleWithLabel(
            "common_error.invalid_value_speaker_record_timeout", "speaker_phrase_timeout_label", "config_page.transcription.speaker_phrase_timeout.label")),
        "VALIDATION_SPEAKER_PHRASE_TIMEOUT" => (Key("speaker_phrase_timeout"), Text::LocaleWithLabel(
            "common_error.invalid_value_speaker_phrase_timeout", "speaker_record_timeout_label", "config_page.transcription.speaker_record_timeout.label")),
        "VALIDATION_SPEAKER_MAX_PHRASES" => (Key("speaker_max_phrases"), Text::Locale("common_error.invalid_value_speaker_max_phrase")),
        // websocket_host or osc_ip_address, whichever was set
        "VALIDATION_INVALID_IP" | "VALIDATION_CANNOT_SET_IP" => (Endpoint, Text::Backend),
        "VALIDATION_OSC_PORT_INVALID" => (Key("osc_port"), Text::Backend),
        "AUTH_DEEPL_LENGTH" => (Key("deepl_auth_key"), Text::Locale("common_error.deepl_auth_key_invalid_length")),
        "AUTH_DEEPL_FAILED" => (Key("deepl_auth_key"), Text::Locale("common_error.deepl_auth_key_failed_authentication")),
        "AUTH_PLAMO_LENGTH" | "AUTH_PLAMO_FAILED" => (Key("plamo_auth_key"), Text::Backend),
        "AUTH_GEMINI_LENGTH" | "AUTH_GEMINI_FAILED" => (Key("gemini_auth_key"), Text::Backend),
        "AUTH_OPENAI_INVALID" | "AUTH_OPENAI_FAILED" => (Key("openai_auth_key"), Text::Backend),
        "AUTH_GROQ_INVALID" | "AUTH_GROQ_FAILED" => (Key("groq_auth_key"), Text::Backend),
        "AUTH_OPENROUTER_INVALID" | "AUTH_OPENROUTER_FAILED" => (Key("openrouter_auth_key"), Text::Backend),
        "AUTH_OPENAI_COMPATIBLE_INVALID" | "AUTH_OPENAI_COMPATIBLE_FAILED" => (Key("openai_compatible_auth_key"), Text::Backend),
        "MODEL_PLAMO_INVALID" => (Key("selected_plamo_model"), Text::Backend),
        "MODEL_GEMINI_INVALID" => (Key("selected_gemini_model"), Text::Backend),
        "MODEL_OPENAI_INVALID" => (Key("selected_openai_model"), Text::Backend),
        "MODEL_GROQ_INVALID" => (Key("selected_groq_model"), Text::Backend),
        "MODEL_OPENROUTER_INVALID" => (Key("selected_openrouter_model"), Text::Backend),
        "MODEL_LMSTUDIO_INVALID" => (Key("selected_lmstudio_model"), Text::Backend),
        "MODEL_OPENAI_COMPATIBLE_INVALID" => (Key("selected_openai_compatible_model"), Text::Backend),
        "MODEL_OLLAMA_INVALID" => (Key("selected_ollama_model"), Text::Backend),
        "CONNECTION_LMSTUDIO_FAILED" => (Key("connected_lmstudio"), Text::Backend),
        "CONNECTION_OLLAMA_FAILED" => (Key("connected_ollama"), Text::Backend),
        "CONNECTION_LMSTUDIO_URL_INVALID" => (Key("lmstudio_url"), Text::Backend),
        "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID" => (Key("openai_compatible_url"), Text::Backend),
        "WEBSOCKET_HOST_INVALID" => (Key("websocket_host"), Text::Backend),
        "WEBSOCKET_PORT_UNAVAILABLE" | "WEBSOCKET_PORT_INVALID" => (Key("websocket_port"), Text::Backend),
        "WEBSOCKET_SERVER_UNAVAILABLE" => (Key("websocket_server"), Text::Backend),
        // the React UI restores websocket_host here too
        "OBS_BROWSER_SOURCE_HOST_UNAVAILABLE" => (Key("websocket_host"), Text::Backend),
        "OBS_BROWSER_SOURCE_PORT_UNAVAILABLE" => (Key("obs_browser_source_port"), Text::Backend),
        "OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE" => (Key("obs_browser_source"), Text::Backend),
        "OBS_BROWSER_SOURCE_MAX_MESSAGES_INVALID" => (Key("obs_browser_source_max_messages"), Text::Backend),
        "OBS_BROWSER_SOURCE_DISPLAY_DURATION_INVALID" => (Key("obs_browser_source_display_duration"), Text::Backend),
        "OBS_BROWSER_SOURCE_FADEOUT_DURATION_INVALID" => (Key("obs_browser_source_fadeout_duration"), Text::Backend),
        "OBS_BROWSER_SOURCE_FONT_SIZE_INVALID" => (Key("obs_browser_source_font_size"), Text::Backend),
        "OBS_BROWSER_SOURCE_FONT_COLOR_INVALID" => (Key("obs_browser_source_font_color"), Text::HexColor),
        "OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS_INVALID" => (Key("obs_browser_source_font_outline_thickness"), Text::Backend),
        "OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID" => (Key("obs_browser_source_font_outline_color"), Text::HexColor),
        "VRC_MIC_MUTE_SYNC_OSC_DISABLED" => (Key("vrc_mic_mute_sync"), Text::Backend),
        // GENERAL_* sets two notifications in one go; React renders only the last, the sticky one
        _ => (Restore::None, Text::Unknown),
    }
}

/// Speech-to-text connection endpoints (transcriptionApis.js speechConnectionEndpoints): after their
/// answer (200 or 400) the selectable / selected transcription engine are read again, and a 400
/// restores the value and shows the backend's message whatever the code.
pub fn is_speech_connection(endpoint: &str) -> bool {
    const APIS: [&str; 4] = ["openai_whisper", "groq_whisper", "deepgram", "custom_whisper"];
    endpoint == "/set/data/custom_whisper_url"
        || APIS.iter().any(|api| {
            endpoint.strip_prefix("/set/data/").or_else(|| endpoint.strip_prefix("/delete/data/")) == Some(&format!("{api}_auth_key"))
        })
}

/// `/set/data/selected_<api>_model` of a speech-to-text API: a 400 restores it with the message.
pub fn is_speech_model(endpoint: &str) -> bool {
    ["openai_whisper", "groq_whisper", "deepgram", "custom_whisper"]
        .iter()
        .any(|api| endpoint == format!("/set/data/selected_{api}_model"))
}

/// 400s the Models tab shows in its rows instead of a notification (useModels.js receiveError).
pub fn is_shown_in_models_tab(endpoint: &str, code: &str) -> bool {
    matches!(
        endpoint,
        "/set/data/hf_endpoint" | "/run/inspect_hf_model" | "/run/add_hf_model" | "/delete/data/custom_model"
            | "/delete/data/model" | "/run/cancel_weight_download"
    ) || (endpoint.starts_with("/run/error_") && code == "WEIGHT_DOWNLOAD")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_the_react_handler() {
        assert_eq!(rule("VALIDATION_OSC_PORT_INVALID"), (Restore::Key("osc_port"), Text::Backend));
        assert_eq!(rule("VALIDATION_INVALID_IP").0, Restore::Endpoint);
        assert_eq!(rule("UPDATE_SOFTWARE_VERIFY").0, Restore::SoftwareUpdating);
        assert_eq!(rule("SOMETHING_NEW"), (Restore::None, Text::Unknown));
        assert!(is_speech_connection("/delete/data/deepgram_auth_key"));
        assert!(is_speech_connection("/set/data/custom_whisper_url"));
        assert!(!is_speech_connection("/set/data/deepl_auth_key"));
        assert!(is_speech_model("/set/data/selected_groq_whisper_model"));
        assert!(is_shown_in_models_tab("/run/error_whisper_weight", "WEIGHT_DOWNLOAD"));
        assert!(!is_shown_in_models_tab("/run/error_whisper_weight", "WEIGHT_WHISPER_DOWNLOAD"));
    }
}
