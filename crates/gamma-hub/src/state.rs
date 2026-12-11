//! The hub's state.

use crate::config::UserConfig;
use crate::jobs::Jobs;
use crate::projects::ProjectState;
use anyhow::{Result, bail};
use gamma_core::project::RemoteCfg;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct Inner {
    pub token: String,
    pub projects: Mutex<HashMap<String, Arc<ProjectState>>>,
    pub jobs: Arc<Jobs>,
    pub films: Arc<crate::films::FilmJobs>,
    pub terminals: Arc<crate::terminal::Terminals>,
    pub pdks: Arc<crate::pdk::Pdks>,
    pub config: Mutex<UserConfig>,
    /// The `gamma` program used to start workers (this program by default).
    pub worker: PathBuf,
    /// Folder of the built interface served to browsers, if any.
    pub ui_dir: Option<PathBuf>,
    pub examples_dir: Option<PathBuf>,
    pub started: std::time::Instant,
    pub agents: crate::agent::Agents,
    pub devices: Vec<gamma_sim::devices::DeviceInfo>,
    pub throughput: Mutex<HashMap<String, f64>>,
    /// Event streams open now (a window or browser tab showing a project):
    /// a hub that exits when idle is not idle while one is.
    pub clients: std::sync::atomic::AtomicUsize,
    /// Host names besides loopback the hub answers to: a reverse proxy in front
    /// of it serves it there (and adds the token after its own login).
    pub public_hosts: std::sync::RwLock<Vec<String>>,
    /// What an agent last asked the person's windows to show.
    pub show: Mutex<Show>,
    /// Seconds after `started` of the last request of an agent connected over
    /// HTTP (`/mcp`): a hub that exits when idle is not idle while one works.
    pub agent_seen: std::sync::atomic::AtomicU64,
}

/// A request to show a project, and a view of it, in the person's window.
pub struct Show {
    /// How many requests there have been (a window follows a new one).
    pub seq: u64,
    /// `project`, `root`, `name`, `view` and what the view shows.
    pub request: Value,
    pub at: std::time::Instant,
    /// When a window that shows no project last asked for it (the start page
    /// asks every two seconds): such a window follows the request by itself.
    pub asked: Option<std::time::Instant>,
    /// When the hub last opened a window itself: it takes a few seconds to
    /// come up, and a second request in that time opens no second one.
    pub opened: Option<std::time::Instant>,
}

#[derive(Clone)]
pub struct Hub(pub Arc<Inner>);

impl std::ops::Deref for Hub {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn throughput_path() -> PathBuf {
    crate::config::data_dir().join("throughput.json")
}

impl Hub {
    pub fn new(
        token: String,
        worker: PathBuf,
        ui_dir: Option<PathBuf>,
        examples_dir: Option<PathBuf>,
    ) -> Hub {
        let tp: HashMap<String, f64> = std::fs::read_to_string(throughput_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Hub(Arc::new(Inner {
            token,
            projects: Mutex::new(HashMap::new()),
            jobs: Arc::new(Jobs::default()),
            films: Arc::new(crate::films::FilmJobs::default()),
            terminals: Arc::new(crate::terminal::Terminals::default()),
            pdks: Arc::new(crate::pdk::Pdks::default()),
            config: Mutex::new(UserConfig::load()),
            worker,
            ui_dir,
            examples_dir,
            started: std::time::Instant::now(),
            agents: crate::agent::Agents::default(),
            devices: gamma_sim::devices::local_devices(),
            throughput: Mutex::new(tp),
            clients: std::sync::atomic::AtomicUsize::new(0),
            public_hosts: std::sync::RwLock::new(Vec::new()),
            show: Mutex::new(Show {
                seq: 0,
                request: Value::Null,
                at: std::time::Instant::now(),
                asked: None,
                opened: None,
            }),
            agent_seen: std::sync::atomic::AtomicU64::new(0),
        }))
    }

    pub fn open(&self, root: &Path) -> Result<Arc<ProjectState>> {
        let root = dunce::canonicalize(root)
            .map_err(|e| anyhow::anyhow!("cannot open {}: {e}", root.display()))?;
        let id = crate::projects::project_id(&root);
        if let Some(p) = self.projects.lock().unwrap().get(&id) {
            return Ok(p.clone());
        }
        let ps = ProjectState::open(&root)?;
        crate::watch::start(self.clone(), ps.clone())?;
        self.projects.lock().unwrap().insert(id.clone(), ps.clone());
        ps.log.push("hub", "project.opened", json!({"root": root}));
        remember_recent(&root);
        Ok(ps)
    }

    /// An agent connected over HTTP made a request now.
    pub fn agent_seen_now(&self) {
        self.agent_seen.store(
            self.started.elapsed().as_secs().max(1),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Is a window open on the start page (it asks every two seconds what to show)?
    pub fn window_waiting(&self) -> bool {
        self.show
            .lock()
            .unwrap()
            .asked
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60))
    }

    /// Did an agent connected over HTTP make a request in the last `within`?
    pub fn agent_recent(&self, within: std::time::Duration) -> bool {
        let at = self.agent_seen.load(std::sync::atomic::Ordering::Relaxed);
        at > 0 && self.started.elapsed().as_secs().saturating_sub(at) < within.as_secs()
    }

    pub fn project(&self, id: &str) -> Result<Arc<ProjectState>> {
        match self.projects.lock().unwrap().get(id) {
            Some(p) => Ok(p.clone()),
            None => bail!("no open project with id {id}; open it first"),
        }
    }

    /// Remotes from the user's config and the project manifest (project wins on name clashes).
    pub fn remotes(&self, ps: Option<&ProjectState>) -> Vec<RemoteCfg> {
        let mut v: Vec<RemoteCfg> = self.config.lock().unwrap().remotes.clone();
        if let Some(ps) = ps {
            for r in ps.snapshot().manifest.remotes {
                v.retain(|x| x.name != r.name);
                v.push(r);
            }
        }
        v
    }

    pub fn remote(&self, name: &str, ps: Option<&ProjectState>) -> Result<RemoteCfg> {
        let all = self.remotes(ps);
        match all.iter().find(|r| r.name == name) {
            Some(r) => Ok(r.clone()),
            None => bail!(
                "no remote host named '{name}'; known: {}",
                if all.is_empty() {
                    "none (add one with `gamma remote add`)".into()
                } else {
                    all.iter()
                        .map(|r| r.name.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ),
        }
    }

    /// Devices with the measured throughput where there is one.
    pub fn devices(&self) -> Vec<gamma_sim::devices::DeviceInfo> {
        let tp = self.throughput.lock().unwrap();
        self.devices
            .iter()
            .map(|d| {
                let mut d = d.clone();
                if let Some(t) = tp.get(&d.throughput_key()) {
                    d.throughput = *t;
                }
                d
            })
            .collect()
    }

    /// Record a measured throughput (cells/s) under a device's key (moving average).
    pub fn record_throughput(&self, device_name: &str, cells_per_s: f64) {
        if !(cells_per_s.is_finite() && cells_per_s > 0.0) {
            return;
        }
        let mut tp = self.throughput.lock().unwrap();
        let e = tp.entry(device_name.to_string()).or_insert(cells_per_s);
        *e = 0.5 * *e + 0.5 * cells_per_s;
        let _ = gamma_core::fsutil::atomic_write(
            &throughput_path(),
            serde_json::to_string_pretty(&*tp)
                .unwrap_or_default()
                .as_bytes(),
        );
    }

    pub fn info(&self) -> Value {
        json!({
            "version": gamma_core::VERSION,
            "lightsim": gamma_sim::LIGHTSIM_REV,
            "pid": std::process::id(),
            "uptime_s": self.started.elapsed().as_secs(),
            "projects": self.projects.lock().unwrap().values().map(|p| p.info()).collect::<Vec<_>>(),
            "devices": self.devices(),
            "precision": gamma_sim::devices::precision(),
            "cuda": cfg!(feature = "cuda"),
            "portable_gpu": cfg!(feature = "wgpu"),
            "jobs_active": self.jobs.active() + self.films.active(),
            "clients": self.clients.load(std::sync::atomic::Ordering::Relaxed),
            "agent_sessions": self.agents.sessions.lock().unwrap().len(),
            "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            "recent": recent(),
            "folder": {
                "path": self.config.lock().unwrap().projects_dir(),
                "projects": folder_projects(&self.config.lock().unwrap().projects_dir()),
            },
        })
    }
}

/// The projects in gamma's projects folder (its subfolders with a gamma.toml),
/// most recently changed first: name, description and folder.
pub fn folder_projects(dir: &Path) -> Vec<Value> {
    #[derive(serde::Deserialize)]
    struct OnlyMeta {
        project: gamma_core::project::ProjectMeta,
    }
    let stamp = |p: &Path| {
        [p.join("gamma.toml"), p.join(".git/index"), p.to_path_buf()]
            .iter()
            .filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .max()
    };
    let mut found: Vec<(Option<std::time::SystemTime>, Value)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(1000)
        .filter_map(|e| {
            let p = e.path();
            let text = std::fs::read_to_string(p.join("gamma.toml")).ok()?;
            let m: OnlyMeta = toml::from_str(&text).ok()?;
            Some((
                stamp(&p),
                json!({"path": p, "name": m.project.name, "description": m.project.description}),
            ))
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, v)| v).take(300).collect()
}

fn recent_path() -> PathBuf {
    crate::config::data_dir().join("recent.json")
}

pub fn recent() -> Vec<String> {
    std::fs::read_to_string(recent_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| Path::new(p).join("gamma.toml").is_file())
        .collect()
}

fn remember_recent(root: &Path) {
    let mut r = recent();
    let s = root.to_string_lossy().to_string();
    r.retain(|x| x != &s);
    r.insert(0, s);
    r.truncate(12);
    let _ = gamma_core::fsutil::atomic_write(
        &recent_path(),
        serde_json::to_string(&r).unwrap_or_default().as_bytes(),
    );
}
