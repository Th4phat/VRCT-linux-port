//! Models tab (models/Models.jsx): every local model family with its rows (size, state, download /
//! cancel / delete, "remove from VRCT" for the user's own), the add-from-Hugging-Face form, the total
//! size and the download source.
use crate::ui;
use crate::{catalog, logic, weights, AddState, ConfigModels, Field, Message};
use std::collections::BTreeMap;
use vrct_ui_core::iced::widget::{column, container, row, Column, Row};
use vrct_ui_core::iced::{Alignment, Border, Fill, Length};
use vrct_ui_core::theme::{size, *};
use vrct_ui_core::widget::*;
use vrct_ui_core::{Element, Env, Setting, State, Value};

/// (section id, weight kind, the setting that selects one of them).
const SECTIONS: [(&str, &str, Option<&str>); 6] = [
    ("whisper_models", "whisper_weight", Some("selected_whisper_weight_type")),
    // speech.cpp models have no single selection: "in use" comes from the row's in_use
    ("speech_models", "speech_weight", None),
    ("ctranslate2_models", "ctranslate2_weight", Some("selected_ctranslate2_weight_type")),
    // listed only when there are some; selected with Whisper's / CTranslate2's
    ("transducer_models", "transducer_weight", Some("selected_whisper_weight_type")),
    ("sensevoice_models", "sensevoice_weight", Some("selected_whisper_weight_type")),
    ("llm_models", "llm_weight", Some("selected_ctranslate2_weight_type")),
];

fn kind_static(kind: &str) -> &'static str {
    logic::KINDS.iter().map(|(k, _)| *k).find(|k| *k == kind).unwrap_or("whisper_weight")
}

impl ConfigModels {
    pub(crate) fn models<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let mut page = Column::new().spacing(24).push(text(env.t("config_page.models.lead")).color(DARK_400));
        let assigned = logic::speech_assigned_languages(env.store.get("speech_language_models"));
        for (i, (id, kind, selected_key)) in SECTIONS.into_iter().enumerate() {
            let list = weights(env, kind);
            if i >= 3 && list.is_empty() {
                continue;
            }
            page = page.push(section(env, id, kind_static(kind), &list, selected_key, (kind == "speech_weight").then_some(&assigned)));
        }
        let total: f64 = env.store.get("model_list").as_array().into_iter().flatten().filter_map(|r| r["bytes"].as_f64()).sum();
        let total = env.t_with("config_page.models.total_size", &[("size", &logic::format_model_size(total, env.i18n.language()))]);
        page.push(self.add_model(env))
            .push(container(text(total)).align_right(Fill).id("total_size"))
            .push(self.source(env))
            .into()
    }

    /// AddModel: a repository to check, then what it holds and the answers VRCT needs.
    fn add_model<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.models.add.{key}"));
        let adding = &self.adding;
        let busy = matches!(adding.state, AddState::Inspecting | AddState::Adding);
        let can_inspect = !busy && !self.repo_input.trim().is_empty();
        let repo = entry(&t("repo"), &self.repo_input)
            .width(Fill)
            .on_input_maybe((!busy).then_some(Message::RepoInput))
            .on_submit_maybe(can_inspect.then_some(Message::Inspect));
        let mut content = column![
            text(t("desc")).color(DARK_400),
            row![repo, ui::small_button(t("inspect"), can_inspect.then_some(Message::Inspect), false)].spacing(8).align_y(Alignment::Center),
        ]
        .spacing(12);
        if adding.state == AddState::Inspecting {
            content = content.push(text(t("inspecting")).color(DARK_400));
        }
        if adding.state != AddState::Idle {
            if let Some(form) = self.add_form(env, busy) {
                content = content.push(form);
            }
        }
        if let Some((reason, detail)) = &adding.error {
            let key = format!("config_page.models.add.errors.{reason}");
            let message = if env.i18n.has(&key) { env.t(&key) } else { t("errors.request") };
            let mut line = row![text(message).size(size::DESC).color(WARNING)].spacing(4);
            if let Some(detail) = detail {
                line = line.push(text(format!("({detail})")).size(size::DESC).color(DARK_400));
            }
            content = content.push(line.wrap());
        }
        container(column![section_label(t("label")), content].spacing(12)).id("add_model").into()
    }

    fn add_form<'a>(&'a self, env: &'a Env, busy: bool) -> Option<Element<'a, Message>> {
        let t = |key: &str| env.t(&format!("config_page.models.add.{key}"));
        let found = &self.adding.found;
        let answers = &self.adding.answers;
        let kinds = found["kinds"].as_array()?;
        let kind = kinds.iter().find(|k| k["kind"] == answers.kind.as_str())?;
        let options = kind["options"].as_array()?;
        let option = options.iter().find(|o| o["key"] == answers.option.as_str())?;
        let language = env.i18n.language();
        let size_of = |v: &Value| logic::format_model_size(v["size"].as_f64().unwrap_or(0.0), language);
        let field = |label: String, control: Element<'a, Message>| -> Element<'a, Message> {
            column![text(label).size(13).color(DARK_400), control].spacing(4).into()
        };
        let revision: String = found["revision"].as_str().unwrap_or("").chars().take(12).collect();
        let mut form = column![row![text(found["repo"].as_str().unwrap_or("").to_string()), text(revision).size(12).color(DARK_400)].spacing(6)].spacing(10);

        let kind_choices =
            kinds.iter().filter_map(|k| k["kind"].as_str()).map(|k| Choice::new(k, t(&format!("kinds.{k}")))).collect();
        form = form.push(field(t("kind"), ui::menu(kind_choices, &answers.kind, &answers.kind, State::Ok, Fill, !busy, |k| Message::Answer(Field::Kind, k))));
        if options.len() > 1 {
            let choices = options
                .iter()
                .filter_map(|o| Some(Choice::new(o["key"].as_str()?, format!("{} ({})", o["key"].as_str()?, size_of(o)))))
                .collect();
            form = form.push(field(t("option"), ui::menu(choices, &answers.option, &answers.option, State::Ok, Fill, !busy, |o| Message::Answer(Field::Option, o))));
        }
        let files = option["files"].as_array().into_iter().flatten().map(|f| {
            row![text(f["path"].as_str().unwrap_or("").to_string()).size(12), text(size_of(f)).size(12).color(DARK_400)].spacing(6).into()
        });
        form = form.push(column![
            text(env.t_with("config_page.models.add.files", &[("size", &size_of(option))])).size(13),
            Column::with_children(files).spacing(2).padding(vrct_ui_core::widget::pad(4.0, 0.0, 0.0, 16.0))
        ]);
        let license = found["license"].as_str().filter(|l| !l.is_empty());
        let license_text = [license.unwrap_or("?"), found["license_name"].as_str().unwrap_or("")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        form = form.push(text(env.t_with("config_page.models.add.license", &[("license", &license_text)])).size(13));
        if license.is_none_or(|l| l == "other") {
            form = form.push(text(t("license_other")).size(size::DESC).color(WARNING));
        }
        let input = |value: &str, f: Field| -> Element<'a, Message> {
            entry("", value).width(Fill).on_input_maybe((!busy).then_some(move |s| Message::Answer(f, s))).into()
        };
        form = form.push(field(t("id"), input(&answers.id, Field::Id)));
        // the kinds VRCT asks the languages of (VRCT language names)
        if ["speech", "transducer", "sensevoice", "llm"].contains(&answers.kind.as_str()) {
            form = form.push(field(t("languages"), input(&answers.languages, Field::Languages)));
        }
        if answers.kind == "ctranslate2" {
            let choices = Choice::same(found["translators"].as_array().into_iter().flatten().filter_map(Value::as_str));
            let menu = ui::menu(choices, &answers.translator, &t("choose"), State::Ok, Fill, !busy, |id| Message::Answer(Field::Translator, id));
            form = form.push(field(t("translator"), menu));
        }
        let can_add = !busy && !(answers.kind == "ctranslate2" && answers.translator.is_empty());
        let label = t(if self.adding.state == AddState::Adding { "adding" } else { "add" });
        form = form.push(
            row![ui::small_button(label, can_add.then_some(Message::AddSubmit), true), ui::small_button(t("cancel"), (!busy).then_some(Message::AddCancel), false)]
                .spacing(8),
        );
        Some(container(form).padding(12).width(Fill).style(background(DARK_888, size::RADIUS)).into())
    }

    /// ModelSource: the download source (Hugging Face or a mirror).
    fn source<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.models.hf_endpoint.{key}"));
        let pending = env.store.is_pending("hf_endpoint");
        let value = vrct_ui_core::store::value_text(env.store.draft_or_value("hf_endpoint"));
        let input = entry(&t("url"), &value)
            .width(Fill)
            .on_input_maybe((!pending).then_some(|s| Message::Setting(Setting::Draft("hf_endpoint", Value::String(s)))))
            .on_submit_maybe((!pending).then_some(Message::SaveSource));
        let mut controls = column![row![
            input,
            save_button(env, pending, Message::SaveSource),
            ui::small_button(t("mirror"), (!pending).then_some(Message::Mirror), false)
        ]
        .spacing(8)
        .align_y(Alignment::Center)]
        .spacing(8)
        .width(Length::Fixed(520.0));
        if let Some(error) = self.source_error {
            controls = controls.push(text(env.t(&format!("config_page.models.{error}"))).size(size::DESC).color(WARNING));
        }
        setting_row(env, "hf_endpoint", label_block(t("label"), Some(t("desc"))), controls)
    }
}

/// ModelSection: a heading and one row per model.
fn section<'a>(
    env: &Env,
    id: &str,
    kind: &'static str,
    list: &ui::Weights<'_>,
    selected_key: Option<&str>,
    assigned: Option<&BTreeMap<String, Vec<String>>>,
) -> Element<'a, Message> {
    let rows = env.store.get("model_list");
    let row_of = |id: &str| rows.as_array().and_then(|r| r.iter().find(|r| r["id"] == id));
    let selected = selected_key.map(|k| env.store.str(k)).unwrap_or_default();
    let selected_pending = selected_key.is_some_and(|k| env.store.is_pending(k));
    let mut items = Column::new().spacing(4).padding(vrct_ui_core::widget::pad(12.0, 0.0, 0.0, 0.0));
    for (model_id, weight) in list {
        items = items.push(model_row(env, kind, model_id, weight, row_of(model_id), &selected, selected_pending, assigned));
    }
    container(column![section_label(env.t(&format!("config_page.models.{id}"))), items]).id(id.to_string()).into()
}

#[allow(clippy::too_many_arguments)]
fn model_row<'a>(
    env: &Env,
    kind: &'static str,
    id: &str,
    weight: &Value,
    row: Option<&Value>,
    selected: &str,
    selected_pending: bool,
    assigned: Option<&BTreeMap<String, Vec<String>>>,
) -> Element<'a, Message> {
    let model = catalog(env, id);
    let size = model.and_then(|m| m["size"].as_f64()).map(|s| logic::format_model_size(s, env.i18n.language())).unwrap_or_default();
    let state = logic::model_status(id, weight, row, selected);
    let badge = |label: String, color| -> Element<'a, Message> {
        container(text(label).size(12).color(color))
            .padding([1, 5])
            .style(move |_| container::Style { border: Border { radius: 3.0.into(), width: 1.0, color }, ..container::Style::default() })
            .into()
    };
    let mut name = Row::new().push(text(id.to_string())).spacing(6).align_y(Alignment::Center);
    if model.is_some_and(|m| m["license"] == "CC-BY-NC-4.0") {
        name = name.push(badge(env.t("config_page.models.non_commercial"), WARNING));
    }
    if let Some(languages) = model.and_then(|m| m["languages"].as_array()).filter(|l| !l.is_empty()) {
        let names: Vec<&str> = languages.iter().filter_map(Value::as_str).collect();
        name = name.push(text(names.join(", ")).size(12).color(DARK_400));
    }
    if let Some(languages) = assigned.and_then(|a| a.get(id)) {
        name = name.push(text(env.t_with("config_page.models.assigned_to", &[("languages", &languages.join(", "))])).size(12).color(DARK_400));
    }
    let status: Element<'a, Message> = if state == "in_use" {
        badge(env.t("config_page.models.in_use"), PRIMARY_200)
    } else {
        text(env.t(&format!("config_page.models.{state}"))).size(13).color(DARK_400).into()
    };
    let line = row![
        container(name.wrap()).width(Fill),
        text(size.clone()).size(13).color(DARK_400).width(72).align_x(Alignment::End),
        container(status).width(124),
        container(ui::download_button(env, kind, id, weight, row, selected, selected_pending)).width(150).align_right(150),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    let mut body = column![line].spacing(6);
    if model.is_some_and(|m| m["custom"] == true) {
        let enabled = !logic::flag(weight, "is_deleting") && state != "in_use" && state != "downloading";
        let remove = ui::small_button(env.t("config_page.models.add.remove"), enabled.then(|| Message::RemoveCustom(id.to_string())), false);
        body = body.push(container(remove).align_right(Fill));
    }
    if let Some(error) = logic::error(weight) {
        body = body.push(text(env.t_with(&format!("config_page.models.{error}"), &[("size", &size)])).size(size::DESC).color(WARNING));
    }
    container(body).padding([8, 12]).width(Fill).style(background(DARK_888, size::RADIUS)).into()
}
