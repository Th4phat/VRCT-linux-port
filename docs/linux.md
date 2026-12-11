# VRCT on Linux

## Install

```sh
git clone <repository-url>
cd VRCT
sh scripts/install-linux.sh
```

The script builds the AppImage and installs it for your user, without root:

- `~/.local/bin/vrct-linux` (the AppImage)
- an application menu entry "VRCT" with its icon

Start VRCT from the application menu, or run `vrct-linux`.

To update, pull and run the script again. To remove VRCT, run `sh scripts/install-linux.sh uninstall`.
Your settings and models are in `~/.local/share/vrct` (`$XDG_DATA_HOME/vrct`); an update or an
uninstall leaves them in place.

## What the build needs

- Rust (https://rustup.rs) and Node.js with npm
- On Debian or Ubuntu:

```sh
sudo apt install build-essential cmake pkg-config curl wget file libwebkit2gtk-4.1-dev libxdo-dev \
  libssl-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev
```

- To run the AppImage: FUSE 2 (`sudo apt install libfuse2t64` on Ubuntu 24.04)

The first build downloads the native libraries and takes several minutes; it fits in 5 GB of memory.
Tested on Ubuntu 24.04 (x86_64) only.

## Development

```sh
npm install
npm run dev-linux
```

## Limits

- Desktop only: no VR overlay.
- The AppImage is for your own use. Do not publish it: it contains `chatbox_yolox_tiny.onnx`, which a
  fork may not ship in its own release (see `docs/ocr_model_license.md`).
