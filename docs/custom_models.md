# Custom models

VRCT can use speech recognition and translation models that are not in its built-in list. The
easy way is to add one from Hugging Face on the Models page. The advanced way is to describe it
yourself in a file named `model_catalog.user.json`, for example for a model that is already on
your PC.

Only the formats that VRCT loads are accepted. VRCT does not convert models: a repository that has
only PyTorch or safetensors weights is refused.

| `family`     | What it is                                             | Folder kind   | Runs in VRCT |
|--------------|--------------------------------------------------------|---------------|--------------|
| `whisper`    | Whisper in CTranslate2 format (as faster-whisper uses)  | `whisper`     | yes          |
| `m2m100`     | M2M100 translation model in CTranslate2 format          | `ctranslate2` | yes          |
| `nllb`       | NLLB translation model in CTranslate2 format            | `ctranslate2` | yes          |
| `speech`     | A GGUF model that speech.cpp runs                        | `speech`      | yes          |
| `transducer` | An ONNX RNN-T transducer (encoder, decoder, joiner)      | `transducer`  | yes          |
| `sensevoice` | SenseVoice in ONNX format, or as a transcribe.cpp GGUF   | `sensevoice`  | yes          |
| `llm`        | A GGUF translation model for llama.cpp's server          | `llm`         | yes (Linux)  |

`transducer` and `sensevoice` models are offered in the same selector as the Whisper models
(Transcription tab, engine "Whisper / ONNX", "Speech Recognition Model"); see
[ONNX speech models](#onnx-speech-models). `llm` models are offered in the same selector as the
CTranslate2 models (Translation tab, "Local Translation Model"); see
[Translation LLMs (GGUF)](#translation-llms-gguf).

## Add a model from Hugging Face

1. Open the Models page and find "Add a model from Hugging Face".
2. Enter the repository ID (`org/name`) or its URL, such as
   `https://huggingface.co/Systran/faster-whisper-tiny.en`. A URL with `/tree/<branch, tag or
   commit>` picks that revision; otherwise VRCT uses `main`.
3. VRCT checks the repository before anything large is downloaded. It pins the revision to its
   commit and shows the kind of model it found, the files it will download, their total size, and
   the repository's license. When the license is `other`, VRCT also shows the license's name:
   read that license on the repository's page before you download the model.
4. Answer what VRCT cannot tell from the files:
   - the kind, when a repository of `.gguf` files can be a speech.cpp model or an LLM;
   - the file, when there are several (a GGUF quantization, or a full and a quantized ONNX model);
   - the languages, as VRCT language names separated by commas (filled in from the repository's
     language tags when they match);
   - for a CTranslate2 translation model, the built-in model whose languages and tokenizer it uses.
5. Press "Add and download". VRCT gets every file's SHA-256 (from Hugging Face for large files,
   by downloading and hashing the small ones), checks the entry as it checks the file below, and
   writes it to `model_catalog.user.json`. Then the download starts, with the usual progress and
   free-disk-space check. You can select the model as soon as it is downloaded, without a restart.

If anything fails before the entry is written (a bad ID, a network error, a refused repository),
the message appears under the form and the catalog does not change. VRCT sends no Hugging Face
token, so a private or gated repository is reported as not accessible. VRCT only contacts the
download source set on the Models page (Hugging Face or a mirror), over HTTPS, and never runs
anything from a repository.

How VRCT tells the kind:

- `.gguf` files: a speech.cpp model or an LLM. The repository's pipeline tag picks the first
  choice and you confirm it. For speech.cpp, VRCT reads the GGUF header of the chosen file: it must
  say `speech.task = recognition` and need speech.cpp 0.11.3 or older. The name the server knows
  the model by (`speech_name`) and whether it takes a language come from the header as well.
  speech.cpp 0.11.3 runs Qwen3-ASR, the FastConformer models (parakeet, ReazonSpeech, Haas) and
  Nemotron 3.5 Transcribe in its own GGUF conversion.
- `model.bin` with `config.json` at the top of the repository: CTranslate2. Whisper when
  `config.json` has `lang_ids` or `suppress_ids` (and the repository has `tokenizer.json`), a
  translation model when it has `decoder_start_token`.
- `.onnx` files: a transducer when one folder has an encoder, a decoder and a joiner `.onnx` with
  `tokens.txt`; SenseVoice when one `.onnx` sits with `tokens.txt` and the repository says it is
  SenseVoice (in its name, tags or base model, spelled `SenseVoice`, `sense-voice` or
  `sense_voice`). Other ONNX layouts are refused.
- `.gguf` files in a repository that says it is SenseVoice and is made for transcribe.cpp (its tags
  or library name, as `ghostwriter-app/SenseVoiceSmall-gguf`): SenseVoice, one file each, run by the
  bundled transcribe.cpp on the CPU (Linux). Other `.gguf` files are speech.cpp or llm models.

To remove a model you added, press "Remove from VRCT" on its row. VRCT deletes its files (as
"Delete" does) and its entry. A model that is selected or downloading cannot be removed.

## ONNX speech models

A `transducer` (an RNN-T such as [Parakeet-Inc/kanaria](https://huggingface.co/Parakeet-Inc/kanaria))
or `sensevoice` model is selected like a Whisper model: on the Transcription tab, choose the
engine "Whisper / ONNX", then the model under "Speech Recognition Model". VRCT uses it at once: a
running transcription restarts with it, and the choice is kept over a restart. Selecting another
model or engine frees it. Tested on Linux; Windows is untested.

- It runs on the CPU with ONNX Runtime (4 threads), whatever the compute device setting says. The
  compute device, hint words and the average log-probability and no-speech settings are Whisper's
  only, so the Transcription tab hides them while an ONNX model is selected.
- It uses the `.onnx` file listed in the catalog entry (the one chosen when it was added, such as
  the quantized or the full model).
- If the model cannot be loaded (a file missing or damaged, a layout that is not a transducer or
  SenseVoice), the transcription does not start and shows the usual model error. The reason is in
  the backend's log, with the model's id and folder.

Languages: the model recognizes only the languages its entry lists (`languages`), and of these
only the ones the model knows. A transducer knows no language list and is used for every language
its entry lists. SenseVoice knows Chinese, English, Japanese, Korean and Cantonese.

- One candidate language: the model is told that language (SenseVoice), or simply run (transducer).
- Several candidate languages: SenseVoice detects the language once per utterance. The text is
  used only when the detected language is one of the candidates. A transducer cannot detect a
  language, so its text goes to the first candidate it covers.
- When the model covers none of the candidate languages, transcription stops with one message
  ("The selected speech recognition model does not recognize the selected languages"), unless a
  speech.cpp model answers for that language.

What comes out:

- SenseVoice runs with its inverse text normalization on, so the text has punctuation, digits and
  capital letters as Whisper's does. VRCT removes the spaces it puts between Japanese or Chinese
  characters; words in Latin script or Hangul keep their spaces.
- Nothing is heard when the model reports no speech, when the text has no letter or digit, or when
  its mean token log-probability is below -0.8. On VRCT's test clips this drops the noise, tone
  and silence outputs (all at -0.91 or lower) and keeps all 24 speech clips (-0.65 or higher).
- Length: an utterance shorter than the model's minimum (0.085 s for Kanaria) is nothing heard.
  One longer than the model takes (60 s for Kanaria; VRCT uses 40 s for SenseVoice, which degrades
  past about 45 s) is cut into equal pieces that are transcribed one after the other and joined.
  Both cases are written to the log. VRCT's voice detection sends at most 10 s at a time; without
  it, an utterance can reach the phrase limit (15 s) plus the record timeout.

### Example: SenseVoice

[csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17](https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17)
is SenseVoice Small exported to ONNX by the sherpa-onnx project, with a full model
(`model.onnx`, 938 MB) and an int8 one (`model.int8.onnx`, 239 MB). Add it on the Models page,
choose `model.int8.onnx`, and type the languages yourself, because the repository has no language
tags: for example `Japanese, English, Chinese Simplified, Chinese Traditional, Korean`. Its license
is that of FunASR's SenseVoice model (the repository's `LICENSE` points to it): read it before you
use the model. The repository sets no license tag, so the Models page shows none.

The entry the Models page writes (it keeps the repository's small files too):

```json
{
  "id": "sensevoice-int8",
  "family": "sensevoice",
  "license": "",
  "repo": "csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17",
  "revision": "2365baeacb507f821a0c8120fcee3d484dba7a07",
  "files": [
    {"path": "model.int8.onnx", "size": 239233841, "sha256": "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51"},
    {"path": "LICENSE", "size": 71, "sha256": "221c6df10b0931a5629adad671ea48fb7747e034c414b6d2bfa275bc3dd4ea17"},
    {"path": "export-onnx.py", "size": 5905, "sha256": "c97f6a33f9d7135efd4d55b3e24e288c47d925f3b4f04b8b3418c2821c0a89ce"},
    {"path": "tokens.txt", "size": 315894, "sha256": "f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc"}
  ],
  "languages": ["Japanese", "English", "Chinese Simplified", "Chinese Traditional", "Korean"]
}
```

## Translation LLMs (GGUF)

An `llm` model is a GGUF file that VRCT runs with llama.cpp's server, which it bundles on Linux
(`_internal/llama/`). Select it on the Translation tab under "Local Translation Model", like an
NLLB model; the translation engine is "CTranslate2 / LLM". VRCT uses it the next time translation
is turned on (closing the settings does this when translation was on), and the choice is kept over
a restart. Tested on Linux; on Windows VRCT does not include the server and refuses the selection.

- Any GGUF translation model works. VRCT picks one of two prompt formats for each model:
  - PLaMo 3 Translate's format, when the `chat_template.jinja` downloaded with the model has PLaMo's
    tags (`<|plamo:`). VRCT builds PLaMo's own completion prompt, and the Japanese form and
    glossary settings apply.
  - The chat format, for every other GGUF. VRCT sends the text as the user message, with the system
    prompt `Translate to <language>.`, to llama.cpp's `/v1/chat/completions`, which applies the chat
    template stored in the GGUF. `<language>` is VRCT's English name for the target language, for
    example `Translate to Japanese.`. The Japanese form and glossary settings do not apply. Some
    models start their answer with `- ` (LFM2 does); VRCT removes it, unless the text itself
    started with `- `. VRCT does not change this prompt, so the result depends on the model: use one
    that is made to translate from it, such as LFM2-350M-ENJP-MT.
- The server runs on the CPU (4 threads, a 4096-token context, one request at a time), whatever
  the compute device setting says, so the Translation tab hides that setting while an `llm` model
  is selected. Each message is translated on its own, with no earlier messages as context.
- The languages depend on the format. A model in PLaMo 3 Translate's format has its 53 languages
  (the table `plamo` in `data/translation_settings/languages/languages.yml`), not the entry's
  `languages`. A model in the chat format has the languages its entry lists (`languages`), among the
  names of the `plamo` table. A language a model does not have is handled as for any CTranslate2
  model: the language falls back to one it has.
- VRCT starts the server when translation is turned on and waits until it answers (at most 60 s).
  If it does not start (the file is missing or damaged, the server is missing), translation stays
  off and a message gives the server's own error. Its output is in
  `logs/llama_server_<id>.log`.
- If the server stops, the next message starts it again, once; after that the message is not
  translated and the translation error appears. Selecting another model while translation is off,
  turning translation on with another model, or closing VRCT stops the server and frees its
  memory. Switching to a cloud translation engine keeps it running, as a CTranslate2 model stays
  loaded, because the local model is the fallback when the cloud engine fails.

### Example: PLaMo 3 Translate

[pfnet/plamo-3-translate-0.8b-GGUF](https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF) is
PLaMo 3 Translate 0.8B in GGUF format. Add it on the Models page, choose the kind "Translation
(LLM, GGUF)" and the file `plamo-3-translate-0.8b-Q4_K_M.gguf` (547 MiB). The language list is
filled in from the repository's tags. On the CPU (4 threads) of the PC it was tested on, it uses about
790 MB of memory and translates a chat message in about 0.2 s.

Its license is the PLaMo Community License: personal and non-commercial use is free, commercial
use needs registration with Preferred Networks (PFN), and you must read the license yourself before
you use the model. VRCT does not include the model; you download it from PFN's repository.

The entry the Models page writes (the `languages` list is shortened here):

```json
{
  "id": "plamo-3-translate-0.8b-q4km",
  "family": "llm",
  "license": "other",
  "repo": "pfnet/plamo-3-translate-0.8b-GGUF",
  "revision": "437115d67f543bcf630eac1cdc0735f8cdee4b2e",
  "files": [
    {"path": "plamo-3-translate-0.8b-Q4_K_M.gguf", "size": 573126848, "sha256": "70891ec70dc7ab4205745a38307867c2881b99239f20327927633abfe4bc9ec6"},
    {"path": "chat_template.jinja", "size": 15609, "sha256": "ad7eb87b161c6792be070d777a9f9da50c9e57a77e1fa5cca3a24b91b6bdb9e9"}
  ],
  "languages": ["Arabic", "Azerbaijani", "Bulgarian", "Japanese", "English", "Chinese Simplified"]
}
```

### Example: LFM2-350M-ENJP-MT

[LiquidAI/LFM2-350M-ENJP-MT-GGUF](https://huggingface.co/LiquidAI/LFM2-350M-ENJP-MT-GGUF) is Liquid
AI's LFM2-350M, fine-tuned to translate between English and Japanese in both directions, in GGUF
format. Add it on the Models page, choose the kind "Translation (LLM, GGUF)" and the file
`LFM2-350M-ENJP-MT-Q4_K_M.gguf` (219 MiB). The language list is filled in from the repository's
tags: English and Japanese. The repository has no `chat_template.jinja`, so VRCT uses the chat
format, with the system prompt `Translate to English.` or `Translate to Japanese.`, as the
repository's page shows for llama.cpp. In VRCT's benchmark on the CPU, it peaked at about 324 MB of
memory, against 707 MB for PLaMo 3 Translate 0.8B Q4_K_M, and it used about 30% less CPU time for a
short chat message. Its translations scored a little lower (COMET 0.874 against 0.903, the mean over
three English to Japanese test sets). On long text its CPU advantage mostly disappears, because its
tokenizer needs about 1.7 times as many tokens for Japanese.

Its license is the LFM Open License v1.0 (the repository's `LICENSE`). Commercial use is licensed
only while you or your legal entity stays below the threshold, which the license defines as annual
revenue of 10 million United States dollars ($10,000,000) or more. Commercial use above the
threshold is not licensed, and the threshold does not apply to a qualified non-profit organization
that uses the model for non-commercial or research purposes. Read the license yourself before you
use the model. VRCT does not include the model; you download it from Liquid AI's repository.

The entry the Models page writes:

```json
{
  "id": "lfm2-350m-enjp-mt-q4km",
  "family": "llm",
  "license": "other",
  "repo": "LiquidAI/LFM2-350M-ENJP-MT-GGUF",
  "revision": "889c88c3d3681b4f342ae210a1d2a1369aba0e10",
  "files": [
    {"path": "LFM2-350M-ENJP-MT-Q4_K_M.gguf", "size": 229310240, "sha256": "574ef7980dd20d69b494bce82565db5f25124d404be02052bbca62277d33077b"}
  ],
  "languages": ["English", "Japanese"]
}
```

## The catalog file (advanced)

You can also write `model_catalog.user.json` yourself. VRCT reads it when it starts and after the
Models page adds or removes a model, so restart VRCT after you change the file or a model folder
by hand. The Models page rewrites the file when it adds or removes a model, and it refuses to
change a file that is not valid catalog JSON.

A custom model shows up wherever the built-in models of its family do: the Models page, the
Whisper and CTranslate2 model selectors, and the speech.cpp language table. `transducer` and
`sensevoice` models are in the Whisper model selector. You can select it, and
VRCT keeps the selection over a restart.

### Where the file goes

Put `model_catalog.user.json` in the folder that holds VRCT's `config.json` and `weights` folder.

- Linux: `$VRCT_DATA_DIR` if that variable is set. Otherwise `$XDG_DATA_HOME/vrct` if
  `XDG_DATA_HOME` is an absolute path. Otherwise `~/.local/share/vrct`.
- Windows: the VRCT installation folder, beside the backend executable and `config.json`.

Each model lives in its own folder, `weights/<kind>/<id>`, under the same folder. `<kind>` is the
folder kind from the table above and `<id>` is the model's `id`.

### File format

The file has the same format as VRCT's built-in catalog (`native/data/model_catalog.json`):

```json
{
  "version": 1,
  "models": [ ... ]
}
```

Each entry in `models` has these fields:

- `id`: the model's name. It is also the folder name. Letters, digits, `.`, `_` and `-` only, and it
  must not start with `.`. It must not be the id of a built-in model or of an earlier entry.
- `family`: `whisper`, `m2m100`, `nllb`, `speech`, `transducer`, `sensevoice` or `llm`.
- `license`: free text. `CC-BY-NC-4.0` makes the Models page show a non-commercial label.
- `local`: `true` for a model that you put in place yourself. Leave it out, or set it to `false`,
  for a model that VRCT downloads.
- `files`: every file of the model, each `{"path": ..., "size": ..., "sha256": ...}`.
  - `path` is relative to the model folder and uses `/` between folder names.
  - `size` is the file's size in bytes.
  - `sha256` is the file's SHA-256 in lowercase hex. It is required for a downloaded model. For a
    local model it is optional; when you give it, VRCT checks it.
- `repo` and `revision`: the Hugging Face repository (`org/name`) and the commit (40 hex digits)
  to download from. Both are required for a downloaded model. A local model does not need them.
- `languages`:
  - `m2m100` and `nllb`: the name of a CTranslate2 language table in
    `data/translation_settings/languages/languages.yml`. The tables are `m2m100_418M-ct2-int8`,
    `m2m100_1.2B-ct2-int8`, `nllb-200-distilled-600M-ct2-int8`, `nllb-200-distilled-1.3B-ct2-int8`
    and `nllb-200-3.3B-ct2-int8`. Use one of the same family as your model.
  - `speech`, `transducer`, `sensevoice` and `llm`: a list of the languages the model recognizes
    (or translates), by their names in `data/transcription_languages.json` (for example
    `"Japanese"`, `"English"`). An `llm` model needs the list. VRCT uses it for a model in the chat
    format, among the names of the `plamo` table in `languages.yml`; a PLaMo 3 Translate model
    translates with the whole `plamo` table instead (see
    [Translation LLMs (GGUF)](#translation-llms-gguf)).
- `tokenizer` (`m2m100` and `nllb` only): `{"repo": ..., "revision": ..., "files": [...]}`, the
  tokenizer repository. `repo` is always required, because it names the tokenizer folder.
  `revision` is required for a downloaded model and not used for a local one. The files must
  include `tokenizer.json` for NLLB, or `sentencepiece.bpe.model` and `vocab.json` for M2M100.
- `speech_name` (`speech` only): the model name that the speech.cpp server reports for this GGUF.
- `takes_language` (`speech` only, optional): `true` if the server should be told the language.

#### Local Whisper model

```json
{
  "id": "my-whisper",
  "family": "whisper",
  "license": "MIT",
  "local": true,
  "files": [
    {"path": "config.json", "size": 2309},
    {"path": "model.bin", "size": 145217532},
    {"path": "tokenizer.json", "size": 2203239},
    {"path": "vocabulary.txt", "size": 459861}
  ]
}
```

The folder is `weights/whisper/my-whisper/`, holding the four files.

#### Local translation model (NLLB)

```json
{
  "id": "my-nllb",
  "family": "nllb",
  "languages": "nllb-200-distilled-600M-ct2-int8",
  "license": "CC-BY-NC-4.0",
  "local": true,
  "files": [
    {"path": "config.json", "size": 159},
    {"path": "model.bin", "size": 622595991},
    {"path": "shared_vocabulary.txt", "size": 2568098}
  ],
  "tokenizer": {
    "repo": "facebook/nllb-200-distilled-600M",
    "files": [{"path": "tokenizer.json", "size": 17331176}]
  }
}
```

The model files go in `weights/ctranslate2/my-nllb/`. The tokenizer goes in
`weights/ctranslate2/my-nllb/tokenizer/` in the Hugging Face cache layout:

```
tokenizer/models--facebook--nllb-200-distilled-600M/
  refs/main                      (a file holding the snapshot's commit, for example f8d333a0...)
  snapshots/<that commit>/tokenizer.json
```

A repository folder copied from a Hugging Face cache (`models--<org>--<name>`) has this layout.

#### Local speech.cpp model (GGUF)

```json
{
  "id": "my-haas-ja",
  "family": "speech",
  "languages": ["Japanese"],
  "speech_name": "Haas-ja-v1.0",
  "license": "Apache-2.0",
  "local": true,
  "files": [
    {"path": "Haas-616M-ja-v1.0-Q8_0.gguf", "size": 656381472}
  ]
}
```

The first file must be the `.gguf`: VRCT starts the speech.cpp server with it. The folder is
`weights/speech/my-haas-ja/`.

#### Downloaded model

```json
{
  "id": "tiny.en",
  "family": "whisper",
  "license": "MIT",
  "repo": "Systran/faster-whisper-tiny.en",
  "revision": "0d3d19a32d3338f10357c0889762bd8d64bbdeba",
  "files": [
    {"path": "config.json", "size": 2317, "sha256": "14b1b421a90349bc551b881461426b561a874049cb9e4c4864f2ca384f6a7cc5"},
    {"path": "model.bin", "size": 75537502, "sha256": "1a5afae06a4db91c975c9a9d78be5cc110ee4ea022ad57d55492e4550e936b2a"},
    {"path": "tokenizer.json", "size": 2128466, "sha256": "929c5252409436dce1b38a75d1abbcb5e132d170d8e324e4e04ed915fa2d22df"},
    {"path": "vocabulary.txt", "size": 422309, "sha256": "ff77588746d3a2595d32ab5b69ffd7b95ce2441ac57533cb66fc3eb575a115cf"}
  ]
}
```

VRCT downloads each file from `https://huggingface.co/<repo>/resolve/<revision>/<path>` (or from
the mirror set on the Models page), checks its SHA-256, and stores it in `weights/whisper/<id>/`.
From a VRCT source tree, `cargo xtask model-catalog-files <repo>` (run in `native/`) prints the
`repo`, `revision` and `files` of a Hugging Face repository in this format.

### Placing a local model

Make the folder `weights/<kind>/<id>` and put the model's files in it, or make that path a
symbolic link to the folder where the model already is:

```sh
ln -s /path/to/my/model ~/.local/share/vrct/weights/whisper/my-whisper
```

On Windows, a directory junction (`mklink /J`) works the same way.

VRCT never downloads a local model. It checks the folder at start-up, and when you press the
model's download button on the Models page: every listed file must be there with its size, and
with its SHA-256 if the entry gives one, and the model must then load. VRCT writes a
`.weight_verified.json` marker in the folder after a successful check and does not check again
until the files change.

Deleting a local model on the Models page removes its folder. On Linux, if the folder is a
symbolic link, only the link is removed and the files it points to stay.

### What VRCT refuses

VRCT never stops because of this file. A missing file changes nothing. If the file is not valid
JSON, or is not `{"version": 1, "models": [...]}`, VRCT ignores the whole file. If an entry is
refused, VRCT skips that entry and loads the others. The built-in models are always there.

An entry is refused when:

- its `id` is empty, starts with `.`, has other characters than letters, digits, `.`, `_` and `-`,
  or is the id of a built-in model or of an earlier entry;
- its `family` is not one of the seven above;
- a file path is absolute, has `..`, `\` or `:`, or is not a plain relative path;
- a file is a pickle (`.pt`, `.pth`, `.pkl`, `.pickle`, `.ckpt`, or any `.bin` but `model.bin`);
- a file has no size or a size of 0, the same path appears twice, or there are no files;
- a downloaded model has no `repo`, no 40-hex `revision`, or a file without a 64-hex `sha256`;
- a `whisper`, `m2m100` or `nllb` model has no `model.bin`;
- a `speech` model's first file is not a `.gguf`, its `languages` are not known language names,
  or it has no `speech_name`;
- an `m2m100` or `nllb` model has no `languages` table or no `tokenizer`, its `languages` is not
  a table of `languages.yml`, or its tokenizer has no `repo` or lacks the files listed above;
- a `whisper` or `speech` model has a `tokenizer` or a table name in `languages`;
- a `transducer`, `sensevoice` or `llm` model has no list of known language names in
  `languages`, or has a `speech_name`;
- a `transducer` model does not have exactly one encoder, one decoder and one joiner `.onnx` (by
  file name) and one `tokens.txt`; a `sensevoice` model does not have exactly one `.onnx` and one
  `tokens.txt`; an `llm` model does not have exactly one `.gguf`, as its first file.

Files keep their repository paths: `onnx/v1_0/encoder.q8.onnx` is stored in
`weights/transducer/<id>/onnx/v1_0/`.

VRCT writes each problem to `error.log` in the same folder as the catalog file, with the file
name, the entry's id and the reason. It also prints the problem in the backend's log stream.
VRCT does not show these problems in its window.

If `config.json` selects a custom model whose entry was removed, VRCT uses the default model
instead, as it does for any unknown value.
