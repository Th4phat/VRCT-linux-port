use tauri::{Manager, PhysicalPosition, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use std::fs::{create_dir_all, OpenOptions};
use std::io::{Error, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
mod offscreen;

// WebView2は同じプロセス内の全ウィンドウで起動引数が一致している必要があるため、
// tauri.conf.json の main ウィンドウと同じ値にする。Tauri既定の --disable-features に加えて、
// 隠れたウィンドウの描画停止を無効にする (VRパネルは画面外に置いて撮影するため)。
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding";

// VRオーバーレイに映す画面。バックエンド (vrct-overlay) がタイトルで見つけて撮影・入力する。
// VR UI が ON の間だけ作る (set_vr_panel_window)。OFF の間も動かしておくと、使わない人にも負荷がかかる
fn create_vr_panel_window<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<()> {
    // 開発用: VRCT_DESKTOP_VR_PANEL を付けて起動すると、VR 画面をデスクトップに出してマウスで触れる
    // (値はその縮小率。数でなければ 0.6: 全体が1枚の画面に入るように)
    let desktop = cfg!(debug_assertions).then(|| std::env::var("VRCT_DESKTOP_VR_PANEL").ok()).flatten()
        .map(|zoom| zoom.parse::<f64>().ok().filter(|z| *z > 0.0).unwrap_or(0.6));
    let zoom = desktop.unwrap_or(1.0);
    let window = WebviewWindowBuilder::new(manager, "vr_panel", WebviewUrl::App("vr.html".into()))
        .title("VRCT VR Panel")
        // 既定の並び (src-ui/views/vr/vr_layout.json の atlas)。ログの大きさを変えるとバックエンドが合わせて変える
        .inner_size(1690.0 * zoom, 1448.0 * zoom)
        .decorations(desktop.is_some())
        .resizable(desktop.is_some())
        .skip_taskbar(desktop.is_none())
        .focused(false)
        .visible(false)
        .additional_browser_args(BROWSER_ARGS)
        .build()?;
    // 画面外に置く。Windows ではビルダーの .position() が効かず既定の位置 (画面内) に出るため、
    // 作ってから動かし、動かした後で表示する (撮影のため、表示状態で画面外に置いておく)
    if desktop.is_some() {
        window.set_position(PhysicalPosition::new(0, 0))?;
    } else {
        keep_offscreen(&window)?;
    }
    ignore_text_scale(&window, window.scale_factor()?);
    if desktop.is_some() {
        window.set_zoom(zoom)?;
    }
    window.show()?;
    Ok(())
}

// デスクトップ全体の外に置き、モニターの構成が変わったら置き直す (offscreen.rs)。
// 窓の見張りは窓を持つスレッド (メインのイベントループ) でしか付けられない
#[cfg(windows)]
fn keep_offscreen<R: Runtime>(window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    // 読めなければ以前の固定の位置 (窓は出して VR 画面を映す)
    let x = offscreen::offscreen_x().unwrap_or_else(|error| {
        startup_log(&format!("Virtual desktop width could not be read: {error}"));
        -10000
    });
    window.set_position(PhysicalPosition::new(x, 0))?;
    let hwnd = window.hwnd()?.0 as isize;
    window.run_on_main_thread(move || {
        if let Err(error) = offscreen::keep(windows::Win32::Foundation::HWND(hwnd as *mut _)) {
            startup_log(&format!("VR panel could not be kept outside the desktop: {error}"));
        }
    })
}

#[cfg(not(windows))]
fn keep_offscreen<R: Runtime>(window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    window.set_position(PhysicalPosition::new(-10000, -10000))
}

// VR画面に Windows の「テキストのサイズ」(アクセシビリティ) を反映させない。
// WebView2 の描画倍率は既定で「モニターのDPI × テキストのサイズ」になり、VR画面では中身だけが大きく描かれる。
// バックエンド (vrct-overlay) はDPIの倍率で領域を切り出してVRに映すので、100% 以外だとずれて操作できなくなる。
// メイン画面は配置し直されて崩れないので、テキストのサイズをそのまま反映する。
// 自動の追従を止めるので、DPI が変わったら呼び直す (WindowEvent::ScaleFactorChanged)
fn ignore_text_scale<R: Runtime>(window: &tauri::WebviewWindow<R>, scale: f64) {
    #[cfg(windows)]
    {
        let label = window.label().to_string();
        let result = window.with_webview(move |webview| {
            use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller3;
            use windows_core::Interface;
            let applied = webview.controller().cast::<ICoreWebView2Controller3>().and_then(|controller| unsafe {
                controller.SetShouldDetectMonitorScaleChanges(false)?;
                controller.SetRasterizationScale(scale)
            });
            if let Err(error) = applied {
                startup_log(&format!("Text scale could not be ignored ({label}): {error}"));
            }
        });
        if let Err(error) = result {
            startup_log(&format!("Text scale could not be ignored ({}): {error}", window.label()));
        }
    }
    #[cfg(not(windows))]
    let _ = (window, scale);
}

#[cfg(windows)]
fn startup_log_path(executable_path: &Path) -> PathBuf {
    executable_path
        .parent()
        .unwrap_or(Path::new("."))
        .join("logs")
        .join("startup.log")
}

#[cfg(windows)]
fn startup_log_file() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|executable_path| startup_log_path(&executable_path))
}

// Not beside the executable: an AppImage is read-only
#[cfg(not(windows))]
fn startup_log_file() -> Option<PathBuf> {
    data_dir(|name| std::env::var_os(name)).map(|dir| dir.join("logs").join("startup.log"))
}

// The one writable root, the same rule as the backend's config::data_dir(): $VRCT_DATA_DIR if set
// and non-empty, else $XDG_DATA_HOME/vrct if absolute, else $HOME/.local/share/vrct
#[cfg(not(windows))]
fn data_dir(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    if let Some(dir) = var("VRCT_DATA_DIR").filter(|dir| !dir.is_empty()) {
        return Some(dir.into());
    }
    if let Some(dir) = var("XDG_DATA_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        return Some(dir.join("vrct"));
    }
    var("HOME").filter(|home| !home.is_empty()).map(|home| Path::new(&home).join(".local/share/vrct"))
}

fn startup_log(message: &str) {
    let Some(log_path) = startup_log_file() else {
        return;
    };
    let Some(log_directory) = log_path.parent() else {
        return;
    };
    if create_dir_all(log_directory).is_err() {
        return;
    }
    let Ok(mut log_file) = OpenOptions::new().create(true).append(true).open(log_path) else {
        return;
    };
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let _ = writeln!(log_file, "[{timestamp}] {message}");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    startup_log("VRCT startup began");
    let result = tauri::Builder::default()
        .setup(|app| {
            let main_window = app.get_webview_window("main").ok_or_else(|| {
                Error::other("main webview window was not created")
            })?;
            main_window.show()?;
            if let Err(error) = main_window.set_focus() {
                startup_log(&format!("Main window focus failed: {error}"));
            }
            startup_log("Main window is ready");

            #[cfg(debug_assertions)]
            { main_window.open_devtools(); }

            Ok(())
        })
        // 画面外の vr_panel ウィンドウが残ることがあるため「最後のウィンドウが閉じたら終了」に頼れない。
        // main が閉じたらアプリを終了する。
        .on_window_event(|window, event| match event {
            WindowEvent::Destroyed if window.label() == "main" => window.app_handle().exit(0),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } if window.label() == "vr_panel" => {
                if let Some(webview_window) = window.app_handle().get_webview_window(window.label()) {
                    ignore_text_scale(&webview_window, *scale_factor);
                }
            }
            _ => {}
        })
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![get_font_list, set_vr_panel_window, global_shortcuts_available])
        .run(tauri::generate_context!());
    match result {
        Ok(()) => startup_log("VRCT event loop ended"),
        Err(error) => {
            startup_log(&format!("VRCT startup failed: {error}"));
            panic!("error while running tauri application: {error}");
        }
    }
}


// The global-shortcut plugin grabs keys on the X11 root window. Without X11 its key thread ends and
// every registration still reports success; on Xwayland a grab only sees keys while an X11 window
// has focus. Either way nothing fires globally, so hotkeys are offered only on X11
#[tauri::command]
fn global_shortcuts_available() -> bool {
    cfg!(not(target_os = "linux")) || (std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some())
}

// VR UI の ON/OFF に合わせて、VR画面のウィンドウを作る・消す (メイン画面が設定に合わせて呼ぶ)。
// ウィンドウを作るので async にする (同期コマンドから作ると Windows で固まることがある)
//
// OFF→ON を素早く繰り返すと、destroy を頼んだ直後はラベルが残っていて、ON が「もうある」と見なされて
// 何もせず、そのあとウィンドウが消えて無い状態になる。呼び出しを1つずつにし (VR_PANEL_LOCK)、
// destroy はウィンドウが消えるのを待ってから戻る。
static VR_PANEL_LOCK: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

#[tauri::command]
async fn set_vr_panel_window(app: tauri::AppHandle, open: bool) -> Result<(), String> {
    let _guard = VR_PANEL_LOCK.lock().await;
    match (open, app.get_webview_window("vr_panel")) {
        // The VR panel is captured by the Windows-only overlay backend
        (true, None) if cfg!(not(windows)) => Err("the VR panel is only available on Windows".into()),
        (true, None) => create_vr_panel_window(&app).map_err(|error| {
            startup_log(&format!("VR panel window creation failed: {error}"));
            error.to_string()
        }),
        (false, Some(window)) => {
            window.destroy().map_err(|error| error.to_string())?;
            // 消えるのを待つ (最大2秒)。待たずに戻ると、次の ON がまだ残っているウィンドウを見てしまう
            for _ in 0..40 {
                if app.get_webview_window("vr_panel").is_none() {
                    break;
                }
                tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(50)))
                    .await
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}


use font_kit::{source::SystemSource};
#[cfg(windows)]
use std::collections::HashSet;

// fontconfig gives the same families without loading every face (measured here: 716 faces,
// 277 families, 7-10 ms instead of 0.46-0.96 s)
#[cfg(not(windows))]
#[tauri::command]
async fn get_font_list() -> Vec<String> {
    SystemSource::new().all_families().unwrap_or_default()
}

#[cfg(windows)]
#[tauri::command]
async fn get_font_list() -> Vec<String> {
    let source = SystemSource::new();
    let mut font_families = HashSet::new();

    if let Ok(fonts) = source.all_fonts() {
        for font in fonts {
            if let Ok(info) = font.load() {
                font_families.insert(info.family_name().to_string());
            }
        }
    }

    font_families.into_iter().collect()
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::startup_log_path;
    use std::path::Path;

    #[cfg(windows)]
    #[test]
    fn startup_log_is_stored_next_to_the_application() {
        assert_eq!(
            startup_log_path(Path::new(r"C:\VRCT\VRCT.exe")),
            Path::new(r"C:\VRCT\logs\startup.log")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn data_dir_follows_the_override_then_xdg_then_home() {
        fn dir(env: &[(&str, &str)]) -> Option<std::path::PathBuf> {
            super::data_dir(|name| env.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).into()))
        }
        assert_eq!(dir(&[("VRCT_DATA_DIR", "rel/data"), ("XDG_DATA_HOME", "/x"), ("HOME", "/h")]).unwrap(), Path::new("rel/data"));
        assert_eq!(dir(&[("VRCT_DATA_DIR", ""), ("XDG_DATA_HOME", "/x"), ("HOME", "/h")]).unwrap(), Path::new("/x/vrct"));
        assert_eq!(dir(&[("XDG_DATA_HOME", "relative"), ("HOME", "/h")]).unwrap(), Path::new("/h/.local/share/vrct"));
        assert_eq!(dir(&[]), None);
    }
}
