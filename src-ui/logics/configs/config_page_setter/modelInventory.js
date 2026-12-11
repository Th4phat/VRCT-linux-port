// 1024-based like the existing model lists (Whisper base = 141MB), so both screens show the same number
export const formatModelSize = (bytes, locale) => {
    const gb = bytes >= 1024 ** 3;
    return new Intl.NumberFormat(locale, { style: "unit", unit: gb ? "gigabyte" : "megabyte",
        maximumFractionDigits: gb ? 2 : 1 }).format(bytes / (gb ? 1024 ** 3 : 1024 ** 2));
};

export const reconcileWeights = (weights, rows) => {
    const previous = new Map(weights.map(weight => [weight.id, weight]));
    return rows.map(row => {
        const weight = previous.get(row.id) ?? { id: row.id };
        return {
            ...weight,
            is_downloaded: row.installed,
            is_pending: row.downloading,
            progress: row.downloading ? weight.progress ?? null : null,
            awaiting_idle: row.downloading && Boolean(weight.awaiting_idle),
        };
    });
};

// Rows carry family: whisper / speech (speech.cpp) / m2m100 and nllb (CTranslate2), transducer and
// sensevoice (ONNX, selected with Whisper's, see localRecognitionModels), llm (GGUF on llama.cpp's
// server, selected with CTranslate2's, see localTranslationModels). Each family keeps its rows: its
// downloads report to its own status. Unknown families are ignored.
export const splitModelRows = rows => ({
    whisper: rows.filter(row => row.family === "whisper"),
    speech: rows.filter(row => row.family === "speech"),
    ctranslate2: rows.filter(row => row.family === "m2m100" || row.family === "nllb"),
    transducer: rows.filter(row => row.family === "transducer"),
    sensevoice: rows.filter(row => row.family === "sensevoice"),
    llm: rows.filter(row => row.family === "llm"),
});

// The local recognition models one selector offers (WHISPER_WEIGHT_TYPE): Whisper's, then the ONNX
// ones. onnx: the selected one is an ONNX model, which the Whisper-only settings (device, hint words,
// avg_logprob / no_speech_prob) do not apply to.
export const localRecognitionModels = (whisper, transducer, sensevoice, selectedId) => {
    const onnx = [...transducer, ...sensevoice];
    return { weights: [...whisper, ...onnx], onnx: onnx.some(weight => weight.id === selectedId) };
};

// The local translation models one selector offers (CTRANSLATE2_WEIGHT_TYPE): CTranslate2's, then the
// llm ones. llm: the selected one is an llm model, which runs on the CPU (the compute device does not apply).
export const localTranslationModels = (ctranslate2, llm, selectedId) =>
    ({ weights: [...ctranslate2, ...llm], llm: llm.some(weight => weight.id === selectedId) });

// "a, b ,c" -> ["a", "b", "c"]: the languages field of the add form
export const parseLanguages = text => text.split(/[,、，]/).map(name => name.trim()).filter(Boolean);

export const getInstalledModelBytes = rows =>
    rows.reduce((total, row) => total + (row.bytes ?? 0), 0);

export const getModelStatus = (weight, status, selectedId) => {
    if (weight.is_pending || weight.progress != null) return "downloading";
    if (weight.is_downloaded) return weight.id === selectedId || status?.in_use ? "in_use" : "downloaded";
    return status?.partial ? "partially_downloaded" : "not_downloaded";
};
