//! Transcription tab (transcription/Transcription.jsx, SpeechConnection.jsx): the engine cards and the
//! API engines' connection panel, the local recognition model (Whisper or an ONNX one) and the mic's
//! own, the Whisper-only settings, speech.cpp per language, then the mic and speaker timings.
use crate::ui::{self, Card};
use crate::{catalog, logic, weights, ConfigModels, Message, NOT_SET, SAME_MODEL};
use vrct_ui_core::iced::widget::{button, column, container, row, Column};
use vrct_ui_core::iced::Alignment;
use vrct_ui_core::theme::*;
use vrct_ui_core::widget::*;
use vrct_ui_core::{json, Element, Env, Setting};

/// The speech-to-text APIs (transcriptionApis.js): card id and store key part.
const APIS: [(&str, &str); 4] =
    [("OpenAI_Whisper", "openai_whisper"), ("Groq_Whisper", "groq_whisper"), ("Deepgram", "deepgram"), ("Custom_Whisper", "custom_whisper")];

fn api_keys(part: &str) -> (&'static str, &'static str, &'static str) {
    match part {
        "openai_whisper" => ("openai_whisper_auth_key", "selectable_openai_whisper_model_list", "selected_openai_whisper_model"),
        "groq_whisper" => ("groq_whisper_auth_key", "selectable_groq_whisper_model_list", "selected_groq_whisper_model"),
        "deepgram" => ("deepgram_auth_key", "selectable_deepgram_model_list", "selected_deepgram_model"),
        _ => ("custom_whisper_auth_key", "selectable_custom_whisper_model_list", "selected_custom_whisper_model"),
    }
}

/// localRecognitionModels: Whisper's then the ONNX ones; whether the selected one is ONNX.
fn local_models(env: &Env) -> (ui::Weights<'_>, bool) {
    let mut all = weights(env, "whisper_weight");
    let onnx: ui::Weights<'_> = weights(env, "transducer_weight").into_iter().chain(weights(env, "sensevoice_weight")).collect();
    let selected = env.store.str("selected_whisper_weight_type");
    let is_onnx = onnx.iter().any(|(id, _)| *id == selected);
    all.extend(onnx);
    (all, is_onnx)
}

/// A timing dropdown (0..count) of a mic / speaker setting; `key`: its store key.
fn number_row<'a>(env: &Env, id: &str, key: &'static str, count: i64) -> Element<'a, Message> {
    let choices = Choice::same((0..count).map(|n| n.to_string()));
    let value = env.store.str(key);
    setting(env, "transcription", id, ui::menu(choices, &value, &value, env.store.state(key), 200.0, true, move |n| {
        Message::Setting(Setting::Set(key, json!(n.parse::<i64>().unwrap_or(0))))
    }))
}

/// A Whisper threshold slider (one decimal, sent when let go).
fn threshold_row<'a>(env: &Env, key: &'static str, min: f64, max: f64) -> Element<'a, Message> {
    let value = env.store.draft_or_value(key).as_f64().unwrap_or(min);
    let control = slider(min..=max, value, 0.1, move |v| Setting::Draft(key, json!((v * 10.0).round() / 10.0)), Setting::SaveDraft(key));
    setting(env, "transcription", key, control.map(Message::Setting))
}

impl ConfigModels {
    pub(crate) fn transcription<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.transcription.{key}"));
        let mut engines = column![ui::section("section_label_transcription_engines", t("section_label_transcription_engines")), self.engines(env)];
        if env.store.str("selected_transcription_engine") == "Whisper" {
            let (models, is_onnx) = local_models(env);
            engines = engines.push(setting(env, "transcription", "whisper_weight_type", ui::model_selector(env, &models, "selected_whisper_weight_type")));
            engines = engines.push(mic_model(env, &models));
            // Whisper's own: an ONNX model runs on the CPU, takes no hints and has no such filters
            if !is_onnx {
                engines = engines.push(ui::compute_device(env, "transcription", t("transcription_compute_device.label")));
                let input = self.list_input.get("transcription_hint_words").map_or("", String::as_str);
                engines = engines.push(setting_row(
                    env,
                    "transcription_hint_words",
                    label_block(t("transcription_hint_words.label"), Some(t("transcription_hint_words.desc"))),
                    ui::word_list(env, "transcription_hint_words", input, true, Some(t("transcription_hint_words.placeholder"))),
                ));
                engines = engines.push(threshold_row(env, "mic_avg_logprob", -2.0, 0.0));
                engines = engines.push(threshold_row(env, "mic_no_speech_prob", 0.0, 1.0));
                engines = engines.push(threshold_row(env, "speaker_avg_logprob", -2.0, 0.0));
                engines = engines.push(threshold_row(env, "speaker_no_speech_prob", 0.0, 1.0));
            }
        }
        let mic = column![
            ui::section("section_label_mic", t("section_label_mic")),
            number_row(env, "mic_record_timeout", "mic_record_timeout", 31),
            number_row(env, "mic_phrase_timeout", "mic_phrase_timeout", 31),
            number_row(env, "mic_max_phrase", "mic_max_phrases", 31),
            self.word_filter(env),
        ];
        let speaker = column![
            ui::section("section_label_speaker", t("section_label_speaker")),
            number_row(env, "speaker_record_timeout", "speaker_record_timeout", 31),
            number_row(env, "speaker_phrase_timeout", "speaker_phrase_timeout", 31),
            number_row(env, "speaker_max_phrase", "speaker_max_phrases", 61),
        ];
        column![engines, self.speech(env), mic, speaker].spacing(64).into()
    }

    /// TranscriptionEngine_Box: Google, Whisper and the APIs as cards; an API without a key offers
    /// "Set up", which opens its connection panel below.
    fn engines<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let base = "config_page.transcription.select_transcription_engine";
        let name = |id: &str| env.t(&format!("{base}.engines.{id}"));
        let selectable = env.store.strings("selectable_transcription_engines");
        let selected = env.store.str("selected_transcription_engine");
        let ids = ["Google", "Whisper"].into_iter().chain(APIS.iter().map(|(id, _)| *id));
        let cards = ids
            .map(|id| {
                let api = APIS.iter().any(|(a, _)| *a == id);
                // Google / Whisper stay selectable: the backend refreshes the list only at start-up and on key saves
                let disabled = api && !selectable.iter().any(|e| e == id);
                let tag = if api { "api" } else if id == "Google" { "free" } else { "local" };
                let action = disabled.then(|| {
                    let open = self.setup == Some(id);
                    let setup = button(text(env.t(&format!("{base}.setup"))).size(12))
                        .padding([7, 12])
                        .on_press(Message::Setup(api_id(id)))
                        .style(move |_, status| button::Style {
                            background: Some(if status == button::Status::Hovered || open { DARK_750 } else { DARK_800 }.into()),
                            text_color: TEXT,
                            border: vrct_ui_core::iced::Border { radius: 4.0.into(), ..Default::default() },
                            ..button::Style::default()
                        });
                    setup.into()
                });
                Card { id: id.to_string(), label: name(id), tag: Some(env.t(&format!("{base}.tags.{tag}"))), desc: None, disabled, action }
            })
            .collect();
        let pending = env.store.is_pending("selected_transcription_engine");
        let mut content = column![ui::cards(cards, &selected, pending, Message::Engine)].spacing(12);
        let active = self.setup.map(str::to_string).unwrap_or(selected);
        if let Some((id, part)) = APIS.iter().find(|(id, _)| *id == active) {
            content = content.push(self.connection(env, id, part, name(id)));
        }
        container(content).padding(vrct_ui_core::widget::pad(12.0, 0.0, 0.0, 0.0)).id("select_transcription_engine").into()
    }

    /// SpeechConnection: the server URL (custom), the API key with Delete, the model, a warning.
    fn connection<'a>(&'a self, env: &'a Env, id: &str, part: &str, label: String) -> Element<'a, Message> {
        let tr = |key: &str| env.t(&format!("config_page.transcription.select_transcription_engine.{key}"));
        let (key, list_key, model_key) = api_keys(part);
        let mut panel = column![section_label(env.t_with("config_page.transcription.select_transcription_engine.connection", &[("engine", &label)]))].spacing(12);
        if id == "Custom_Whisper" {
            panel = panel.push(setting_row(
                env,
                "custom_whisper_url",
                label_block(tr("server_url"), Some(tr("server_url_desc"))),
                entry_with_save_for(env, "custom_whisper_url", 260.0, false).map(Message::Setting),
            ));
        }
        let can_delete = !env.store.str(key).is_empty() && !env.store.is_pending(key);
        let delete = ui::small_button(env.t("config_page.models.delete"), can_delete.then_some(Message::Setting(Setting::Delete(key))), false);
        panel = panel.push(setting_row(
            env,
            key,
            label_block(tr("api_key"), Some(tr(&format!("key_hint.{id}")))),
            row![ui::auth_key(env, key, self.editing.contains(key), 220.0, true), delete].spacing(8).align_y(Alignment::Center),
        ));
        let models = env.store.strings(list_key);
        let selected = env.store.str(model_key);
        let shown = if selected.is_empty() { env.t("config_page.common.correct_auth_key_required") } else { selected.clone() };
        let enabled = !models.is_empty();
        panel = panel.push(setting_row(
            env,
            model_key,
            label_block(tr("api_model"), Some(tr("api_model_desc"))),
            ui::menu(Choice::same(models), &selected, &shown, env.store.state(model_key), 260.0, enabled, move |m| {
                Message::Setting(Setting::Set(model_key, json!(m)))
            }),
        ));
        panel.push(ui::warning_text(tr("api_warning"))).into()
    }

    /// WordFilterContainer: the count with a show/hide arrow, then the words and the entry.
    fn word_filter<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let base = "config_page.transcription.mic_word_filter";
        let count = env.store.strings("mic_word_filter").len().to_string();
        let arrow = icon(ui::arrow(self.word_filter_open), 24.0, TEXT);
        let toggle = row![
            text(env.t_with(&format!("{base}.count_desc"), &[("count", &count)])).size(16),
            flat_button(arrow, Some(Message::ToggleWordFilter)).padding(16)
        ]
        .spacing(20)
        .align_y(Alignment::Center);
        let input = self.list_input.get("mic_word_filter").map_or("", String::as_str);
        column![
            setting_row(env, "mic_word_filter", label_block(env.t(&format!("{base}.label")), Some(env.t(&format!("{base}.desc")))), toggle),
            container(ui::word_list(env, "mic_word_filter", input, self.word_filter_open, None)).padding(20),
            divider(),
        ]
        .into()
    }

    /// Speech_Container: speech.cpp's model per language.
    fn speech<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let base = "config_page.transcription.speech";
        let t = |key: &str| env.t(&format!("{base}.{key}"));
        let tab = env.store.str("selected_tab_no");
        let selectable = env.store.get("selectable_speech_language_models");
        let assigned = env.store.get("speech_language_models");
        let used = logic::used_speech_languages(&env.store.get("selected_your_languages")[&tab], &env.store.get("selected_target_languages")[&tab], selectable);
        let rows = logic::speech_row_languages(&used, assigned, &self.speech_pending, &self.speech_added, selectable);
        let addable = logic::addable_speech_languages(selectable, &rows);
        let has_models = weights(env, "speech_weight").iter().any(|(_, w)| logic::flag(w, "is_downloaded"));

        let mut section = Column::new()
            .push(ui::section("speech", t("label")))
            .push(ui::label_row(env, "speech_language_models", t("intro.label"), Some(t("intro.desc"))));
        for language in &rows {
            section = section.push(self.speech_row(env, language, used.contains(language)));
        }
        let nothing = rows.is_empty() && addable.is_empty();
        if !addable.is_empty() {
            let placeholder = t("add_language.placeholder");
            section = section.push(setting_row(
                env,
                "speech_add_language",
                label_block(t("add_language.label"), Some(t("add_language.desc"))),
                ui::menu(Choice::same(addable), "", &placeholder, vrct_ui_core::State::Ok, 260.0, true, Message::AddSpeechLanguage),
            ));
        }
        if nothing {
            section = section.push(ui::label_row(env, "speech_no_supported_language", t("no_supported_language"), None));
        }
        let manage: Element<'a, Message> = if has_models {
            ui::text_link(env.t("config_page.models.download_other"), Message::GoToModels)
        } else {
            primary_button(env.t("config_page.models.download_in_models"), Some(Message::GoToModels)).into()
        };
        section = section.push(setting_row(env, "speech_manage_models", label_block(t("manage_models.label"), Some(t("manage_models.desc"))), manage));
        let devices = env
            .store
            .strings("selectable_speech_device_list")
            .into_iter()
            .map(|id| {
                let key = format!("{base}.device.{id}");
                let label = if env.i18n.has(&key) { env.t(&key) } else { id.clone() };
                Choice::new(id, label)
            })
            .collect();
        let device = env.store.str("selected_speech_device");
        section = section.push(setting_row(
            env,
            "speech_device",
            label_block(t("device.label"), None),
            ui::menu(devices, &device, &device, env.store.state("selected_speech_device"), 260.0, true, |id| {
                Message::Setting(Setting::Set("selected_speech_device", json!(id)))
            }),
        ));
        // a backend without per-model states: one line for the whole server
        let server = env.store.get("speech_server_state");
        if server.is_object() && server.get("models").is_none() {
            let state = server["state"].as_str().unwrap_or("stopped");
            let empty = assigned.as_object().is_none_or(|m| m.is_empty());
            if !(state == "stopped" && empty) {
                let reason = server["reason"].as_str().filter(|_| state == "unavailable").map(|r| or_id(env, &format!("{base}.reason.{r}"), r));
                let label = format!("{}: {}", t("state.label"), or_id(env, &format!("{base}.state.{state}"), state));
                section = section.push(ui::label_row(env, "speech_server_state", label, reason));
            }
        }
        section.into()
    }

    /// SpeechLanguageModel_Box: one language's model (or the engine above), and its state.
    fn speech_row<'a>(&'a self, env: &'a Env, language: &str, used: bool) -> Element<'a, Message> {
        let base = "config_page.transcription.speech";
        let assigned = env.store.get("speech_language_models")[language].as_str();
        let waiting = self.speech_pending.get(language).map(String::as_str);
        let speech_weights = env.store.get("speech_weight");
        let choices = logic::speech_model_choices(&env.store.get("selectable_speech_language_models")[language], speech_weights);
        let language_count = |id: &str| catalog(env, id).and_then(|m| m["languages"].as_array()).map_or(0, Vec::len);
        let size = |id: &str| logic::format_model_size(catalog(env, id).and_then(|m| m["size"].as_f64()).unwrap_or(0.0), env.i18n.language());
        let model_label = |id: &str, status: &str| {
            let (name, trait_key) = logic::speech_model_info(id, language_count(id));
            let label = match trait_key {
                Some(key) => format!("{name} ・ {}", env.t_with(&format!("{base}.traits.{key}"), &[("count", &language_count(id).to_string())])),
                None => name,
            };
            match status {
                "installed" => label,
                "downloading" => env.t_with(&format!("{base}.option_downloading"), &[("label", &label), ("size", &size(id))]),
                _ => env.t_with(&format!("{base}.option_not_installed"), &[("label", &label), ("size", &size(id))]),
            }
        };
        let engine = env.store.str("selected_transcription_engine");
        let engine_name = or_id(env, &format!("config_page.transcription.select_transcription_engine.engines.{engine}"), &engine);
        let mut list = vec![Choice::new(NOT_SET, env.t_with(&format!("{base}.engine_option"), &[("engine", &engine_name)]))];
        list.extend(choices.iter().map(|(id, status)| Choice::new(id.clone(), model_label(id, status))));

        // after "used / unused": the download, a download error, or the server's state of the model
        let detail = if let Some(weight) = waiting.and_then(|id| speech_weights.get(id)) {
            let name = logic::speech_model_info(waiting.unwrap_or(""), 0).0;
            let progress = format!("{}%", logic::progress(weight).unwrap_or(0.0).round());
            Some(env.t_with("config_page.models.downloading_model", &[("model", &name), ("progress", &progress)]))
        } else if let Some((id, error)) = choices.iter().find_map(|(id, _)| logic::error(&speech_weights[id.as_str()]).map(|e| (id, e))) {
            Some(env.t_with(&format!("config_page.models.{error}"), &[("size", &size(id))]))
        } else {
            logic::speech_row_status(env.store.get("speech_server_state"), assigned).map(|status| {
                let state = status["state"].as_str().unwrap_or("");
                if state == "unavailable" {
                    let reason = status["reason"].as_str().unwrap_or("");
                    let reason = or_id(env, &format!("{base}.reason.{reason}"), reason);
                    env.t_with(&format!("{base}.state.unavailable_reason"), &[("reason", &reason)])
                } else {
                    or_id(env, &format!("{base}.state.{state}"), state)
                }
            })
        };
        let lead = env.t(&format!("{base}.row.{}", if used { "used" } else { "unused" }));
        let desc = match detail {
            Some(detail) => format!("{lead} ・ {detail}"),
            None => lead,
        };
        let selected = waiting.or(assigned).unwrap_or(NOT_SET).to_string();
        let row_id = format!("speech_language_model_{language}");
        let label = language.to_string();
        let language = language.to_string();
        let menu = ui::menu(list, &selected, &selected, env.store.state("speech_language_models"), 580.0, true, move |id| {
            Message::SpeechModel(language.clone(), id)
        });
        setting_row(env, &row_id, label_block(label, Some(desc)), menu)
    }
}

/// The text of `key`, or `fallback` when the locale has none (i18next defaultValue).
fn or_id(env: &Env, key: &str, fallback: &str) -> String {
    if env.i18n.has(key) { env.t(key) } else { fallback.to_string() }
}

/// The card's "Set up" target as a static id.
fn api_id(id: &str) -> &'static str {
    APIS.iter().map(|(a, _)| *a).find(|a| *a == id).unwrap_or("OpenAI_Whisper")
}

/// MicWhisperWeightType_Box: "same as above" or an installed model, for the mic alone.
fn mic_model<'a>(env: &Env, models: &ui::Weights<'_>) -> Element<'a, Message> {
    let prefix = "config_page.transcription.mic_whisper_weight_type";
    let mut list = vec![Choice::new(SAME_MODEL, env.t(&format!("{prefix}.same")))];
    list.extend(Choice::same(models.iter().filter(|(_, w)| logic::flag(w, "is_downloaded")).map(|(id, _)| id.to_string())));
    let current = env.store.str("mic_whisper_weight_type");
    let selected = if list.iter().any(|c| c.id == current) { current } else { SAME_MODEL.to_string() };
    setting(env, "transcription", "mic_whisper_weight_type", ui::menu(list, &selected, &selected, env.store.state("mic_whisper_weight_type"), 260.0, true, Message::MicModel))
}
