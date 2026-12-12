# VRCT Linux 移植版

[English](../../README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | **繁體中文**

> **這是非官方的分支（fork）。** 本專案將 misyaguziya 的 [VRCT](https://github.com/misyaguziya/VRCT) 移植為可在 Linux 上原生執行。本專案並非由 VRCT 開發者製作、認可或支援。請勿將本移植版的問題回報給原專案。

VRCT 是以翻譯和語音轉文字輔助 VRChat 對話的軟體：可傳送訊息至 VRChat、翻譯訊息，並將麥克風和喇叭的聲音轉成文字。原版僅支援 Windows。本分支將同一個應用程式建置為 Linux 原生的 AppImage，不需要 Wine，也不需要 Python。

## 現況

開發中。僅在 Ubuntu 24.04（x86_64）的 X11 環境下測試過。

| 項目 | 在 Linux 上 |
|---|---|
| 傳送訊息、翻譯、麥克風與喇叭轉文字 | 可用 |
| 音訊擷取 | PulseAudio 原生協定（也可搭配 PipeWire 的 PulseAudio 伺服器） |
| 語音辨識 | Whisper（CTranslate2）、speech.cpp GGUF 模型（CPU 與 Vulkan）、ONNX transducer 與 SenseVoice 模型 |
| 語音活動偵測 | Silero VAD v6.3 |
| 本機翻譯 | CTranslate2（M2M100、NLLB），以及透過內附 llama.cpp 伺服器執行的 GGUF 模型 |
| 線上翻譯 | DeepL API、OpenAI、Gemini、Groq、OpenRouter、PLaMo API、LM Studio、Ollama |
| Google、Bing、Papago 翻譯 | 不可用 |
| VR 覆蓋層、VR 鍵盤、OCR 擷取 | 不可用（僅限桌面） |
| CUDA 與 AMD GPU 版本 | 不可用 |
| 應用程式內的更新檢查與更新程式 | 不可用：請以 `git pull` 和安裝腳本更新 |

## 本分支新增的內容

- Linux 原生建置：音訊、後端與應用程式的 crate 可在 Linux 上編譯並執行，Windows 專用的部分在建置時排除。
- 自訂模型：可在 Models 頁面從 Hugging Face 加入語音辨識與翻譯模型，或自行寫入 `model_catalog.user.json`。請參閱 [docs/custom_models.md](../custom_models.md)（英文）。
- 麥克風與喇叭可各自使用不同的語音辨識模型。
- 降低記憶體用量：翻譯關閉時會停止 llama.cpp 伺服器；麥克風與喇叭共用同一個已載入的 ONNX 語音模型。

## 安裝

AppImage 需要自行建置。本移植版沒有預先建置的發行版本（請參閱[授權條款](#授權條款)）。

```sh
git clone https://github.com/Th4phat/VRCT-linux-port.git
cd VRCT-linux-port
sh scripts/install-linux.sh
```

腳本會安裝到你的使用者帳號，不需要 root 權限。可從應用程式選單啟動 VRCT，或執行 `vrct-linux`。建置需求、更新與解除安裝方式請參閱 [docs/linux.md](../linux.md)（英文）。

## 開發

```sh
npm install
npm run dev-linux
```

本分支以 `cfg` 條件保留 Windows 程式碼，因此仍可合併原專案的變更。原專案的文件位於[docs/readmes](../readmes/README.zh-Hant.md) 與 [VRCT 文件網站](https://misyaguziya.github.io/VRCT-Docs/)，內容大多是關於 Windows 版。

## 遙測

原版 VRCT 會將匿名使用資料傳送至 PostHog。本移植版的建置不會傳送任何資料：PostHog 金鑰只存在於原專案的官方建置中。

## 授權條款

程式碼與原專案相同，採用 [MIT License](../../LICENSE)。但以下兩個檔案例外：

- `native/data/ocr/chatbox_yolox_tiny.onnx`（聊天氣泡偵測模型）採用 VRCT 專用授權，分支不得將其包含在自己的發行版本中。請參閱 [NOTICE.md](../../NOTICE.md)。
- `native/vrct-translator-engines/bin/translator_engines.dll` 為閉源檔案，不得用於分支。Linux 建置不使用此檔案。

因此，你建置的 AppImage 僅限自己使用，請勿公開發布。

## 致謝

VRCT 由 [misyaguziya](https://github.com/misyaguziya) 與 VRCT 貢獻者開發。原版應用程式、其設計與模型的所有功勞歸於他們。如果 VRCT 對你有幫助，請考慮支持原專案：[GitHub Sponsors](https://github.com/sponsors/misyaguziya)、[pixivFANBOX](https://vrct-dev.fanbox.cc)、[Patreon](https://patreon.com/vrct_dev)。

---

本移植版與 VRCT 未得到 VRChat 的認可，也不反映 VRChat 或正式參與製作或管理 VRChat 財產的任何人的觀點或意見。VRChat 和所有相關財產均為 VRChat Inc. 的商標或註冊商標。
