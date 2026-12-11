import { useEffect, useState } from "react";
import { useI18n } from "@useI18n";
import { useModels, useRefreshModelListOnOpen, useTranscription, useTranslation } from "@logics_configs";
import { formatModelSize, getInstalledModelBytes, getModelStatus, parseLanguages } from "@logics_configs/config_page_setter/modelInventory";
import { speechAssignedLanguages } from "@logics_configs/config_page_setter/usedSpeechLanguages";
import { EntryWithSaveButton, LabelComponent, SectionLabelComponent } from "../_components";
import { _DownloadButton } from "../_components/_atoms/_download_button/_DownloadButton";
import { _Entry } from "../_components/_atoms/_entry/_Entry";
import { TemplatesContainerWrapper } from "../_templates/Templates";
import styles from "./Models.module.scss";

// speech.cpp models have no single selection: "in use" comes from the row's in_use.
const noSelection = { data: undefined, state: "ok" };

export const Models = () => {
    const { t, i18n } = useI18n();
    const { catalog, list, cancel, remove, removeCustom, source, saveSource } = useModels();
    const whisper = useTranscription();
    const translation = useTranslation();
    useRefreshModelListOnOpen();
    const rowProps = { catalog, list, cancel, remove, removeCustom };
    // Families listed only when there are some: the ONNX speech models, selected with Whisper's (the
    // Transcription tab), and the llm models, selected with CTranslate2's (the Translation tab).
    const added = [
        ["transducer_models", whisper.currentTransducerWeightTypeStatus.data, whisper.pendingTransducerWeightTypeStatus,
            whisper.downloadTransducerWeightTypeStatus, whisper.currentSelectedWhisperWeightType],
        ["sensevoice_models", whisper.currentSenseVoiceWeightTypeStatus.data, whisper.pendingSenseVoiceWeightTypeStatus,
            whisper.downloadSenseVoiceWeightTypeStatus, whisper.currentSelectedWhisperWeightType],
        ["llm_models", translation.currentLlmWeightTypeStatus.data, translation.pendingLlmWeightTypeStatus, translation.downloadLlmWeightTypeStatus,
            translation.currentSelectedCTranslate2WeightType],
    ];

    return (
        <div className={styles.container}>
            <p className={styles.lead}>{t("config_page.models.lead")}</p>
            <ModelSection {...rowProps} settingId="whisper_models"
                weights={whisper.currentWhisperWeightTypeStatus.data} selected={whisper.currentSelectedWhisperWeightType}
                downloadStartFunction={id => {
                    whisper.pendingWhisperWeightTypeStatus(id);
                    whisper.downloadWhisperWeightTypeStatus(id);
                }} />
            <ModelSection {...rowProps} settingId="speech_models"
                weights={whisper.currentSpeechWeightTypeStatus.data} selected={noSelection}
                assigned={speechAssignedLanguages(whisper.currentSpeechLanguageModels.data)}
                downloadStartFunction={id => {
                    whisper.pendingSpeechWeightTypeStatus(id);
                    whisper.downloadSpeechWeightTypeStatus(id);
                }} />
            <ModelSection {...rowProps} settingId="ctranslate2_models"
                weights={translation.currentCTranslate2WeightTypeStatus.data} selected={translation.currentSelectedCTranslate2WeightType}
                downloadStartFunction={id => {
                    translation.pendingCTranslate2WeightTypeStatus(id);
                    translation.downloadCTranslate2WeightTypeStatus(id);
                }} />
            {added.filter(([, weights]) => weights.length > 0).map(([settingId, weights, pending, download, selected]) => (
                <ModelSection key={settingId} {...rowProps} settingId={settingId} weights={weights} selected={selected}
                    downloadStartFunction={id => {
                        pending(id);
                        download(id);
                    }} />
            ))}
            <AddModel />
            <p className={styles.total} data-setting-id="total_size">
                {t("config_page.models.total_size", { size: formatModelSize(getInstalledModelBytes(list), i18n.language) })}
            </p>
            <ModelSource source={source} saveSource={saveSource} />
        </div>
    );
};

const ModelSection = ({ settingId, weights, selected, assigned, catalog, list, downloadStartFunction, cancel, remove, removeCustom }) => {
    const { t, i18n } = useI18n();
    const label = t(`config_page.models.${settingId}`);
    return (
        <section data-setting-id={settingId} aria-label={label}>
            <SectionLabelComponent label={label} />
            <ul className={styles.model_list}>
                {weights.map(weight => {
                    const model = catalog.find(item => item.id === weight.id);
                    const status = list.find(item => item.id === weight.id);
                    const size = model ? formatModelSize(model.size, i18n.language) : weight.capacity;
                    const state = getModelStatus(weight, status, selected.data);
                    return (
                        <li key={weight.id} className={styles.row}>
                            <div className={styles.model_name}>
                                {weight.id}
                                {model?.license === "CC-BY-NC-4.0" && (
                                    <span className={styles.license}>{t("config_page.models.non_commercial")}</span>
                                )}
                                {model?.languages?.length > 0 && (
                                    <span className={styles.languages}>{model.languages.join(", ")}</span>
                                )}
                                {assigned?.[weight.id] && (
                                    <span className={styles.languages}>{t("config_page.models.assigned_to", { languages: assigned[weight.id].join(", ") })}</span>
                                )}
                            </div>
                            <span className={styles.size}>{size}</span>
                            <span className={state === "in_use" ? styles.in_use : styles.status}>
                                {t(`config_page.models.${state}`)}
                            </span>
                            <_DownloadButton option={weight} status={status} selected={selected}
                                downloadStartFunction={downloadStartFunction} cancel={cancel} remove={remove} />
                            {model?.custom && (
                                <button type="button" className={styles.remove_custom} disabled={weight.is_deleting || state === "in_use" || state === "downloading"}
                                    onClick={() => removeCustom(weight.id)}>
                                    {t("config_page.models.add.remove")}
                                </button>
                            )}
                            {weight.error && (
                                <p className={styles.error} role="alert">{t(`config_page.models.${weight.error}`, { size })}</p>
                            )}
                        </li>
                    );
                })}
            </ul>
        </section>
    );
};

const ModelSource = ({ source, saveSource }) => {
    const { t } = useI18n();
    const [draft, setDraft] = useState(source.value);
    useEffect(() => {
        if (source.state === "ok") setDraft(source.value);
    }, [source]);

    const busy = source.state === "loading" || source.state === "pending";
    const label = t("config_page.models.hf_endpoint.label");
    return (
        <TemplatesContainerWrapper setting_id="hf_endpoint" label={label}>
            <LabelComponent label={label} desc={t("config_page.models.hf_endpoint.desc")} />
            <div className={styles.source_controls}>
                <EntryWithSaveButton variable={draft} state={busy ? "pending" : "ok"} label={t("config_page.models.hf_endpoint.url")}
                    width="100%" onChangeFunction={setDraft} saveFunction={() => saveSource(draft)} />
                <button type="button" className={styles.mirror} disabled={busy} onClick={() => setDraft("https://hf-mirror.com")}>
                    {t("config_page.models.hf_endpoint.mirror")}
                </button>
                {["source_invalid", "error_request"].includes(source.state) && (
                    <p className={styles.error} role="alert">{t(`config_page.models.${source.state}`)}</p>
                )}
            </div>
        </TemplatesContainerWrapper>
    );
};

// The kinds VRCT asks the languages of (a list of VRCT language names) and the translator a CTranslate2 model shares
const listsLanguages = kind => ["speech", "transducer", "sensevoice", "llm"].includes(kind);

const AddModel = () => {
    const { t, i18n } = useI18n();
    const { adding, inspect, add, cancelAdd } = useModels();
    const [text, setText] = useState("");
    const [answers, setAnswers] = useState({});
    const found = adding.found;
    useEffect(() => {
        if (adding.state === "found" && found && answers.revision !== found.revision) {
            const kind = found.kinds[0];
            setAnswers({ repo: found.repo, revision: found.revision, kind: kind.kind, option: kind.options[0].key, id: found.id,
                languages: found.languages.join(", "), translator: "" });
        }
        if (adding.state === "idle") setAnswers({});
    }, [adding.state, found]);

    const label = t("config_page.models.add.label");
    const busy = adding.state === "inspecting" || adding.state === "adding";
    const kind = found?.kinds.find(k => k.kind === answers.kind);
    const option = kind?.options.find(o => o.key === answers.option);
    const set = patch => setAnswers(old => ({ ...old, ...patch }));
    const submit = () => add({ ...answers, languages: parseLanguages(answers.languages ?? "") });
    const license = found?.license;
    return (
        <section data-setting-id="add_model" aria-label={label}>
            <SectionLabelComponent label={label} />
            <div className={styles.add}>
                <p className={styles.lead}>{t("config_page.models.add.desc")}</p>
                <div className={styles.source_controls}>
                    <_Entry aria-label={t("config_page.models.add.repo")} width="100%" ui_variable={text} is_disabled={busy}
                        onChange={e => setText(e.target.value)} onEnterPressed={() => !busy && inspect(text)} />
                    <button type="button" className={styles.mirror} disabled={busy || !text.trim()} onClick={() => inspect(text)}>
                        {t("config_page.models.add.inspect")}
                    </button>
                </div>
                {adding.state === "inspecting" && <p className={styles.status}>{t("config_page.models.add.inspecting")}</p>}
                {found && option && adding.state !== "idle" && (
                    <form className={styles.add_form} aria-label={found.repo} onSubmit={e => {
                        e.preventDefault();
                        submit();
                    }}>
                        <p className={styles.model_name}>{found.repo} <span className={styles.languages}>{found.revision.slice(0, 12)}</span></p>
                        <label>
                            {t("config_page.models.add.kind")}
                            <select value={answers.kind} disabled={busy} onChange={e => {
                                const next = found.kinds.find(k => k.kind === e.target.value);
                                set({ kind: next.kind, option: next.options[0].key });
                            }}>
                                {found.kinds.map(k => <option key={k.kind} value={k.kind}>{t(`config_page.models.add.kinds.${k.kind}`)}</option>)}
                            </select>
                        </label>
                        {kind.options.length > 1 && (
                            <label>
                                {t("config_page.models.add.option")}
                                <select value={answers.option} disabled={busy} onChange={e => set({ option: e.target.value })}>
                                    {kind.options.map(o => <option key={o.key} value={o.key}>{o.key} ({formatModelSize(o.size, i18n.language)})</option>)}
                                </select>
                            </label>
                        )}
                        <div>
                            <p>{t("config_page.models.add.files", { size: formatModelSize(option.size, i18n.language) })}</p>
                            <ul className={styles.files}>
                                {option.files.map(f => <li key={f.path}>{f.path} <span className={styles.size}>{formatModelSize(f.size, i18n.language)}</span></li>)}
                            </ul>
                        </div>
                        <p>{t("config_page.models.add.license", { license: [license || "?", found?.license_name].filter(Boolean).join(": ") })}</p>
                        {(!license || license === "other") && <p className={styles.error}>{t("config_page.models.add.license_other")}</p>}
                        <label>
                            {t("config_page.models.add.id")}
                            <input value={answers.id ?? ""} disabled={busy} onChange={e => set({ id: e.target.value })} />
                        </label>
                        {listsLanguages(answers.kind) && (
                            <label>
                                {t("config_page.models.add.languages")}
                                <input value={answers.languages ?? ""} disabled={busy} onChange={e => set({ languages: e.target.value })} />
                            </label>
                        )}
                        {answers.kind === "ctranslate2" && (
                            <label>
                                {t("config_page.models.add.translator")}
                                <select value={answers.translator} disabled={busy} onChange={e => set({ translator: e.target.value })}>
                                    <option value="" disabled>{t("config_page.models.add.choose")}</option>
                                    {found.translators.map(id => <option key={id} value={id}>{id}</option>)}
                                </select>
                            </label>
                        )}
                        <div className={styles.source_controls}>
                            <button type="submit" className={styles.mirror} disabled={busy || (answers.kind === "ctranslate2" && !answers.translator)}>
                                {t(adding.state === "adding" ? "config_page.models.add.adding" : "config_page.models.add.add")}
                            </button>
                            <button type="button" className={styles.mirror} disabled={busy} onClick={cancelAdd}>{t("config_page.models.add.cancel")}</button>
                        </div>
                    </form>
                )}
                {adding.error && (
                    <p className={styles.error} role="alert">
                        {t(`config_page.models.add.errors.${adding.error.reason}`, { defaultValue: t("config_page.models.add.errors.request") })}
                        {adding.error.detail && <span className={styles.detail}> ({adding.error.detail})</span>}
                    </p>
                )}
            </div>
        </section>
    );
};
