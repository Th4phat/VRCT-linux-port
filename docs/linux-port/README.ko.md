# VRCT Linux 포트

[English](../../README.md) | [日本語](README.ja.md) | **한국어** | [繁體中文](README.zh-Hant.md)

> **이 저장소는 비공식 포크입니다.** misyaguziya의 [VRCT](https://github.com/misyaguziya/VRCT)를
> Linux에서 네이티브로 실행되도록 포팅한 것입니다. VRCT 개발자가 만들거나 승인하거나 지원하는
> 프로젝트가 아닙니다. 이 포트의 문제를 원본 프로젝트에 보고하지 마세요.

VRCT는 VRChat에서의 대화를 번역과 음성인식으로 지원하는 소프트웨어입니다. VRChat으로 채팅을 보내고,
번역하고, 마이크와 스피커의 음성을 텍스트로 바꿉니다. 원본은 Windows 전용입니다. 이 포크는 같은 앱을
Linux 네이티브 AppImage로 빌드하며, Wine이나 Python을 사용하지 않습니다.

## 현황

개발 중입니다. Ubuntu 24.04 (x86_64)의 X11 환경에서만 테스트했습니다.

| 항목 | Linux에서 |
|---|---|
| 채팅 전송, 번역, 마이크·스피커 음성인식 | 작동 |
| 오디오 캡처 | PulseAudio 네이티브 프로토콜 (PipeWire의 PulseAudio 서버에서도 작동) |
| 음성인식 | Whisper (CTranslate2), speech.cpp GGUF 모델 (CPU, Vulkan), ONNX transducer 및 SenseVoice 모델 |
| 음성 구간 검출 | Silero VAD v6.3 |
| 로컬 번역 | CTranslate2 (M2M100, NLLB), 내장 llama.cpp 서버로 실행하는 GGUF 모델 |
| 온라인 번역 | DeepL API, OpenAI, Gemini, Groq, OpenRouter, PLaMo API, LM Studio, Ollama |
| Google, Bing, Papago 번역 | 사용 불가 |
| VR 오버레이, VR 키보드, OCR 캡처 | 사용 불가 (데스크톱 전용) |
| CUDA 및 AMD GPU 빌드 | 사용 불가 |
| 앱 내 업데이트 확인 및 업데이터 | 사용 불가: `git pull`과 설치 스크립트로 업데이트 |

## 이 포크에서 추가한 기능

- Linux 네이티브 빌드: 오디오, 백엔드, 앱 crate가 Linux에서 컴파일되고 실행됩니다. Windows 전용
  부분은 빌드할 때 제외됩니다.
- 사용자 지정 모델: Models 페이지에서 Hugging Face의 음성인식·번역 모델을 추가하거나,
  `model_catalog.user.json`에 직접 적을 수 있습니다. [docs/custom_models.md](../custom_models.md)(영어)를 참고하세요.
- 마이크와 스피커가 각각 다른 음성인식 모델을 쓸 수 있습니다.
- 메모리 사용량 감소: 번역이 꺼져 있는 동안 llama.cpp 서버를 멈추고, 마이크와 스피커가 불러온 ONNX
  음성 모델 하나를 함께 씁니다.

## 설치

AppImage는 직접 빌드합니다. 이 포트에는 미리 빌드된 릴리스가 없습니다 ([라이선스](#라이선스) 참고).

```sh
git clone https://github.com/Th4phat/VRCT-linux-port.git
cd VRCT-linux-port
sh scripts/install-linux.sh
```

스크립트는 root 권한 없이 사용자 계정에 설치합니다. 애플리케이션 메뉴에서 VRCT를 실행하거나
`vrct-linux`를 실행하세요. 빌드에 필요한 것, 업데이트와 제거 방법은 [docs/linux.md](../linux.md)(영어)에 있습니다.

## 개발

```sh
npm install
npm run dev-linux
```

이 포크는 Windows 코드를 `cfg` 조건으로 남겨 두므로, 원본 프로젝트의 변경 사항을 계속 병합할 수 있습니다.
원본 프로젝트의 문서는 [docs/readmes](../readmes/README.ko.md)와
[VRCT 문서 사이트](https://misyaguziya.github.io/VRCT-Docs/)에 있으며, 대부분 Windows 앱에 대한 내용입니다.

## 텔레메트리

원본 VRCT는 익명 사용 데이터를 PostHog로 보냅니다. 이 포트의 빌드는 아무것도 보내지 않습니다. PostHog
키는 원본 프로젝트의 공식 빌드에만 들어 있기 때문입니다.

## 라이선스

코드는 원본 프로젝트와 같이 [MIT License](../../LICENSE)입니다. 다만 다음 두 파일은 예외입니다.

- `native/data/ocr/chatbox_yolox_tiny.onnx`(채팅 말풍선 감지 모델)는 VRCT 전용 라이선스입니다. 포크의
  자체 릴리스에 포함할 수 없습니다. [NOTICE.md](../../NOTICE.md)를 참고하세요.
- `native/vrct-translator-engines/bin/translator_engines.dll`은 비공개 소스이며 포크에서 사용할 수
  없습니다. Linux 빌드는 이 파일을 사용하지 않습니다.

따라서 직접 빌드한 AppImage는 본인만 사용하세요. 공개하지 마세요.

## 크레딧

VRCT는 [misyaguziya](https://github.com/misyaguziya)와 VRCT 기여자들이 만들었습니다. 원본 앱과 그
디자인, 모델에 대한 모든 공로는 그들에게 있습니다. VRCT가 유용했다면 원본 프로젝트 후원을 고려해 주세요:
[GitHub Sponsors](https://github.com/sponsors/misyaguziya),
[pixivFANBOX](https://vrct-dev.fanbox.cc), [Patreon](https://patreon.com/vrct_dev).

---

이 포트와 VRCT는 VRChat의 어떠한 승인도 받지 않았으며, VRChat 또는 VRChat의 개발 또는 관리에 공식적으로
관여하는 사람의 견해나 의견을 반영하지 않습니다. VRChat 및 모든 관련 재산은 미국 VRChat, Inc의 상표
또는 등록상표입니다.
