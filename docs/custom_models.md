# Custom models

VRCT can use speech recognition and translation models that are not in its built-in list. You
describe them in a file named `model_catalog.user.json`. VRCT reads this file once, when it
starts, so restart VRCT after you change the file or a model folder.

A custom model then shows up wherever the built-in models do: the Models page, the Whisper and
CTranslate2 model selectors, and the speech.cpp language table. You can select it, and VRCT keeps
the selection over a restart.

Only the formats that VRCT already loads are accepted:

| `family`  | What it is                                          | Folder kind   |
|-----------|-----------------------------------------------------|---------------|
| `whisper` | Whisper in CTranslate2 format (as faster-whisper uses) | `whisper`     |
| `m2m100`  | M2M100 translation model in CTranslate2 format      | `ctranslate2` |
| `nllb`    | NLLB translation model in CTranslate2 format        | `ctranslate2` |
| `speech`  | A GGUF model that speech.cpp runs                   | `speech`      |

## Where the file goes

Put `model_catalog.user.json` in the folder that holds VRCT's `config.json` and `weights` folder.

- Linux: `$VRCT_DATA_DIR` if that variable is set. Otherwise `$XDG_DATA_HOME/vrct` if
  `XDG_DATA_HOME` is an absolute path. Otherwise `~/.local/share/vrct`.
- Windows: the VRCT installation folder, beside the backend executable and `config.json`.

Each model lives in its own folder, `weights/<kind>/<id>`, under the same folder. `<kind>` is the
folder kind from the table above and `<id>` is the model's `id`.

## File format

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
- `family`: `whisper`, `m2m100`, `nllb` or `speech`.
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
  - `speech`: a list of the languages the model recognizes, by their names in
    `data/transcription_languages.json` (for example `"Japanese"`, `"English"`).
- `tokenizer` (`m2m100` and `nllb` only): `{"repo": ..., "revision": ..., "files": [...]}`, the
  tokenizer repository. `repo` is always required, because it names the tokenizer folder.
  `revision` is required for a downloaded model and not used for a local one. The files must
  include `tokenizer.json` for NLLB, or `sentencepiece.bpe.model` and `vocab.json` for M2M100.
- `speech_name` (`speech` only): the model name that the speech.cpp server reports for this GGUF.
- `takes_language` (`speech` only, optional): `true` if the server should be told the language.

### Local Whisper model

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

### Local translation model (NLLB)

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

### Local speech.cpp model (GGUF)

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

### Downloaded model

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

## Placing a local model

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

## What VRCT refuses

VRCT never stops because of this file. A missing file changes nothing. If the file is not valid
JSON, or is not `{"version": 1, "models": [...]}`, VRCT ignores the whole file. If an entry is
refused, VRCT skips that entry and loads the others. The built-in models are always there.

An entry is refused when:

- its `id` is empty, starts with `.`, has other characters than letters, digits, `.`, `_` and `-`,
  or is the id of a built-in model or of an earlier entry;
- its `family` is not one of the four above;
- a file path is absolute, has `..`, `\` or `:`, or is not a plain relative path;
- a file is a pickle (`.pt`, `.pth`, `.pkl`, `.pickle`, `.ckpt`, or any `.bin` but `model.bin`);
- a file has no size or a size of 0, the same path appears twice, or there are no files;
- a downloaded model has no `repo`, no 40-hex `revision`, or a file without a 64-hex `sha256`;
- a `whisper`, `m2m100` or `nllb` model has no `model.bin`;
- a `speech` model's first file is not a `.gguf`, its `languages` are not known language names,
  or it has no `speech_name`;
- an `m2m100` or `nllb` model has no `languages` table or no `tokenizer`, its `languages` is not
  a table of `languages.yml`, or its tokenizer has no `repo` or lacks the files listed above;
- a `whisper` or `speech` model has a `tokenizer` or a table name in `languages`.

VRCT writes each problem to `error.log` in the same folder as the catalog file, with the file
name, the entry's id and the reason. It also prints the problem in the backend's log stream.
VRCT does not show these problems in its window.

If `config.json` selects a custom model whose entry was removed, VRCT uses the default model
instead, as it does for any unknown value.
