# VRCT Linux 移植版

[English](../../README.md) | **日本語** | [한국어](README.ko.md) | [繁體中文](README.zh-Hant.md)

> **これは非公式のフォークです。** misyaguziya 氏の [VRCT](https://github.com/misyaguziya/VRCT) を、Linux でネイティブに動くように移植したものです。VRCT の開発者が作ったもの、承認したもの、サポートしているものではありません。この移植版の問題を本家プロジェクトに報告しないでください。

VRCT は VRChat での会話を翻訳と文字起こしで支援するソフトウェアです。VRChat へのチャット送信、翻訳、マイクとスピーカーの音声の文字起こしができます。本家は Windows 専用です。このフォークは同じアプリを Linux ネイティブの AppImage としてビルドします。Wine も Python も使いません。

## 現状

開発中です。動作確認は Ubuntu 24.04（x86_64）の X11 環境のみです。

| 項目 | Linux での対応 |
|---|---|
| チャット送信、翻訳、マイクとスピーカーの文字起こし | 動作する |
| 音声の取得 | PulseAudio ネイティブプロトコル（PipeWire の PulseAudio サーバーでも動作） |
| 音声認識 | Whisper（CTranslate2）、speech.cpp の GGUF モデル（CPU と Vulkan）、ONNX の transducer と SenseVoice モデル |
| 発話区間検出 | Silero VAD v6.3 |
| ローカル翻訳 | CTranslate2（M2M100、NLLB）と、同梱の llama.cpp サーバーで動かす GGUF モデル |
| オンライン翻訳 | DeepL API、OpenAI、Gemini、Groq、OpenRouter、PLaMo API、LM Studio、Ollama |
| Google、Bing、Papago 翻訳 | 使えない |
| VR オーバーレイ、VR キーボード、OCR キャプチャ | 使えない（デスクトップのみ） |
| CUDA 版と AMD GPU 版 | 使えない |
| アプリ内の更新確認とアップデーター | 使えない（`git pull` とインストールスクリプトで更新） |

## このフォークで追加したもの

- Linux ネイティブのビルド: 音声、バックエンド、アプリの各 crate が Linux でコンパイルでき、動作します。Windows 専用の部分はビルド時に除外します。
- カスタムモデル: 音声認識と翻訳のモデルを Models ページで Hugging Face から追加するか、`model_catalog.user.json` に自分で書けます。[docs/custom_models.md](../custom_models.md)（英語）を参照してください。
- マイクとスピーカーで、それぞれ別の音声認識モデルを使えます。
- メモリ使用量の削減: 翻訳がオフの間は llama.cpp サーバーを止めます。マイクとスピーカーは、読み込んだ ONNX 音声モデルを 1 つ共有します。

## インストール

AppImage は自分でビルドします。この移植版のビルド済みリリースはありません（[ライセンス](#ライセンス)を参照）。

```sh
git clone https://github.com/Th4phat/VRCT-linux-port.git
cd VRCT-linux-port
sh scripts/install-linux.sh
```

スクリプトは root 権限なしで、自分のユーザーアカウントにインストールします。アプリケーションメニューからVRCT を起動するか、`vrct-linux` を実行してください。ビルドに必要なもの、更新とアンインストールの方法は[docs/linux.md](../linux.md)（英語）にあります。

## 開発

```sh
npm install
npm run dev-linux
```

このフォークは Windows のコードを `cfg` で切り替えて残しているので、本家の変更を引き続き取り込めます。本家のドキュメントは [docs/readmes](../readmes/README.ja.md) と [VRCT ドキュメントサイト](https://misyaguziya.github.io/VRCT-Docs/) にあります。ほとんどは Windows 版の内容です。

## テレメトリ

本家の VRCT は匿名の利用データを PostHog に送ります。この移植版のビルドは何も送りません。PostHog のキーは本家の公式ビルドにしか入っていないためです。

## ライセンス

コードは本家と同じく [MIT License](../../LICENSE) です。ただし、次の 2 つのファイルは違います。

- `native/data/ocr/chatbox_yolox_tiny.onnx`（チャット吹き出し検出モデル）は VRCT 専用ライセンスです。フォーク独自のリリースに含めることはできません。[NOTICE.md](../../NOTICE.md) を参照してください。
- `native/vrct-translator-engines/bin/translator_engines.dll` はクローズドソースで、フォークでは使えません。Linux ビルドはこのファイルを使いません。

このため、ビルドした AppImage は自分で使うだけにしてください。公開しないでください。

## クレジット

VRCT は [misyaguziya](https://github.com/misyaguziya) 氏と VRCT のコントリビューターが作ったソフトウェアです。本家アプリ、そのデザインとモデルの功績はすべて彼らのものです。VRCT が役に立ったら、本家プロジェクトの支援をご検討ください: [GitHub Sponsors](https://github.com/sponsors/misyaguziya)、[pixivFANBOX](https://vrct-dev.fanbox.cc)、[Patreon](https://patreon.com/vrct_dev)。

---

この移植版と VRCT は VRChat によって承認されておらず、VRChat または VRChat の開発もしくは管理に公式に関与する者の見解や意見が反映されたものではありません。VRChat および関連するすべての財産は米国VRChat, Inc の商標または登録商標です。
