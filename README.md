# VRCT Linux Port

**English** | [日本語](docs/linux-port/README.ja.md) | [한국어](docs/linux-port/README.ko.md) | [繁體中文](docs/linux-port/README.zh-Hant.md)

> **This is an unofficial fork.** It ports [VRCT](https://github.com/misyaguziya/VRCT) by
> misyaguziya to run natively on Linux. It is not made, endorsed or supported by the VRCT
> developers. Do not report problems with this port to the original project.

VRCT translates and transcribes your conversations in VRChat: it sends chat to VRChat, translates
it, and turns your microphone and speaker audio into text. The original runs on Windows only. This
fork builds the same app as a native Linux AppImage, with no Wine and no Python.

## Status

Work in progress. Tested on Ubuntu 24.04 (x86_64) under X11 only.

| Area | On Linux |
|---|---|
| Chat, translation, transcription of microphone and speaker | Works |
| Audio capture | PulseAudio native protocol (works with PipeWire's PulseAudio server) |
| Speech recognition | Whisper (CTranslate2), speech.cpp GGUF models (CPU and Vulkan), ONNX transducer and SenseVoice models |
| Voice activity detection | Silero VAD v6.3 |
| Local translation | CTranslate2 (M2M100, NLLB) and GGUF models through a bundled llama.cpp server |
| Online translation | DeepL API, OpenAI, Gemini, Groq, OpenRouter, PLaMo API, LM Studio, Ollama |
| Google, Bing and Papago translators | Not available |
| VR overlay, VR keyboard, OCR capture | Not available (desktop only) |
| CUDA and AMD GPU builds | Not available |
| In-app update check and updater | Not available: update with `git pull` and the install script |

## What this fork adds

- A native Linux build: the audio, backend and app crates compile and run on Linux, with the
  Windows-only parts left out at build time.
- Custom models: add speech recognition and translation models from Hugging Face on the Models
  page, or list your own in `model_catalog.user.json`. See [docs/custom_models.md](docs/custom_models.md).
- The microphone and the speaker can each use their own speech recognition model.
- Lower memory use: the llama.cpp server stops while translation is off, and the microphone and
  the speaker share one loaded ONNX speech model.

## Install

You build the AppImage yourself. There are no prebuilt releases of this port (see
[Licence](#licence)).

```sh
git clone https://github.com/Th4phat/VRCT-linux-port.git
cd VRCT-linux-port
sh scripts/install-linux.sh
```

The script installs to your user account, without root. Start VRCT from the application menu, or
run `vrct-linux`. Build requirements, updating and uninstalling are described in
[docs/linux.md](docs/linux.md).

## Development

```sh
npm install
npm run dev-linux
```

The fork keeps the Windows code in place behind `cfg` gates, so changes from the original project
still merge. The original project's documentation is in [docs/readmes](docs/readmes/README.en.md)
and on the [VRCT documentation site](https://misyaguziya.github.io/VRCT-Docs/); most of it applies
to the Windows app.

## Telemetry

The original VRCT sends anonymous usage data to PostHog. A build of this port sends nothing: the
PostHog key is only present in the original project's official builds.

## Licence

The code is under the [MIT License](LICENSE), as in the original project. Two files are not:

- `native/data/ocr/chatbox_yolox_tiny.onnx`, the chat-bubble detection model, is under a
  VRCT-only licence. A fork may not ship it in its own release. See [NOTICE.md](NOTICE.md).
- `native/vrct-translator-engines/bin/translator_engines.dll` is closed-source and may not be used
  in forks. The Linux build does not use it.

For these reasons the AppImage you build is for your own use only. Do not publish it.

## Credits

VRCT is created by [misyaguziya](https://github.com/misyaguziya) and the VRCT contributors. All
credit for the original app, its design and its models goes to them. If you find VRCT useful,
consider supporting the original project:
[GitHub Sponsors](https://github.com/sponsors/misyaguziya),
[pixivFANBOX](https://vrct-dev.fanbox.cc), [Patreon](https://patreon.com/vrct_dev).

---

This port and VRCT are not endorsed by VRChat and do not reflect the views or opinions of VRChat or
anyone officially involved in producing or managing VRChat properties. VRChat and all associated
properties are trademarks or registered trademarks of VRChat Inc.
