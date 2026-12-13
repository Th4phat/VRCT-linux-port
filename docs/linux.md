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

- Rust (https://rustup.rs). Neither Node.js nor WebKit: the window is the iced UI in `native/vrct-ui`.
- On Debian or Ubuntu:

```sh
sudo apt install build-essential cmake pkg-config curl libssl-dev libasound2-dev
```

- To run the AppImage: FUSE (`fusermount3` or `fusermount`; `sudo apt install fuse3`). libfuse2 is
  not needed.

The first build downloads the native libraries and takes several minutes; it fits in 5 GB of memory.
It also downloads `appimagetool` 1.9.1 (unless `$APPIMAGETOOL` or an `appimagetool` on `PATH` is
there) and the AppImage runtime (type2-runtime 20251108) from the AppImage project's GitHub
releases into `native/vrct-ui/target/appimage/tools`, and checks both against the SHA-256 in
`scripts/build-linux.sh`. Tested on Ubuntu 24.04 (x86_64) only.

`scripts/build-linux.sh` has three steps: `sidecar` (the backend and its `_internal` into
`src-tauri/bin`), `ui` (the UI, then the AppImage around it and the staged backend, in
`native/vrct-ui/target/appimage/VRCT-x86_64.AppImage`) and `appimage` (both).

## Development

```sh
sh scripts/build-linux.sh sidecar    # once, and after backend changes
cd native/vrct-ui
VRCT_SIDECAR=../../src-tauri/bin/VRCT-sidecar-x86_64-unknown-linux-gnu cargo run --bin VRCT
```

`npm run dev-linux` does the same. Without a backend build, a stand-in backend for UI work (no audio,
no models) runs with `cargo build --example mock_sidecar` and
`VRCT_SIDECAR=target/debug/examples/mock_sidecar VRCT_DATA_DIR=/tmp/vrct-ui-test cargo run --bin VRCT`.

## Limits

- Desktop only: no VR overlay.
- Global hotkeys (Settings, Hotkeys) work in an X11 session only, not under Wayland.
- The Supporters page loads its list with `curl` (or `wget`).
- The AppImage is for your own use. Do not publish it: it contains `chatbox_yolox_tiny.onnx`, which a
  fork may not ship in its own release (see `docs/ocr_model_license.md`).
