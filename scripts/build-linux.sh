#!/bin/sh
# Linux build entry point (Windows uses bat\*.bat and the npm scripts without "-linux").
#
#   scripts/build-linux.sh sidecar    the backend with its _internal into src-tauri/bin (what tauri dev runs)
#   scripts/build-linux.sh appimage   the above, then the UI and the AppImage
#                                     (src-tauri/target/release/bundle/appimage/VRCT_<version>_amd64.AppImage)
#
# The AppImage layout comes from src-tauri/tauri.linux.conf.json: the sidecar is /usr/bin/VRCT-sidecar
# and _internal is copied beside it as /usr/bin/_internal (not as a Tauri resource, which Linux puts
# in /usr/lib/VRCT). Writable data goes to $VRCT_DATA_DIR, else $XDG_DATA_HOME/vrct, else
# ~/.local/share/vrct.
set -eu

triple=x86_64-unknown-linux-gnu
root=$(cd "$(dirname "$0")/.." && pwd)

sidecar() {
    cd "$root/native"
    cargo xtask fetch-native
    cargo build --release -p vrct-backend --bin VRCT-sidecar
    cargo xtask stage-sidecar --release --out ../src-tauri/bin --exe-name "VRCT-sidecar-$triple"
    # tauri dev runs target/debug/VRCT-sidecar; on Linux _internal is no Tauri resource, so point it here
    mkdir -p "$root/src-tauri/target/debug"
    ln -sfn ../../bin/_internal "$root/src-tauri/target/debug/_internal"
}

case "${1:-}" in
sidecar)
    sidecar
    ;;
appimage)
    sidecar
    cd "$root"
    npm run vite-build
    npm run tauri build
    # linuxdeploy (inside tauri build) points every ELF in usr/bin at usr/lib: it turns the sidecar's
    # DT_RPATH $ORIGIN/_internal:$ORIGIN into RUNPATH $ORIGIN/../lib and copies the _internal
    # libraries it links into usr/lib. Put the staged sidecar back, drop the copies, and pack the
    # AppDir again with the appimage plugin tauri build downloaded (it only runs appimagetool)
    bundle="$root/src-tauri/target/release/bundle/appimage"
    appdir=$(echo "$bundle"/*.AppDir)
    appimage=$(echo "$bundle"/*.AppImage)
    cp "$root/src-tauri/bin/VRCT-sidecar-$triple" "$appdir/usr/bin/VRCT-sidecar"
    for lib in "$root"/src-tauri/bin/_internal/*.so*; do
        rm -f "$appdir/usr/lib/${lib##*/}"
    done
    rm "$appimage"
    LDAI_OUTPUT="$appimage" ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 \
        "$bundle/tools/linuxdeploy-plugin-appimage.AppImage" --appdir="$appdir"
    ls -l "$appimage"
    ;;
*)
    echo "usage: $0 sidecar | appimage" >&2
    exit 2
    ;;
esac
