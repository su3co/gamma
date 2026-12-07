// gamma's desktop shell: starts (or finds) the hub, opens the window, and
// runs updates with channels, signature checks and rollback.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod update;

use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;

struct Shell {
    hub: Mutex<Option<gamma_hub::HubInfo>>,
    /// Project files (.gm) the system asked gamma to open, not yet imported.
    opened: Mutex<Vec<PathBuf>>,
}

/// The project files among a launch's arguments (Windows and Linux open a file
/// by starting the app with its path).
fn project_files(args: &[String]) -> Vec<PathBuf> {
    args.iter()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(gamma_hub::archive::EXT))
                && p.is_file()
        })
        .collect()
}

/// The project files to import, once: the window asks at start and when told
/// that more arrived.
#[tauri::command]
fn opened_files(state: tauri::State<Shell>) -> Vec<PathBuf> {
    std::mem::take(&mut *state.opened.lock().unwrap())
}

/// The `gamma` program bundled next to this executable (Tauri's externalBin),
/// or on PATH in development.
fn gamma_program() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let name = if cfg!(windows) { "gamma.exe" } else { "gamma" };
    if let Some(dir) = exe.parent() {
        let p = dir.join(name);
        if p.is_file() {
            return p;
        }
    }
    if let Ok(p) = std::env::var("GAMMA_PROGRAM") {
        return PathBuf::from(p);
    }
    PathBuf::from(name)
}

#[tauri::command]
fn hub_address(state: tauri::State<Shell>) -> Result<Value, String> {
    let mut g = state.hub.lock().unwrap();
    if let Some(h) = g.as_ref()
        && gamma_hub::discovery::alive(h)
    {
        return Ok(json!({"url": h.url(), "token": h.token}));
    }
    // a hub of another version (the one before an update or a rollback, still running) gives way
    // to this version's own when it runs nothing: no job and no agent turn
    if g.is_none()
        && let Some(i) = gamma_hub::read_hub_info()
        && i.version != gamma_core::VERSION
        && !i.service
        && gamma_hub::discovery::status(&i).is_some_and(|s| {
            s["jobs_active"].as_u64() == Some(0) && s["agent_sessions"].as_u64() == Some(0)
        })
    {
        let _ = gamma_hub::discovery::stop(&i);
    }
    let h =
        gamma_hub::discovery::connect_or_spawn_with(&gamma_program(), &["--idle-exit-min", "30"])
            .map_err(|e| format!("{e:#}"))?;
    let v = json!({"url": h.url(), "token": h.token});
    *g = Some(h);
    Ok(v)
}

#[tauri::command]
fn app_info(app: tauri::AppHandle) -> Value {
    json!({
        "version": app.package_info().version.to_string(),
        "install_kind": update::install_kind().as_str(),
        "rollback_version": update::rollback_version(),
        "gamma": gamma_program(),
    })
}

#[tauri::command]
fn mark_healthy(app: tauri::AppHandle) -> Result<(), String> {
    update::mark_healthy(&app.package_info().version.to_string()).map_err(|e| format!("{e:#}"))
}

/// The window opens at its configured size where the screen has room for it,
/// and on a smaller screen (1366 x 768, 1280 x 800) at most of the screen's
/// free area, centred: it opened partly off such a screen.
fn fit_to_screen(w: &tauri::WebviewWindow) {
    let monitor = match w.current_monitor() {
        Ok(Some(m)) => m,
        _ => match w.primary_monitor() {
            Ok(Some(m)) => m,
            _ => return,
        },
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let (aw, ah) = (
        area.size.width as f64 / scale,
        area.size.height as f64 / scale,
    );
    let Ok(size) = w.outer_size() else { return };
    let (ww, wh) = (size.width as f64 / scale, size.height as f64 / scale);
    if ww > aw || wh > ah {
        let _ = w.set_size(tauri::LogicalSize::new(
            ww.min(0.95 * aw),
            wh.min(0.95 * ah),
        ));
        let _ = w.center();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let headless = update::headless_command(&args);
    // an update that failed to start twice is rolled back before anything else
    update::on_start(headless.is_some());
    let windowed = headless.is_none();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(Shell {
            hub: Mutex::new(None),
            opened: Mutex::new(project_files(&args)),
        })
        .invoke_handler(tauri::generate_handler![
            hub_address,
            app_info,
            mark_healthy,
            opened_files,
            update::update_check,
            update::update_install,
            update::update_auto,
            update::update_rollback
        ])
        .setup(move |app| {
            if windowed {
                let cfg = app
                    .config()
                    .app
                    .windows
                    .first()
                    .cloned()
                    .expect("window config");
                let window =
                    tauri::WebviewWindowBuilder::from_config(app.handle(), &cfg)?.build()?;
                fit_to_screen(&window);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting gamma");
    if let Some(cmd) = headless {
        // scriptable update commands (CI and tests): no window
        let code = tauri::async_runtime::block_on(update::run_headless(app.handle().clone(), cmd));
        std::process::exit(code);
    }
    app.run(|_app, _event| {
        // macOS hands the files to open to the running app
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = &_event {
            use tauri::{Emitter, Manager};
            let files: Vec<PathBuf> = urls
                .iter()
                .filter_map(|u| u.to_file_path().ok())
                .filter(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case(gamma_hub::archive::EXT))
                })
                .collect();
            if !files.is_empty() {
                _app.state::<Shell>().opened.lock().unwrap().extend(files);
                let _ = _app.emit("gamma-opened", ());
            }
        }
    });
}
