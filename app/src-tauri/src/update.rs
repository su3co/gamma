//! Updates: signed feeds per channel (Tauri updater, ed25519 signatures
//! checked against the public key compiled into the app), a kept copy of the
//! previous version, probation for a newly installed version, and rollback.
//!
//! A new version starts on probation. The window reports a healthy start
//! (hub reachable, interface loaded) a few seconds after launch; if two
//! launches in a row do not, the third launch restores the kept version
//! before it opens anything. A person can also go back from Settings.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tauri_plugin_updater::UpdaterExt;

/// The update feeds of gamma's releases: one file per channel, kept with the
/// releases on GitHub.
const RELEASE_FEED: &str =
    "https://github.com/su3co/gamma/releases/download/updates/{channel}.json";

/// The address of a channel's update feed. `GAMMA_UPDATE_BASE` (at build time,
/// or at run time for test feeds) replaces the releases' feed: an address with
/// `{channel}` in it, or a folder served as `<base>/<channel>/latest.json`.
pub fn feed_url(channel: &str) -> String {
    let base = std::env::var("GAMMA_UPDATE_BASE")
        .ok()
        .or_else(|| option_env!("GAMMA_UPDATE_BASE").map(|s| s.to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| RELEASE_FEED.into());
    let ch = if channel == "beta" { "beta" } else { "stable" };
    if base.contains("{channel}") {
        base.replace("{channel}", ch)
    } else {
        format!("{}/{ch}/latest.json", base.trim_end_matches('/'))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InstallKind {
    MacApp,
    AppImage,
    Package,
    Windows,
    Dev,
}

impl InstallKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            InstallKind::MacApp => "app",
            InstallKind::AppImage => "appimage",
            InstallKind::Package => "package",
            InstallKind::Windows => "windows",
            InstallKind::Dev => "dev",
        }
    }
}

pub fn install_kind() -> InstallKind {
    let exe = std::env::current_exe().unwrap_or_default();
    if cfg!(target_os = "macos") {
        if bundle_path().is_some() {
            InstallKind::MacApp
        } else {
            InstallKind::Dev
        }
    } else if cfg!(target_os = "linux") {
        if std::env::var_os("APPIMAGE").is_some() {
            InstallKind::AppImage
        } else if exe.starts_with("/usr") || exe.starts_with("/opt") {
            InstallKind::Package
        } else {
            InstallKind::Dev
        }
    } else if cfg!(windows) {
        if windows_install_dir().is_some() {
            InstallKind::Windows
        } else {
            InstallKind::Dev
        }
    } else {
        InstallKind::Dev
    }
}

/// The `.app` folder this executable runs from (macOS).
fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension().map(|e| e == "app").unwrap_or(false)).then(|| app.to_path_buf())
}

/// The folder the Windows installer put gamma in (`%LOCALAPPDATA%\gamma`): the
/// folder of this program, when the installer's uninstaller is in it.
fn windows_install_dir() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("uninstall.exe").is_file().then_some(dir)
}

/// What is replaced by an update: the `.app` folder, the AppImage file, or the
/// folder of the Windows installation.
fn installed_path() -> Option<PathBuf> {
    match install_kind() {
        InstallKind::MacApp => bundle_path(),
        InstallKind::AppImage => std::env::var_os("APPIMAGE").map(PathBuf::from),
        InstallKind::Windows => windows_install_dir(),
        _ => None,
    }
}

fn state_dir() -> PathBuf {
    std::env::var_os("GAMMA_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::data_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("gamma")
        })
        .join("updates")
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct UpdateState {
    /// A newly installed version that has not yet reported a healthy start.
    pub probation: bool,
    pub failed_starts: u32,
    pub previous_version: Option<String>,
    pub installed_version: Option<String>,
    pub backup: Option<PathBuf>,
}

fn state_path() -> PathBuf {
    state_dir().join("state.json")
}

pub fn load_state() -> UpdateState {
    std::fs::read_to_string(state_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_state(s: &UpdateState) -> Result<()> {
    std::fs::create_dir_all(state_dir())?;
    let p = state_path();
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    std::fs::rename(tmp, p)?;
    Ok(())
}

pub fn rollback_version() -> Option<String> {
    let s = load_state();
    s.backup
        .as_ref()
        .filter(|b| b.exists())
        .and(s.previous_version)
}

/// Copy a folder or file, keeping symlinks and signatures (ditto on macOS).
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        if to.is_dir() {
            std::fs::remove_dir_all(to)?
        } else {
            std::fs::remove_file(to)?
        }
    }
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    if from.is_dir() {
        #[cfg(target_os = "macos")]
        {
            let st = std::process::Command::new("ditto")
                .arg(from)
                .arg(to)
                .status()?;
            anyhow::ensure!(st.success(), "ditto failed");
            return Ok(());
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut files = Vec::new();
            list_files(from, Path::new(""), &mut files)?;
            for rel in files {
                let dst = to.join(&rel);
                if let Some(p) = dst.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::copy(from.join(&rel), dst)?;
            }
            return Ok(());
        }
    }
    std::fs::copy(from, to)?;
    Ok(())
}

/// The files of a folder (the Windows installation: plain files and folders),
/// as paths relative to `dir`, without the hub's address file (on Windows the
/// hub keeps it in gamma's folder, and an old one must not come back with a
/// restored version) and without files an earlier restore moved aside.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn list_files(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let hub_file = gamma_hub::discovery::hub_file();
    for e in std::fs::read_dir(dir.join(rel))? {
        let e = e?;
        let r = rel.join(e.file_name());
        if e.file_type()?.is_dir() {
            list_files(dir, &r, out)?;
        } else if Some(e.file_name().as_os_str()) != hub_file.file_name()
            && !e.file_name().to_string_lossy().ends_with(".replaced")
        {
            out.push(r);
        }
    }
    Ok(())
}

/// Keep the running version before an update replaces it.
fn backup_current(version: &str) -> Result<PathBuf> {
    let src = installed_path().context("this installation does not update itself")?;
    let name = src.file_name().context("no file name")?.to_owned();
    let dst = state_dir().join("previous").join(name);
    copy_tree(&src, &dst)?;
    let mut s = load_state();
    s.previous_version = Some(version.to_string());
    s.backup = Some(dst.clone());
    save_state(&s)?;
    Ok(dst)
}

/// Put the kept version back in place.
fn restore() -> Result<String> {
    let s = load_state();
    let backup = s
        .backup
        .clone()
        .filter(|b| b.exists())
        .context("no earlier version is kept")?;
    let target = installed_path().context("this installation does not update itself")?;
    #[cfg(windows)]
    windows::put_back(&backup, &target)?;
    #[cfg(not(windows))]
    {
        let aside = target.with_extension("replaced");
        let _ = std::fs::remove_dir_all(&aside);
        let _ = std::fs::remove_file(&aside);
        std::fs::rename(&target, &aside).context("moving the current version aside")?;
        if let Err(e) = copy_tree(&backup, &target) {
            let _ = std::fs::rename(&aside, &target);
            return Err(e).context("restoring the earlier version");
        }
        let _ = if aside.is_dir() {
            std::fs::remove_dir_all(&aside)
        } else {
            std::fs::remove_file(&aside)
        };
    }
    let v = s.previous_version.clone().unwrap_or_default();
    #[cfg(windows)]
    windows::set_listed_version(&v);
    save_state(&UpdateState {
        probation: false,
        failed_starts: 0,
        previous_version: None,
        installed_version: Some(v.clone()),
        backup: None,
    })?;
    // the kept copy is the installed version now
    let _ = if backup.is_dir() {
        std::fs::remove_dir_all(&backup)
    } else {
        std::fs::remove_file(&backup)
    };
    Ok(v)
}

fn relaunch() -> ! {
    if let Some(p) = installed_path() {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg("-n").arg(&p).spawn();
        #[cfg(windows)]
        let _ = std::process::Command::new(p.join(concat!(env!("CARGO_BIN_NAME"), ".exe"))).spawn();
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = std::process::Command::new(&p).spawn();
    }
    std::process::exit(0)
}

/// Called first thing at start-up. A windowless command (`headless`) that
/// triggers the rollback restores the kept version and exits without
/// relaunching the app.
pub fn on_start(headless: bool) {
    #[cfg(windows)]
    windows::remove_moved_aside();
    let mut s = load_state();
    if !s.probation {
        return;
    }
    s.failed_starts += 1;
    if s.failed_starts >= 3 {
        eprintln!(
            "gamma: this version did not start properly twice; going back to {}",
            s.previous_version.clone().unwrap_or_default()
        );
        if restore().is_ok() {
            if headless {
                std::process::exit(0);
            }
            relaunch();
        }
        s.probation = false;
    }
    let _ = save_state(&s);
}

/// The running version started properly. A version installed in the
/// background while an older one runs stays on probation until it runs itself.
pub fn mark_healthy(running: &str) -> Result<()> {
    let mut s = load_state();
    if s.installed_version.as_deref().is_some_and(|v| v != running) {
        return Ok(());
    }
    if s.probation || s.failed_starts > 0 {
        s.probation = false;
        s.failed_starts = 0;
        save_state(&s)?;
    }
    Ok(())
}

async fn updater(app: &tauri::AppHandle, channel: &str) -> Result<tauri_plugin_updater::Updater> {
    // https only, except in test builds made for a feed on this machine
    // (scripts/package.sh sets dangerousInsecureTransportProtocol for those)
    let url: tauri::Url = feed_url(channel).parse()?;
    Ok(app.updater_builder().endpoints(vec![url])?.build()?)
}

#[tauri::command]
pub async fn update_check(app: tauri::AppHandle, channel: String) -> Result<Value, String> {
    if matches!(install_kind(), InstallKind::Package) {
        return Ok(json!({"available": false, "managed_by": "package manager"}));
    }
    let up = updater(&app, &channel)
        .await
        .map_err(|e| format!("{e:#}"))?;
    match up.check().await.map_err(|e| e.to_string())? {
        Some(u) => Ok(
            json!({"available": true, "version": u.version, "notes": u.body, "date": u.date.map(|d| d.to_string()), "feed": feed_url(&channel)}),
        ),
        None => Ok(json!({"available": false, "feed": feed_url(&channel)})),
    }
}

/// Download an update and check its ed25519 signature, keep the running
/// version, put the new one on probation, and install it. On Windows the
/// installer then runs on its own and this process ends inside `install`
/// (after `before_install`); with `restart` the installer starts the app again.
async fn install(
    app: &tauri::AppHandle,
    u: tauri_plugin_updater::Update,
    restart: bool,
    before_install: impl FnOnce(),
) -> Result<(), String> {
    let bytes = u
        .download(|_, _| {}, || {})
        .await
        .map_err(|e| format!("update failed, nothing was replaced: {e}"))?;
    let current = app.package_info().version.to_string();
    backup_current(&current)
        .map_err(|e| format!("keeping the current version failed, update not installed: {e:#}"))?;
    let mut s = load_state();
    let before = (s.probation, s.failed_starts, s.installed_version.clone());
    s.probation = true;
    s.failed_starts = 0;
    s.installed_version = Some(u.version.clone());
    save_state(&s).map_err(|e| e.to_string())?;
    let u = u.restart_after_install(restart);
    before_install();
    if let Err(e) = u.install(&bytes) {
        (s.probation, s.failed_starts, s.installed_version) = before;
        let _ = save_state(&s);
        return Err(format!("update failed, nothing was replaced: {e}"));
    }
    Ok(())
}

#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, channel: String) -> Result<(), String> {
    let up = updater(&app, &channel)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let u = up
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("no update available")?;
    install(&app, u, true, || {}).await?;
    app.restart();
}

/// An automatic update, for a person who allowed them: on macOS and Linux the
/// new version is installed in place and starts the next time gamma opens
/// (`installed`); on Windows the installer has to end gamma, so this only
/// reports the update (`available`) and the window installs it when it opens.
#[tauri::command]
pub async fn update_auto(app: tauri::AppHandle, channel: String) -> Result<Value, String> {
    if matches!(install_kind(), InstallKind::Package | InstallKind::Dev) {
        return Ok(json!({"available": false}));
    }
    let up = updater(&app, &channel)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let Some(u) = up.check().await.map_err(|e| e.to_string())? else {
        return Ok(json!({"available": false}));
    };
    let version = u.version.clone();
    if cfg!(windows) {
        return Ok(json!({"available": true, "version": version}));
    }
    install(&app, u, false, || {}).await?;
    Ok(json!({"available": true, "installed": true, "version": version}))
}

#[tauri::command]
pub async fn update_rollback() -> Result<(), String> {
    restore().map_err(|e| format!("{e:#}"))?;
    relaunch();
}

/// Commands that run without a window:
/// `--version-info`, `--check-update [channel]`, `--self-update [channel]`,
/// `--auto-update` (only if allowed in the settings), `--rollback`.
#[derive(Clone, Debug)]
pub enum Headless {
    Info,
    Check(String),
    Update(String),
    /// `--auto-update`: update only if the person allowed automatic installs
    /// (for a timer on a machine where gamma runs as a service).
    Auto,
    Rollback,
}

pub fn headless_command(args: &[String]) -> Option<Headless> {
    let ch = |i: usize| {
        args.get(i)
            .filter(|a| !a.starts_with("--"))
            .cloned()
            .unwrap_or_else(|| "stable".into())
    };
    for (i, a) in args.iter().enumerate() {
        match a.as_str() {
            "--version-info" => return Some(Headless::Info),
            "--check-update" => return Some(Headless::Check(ch(i + 1))),
            "--self-update" => return Some(Headless::Update(ch(i + 1))),
            "--auto-update" => return Some(Headless::Auto),
            "--rollback" => return Some(Headless::Rollback),
            _ => {}
        }
    }
    None
}

fn info_json(app: &tauri::AppHandle) -> Value {
    let s = load_state();
    json!({"version": app.package_info().version.to_string(), "install_kind": install_kind().as_str(), "probation": s.probation, "failed_starts": s.failed_starts, "rollback_version": rollback_version()})
}

pub async fn run_headless(app: tauri::AppHandle, cmd: Headless) -> i32 {
    let r: Result<Value, String> = match cmd {
        Headless::Info => Ok(info_json(&app)),
        Headless::Check(ch) => update_check(app.clone(), ch).await,
        Headless::Auto => {
            let cfg = gamma_hub::config::UserConfig::load().updates;
            if !(cfg.check && cfg.install) {
                Ok(
                    json!({"updated": false, "reason": "automatic installs are off in gamma's settings"}),
                )
            } else {
                run_headless_update(app.clone(), cfg.channel).await
            }
        }
        Headless::Update(ch) => run_headless_update(app.clone(), ch).await,
        Headless::Rollback => restore()
            .map(|v| json!({"restored": v}))
            .map_err(|e| format!("{e:#}")),
    };
    match r {
        Ok(v) => {
            println!("{v}");
            0
        }
        Err(e) => {
            println!("{}", json!({"error": e}));
            1
        }
    }
}

async fn run_headless_update(app: tauri::AppHandle, ch: String) -> Result<Value, String> {
    let up = updater(&app, &ch).await.map_err(|e| format!("{e:#}"))?;
    let Some(u) = up.check().await.map_err(|e| e.to_string())? else {
        return Ok(json!({"updated": false, "reason": "no update available"}));
    };
    let current = app.package_info().version.to_string();
    let done = json!({"updated": true, "from": current, "to": u.version});
    // on Windows the installer finishes after this process has ended, without
    // starting the app: report before handing over to it
    let report = done.clone();
    install(&app, u, false, move || {
        if cfg!(windows) {
            println!("{report}");
        }
    })
    .await?;
    Ok(done)
}

/// Windows: a running program's files can be neither replaced nor deleted,
/// but they can be renamed.
#[cfg(windows)]
mod windows {
    use super::*;

    fn aside(p: &Path) -> PathBuf {
        let mut n = p.file_name().unwrap_or_default().to_os_string();
        n.push(".replaced");
        p.with_file_name(n)
    }

    /// Put the kept version's files in the installation folder: each file it
    /// replaces is moved aside (`<name>.replaced`, removed now or at a later
    /// start when it is no longer running), and if a step fails the files moved
    /// aside go back.
    pub fn put_back(backup: &Path, target: &Path) -> Result<()> {
        let mut files = Vec::new();
        list_files(backup, Path::new(""), &mut files)?;
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let undo = |moved: &[(PathBuf, PathBuf)]| {
            for (t, a) in moved.iter().rev() {
                let _ = std::fs::remove_file(t);
                let _ = std::fs::rename(a, t);
            }
        };
        for rel in &files {
            let t = target.join(rel);
            if t.exists() {
                let a = aside(&t);
                let _ = std::fs::remove_file(&a);
                if let Err(e) = std::fs::rename(&t, &a) {
                    undo(&moved);
                    return Err(e).with_context(|| format!("moving {} aside", t.display()));
                }
                moved.push((t, a));
            }
        }
        for rel in &files {
            let t = target.join(rel);
            let copied = t
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::copy(backup.join(rel), &t));
            if let Err(e) = copied {
                undo(&moved);
                return Err(e).context("restoring the earlier version");
            }
        }
        for (_, a) in moved {
            let _ = std::fs::remove_file(a);
        }
        Ok(())
    }

    /// Remove the files an earlier restore moved aside (those still running stay).
    pub fn remove_moved_aside() {
        fn walk(d: &Path) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p);
                } else if e.file_name().to_string_lossy().ends_with(".replaced") {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        if let Some(d) = windows_install_dir() {
            walk(&d);
        }
    }

    /// The version Windows lists under Settings > Apps, which the installer
    /// wrote, follows a restore.
    pub fn set_listed_version(v: &str) {
        const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\gamma";
        let reg = |args: &[&str]| {
            gamma_core::process::command("reg")
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        if !v.is_empty() && reg(&["query", KEY, "/v", "DisplayVersion"]) {
            reg(&["add", KEY, "/v", "DisplayVersion", "/d", v, "/f"]);
        }
    }
}
