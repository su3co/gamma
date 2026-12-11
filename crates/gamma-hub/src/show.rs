//! Showing something to the person: an agent asks for a project, and a view
//! of it, to be in front of them. A window that has the project open goes to
//! the view; a window on another project or on the start page goes to the
//! project; with no window at all the hub opens one (the desktop app, else
//! the default browser).

use crate::projects::ProjectState;
use crate::state::Hub;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The views a request can name, and the tab of the window that shows each.
pub const VIEWS: &[(&str, &str)] = &[
    ("layout", "layout"),
    ("3d", "3d"),
    ("setup", "setup"),
    ("live", "run"),
    ("run", "run"),
    ("field", "results"),
    ("spectrum", "results"),
    ("sparams", "results"),
    ("decay", "results"),
    ("time", "results"),
    ("results", "results"),
    ("circuit", "circuit"),
    ("study", "studies"),
    ("film", "films"),
    ("pdk", "pdks"),
    ("history", "history"),
    ("notes", "notes"),
];

/// The last request and its age, for a window that starts or shows no project.
pub fn current(hub: &Hub, window: bool) -> Value {
    let mut s = hub.show.lock().unwrap();
    if window {
        s.asked = Some(Instant::now());
    }
    json!({"seq": s.seq, "age_s": s.at.elapsed().as_secs_f64(), "request": s.request})
}

/// Put `ps` (and the view `request` names) in front of the person. Returns
/// what happened: `window` is `open` (a window shows it now), `started` (the
/// hub opened one) or `none`, then with the `reason` and either the `url` to
/// give the person (a hub served to other devices) or a `hint`.
pub fn show(hub: &Hub, ps: &ProjectState, actor: &str, mut request: Value) -> Value {
    let info = ps.info();
    if !request.is_object() {
        request = json!({});
    }
    for k in ["id", "root", "name"] {
        request[if k == "id" { "project" } else { k }] = info[k].clone();
    }
    if let Some(v) = request["view"].as_str() {
        request["tab"] = json!(VIEWS.iter().find(|(n, _)| *n == v).map(|(_, t)| *t));
    }
    let asked = {
        let mut s = hub.show.lock().unwrap();
        s.seq += 1;
        s.request = request.clone();
        s.at = Instant::now();
        request["seq"] = json!(s.seq);
        s.asked
    };
    // a window that has the project open
    if ps.log.watchers() > 0 {
        ps.log.ephemeral(actor, "view.show", request);
        return json!({"window": "open"});
    }
    // a window on another project: it changes to this one, and reads the view when it has
    let others: Vec<_> = hub
        .projects
        .lock()
        .unwrap()
        .values()
        .filter(|p| p.id != ps.id && p.log.watchers() > 0)
        .cloned()
        .collect();
    if let Some(other) = others.first() {
        other.log.ephemeral(actor, "window.project", request);
        return json!({"window": "open"});
    }
    // a window on the start page asks every two seconds
    if asked.is_some_and(|t| t.elapsed() < Duration::from_secs(6)) {
        return json!({"window": "open"});
    }
    let address = address(hub, &info);
    if let Some(public) = &address.public {
        return json!({"window": "none", "url": public,
            "reason": "this gamma is served to browsers: give the person this address"});
    }
    if std::env::var_os("GAMMA_NO_WINDOW").is_some() {
        return json!({"window": "none", "reason": "opening windows is turned off (GAMMA_NO_WINDOW)"});
    }
    if hub
        .show
        .lock()
        .unwrap()
        .opened
        .is_some_and(|t| t.elapsed() < Duration::from_secs(20))
    {
        return json!({"window": "started", "with": "a window (it is coming up)"});
    }
    match open_window(hub, address.local.as_deref()) {
        Ok(how) => {
            hub.show.lock().unwrap().opened = Some(Instant::now());
            json!({"window": "started", "with": how})
        }
        // (the address on this machine carries the hub's token: the person gets it from
        // `gamma open`, not through the agent)
        Err(e) => json!({"window": "none", "reason": format!("{e:#}"),
            "hint": "`gamma open` in the project folder prints the address for a browser on this computer"}),
    }
}

struct Address {
    /// Through the proxy that serves this hub to other devices.
    public: Option<String>,
    /// On this machine, with the token.
    local: Option<String>,
}

fn address(hub: &Hub, info: &Value) -> Address {
    let root = info["root"].as_str().unwrap_or("");
    let project = enc(root);
    let public = hub
        .public_hosts
        .read()
        .unwrap()
        .first()
        .map(|h| format!("https://{h}/?project={project}"));
    let local = hub.ui_dir.as_ref().and_then(|_| {
        let i = crate::read_hub_info().filter(|i| i.pid == std::process::id())?;
        Some(format!("{}/?token={}&project={project}", i.url(), i.token))
    });
    Address { public, local }
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// The desktop app installed with this `gamma` program, if there is one: it
/// sits next to it (in the application bundle, the install folder or `bin`).
pub fn desktop_app(worker: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "gamma-app.exe"
    } else {
        "gamma-app"
    };
    let real = dunce::canonicalize(worker).unwrap_or_else(|_| worker.to_path_buf());
    [worker, real.as_path()]
        .iter()
        .filter_map(|p| p.parent())
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Open a window on the hub: the desktop app (it finds the hub and follows the
/// request by itself), else the default browser at `url`.
fn open_window(hub: &Hub, url: Option<&str>) -> anyhow::Result<&'static str> {
    use std::process::{Command, Stdio};
    let quiet = |c: &mut Command| {
        c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    };
    if let Some(app) = desktop_app(&hub.worker) {
        // on macOS through the bundle, which brings a running app forward instead
        let bundle = app
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .filter(|_| cfg!(target_os = "macos"));
        let mut c = match bundle {
            Some(b) => {
                let mut c = Command::new("open");
                c.arg("-a").arg(b);
                c
            }
            None => Command::new(&app),
        };
        quiet(&mut c);
        gamma_core::process::spawn_detached(&mut c)?;
        return Ok("the desktop app");
    }
    let Some(url) = url else {
        anyhow::bail!(
            "no desktop app is installed next to gamma and this hub serves no interface to browsers"
        );
    };
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else if cfg!(windows) {
        let mut c = gamma_core::process::command("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            anyhow::bail!("this machine shows no desktop: open the address in a browser");
        }
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    quiet(&mut c);
    gamma_core::process::spawn_detached(&mut c)
        .map_err(|e| anyhow::anyhow!("could not open a browser: {e}"))?;
    Ok("the browser")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_view_has_a_tab_of_the_window() {
        let tabs = [
            "layout", "3d", "setup", "run", "results", "circuit", "studies", "films", "pdks",
            "history", "notes",
        ];
        for (view, tab) in VIEWS {
            assert!(tabs.contains(tab), "{view} -> {tab}");
        }
    }

    #[test]
    fn the_desktop_app_is_found_next_to_the_program() {
        let d = tempfile::tempdir().unwrap();
        let gamma = d.path().join("gamma");
        std::fs::write(&gamma, "").unwrap();
        assert_eq!(desktop_app(&gamma), None);
        let name = if cfg!(windows) {
            "gamma-app.exe"
        } else {
            "gamma-app"
        };
        std::fs::write(d.path().join(name), "").unwrap();
        assert!(desktop_app(&gamma).is_some());
    }
}
