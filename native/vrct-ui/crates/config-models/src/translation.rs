//! Translation tab (translation/Translation.jsx): the local model (CTranslate2 or an llm GGUF), its
//! compute device or the local PLaMo style, then one card per translation service and the chosen
//! service's connection settings.
use crate::ui::{self, Card};
use crate::{weights, ConfigModels, Message};
use vrct_ui_core::iced::widget::{column, container};
use vrct_ui_core::theme::{size, DARK_500};
use vrct_ui_core::widget::*;
use vrct_ui_core::{json, Element, Env, Setting};

/// A translation service: its card id (the locale key under translation_services.services), its tag,
/// and the store key that makes it ready (an API key, or a local server's connection state).
struct Service {
    id: &'static str,
    tag: Option<&'static str>,
    ready_key: &'static str,
    /// The ready key is an API key (else a connection).
    keyed: bool,
}

const SERVICES: [Service; 9] = [
    Service { id: "DeepL", tag: Some("api"), ready_key: "deepl_auth_key", keyed: true },
    Service { id: "Plamo", tag: Some("api"), ready_key: "plamo_auth_key", keyed: true },
    Service { id: "Gemini", tag: Some("api"), ready_key: "gemini_auth_key", keyed: true },
    Service { id: "OpenAI", tag: Some("api"), ready_key: "openai_auth_key", keyed: true },
    Service { id: "Groq", tag: Some("api"), ready_key: "groq_auth_key", keyed: true },
    Service { id: "OpenRouter", tag: Some("api"), ready_key: "openrouter_auth_key", keyed: true },
    Service { id: "LMStudio", tag: Some("local"), ready_key: "connected_lmstudio", keyed: false },
    Service { id: "Ollama", tag: Some("local"), ready_key: "connected_ollama", keyed: false },
    // no tag: the endpoint may be this PC or a remote server
    Service { id: "OpenAICompatible", tag: None, ready_key: "openai_compatible_auth_key", keyed: true },
];

/// (store key prefix, auth key page) of the API services with a model list.
const API_URLS: [(&str, &str); 6] = [
    ("deepl", "https://www.deepl.com/ja/your-account/keys"),
    ("plamo", "https://plamo.preferredai.jp/api"),
    ("gemini", "https://aistudio.google.com/api-keys"),
    ("openai", "https://platform.openai.com/api-keys"),
    ("groq", "https://console.groq.com/keys"),
    ("openrouter", "https://openrouter.ai/keys"),
];

fn ready(env: &Env, service: &Service) -> bool {
    if service.keyed {
        !env.store.str(service.ready_key).is_empty()
    } else {
        env.store.bool(service.ready_key)
    }
}

/// The card shown first: the first ready service, else DeepL.
pub fn first_ready(env: &Env) -> &'static str {
    SERVICES.iter().find(|s| ready(env, s)).unwrap_or(&SERVICES[0]).id
}

/// localTranslationModels: CTranslate2's then the llm ones; whether the selected one is an llm.
fn local_models(env: &Env) -> (ui::Weights<'_>, bool) {
    let mut all = weights(env, "ctranslate2_weight");
    let llm = weights(env, "llm_weight");
    let selected = env.store.str("selected_ctranslate2_weight_type");
    let is_llm = llm.iter().any(|(id, _)| *id == selected);
    all.extend(llm);
    (all, is_llm)
}

impl ConfigModels {
    pub(crate) fn translation<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.translation.{key}"));
        let (models, is_llm) = local_models(env);
        let mut local = column![
            ui::section("section_label_ai_translation", t("section_label_ai_translation")),
            setting(env, "translation", "ctranslate2_weight_type", ui::model_selector(env, &models, "selected_ctranslate2_weight_type")),
        ];
        if is_llm {
            let plamo = |key: &str| t(&format!("local_plamo.{key}"));
            let forms = ["default", "plain", "polite"].map(|id| RadioOption::new(id, plamo(&format!("form_{id}")))).to_vec();
            // id: the locale key the config search knows (local_plamo)
            local = local.push(setting_row(
                env,
                "local_plamo",
                label_block(plamo("form_label"), Some(plamo("form_desc"))),
                radio_for(env, "local_plamo_form", forms, false).map(Message::Setting),
            ));
            let input = self.list_input.get("local_plamo_glossary").map_or("", String::as_str);
            local = local.push(setting_row(
                env,
                "local_plamo_glossary",
                label_block(plamo("glossary_label"), Some(plamo("glossary_desc"))),
                ui::word_list(env, "local_plamo_glossary", input, true, Some(plamo("glossary_placeholder"))),
            ));
        } else {
            // CTranslate2's own: an llm model runs on the CPU
            local = local.push(ui::compute_device(env, "translation", t("translation_compute_device.label")));
        }
        column![local, self.services(env)].spacing(64).into()
    }

    fn services<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let tr = |key: &str| env.t(&format!("config_page.translation.translation_services.{key}"));
        let selected = self.service.unwrap_or_else(|| first_ready(env));
        let cards = SERVICES
            .iter()
            .map(|s| {
                let status = match (ready(env, s), s.keyed) {
                    (true, true) => "ready",
                    (true, false) => "connected",
                    (false, true) => "needs_key",
                    (false, false) => "needs_connection",
                };
                Card {
                    id: s.id.to_string(),
                    label: tr(&format!("services.{}", s.id)),
                    tag: s.tag.map(|tag| tr(&format!("tags.{tag}"))),
                    desc: Some(tr(&format!("status.{status}"))),
                    disabled: false,
                    action: None,
                }
            })
            .collect();
        let pick = |id: String| Message::Service(SERVICES.iter().find(|s| s.id == id).map_or("DeepL", |s| s.id));
        let head = container(
            column![
                section_label(tr("label")),
                text(tr("desc")).size(size::DESC).color(DARK_500),
                ui::cards(cards, selected, false, pick)
            ]
            .spacing(12),
        )
        .id("translation_services");
        let name = tr(&format!("services.{selected}"));
        let connection = env.t_with("config_page.translation.translation_services.connection", &[("service", &name)]);
        let mut panel = column![section_label(connection)].spacing(12);
        for row in self.panel(env, selected) {
            panel = panel.push(row);
        }
        column![head, panel].spacing(24).into()
    }

    /// The selected service's settings (services[].Panel).
    fn panel<'a>(&'a self, env: &'a Env, service: &str) -> Vec<Element<'a, Message>> {
        match service {
            "DeepL" => vec![self.auth_row(env, "deepl")],
            "LMStudio" => vec![
                setting(env, "translation", "lmstudio_connection_check", ui::connection_check(env, "connected_lmstudio")),
                setting_row(env, "lmstudio_url", label_block("LM Studio URL", None), entry_with_save_for(env, "lmstudio_url", 260.0, false).map(Message::Setting)),
                model_row(env, "lmstudio", env.store.bool("connected_lmstudio"), "config_page.translation.select_lmstudio_model.connection_required"),
            ],
            "Ollama" => vec![
                setting(env, "translation", "ollama_connection_check", ui::connection_check(env, "connected_ollama")),
                model_row(env, "ollama", env.store.bool("connected_ollama"), "config_page.translation.select_ollama_model.connection_required"),
            ],
            "OpenAICompatible" => vec![
                setting(env, "translation", "openai_compatible_url", entry_with_save_for(env, "openai_compatible_url", 260.0, false).map(Message::Setting)),
                self.auth_row(env, "openai_compatible"),
                model_row(env, "openai_compatible", has_key(env, "openai_compatible"), "config_page.common.correct_auth_key_required"),
            ],
            other => {
                let prefix = other.to_lowercase();
                let prefix = API_URLS.iter().map(|(p, _)| *p).find(|p| *p == prefix).unwrap_or("deepl");
                vec![self.auth_row(env, prefix), model_row(env, prefix, has_key(env, prefix), "config_page.common.correct_auth_key_required")]
            }
        }
    }

    /// AuthKeyContainer: label (+ desc, + the key page's link), and the key entry.
    fn auth_row<'a>(&'a self, env: &'a Env, prefix: &'static str) -> Element<'a, Message> {
        let key = auth_key_name(prefix);
        let base = format!("config_page.translation.{key}");
        let desc = (prefix == "deepl").then(|| env.t_with(&format!("{base}.desc"), &[("translator", &env.t("main_page.translator"))]));
        let mut label = label_block(env.t(&format!("{base}.label")), desc);
        if let Some((_, url)) = API_URLS.iter().find(|(p, _)| *p == prefix) {
            label = label.push(link_button(env.t("config_page.common.open_auth_key_webpage"), Message::OpenUrl(url)));
        }
        setting_row(env, key, label, ui::auth_key(env, key, self.editing.contains(key), 240.0, false))
    }
}

fn has_key(env: &Env, prefix: &str) -> bool {
    !env.store.str(auth_key_name(prefix)).is_empty()
}

/// `<prefix>_auth_key` as a static key.
fn auth_key_name(prefix: &str) -> &'static str {
    match prefix {
        "deepl" => "deepl_auth_key",
        "plamo" => "plamo_auth_key",
        "gemini" => "gemini_auth_key",
        "openai" => "openai_auth_key",
        "groq" => "groq_auth_key",
        "openrouter" => "openrouter_auth_key",
        _ => "openai_compatible_auth_key",
    }
}

/// `select_<prefix>_model`: the service's models, disabled until its key / connection is there.
fn model_row<'a>(env: &Env, prefix: &str, enabled: bool, missing: &str) -> Element<'a, Message> {
    let (list_key, selected_key): (&'static str, &'static str) = match prefix {
        "plamo" => ("selectable_plamo_model_list", "selected_plamo_model"),
        "gemini" => ("selectable_gemini_model_list", "selected_gemini_model"),
        "openai" => ("selectable_openai_model_list", "selected_openai_model"),
        "groq" => ("selectable_groq_model_list", "selected_groq_model"),
        "openrouter" => ("selectable_openrouter_model_list", "selected_openrouter_model"),
        "lmstudio" => ("selectable_lmstudio_model_list", "selected_lmstudio_model"),
        "ollama" => ("selectable_ollama_model_list", "selected_ollama_model"),
        _ => ("selectable_openai_compatible_model_list", "selected_openai_compatible_model"),
    };
    let selected = env.store.str(selected_key);
    let shown = if !enabled && selected.is_empty() { env.t(missing) } else { selected.clone() };
    let menu = ui::menu(Choice::same(env.store.strings(list_key)), &selected, &shown, env.store.state(selected_key), 260.0, enabled, move |id| {
        Message::Setting(Setting::Set(selected_key, json!(id)))
    });
    setting(env, "translation", &format!("select_{prefix}_model"), menu)
}
