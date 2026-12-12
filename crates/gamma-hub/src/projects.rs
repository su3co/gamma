//! An open project: its manifest, caches of the layout, stack and
//! simulations, the event log, builds, runs, selection and comments.

use crate::events::EventLog;
use anyhow::{Context, Result, bail};
use gamma_core::layout::Layout;
use gamma_core::project::Project;
use gamma_core::stack::Stack;
use gamma_sim::Simulation;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Default)]
pub struct Cache {
    pub layout: Option<Option<Arc<Layout>>>,
    pub stack: Option<Option<Arc<Stack>>>,
    pub sims: HashMap<(String, bool), Arc<Simulation>>,
    pub layout_error: Option<String>,
}

pub struct ProjectState {
    pub id: String,
    pub project: RwLock<Project>,
    pub log: EventLog,
    pub cache: Mutex<Cache>,
    pub selection: Mutex<Option<Value>>,
    pub build_lock: tokio::sync::Mutex<()>,
    pub autobuild: std::sync::atomic::AtomicBool,
    pub watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

pub fn project_id(root: &Path) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(root.to_string_lossy().as_bytes())[..6])
}

#[derive(Clone, Debug, Serialize)]
pub struct RunInfo {
    pub sim: String,
    pub id: String,
    pub run: Value,
    pub has_results: bool,
}

impl ProjectState {
    pub fn open(root: &Path) -> Result<Arc<ProjectState>> {
        let project = Project::open(root)?;
        let log = EventLog::open(project.local_dir().join("events.jsonl"))?;
        let trusted = crate::archive::untrusted(&project.root).is_none();
        Ok(Arc::new(ProjectState {
            id: project_id(&project.root),
            project: RwLock::new(project),
            log,
            cache: Mutex::new(Cache::default()),
            selection: Mutex::new(None),
            build_lock: tokio::sync::Mutex::new(()),
            // a project imported from a file runs its scripts when the person builds,
            // not by itself, until they turn automatic builds on
            autobuild: std::sync::atomic::AtomicBool::new(trusted),
            watcher: Mutex::new(None),
        }))
    }

    pub fn root(&self) -> PathBuf {
        self.project.read().unwrap().root.clone()
    }

    pub fn snapshot(&self) -> Project {
        self.project.read().unwrap().clone()
    }

    pub fn reload_manifest(&self) -> Result<()> {
        let root = self.root();
        let p = Project::open(&root)?;
        *self.project.write().unwrap() = p;
        self.invalidate_all();
        Ok(())
    }

    pub fn invalidate_all(&self) {
        *self.cache.lock().unwrap() = Cache::default();
    }

    pub fn invalidate_layout(&self) {
        let mut c = self.cache.lock().unwrap();
        c.layout = None;
        c.layout_error = None;
    }

    pub fn invalidate_stack(&self) {
        let mut cache = self.cache.lock().unwrap();
        cache.stack = None;
        cache.sims.clear();
    }

    pub fn invalidate_sims(&self) {
        self.cache.lock().unwrap().sims.clear();
    }

    pub fn layout(&self) -> Result<Option<Arc<Layout>>> {
        if let Some(l) = self.cache.lock().unwrap().layout.clone() {
            return Ok(l);
        }
        let p = self.snapshot();
        match Layout::of_project(&p) {
            Ok(l) => {
                let l = l.map(Arc::new);
                self.cache.lock().unwrap().layout = Some(l.clone());
                Ok(l)
            }
            Err(e) => {
                self.cache.lock().unwrap().layout_error = Some(format!("{e:#}"));
                Err(e)
            }
        }
    }

    pub fn stack(&self) -> Option<Arc<Stack>> {
        if let Some(s) = self.cache.lock().unwrap().stack.clone() {
            return s;
        }
        let p = self.snapshot();
        let path = p
            .manifest
            .layout
            .as_ref()
            .map(|l| p.path(&l.stack))
            .unwrap_or_else(|| p.root.join("stack.toml"));
        let s = Stack::load(&path).ok().map(Arc::new);
        self.cache.lock().unwrap().stack = Some(s.clone());
        s
    }

    pub fn sim(&self, name: &str, preview: bool) -> Result<Arc<Simulation>> {
        if let Some(s) = self
            .cache
            .lock()
            .unwrap()
            .sims
            .get(&(name.to_string(), preview))
        {
            return Ok(s.clone());
        }
        let text = self.sim_text(name, preview)?;
        let sim =
            Simulation::from_json(&text).with_context(|| format!("reading simulation {name}"))?;
        sim.validate()
            .with_context(|| format!("validating simulation {name}"))?;
        let sim = Arc::new(sim);
        self.cache
            .lock()
            .unwrap()
            .sims
            .insert((name.to_string(), preview), sim.clone());
        Ok(sim)
    }

    /// The spec for setup and execution, including fitted media from the stack.
    /// Keep unknown JSON keys for workers running a newer lightsim. A preview
    /// coarsened here also replaces the mesh and run time.
    pub fn sim_text(&self, name: &str, preview: bool) -> Result<String> {
        let p = self.snapshot();
        let cfg = p.sim(name)?;
        gamma_sim::solvers::require(if cfg.solver.is_empty() {
            "fdtd"
        } else {
            &cfg.solver
        })?;
        let path = p.path(&cfg.spec);
        if !path.is_file() {
            bail!(
                "simulation {name}: {} does not exist yet{}",
                cfg.spec,
                if cfg.generator.is_some() {
                    "; build it first"
                } else {
                    ""
                }
            );
        }
        let mut file = path.clone();
        let mut coarsen = false;
        if preview {
            let built = p.path(&preview_spec_rel(&cfg.spec));
            let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
            if built.is_file()
                && modified(&built)
                    >= modified(&path)
                        .and_then(|t| t.checked_sub(std::time::Duration::from_secs(600)))
            {
                file = built;
            } else {
                coarsen = true;
            }
        }
        let text = std::fs::read_to_string(&file)?;
        let stack = self.stack();
        let fitted = stack
            .as_ref()
            .is_some_and(|s| s.materials.iter().any(|m| m.dispersion.is_some()));
        if !fitted && !coarsen {
            return Ok(text);
        }
        let mut spec: Value = serde_json::from_str(&text)?;
        if let Some(stack) = stack {
            for material in &stack.materials {
                let Some(d) = &material.dispersion else {
                    continue;
                };
                let same = |n: &str| n.eq_ignore_ascii_case(&material.name);
                let used = spec["background"]
                    .as_str()
                    .filter(|n| same(n))
                    .or_else(|| {
                        spec["structures"]
                            .as_array()?
                            .iter()
                            .find_map(|s| s["medium"].as_str().filter(|n| same(n)))
                    })
                    .map(str::to_owned);
                if spec.get("media").is_none() {
                    spec["media"] = json!([]);
                }
                let media = spec["media"]
                    .as_array_mut()
                    .context("simulation media must be an array")?;
                let medium =
                    |name: &str| json!({"name":name, "eps":vec![d.eps_inf; 3], "poles":d.poles});
                if let Some(m) = media
                    .iter_mut()
                    .find(|m| m["name"].as_str().is_some_and(same))
                {
                    *m = medium(m["name"].as_str().unwrap());
                } else if let Some(n) = used {
                    media.push(medium(&n));
                }
            }
        }
        if coarsen {
            let sim = Simulation::from_json(&serde_json::to_string(&spec)?)?;
            if has_mode_profiles(&sim) {
                bail!(
                    "simulation {name} solves port modes on its grid, so its preview must be built by its script with a coarser mesh: add [simulation.preview] to gamma.toml and build (the script reads gamma_pic.mesh_scale())"
                );
            }
            let (mesh, time) = cfg
                .preview
                .as_ref()
                .map(|p| (p.mesh_scale, p.run_time_scale))
                .unwrap_or((2., 1.));
            let scaled = gamma_sim::setup::preview(&sim, mesh, time);
            spec["mesh"] = json!(scaled.mesh);
            spec["run_time"] = json!(scaled.run_time);
        }
        Ok(serde_json::to_string(&spec)?)
    }

    /// Run a generator script with the project's interpreter.
    pub async fn run_generator(&self, script: &str, actor: &str, what: &str) -> Result<Value> {
        self.run_generator_env(script, actor, what, &[]).await
    }

    pub async fn run_generator_env(
        &self,
        script: &str,
        actor: &str,
        what: &str,
        env: &[(String, String)],
    ) -> Result<Value> {
        let p = self.snapshot();
        let py = p.python();
        let t0 = std::time::Instant::now();
        self.log.push(
            actor,
            "build.started",
            json!({"target": what, "script": script}),
        );
        let mut cmd = tokio::process::Command::new(&py);
        gamma_core::process::quiet(cmd.as_std_mut());
        cmd.arg(script)
            .current_dir(&p.root)
            .env("GAMMA_PROJECT", &p.root)
            .env("PYTHONUNBUFFERED", "1")
            .kill_on_drop(true);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = tokio::time::timeout(std::time::Duration::from_secs(1800), cmd.output())
            .await
            .map_err(|_| anyhow::anyhow!("{script} did not finish within 30 minutes"))?
            .with_context(|| {
                format!(
                    "running {} {script} (set [python] interpreter in gamma.toml)",
                    py.display()
                )
            })?;
        let tail = |b: &[u8]| -> String {
            let s = String::from_utf8_lossy(b);
            let lines: Vec<&str> = s.lines().collect();
            lines[lines.len().saturating_sub(40)..].join("\n")
        };
        let res = json!({"target": what, "script": script, "ok": out.status.success(), "seconds": t0.elapsed().as_secs_f64(), "stdout": tail(&out.stdout), "stderr": tail(&out.stderr)});
        self.log.push(actor, "build.done", res.clone());
        if !out.status.success() {
            bail!(
                "{script} failed ({}):\n{}{}",
                out.status,
                tail(&out.stderr),
                missing_module(&String::from_utf8_lossy(&out.stderr), &py)
            );
        }
        Ok(res)
    }

    /// Build the layout, simulation specs and study files from their
    /// generators. `target`: `all`, `layout`, `sim:<name>` or `study:<name>`.
    pub async fn build(&self, target: &str, actor: &str) -> Result<Vec<Value>> {
        let _g = self.build_lock.lock().await;
        let p = self.snapshot();
        let mut out = vec![];
        if target == "all" || target == "layout" {
            if let Some(g) = p.manifest.layout.as_ref().and_then(|l| l.generator.clone()) {
                out.push(self.run_generator(&g, actor, "layout").await?);
                self.invalidate_layout();
                self.log.push("hub", "layout.changed", json!({}));
            }
        }
        for s in &p.manifest.simulations {
            if target == "all" || target == format!("sim:{}", s.name) {
                if let Some(g) = &s.generator {
                    out.push(
                        self.run_generator(g, actor, &format!("sim:{}", s.name))
                            .await?,
                    );
                    if let Some(pv) = &s.preview {
                        // the coarse variant, built by the script itself (mode profiles
                        // belong to the grid they were solved on)
                        let env = vec![
                            (
                                "GAMMA_PREVIEW_MESH_SCALE".to_string(),
                                pv.mesh_scale.to_string(),
                            ),
                            (
                                "GAMMA_PREVIEW_RUN_TIME_SCALE".to_string(),
                                pv.run_time_scale.to_string(),
                            ),
                            ("GAMMA_SPEC_OUT".to_string(), preview_spec_rel(&s.spec)),
                        ];
                        out.push(
                            self.run_generator_env(
                                g,
                                actor,
                                &format!("sim:{} (preview)", s.name),
                                &env,
                            )
                            .await?,
                        );
                    }
                }
            }
        }
        for s in &p.manifest.studies {
            if target == "all" || target == format!("study:{}", s.name) {
                if let Some(g) = &s.generator {
                    out.push(
                        self.run_generator(g, actor, &format!("study:{}", s.name))
                            .await?,
                    );
                }
            }
        }
        self.invalidate_sims();
        if target != "layout" {
            self.log
                .push("hub", "sim.changed", json!({"target": target}));
        }
        Ok(out)
    }

    pub fn runs(&self, sim: Option<&str>) -> Vec<RunInfo> {
        let p = self.snapshot();
        let mut out = vec![];
        let base = p.root.join("results");
        let Ok(sims) = std::fs::read_dir(&base) else {
            return out;
        };
        for s in sims.flatten() {
            let sname = s.file_name().to_string_lossy().to_string();
            if sim.map(|x| x != sname).unwrap_or(false) {
                continue;
            }
            let Ok(runs) = std::fs::read_dir(s.path()) else {
                continue;
            };
            for r in runs.flatten() {
                let rp = r.path();
                let Ok(t) = std::fs::read_to_string(rp.join("run.json")) else {
                    continue;
                };
                let run: Value = serde_json::from_str(&t).unwrap_or(json!({}));
                out.push(RunInfo {
                    sim: sname.clone(),
                    id: r.file_name().to_string_lossy().to_string(),
                    has_results: rp.join("results.json").is_file(),
                    run,
                });
            }
        }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        out
    }

    pub fn run_dir(&self, sim: &str, id: &str) -> Result<PathBuf> {
        if sim.contains("..") || id.contains("..") || id.contains('/') || sim.contains('/') {
            bail!("bad run reference");
        }
        let d = self.root().join("results").join(sim).join(id);
        if !d.is_dir() {
            bail!("no run {sim}/{id}");
        }
        Ok(d)
    }

    /// The spec a run used (its copy, else the project's current spec).
    pub fn run_spec(&self, sim: &str, id: &str) -> Result<Simulation> {
        let d = self.run_dir(sim, id)?;
        let copy = d.join("spec.json");
        if copy.is_file() {
            return gamma_sim::setup::load(&copy);
        }
        Ok((*self.sim(sim, false)?).clone())
    }

    pub fn comments_path(&self) -> PathBuf {
        self.root().join(".gamma").join("comments.jsonl")
    }

    pub fn comments(&self) -> Vec<Value> {
        gamma_core::fsutil::read_lines_repair(&self.comments_path())
            .unwrap_or_default()
            .iter()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    pub fn add_comment(
        &self,
        actor: &str,
        text: &str,
        object: Option<&str>,
        checkpoint: Option<u32>,
    ) -> Result<Value> {
        let c = json!({"time": crate::events::now(), "actor": actor, "text": text, "object": object, "checkpoint": checkpoint, "id": format!("c{}", rand::random::<u32>())});
        gamma_core::fsutil::append_line(&self.comments_path(), &c.to_string())?;
        self.log.push(actor, "comment", c.clone());
        Ok(c)
    }

    /// Relative path inside the project, refusing escapes.
    pub fn safe_path(&self, rel: &str) -> Result<PathBuf> {
        let root = self.root();
        let p = Path::new(rel);
        if p.is_absolute()
            || p.components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            bail!("path must be relative to the project and stay inside it: {rel}");
        }
        Ok(root.join(p))
    }

    pub fn info(&self) -> Value {
        let p = self.snapshot();
        json!({
            "id": self.id,
            "root": p.root,
            "name": p.manifest.project.name,
            "description": p.manifest.project.description,
            "manifest": p.manifest,
            "autobuild": self.autobuild.load(std::sync::atomic::Ordering::Relaxed),
            "imported": crate::archive::untrusted(&p.root),
            "layout_error": self.cache.lock().unwrap().layout_error,
        })
    }
}

/// Where a script writes the preview variant of a spec: `x.json` -> `x.preview.json`.
pub fn preview_spec_rel(spec: &str) -> String {
    match spec.strip_suffix(".json") {
        Some(b) => format!("{b}.preview.json"),
        None => format!("{spec}.preview"),
    }
}

pub fn has_mode_profiles(sim: &Simulation) -> bool {
    use gamma_sim::lightsim_core::monitors::Monitor;
    use gamma_sim::lightsim_core::sources::Source;
    sim.sources.iter().any(|s| matches!(s, Source::Mode { .. }))
        || sim
            .monitors
            .iter()
            .any(|m| matches!(m, Monitor::Mode { .. }))
}

/// Files of the project for the tree (skipping build outputs, caches and git).
pub fn file_tree(root: &Path) -> Vec<Value> {
    let mut out = vec![];
    fn walk(base: &Path, dir: &Path, out: &mut Vec<Value>, depth: usize) {
        if depth > 6 || out.len() > 2000 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && name != ".gamma"
                || name == "__pycache__"
                || name == "node_modules"
                || name == "local" && dir.ends_with(".gamma")
            {
                continue;
            }
            let p = e.path();
            let rel = p
                .strip_prefix(base)
                .unwrap_or(&p)
                .to_string_lossy()
                .to_string();
            let is_dir = p.is_dir();
            let size = if is_dir {
                0
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            };
            out.push(json!({"path": rel, "dir": is_dir, "size": size}));
            if is_dir {
                walk(base, &p, out, depth + 1);
            }
        }
    }
    walk(root, root, &mut out, 0);
    out
}

/// Keep the layout of a checkpoint (the GDS is a generated, git-ignored file)
/// so checkpoints can be compared later.
pub fn save_checkpoint_layout(ps: &ProjectState, n: u32) -> Result<()> {
    let p = ps.snapshot();
    let Some(l) = &p.manifest.layout else {
        return Ok(());
    };
    let dir = p.local_dir().join("checkpoints").join(n.to_string());
    std::fs::create_dir_all(&dir)?;
    let gds = p.path(&l.gds);
    if gds.is_file() {
        std::fs::copy(&gds, dir.join("layout.gds"))?;
    }
    if let Some(pp) = &l.ports {
        let src = p.path(pp);
        if src.is_file() {
            std::fs::copy(src, dir.join("ports.json"))?;
        }
    }
    Ok(())
}

pub fn checkpoint_layout(ps: &ProjectState, n: u32) -> Result<Option<Layout>> {
    let p = ps.snapshot();
    let dir = p.local_dir().join("checkpoints").join(n.to_string());
    let gds = dir.join("layout.gds");
    if !gds.is_file() {
        return Ok(None);
    }
    let ports = dir.join("ports.json");
    let top = p.manifest.layout.as_ref().and_then(|l| l.top.clone());
    Layout::read(
        &gds,
        top.as_deref(),
        if ports.is_file() {
            Some(ports.as_path())
        } else {
            None
        },
    )
    .map(Some)
}

/// Create a new project folder: manifest, stack, folders, .gitignore, git.
pub fn init_project(root: &Path, name: Option<&str>) -> Result<()> {
    std::fs::create_dir_all(root)?;
    let mf = root.join(gamma_core::project::MANIFEST);
    if mf.exists() {
        return Ok(());
    }
    let name = name.map(|s| s.to_string()).unwrap_or_else(|| {
        root.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "project".into())
    });
    let mut m = gamma_core::Manifest::new(&name);
    m.layout = Some(gamma_core::project::LayoutCfg {
        gds: "build/layout.gds".into(),
        generator: None,
        ports: None,
        top: None,
        stack: "stack.toml".into(),
        pdk: None,
    });
    gamma_core::fsutil::atomic_write(&mf, toml::to_string_pretty(&m)?.as_bytes())?;
    let st = root.join("stack.toml");
    if !st.exists() {
        gamma_core::fsutil::atomic_write(&st, gamma_core::Stack::soi220().to_toml().as_bytes())?;
    }
    for d in ["layout", "sims", "circuits", "studies", "results"] {
        std::fs::create_dir_all(root.join(d))?;
    }
    let gi = root.join(".gitignore");
    if !gi.exists() {
        std::fs::write(gi, gamma_core::project::PROJECT_GITIGNORE)?;
    }
    if crate::git::available() {
        crate::git::init(root)?;
    }
    Ok(())
}

/// Simulation script written into projects made from a GDS file.
const LAYOUT_SIM_TEMPLATE: &str = include_str!("templates/layout_sim.py");

fn natural_key(s: &str) -> (String, u64) {
    let i = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    (s[..i].to_string(), s[i..].parse().unwrap_or(0))
}

/// Create a project around a plain GDS file (any design tool): the GDS is
/// copied to `layout/`, the stack is copied or the generic SOI stack written,
/// and ports come from a ports file (JSON or CSV) or from gdsfactory metadata
/// in the GDS.
pub fn init_from_gds(
    root: &Path,
    name: Option<&str>,
    gds: &Path,
    stack: Option<&Path>,
    ports: Option<&Path>,
) -> Result<()> {
    if root.join(gamma_core::project::MANIFEST).exists() {
        bail!("{} already has a gamma.toml", root.display());
    }
    let lib = gamma_core::gds::Library::read(gds)?;
    let top = lib
        .top_cells()
        .first()
        .map(|s| s.to_string())
        .context("the GDS file has no top cell")?;
    std::fs::create_dir_all(root.join("layout"))?;
    let gname = gds
        .file_name()
        .context("GDS file name")?
        .to_string_lossy()
        .to_string();
    let gds_rel = format!("layout/{gname}");
    if dunce::canonicalize(gds)? != dunce::canonicalize(root.join(&gds_rel)).unwrap_or_default() {
        std::fs::copy(gds, root.join(&gds_rel))?;
    }
    let ports_rel = match ports {
        Some(p) => {
            let text = std::fs::read_to_string(p)?;
            let list = gamma_core::layout::parse_ports(&text)
                .with_context(|| format!("reading ports from {}", p.display()))?;
            let rel = "layout/ports.json".to_string();
            gamma_core::fsutil::atomic_write(
                &root.join(&rel),
                serde_json::to_string_pretty(&list)?.as_bytes(),
            )?;
            Some(rel)
        }
        None => {
            // ports from the GDS's gdsfactory metadata, written as a neutral
            // port file so tools other than gamma read them too
            let kp = lib.kfactory_ports(&top);
            if kp.is_empty() {
                None
            } else {
                let list: Vec<Value> = kp
                    .iter()
                    .map(|(n, x, y, w, o)| json!({"name": n, "x": x, "y": y, "width": w, "orientation": o, "layer": null}))
                    .collect();
                let rel = "layout/ports.json".to_string();
                gamma_core::fsutil::atomic_write(
                    &root.join(&rel),
                    serde_json::to_string_pretty(&list)?.as_bytes(),
                )?;
                Some(rel)
            }
        }
    };
    let st = root.join("stack.toml");
    match stack {
        Some(s) => {
            gamma_core::Stack::load(s)?;
            std::fs::copy(s, &st)?;
        }
        None => {
            gamma_core::fsutil::atomic_write(&st, gamma_core::Stack::soi220().to_toml().as_bytes())?
        }
    }
    let name = name.map(|s| s.to_string()).unwrap_or_else(|| {
        gds.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(top.clone())
    });
    let mut m = gamma_core::Manifest::new(&name);
    // an S-parameter simulation set up by lightsim's layout layer, launched
    // from the first port
    let source = ports_rel
        .as_ref()
        .and_then(|rel| std::fs::read_to_string(root.join(rel)).ok())
        .and_then(|t| gamma_core::layout::parse_ports(&t).ok())
        .and_then(|mut l| {
            l.sort_by_key(|p| natural_key(&p.name));
            l.into_iter().next().map(|p| p.name)
        });
    if let (Some(src), Some(prel)) = (&source, &ports_rel) {
        let script = LAYOUT_SIM_TEMPLATE
            .replace("{gds}", &gds_rel)
            .replace("{cell}", &top)
            .replace("{ports}", prel)
            .replace("{source}", src)
            .replace("{spec}", "build/sims/sparams.json");
        gamma_core::fsutil::atomic_write(&root.join("sims/sparams.py"), script.as_bytes())?;
        m.simulations.push(gamma_core::project::SimCfg {
            name: "sparams".into(),
            solver: "fdtd".into(),
            spec: "build/sims/sparams.json".into(),
            generator: Some("sims/sparams.py".into()),
            device: None,
            description: format!(
                "Mode source at {src}; S-parameters at every port. Set up by lightsim's layout layer from the GDS, stack.toml and the port file."
            ),
            preview: Some(gamma_core::project::PreviewCfg {
                mesh_scale: 1.6,
                run_time_scale: 1.0,
            }),
        });
    }
    m.layout = Some(gamma_core::project::LayoutCfg {
        gds: gds_rel,
        generator: None,
        ports: ports_rel,
        top: Some(top),
        stack: "stack.toml".into(),
        pdk: None,
    });
    gamma_core::fsutil::atomic_write(
        &root.join(gamma_core::project::MANIFEST),
        toml::to_string_pretty(&m)?.as_bytes(),
    )?;
    for d in ["sims", "results"] {
        std::fs::create_dir_all(root.join(d))?;
    }
    if !root.join(".gitignore").exists() {
        std::fs::write(
            root.join(".gitignore"),
            gamma_core::project::PROJECT_GITIGNORE,
        )?;
    }
    if crate::git::available() {
        crate::git::init(root)?;
    }
    Ok(())
}

/// Write a run's S-parameters in a neutral format next to its results.
pub fn export_sparams(
    ps: &ProjectState,
    sim: &str,
    run: &str,
    format: &str,
) -> Result<(PathBuf, String)> {
    let spec = ps.run_spec(sim, run)?;
    let dir = ps.run_dir(sim, run)?;
    let l = gamma_sim::results::Loaded::read(&dir.join("results.json"), &spec)?;
    let sp = gamma_sim::results::sparams(&l)?
        .context("this run has no S-parameters (it needs one mode source and mode monitors)")?;
    let mut sides = std::collections::BTreeMap::new();
    if let Ok(Some(layout)) = ps.layout() {
        for p in &layout.ports {
            let o = p.orientation.rem_euclid(360.0);
            let side = if !(45.0..315.0).contains(&o) {
                "RIGHT"
            } else if o < 135.0 {
                "TOP"
            } else if o < 225.0 {
                "LEFT"
            } else {
                "BOTTOM"
            };
            sides.insert(p.name.clone(), side);
        }
    }
    let n = gamma_sim::export::ports(&sp).len();
    let (file, text) = match format {
        "touchstone" | "s-parameters" | "snp" => (
            format!("{sim}.s{n}p"),
            gamma_sim::export::touchstone(&sp, &format!("{sim} run {run}")),
        ),
        "lumerical" | "interconnect" | "dat" => (
            format!("{sim}.dat"),
            gamma_sim::export::lumerical(&sp, &sides),
        ),
        other => bail!("unknown format '{other}': touchstone or lumerical"),
    };
    let path = dir.join(file);
    gamma_core::fsutil::atomic_write(&path, text.as_bytes())?;
    Ok((path, text))
}

/// Compare checkpoint `a` with checkpoint `b` (or the working state).
pub fn diff_checkpoints(ps: &ProjectState, a: u32, b: Option<u32>) -> Result<Value> {
    let root = ps.root();
    let list = crate::git::list(&root)?;
    let ca = list
        .iter()
        .find(|c| c.n == a)
        .with_context(|| format!("no checkpoint {a}"))?;
    let cb = match b {
        Some(b) => Some(
            list.iter()
                .find(|c| c.n == b)
                .with_context(|| format!("no checkpoint {b}"))?,
        ),
        None => None,
    };
    let la = checkpoint_layout(ps, a)?;
    let lb = match b {
        Some(b) => checkpoint_layout(ps, b)?,
        None => ps.layout()?.map(|l| (*l).clone()),
    };
    let layout = match (&la, &lb) {
        (Some(x), Some(y)) => json!(gamma_core::layout::diff(x, y)),
        _ => json!(null),
    };
    let files = match cb {
        Some(cb) => crate::git::changed_files(&root, &ca.commit, &cb.commit)?,
        None => crate::git::changed_files(&root, &ca.commit, "HEAD").unwrap_or_default(),
    };
    // result diff: latest run metrics of each simulation at both checkpoints
    let metrics_at = |commit: Option<&str>| -> HashMap<String, Value> {
        let mut out = HashMap::new();
        let Ok(rd) = std::fs::read_dir(root.join("results")) else {
            return out;
        };
        for s in rd.flatten() {
            let sim = s.file_name().to_string_lossy().to_string();
            let mut runs: Vec<String> = std::fs::read_dir(s.path())
                .map(|r| {
                    r.flatten()
                        .map(|e| e.file_name().to_string_lossy().to_string())
                        .collect()
                })
                .unwrap_or_default();
            runs.sort();
            for run in runs.iter().rev() {
                let rel = format!("results/{sim}/{run}/run.json");
                let text = match commit {
                    Some(c) => crate::git::show(&root, c, &rel)
                        .ok()
                        .map(|b| String::from_utf8_lossy(&b).to_string()),
                    None => std::fs::read_to_string(root.join(&rel)).ok(),
                };
                if let Some(t) = text {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        if v["status"] == "done" {
                            out.insert(sim.clone(), json!({"run": run, "metrics": v["metrics"]}));
                            break;
                        }
                    }
                }
            }
        }
        out
    };
    let ma = metrics_at(Some(&ca.commit));
    let mb = metrics_at(cb.map(|c| c.commit.as_str()));
    let mut results = vec![];
    let mut sims: Vec<&String> = ma.keys().chain(mb.keys()).collect();
    sims.sort();
    sims.dedup();
    for s in sims {
        let x = ma.get(s).cloned().unwrap_or(json!({}));
        let y = mb.get(s).cloned().unwrap_or(json!({}));
        results.push(json!({"sim": s, "before": x["run"], "after": y["run"], "metrics": gamma_sim::results::diff_metrics(&x["metrics"], &y["metrics"])}));
    }
    Ok(
        json!({"a": ca, "b": cb, "files": files, "layout": layout, "results": results, "layout_note": if la.is_none() { "the layout of the first checkpoint was not kept on this machine" } else { "" }}),
    )
}

/// What to do about a script that stopped for a Python package it could not
/// import: said after the traceback, for an agent as much as for a person.
fn missing_module(stderr: &str, python: &std::path::Path) -> String {
    let Some(at) = stderr.rfind("ModuleNotFoundError: No module named '") else {
        return String::new();
    };
    let rest = &stderr[at + "ModuleNotFoundError: No module named '".len()..];
    let module = rest.split(['\'', '.']).next().unwrap_or_default();
    if module.is_empty() {
        return String::new();
    }
    format!(
        "\n\n{module} is not installed for the Python of this project ({0}). Install it there (`{0} -m pip install {module}`), or name an interpreter that has it in gamma.toml: [python] interpreter = \"/path/to/python\".",
        python.display()
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_missing_python_package_is_named_with_what_to_do() {
        let py = std::path::Path::new("/opt/env/bin/python");
        let said = super::missing_module(
            "Traceback (most recent call last):\n  File \"layout/mmi.py\", line 7, in <module>\n    import gdsfactory as gf\nModuleNotFoundError: No module named 'gdsfactory.pdk'\n",
            py,
        );
        assert!(
            said.contains("gdsfactory is not installed")
                && said.contains("/opt/env/bin/python -m pip install gdsfactory")
                && said.contains("[python] interpreter"),
            "{said}"
        );
        assert_eq!(
            super::missing_module("ValueError: width must be positive\n", py),
            ""
        );
    }

    use super::*;

    #[test]
    fn project_from_plain_gds_with_csv_ports() {
        let d = tempfile::tempdir().unwrap();
        let gds = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/wire/build/wire.gds");
        let ports = d.path().join("ports.csv");
        std::fs::write(
            &ports,
            "name,x,y,width,orientation\nin,0,0,0.45,180\nout,5,0,0.45,0\n",
        )
        .unwrap();
        let root = d.path().join("p");
        std::fs::create_dir_all(&root).unwrap();
        init_from_gds(&root, Some("Wire"), &gds, None, Some(&ports)).unwrap();
        let p = gamma_core::Project::open(&root).unwrap();
        let l = gamma_core::Layout::of_project(&p).unwrap().unwrap();
        assert_eq!(
            l.ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["in", "out"]
        );
        assert!(
            !std::fs::read_to_string(root.join("gamma.toml"))
                .unwrap()
                .contains("simulation = []")
        );
        // without a ports file, the gdsfactory metadata in the GDS gives the ports
        let root2 = d.path().join("q");
        std::fs::create_dir_all(&root2).unwrap();
        init_from_gds(&root2, None, &gds, None, None).unwrap();
        let l2 = gamma_core::Layout::of_project(&gamma_core::Project::open(&root2).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(l2.ports.len(), 2);
        assert!(init_from_gds(&root2, None, &gds, None, None).is_err());
        // the metadata ports are written as a neutral port file
        let pj: Vec<gamma_core::layout::Port> = serde_json::from_str(
            &std::fs::read_to_string(root2.join("layout/ports.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(pj.len(), 2);
        // both projects get an S-parameter simulation set up by lightsim's layout layer
        let m = gamma_core::Project::open(&root).unwrap().manifest;
        assert_eq!(m.simulations.len(), 1);
        assert_eq!(
            m.simulations[0].generator.as_deref(),
            Some("sims/sparams.py")
        );
        let script = std::fs::read_to_string(root.join("sims/sparams.py")).unwrap();
        assert!(script.contains("import lightsim.layout as ll"));
        assert!(script.contains("SOURCE = \"in\""));
        assert!(script.contains("PORTS = \"layout/ports.json\""));
        assert!(script.contains("GDS = \"layout/wire.gds\""));
        assert!(!script.contains("{cell}") && !script.contains("{source}"));
    }
}
