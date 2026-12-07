//! gdsfactory PDKs (process design kits): which of the open kits are installed
//! in the project's Python environment, their cells with parameters, a cell
//! built to GDS and drawn, a kit's layer stack, and using a kit in the project
//! (`[layout] pdk` in gamma.toml, optionally its layer stack as stack.toml).
//!
//! The Python side is `python/gamma_pic/pdk.py`, shipped inside the hub and run
//! with the project's interpreter: `list` answers without importing any kit;
//! `serve MODULE` imports a kit once (seconds for the larger ones) and then
//! answers requests on stdin, so drawing a cell with other parameters takes
//! milliseconds. One such worker runs per project and kit, and ends after ten
//! minutes without requests. Built cells are kept in `.gamma/local/pdk/`.

use crate::projects::ProjectState;
use anyhow::{Context, Result, bail};
use gamma_core::Project;
use gamma_core::stack::Stack;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};

pub const HELPER: &str = include_str!("../../../python/gamma_pic/pdk.py");

/// The kit gdsfactory activates when the project names none.
pub const DEFAULT: &str = "gdsfactory.gpdk";

/// What `install` installs: the open kits gamma lists, and gdsfactory itself.
pub const PACKAGES: [&str; 7] = [
    "gdsfactory",
    "cspdk",
    "ubcpdk",
    "qpdk",
    "sky130",
    "gf180",
    "ihp-gdsfactory",
];

const IDLE: Duration = Duration::from_secs(600);

/// A Python module path: `cspdk.si220`.
pub fn valid_module(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 120
        && m.split('.').all(|p| {
            !p.is_empty()
                && !p.starts_with(|c: char| c.is_ascii_digit())
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A cell name as kits name their factories.
pub fn valid_cell(c: &str) -> bool {
    !c.is_empty() && c.len() <= 200 && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// The kit the project uses.
pub fn active(p: &Project) -> String {
    p.manifest
        .layout
        .as_ref()
        .and_then(|l| l.pdk.clone())
        .unwrap_or_else(|| DEFAULT.into())
}

fn local(p: &Project) -> PathBuf {
    p.root.join(".gamma/local/pdk")
}

/// The helper script, written next to the cache when it is missing or another version.
fn helper(p: &Project) -> Result<PathBuf> {
    let f = local(p).join("gamma_pdk.py");
    if std::fs::read_to_string(&f).ok().as_deref() != Some(HELPER) {
        gamma_core::fsutil::atomic_write(&f, HELPER.as_bytes())?;
    }
    Ok(f)
}

fn python_missing(p: &Project, e: std::io::Error) -> anyhow::Error {
    anyhow::anyhow!(
        "running {}: {e} (set [python] interpreter in gamma.toml to the Python that has gdsfactory)",
        p.python().display()
    )
}

fn tail(b: &[u8], n: usize) -> String {
    let s = String::from_utf8_lossy(b);
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Eight hex digits of the helper, so what it wrote before a change is not read after.
fn helper_hash() -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    HELPER.hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

struct Io {
    stdin: ChildStdin,
    stdout: tokio::io::Lines<BufReader<ChildStdout>>,
}

struct Worker {
    io: tokio::sync::Mutex<Io>,
    child: Mutex<Option<tokio::process::Child>>,
    used: Mutex<Instant>,
    stderr: Arc<Mutex<Vec<String>>>,
}

impl Worker {
    fn stderr_tail(&self) -> String {
        self.stderr.lock().unwrap().join("\n")
    }

    fn kill(&self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.start_kill();
        }
    }

    async fn ask(&self, req: &Value, secs: u64) -> Result<Value> {
        *self.used.lock().unwrap() = Instant::now();
        let mut io = self.io.lock().await;
        let line = format!("{req}\n");
        io.stdin.write_all(line.as_bytes()).await?;
        io.stdin.flush().await?;
        let r = tokio::time::timeout(Duration::from_secs(secs), io.stdout.next_line()).await;
        *self.used.lock().unwrap() = Instant::now();
        match r {
            Ok(Ok(Some(l))) => Ok(serde_json::from_str(&l)
                .with_context(|| format!("the PDK helper answered {l:?}"))?),
            Ok(Ok(None)) => bail!("the PDK helper ended:\n{}", self.stderr_tail()),
            Ok(Err(e)) => Err(e.into()),
            Err(_) => {
                self.kill();
                bail!("the PDK helper did not answer within {secs} s")
            }
        }
    }
}

#[derive(Default)]
pub struct Pdks {
    workers: Mutex<HashMap<String, Arc<Worker>>>,
    /// The kits' versions per project (root + interpreter), looked up at most every 30 s.
    lists: Mutex<HashMap<String, (Instant, Value)>>,
    building: Mutex<HashSet<String>>,
}

impl Pdks {
    /// The kits gamma knows, whether each is installed (and its version), and the one in use.
    pub async fn list(&self, p: &Project) -> Result<Value> {
        let key = format!("{}\n{}", p.root.display(), p.python().display());
        if let Some((t, v)) = self.lists.lock().unwrap().get(&key)
            && t.elapsed() < Duration::from_secs(30)
        {
            let mut v = v.clone();
            v["active"] = json!(active(p));
            return Ok(v);
        }
        let f = helper(p)?;
        let mut cmd = tokio::process::Command::new(p.python());
        gamma_core::process::quiet(cmd.as_std_mut());
        cmd.arg(&f)
            .arg("list")
            .current_dir(&p.root)
            .env("GAMMA_PROJECT", &p.root)
            .kill_on_drop(true);
        let out = tokio::time::timeout(Duration::from_secs(60), cmd.output())
            .await
            .map_err(|_| anyhow::anyhow!("listing the PDKs took longer than a minute"))?
            .map_err(|e| python_missing(p, e))?;
        if !out.status.success() {
            bail!(
                "listing the PDKs with {} failed:\n{}",
                p.python().display(),
                tail(&out.stderr, 20)
            );
        }
        let mut v: Value = serde_json::from_slice(&out.stdout).context("the PDK helper's list")?;
        v["interpreter"] = json!(p.python());
        self.lists
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), v.clone()));
        v["active"] = json!(active(p));
        Ok(v)
    }

    fn forget_list(&self, p: &Project) {
        self.lists
            .lock()
            .unwrap()
            .retain(|k, _| !k.starts_with(&format!("{}\n", p.root.display())));
    }

    /// The cache folder of a kit at its installed version (a kit gamma does not
    /// list is cached as `any`). A listed kit that is not installed is an error.
    async fn cache(&self, p: &Project, module: &str) -> Result<PathBuf> {
        let l = self.list(p).await?;
        let ver = match l["pdks"]
            .as_array()
            .and_then(|a| a.iter().find(|k| k["module"] == module))
        {
            Some(k) if k["installed"] != true => bail!(
                "{module} is not installed in {}: pip install {} (or the tool pdk_install)",
                p.python().display(),
                k["package"].as_str().unwrap_or(module)
            ),
            Some(k) => format!(
                "{}-gf{}-{}",
                k["version"].as_str().unwrap_or("0"),
                l["gdsfactory"].as_str().unwrap_or("0"),
                helper_hash()
            ),
            None => format!("any-{}", helper_hash()),
        };
        Ok(local(p).join(module).join(ver))
    }

    async fn worker(&self, p: &Project, module: &str) -> Result<(String, Arc<Worker>)> {
        let key = format!("{}\n{}\n{module}", p.root.display(), p.python().display());
        if let Some(w) = self.workers.lock().unwrap().get(&key).cloned() {
            return Ok((key, w));
        }
        let f = helper(p)?;
        let mut cmd = tokio::process::Command::new(p.python());
        gamma_core::process::quiet(cmd.as_std_mut());
        cmd.arg(&f)
            .arg("serve")
            .arg(module)
            .current_dir(&p.root)
            .env("GAMMA_PROJECT", &p.root)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| python_missing(p, e))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let stderr = child.stderr.take().context("no stderr")?;
        let err = Arc::new(Mutex::new(Vec::<String>::new()));
        {
            let err = err.clone();
            tokio::spawn(async move {
                let mut l = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = l.next_line().await {
                    let mut e = err.lock().unwrap();
                    e.push(line);
                    if e.len() > 30 {
                        e.remove(0);
                    }
                }
            });
        }
        let mut stdout = BufReader::new(stdout).lines();
        // importing a kit the first time compiles its Python and can take a minute
        let first = tokio::time::timeout(Duration::from_secs(300), stdout.next_line()).await;
        let w = Arc::new(Worker {
            io: tokio::sync::Mutex::new(Io { stdin, stdout }),
            child: Mutex::new(Some(child)),
            used: Mutex::new(Instant::now()),
            stderr: err,
        });
        let ready: Value = match first {
            Ok(Ok(Some(l))) => serde_json::from_str(&l).unwrap_or_else(|_| json!({"error": l})),
            Ok(_) => {
                w.kill();
                bail!("{module} did not load:\n{}", w.stderr_tail())
            }
            Err(_) => {
                w.kill();
                bail!("{module} did not load within 5 minutes")
            }
        };
        if let Some(e) = ready["error"].as_str() {
            w.kill();
            bail!("loading {module}: {e}");
        }
        self.workers.lock().unwrap().insert(key.clone(), w.clone());
        // ends after ten minutes without requests
        let weak: Weak<Worker> = Arc::downgrade(&w);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let Some(w) = weak.upgrade() else { break };
                if w.child.lock().unwrap().is_none() {
                    break;
                }
                if w.used.lock().unwrap().elapsed() > IDLE {
                    w.kill();
                    break;
                }
            }
        });
        Ok((key, w))
    }

    /// One request to the kit's worker (started if needed, started again once if it ended).
    async fn request(&self, p: &Project, module: &str, req: Value, secs: u64) -> Result<Value> {
        let mut last = None;
        for _ in 0..2 {
            let (key, w) = self.worker(p, module).await?;
            if w.child.lock().unwrap().is_none() {
                self.workers.lock().unwrap().remove(&key);
                continue;
            }
            match w.ask(&req, secs).await {
                Ok(v) => {
                    if let Some(e) = v["error"].as_str() {
                        bail!("{e}");
                    }
                    return Ok(v);
                }
                Err(e) => {
                    w.kill();
                    self.workers.lock().unwrap().remove(&key);
                    last = Some(e);
                }
            }
        }
        Err(last
            .unwrap_or_else(|| anyhow::anyhow!("the PDK helper for {module} could not be started")))
    }

    /// A kit's cells (name, first line of the documentation, parameters with
    /// defaults), layers, cross-sections and layer stack (gamma's form).
    pub async fn info(&self, p: &Project, module: &str) -> Result<Value> {
        if !valid_module(module) {
            bail!("'{module}' is not a Python module name");
        }
        let dir = self.cache(p, module).await?;
        let f = dir.join("info.json");
        if let Some(v) = std::fs::read(&f)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        {
            return Ok(v);
        }
        let v = self.request(p, module, json!({"op": "info"}), 300).await?;
        gamma_core::fsutil::atomic_write(&f, serde_json::to_string(&v)?.as_bytes())?;
        Ok(v)
    }

    /// A cell built with these parameters (the defaults when empty): its GDS
    /// (kept, with a ports file beside it) and what it is: ports, bounding box,
    /// layers. A default build that failed is remembered.
    pub async fn build(
        &self,
        p: &Project,
        module: &str,
        cell: &str,
        settings: &Value,
    ) -> Result<(PathBuf, Value)> {
        if !valid_cell(cell) {
            bail!("'{cell}' is not a cell name");
        }
        let settings = match settings {
            Value::Null => json!({}),
            Value::Object(_) => settings.clone(),
            _ => bail!("settings are an object of parameter values"),
        };
        let dir = self.cache(p, module).await?.join("cells");
        let default = settings.as_object().is_some_and(|o| o.is_empty());
        let stem = if default {
            cell.to_string()
        } else {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            settings.to_string().hash(&mut h);
            format!("{cell}-{:016x}", h.finish())
        };
        let gds = dir.join(format!("{stem}.gds"));
        let meta = dir.join(format!("{stem}.json"));
        if let Some(v) = std::fs::read(&meta)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        {
            if let Some(e) = v["error"].as_str() {
                bail!("{cell} does not build with its defaults: {e}");
            }
            if gds.is_file() {
                return Ok((gds, v));
            }
        }
        let r = self
            .request(p, module, json!({"op": "build", "cell": cell, "settings": settings, "gds": gds, "timeout": 60}), 120)
            .await;
        match r {
            Ok(mut v) => {
                if let Some(o) = v.as_object_mut() {
                    o.remove("gds");
                }
                v["pdk"] = json!(module);
                gamma_core::fsutil::atomic_write(
                    &gds.with_extension("ports.json"),
                    serde_json::to_string(&v["ports"])?.as_bytes(),
                )?;
                gamma_core::fsutil::atomic_write(&meta, serde_json::to_string(&v)?.as_bytes())?;
                Ok((gds, v))
            }
            Err(e) => {
                if default {
                    let _ = gamma_core::fsutil::atomic_write(
                        &meta,
                        json!({"error": format!("{e:#}")}).to_string().as_bytes(),
                    );
                }
                Err(e)
            }
        }
    }

    /// A cell drawn as the layout view draws a layout (the kit's layer colours), as PNG.
    #[allow(clippy::too_many_arguments)]
    pub async fn render(
        &self,
        p: &Project,
        module: &str,
        cell: &str,
        settings: &Value,
        width: u32,
        height: u32,
        theme: gamma_render::Theme,
        title: bool,
    ) -> Result<Vec<u8>> {
        let (gds, meta) = self.build(p, module, cell, settings).await?;
        let info = self.info(p, module).await?;
        let stack: Option<Stack> = serde_json::from_value(info["stack"].clone())
            .ok()
            .filter(|s: &Stack| !s.layers.is_empty());
        let top = meta["component"].as_str().map(String::from);
        let title = title.then(|| format!("{} · {cell}", info["name"].as_str().unwrap_or(module)));
        tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
            let ports = gds.with_extension("ports.json");
            let l = gamma_core::layout::Layout::read(&gds, top.as_deref(), Some(&ports))
                .or_else(|_| gamma_core::layout::Layout::read(&gds, None, Some(&ports)))?;
            let png = gamma_render::scene::render_layout(
                &l,
                stack.as_ref(),
                &gamma_render::scene::LayoutOptions {
                    width,
                    height,
                    theme,
                    window: None,
                    highlight: vec![],
                    hidden_layers: vec![],
                    title,
                },
            )?;
            Ok(png.0)
        })
        .await?
    }

    /// The cells of a kit that have been built with their defaults, and those that failed.
    pub async fn built(&self, p: &Project, module: &str) -> Result<Value> {
        let dir = self.cache(p, module).await?.join("cells");
        let (mut ok, mut failed) = (vec![], serde_json::Map::new());
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let Some(stem) = n.strip_suffix(".json") else {
                continue;
            };
            if stem.ends_with(".ports") || stem.contains('-') {
                continue;
            }
            match std::fs::read(e.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                Some(v) if v["error"].is_string() => {
                    failed.insert(stem.to_string(), v["error"].clone());
                }
                Some(_) if dir.join(format!("{stem}.gds")).is_file() => ok.push(stem.to_string()),
                _ => {}
            }
        }
        ok.sort();
        let building = self
            .building
            .lock()
            .unwrap()
            .contains(&format!("{}\n{module}", p.root.display()));
        Ok(json!({"built": ok, "failed": failed, "building": building}))
    }

    /// Build every cell of a kit with its defaults, in the background, so the
    /// browser shows a picture of each; `pdk.built` events follow it.
    pub fn thumbnails(self: &Arc<Self>, ps: Arc<ProjectState>, module: String) -> bool {
        let p = ps.snapshot();
        let key = format!("{}\n{module}", p.root.display());
        if !self.building.lock().unwrap().insert(key.clone()) {
            return false;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let res: Result<(usize, usize)> = async {
                let info = me.info(&p, &module).await?;
                let cells: Vec<String> = info["cells"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter(|c| c["error"].is_null())
                            // cells that need a value without a default cannot be built alone
                            .filter(|c| !c["params"].as_array().is_some_and(|ps| ps.iter().any(|x| x["required"] == true)))
                            .filter_map(|c| c["name"].as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let (mut ok, mut bad) = (0, 0);
                for (i, c) in cells.iter().enumerate() {
                    let r = me.build(&p, &module, c, &json!({})).await;
                    match &r {
                        Ok(_) => ok += 1,
                        Err(_) => bad += 1,
                    }
                    ps.log.ephemeral(
                        "hub",
                        "pdk.built",
                        json!({"pdk": module, "cell": c, "ok": r.is_ok(), "error": r.err().map(|e| format!("{e:#}")), "done": i + 1, "of": cells.len()}),
                    );
                }
                Ok((ok, bad))
            }
            .await;
            me.building.lock().unwrap().remove(&key);
            ps.log.ephemeral(
                "hub",
                "pdk.thumbnails",
                match res {
                    Ok((ok, bad)) => json!({"pdk": module, "built": ok, "failed": bad}),
                    Err(e) => json!({"pdk": module, "error": format!("{e:#}")}),
                },
            );
        });
        true
    }

    /// Use a kit in the project: `[layout] pdk` in gamma.toml and, with
    /// `write_stack`, the kit's layer stack as the project's stack file.
    pub async fn use_pdk(
        &self,
        ps: &Arc<ProjectState>,
        module: &str,
        write_stack: bool,
        actor: &str,
    ) -> Result<Value> {
        let p = ps.snapshot();
        let info = self.info(&p, module).await?;
        let path = p.root.join(gamma_core::project::MANIFEST);
        let text = std::fs::read_to_string(&path)?;
        let mut doc: toml_edit::DocumentMut = text.parse().context("gamma.toml")?;
        if doc.get("layout").is_none() {
            let mut t = toml_edit::Table::new();
            t["gds"] = toml_edit::value("build/layout.gds");
            doc["layout"] = toml_edit::Item::Table(t);
        }
        doc["layout"]["pdk"] = toml_edit::value(module);
        let m = doc.to_string();
        let parsed: gamma_core::project::Manifest = toml::from_str(&m)?;
        parsed.validate()?;
        gamma_core::fsutil::atomic_write(&path, m.as_bytes())?;
        let mut stack_file = None;
        let mut note = String::new();
        if write_stack {
            let stack: Stack =
                serde_json::from_value(info["stack"].clone()).context("the kit's layer stack")?;
            if stack.layers.is_empty() {
                note = format!("{module} has no layer stack; the stack file is unchanged. ");
            } else {
                let rel = parsed
                    .layout
                    .as_ref()
                    .map(|l| l.stack.clone())
                    .unwrap_or_else(|| "stack.toml".into());
                let head = format!(
                    "# The layer stack of {} ({module} {}), written by gamma from the kit's LayerStack.\n# Check materials without an index before simulating.\n",
                    info["name"].as_str().unwrap_or(module),
                    info["version"].as_str().unwrap_or("")
                );
                gamma_core::fsutil::atomic_write(
                    &p.root.join(&rel),
                    format!("{head}{}", stack.to_toml()).as_bytes(),
                )?;
                stack_file = Some(rel);
            }
        }
        ps.reload_manifest()?;
        ps.log.push(
            actor,
            "pdk.used",
            json!({"pdk": module, "stack": stack_file}),
        );
        let netlist = std::fs::read_dir(p.root.join("layout"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".pic.yml"));
        note += "Netlists built with gamma_pic.build_netlist use it; a layout script calls gamma_pic.pdk.activate() (or the kit's PDK.activate()) before making components.";
        if netlist {
            note += " Rebuild the layout (build) to place the netlist's cells from it.";
        }
        Ok(
            json!({"pdk": module, "name": info["name"], "version": info["version"], "stack": stack_file, "cells": info["cells"].as_array().map(|a| a.len()), "note": note}),
        )
    }

    /// Install one of the open kits (or gdsfactory) into the project's Python
    /// environment, with uv when it is on PATH (uv's environments have no pip), else pip.
    pub async fn install(&self, p: &Project, package: &str) -> Result<Value> {
        if !PACKAGES.contains(&package) {
            bail!(
                "gamma installs the open kits it lists ({}); install other packages with pip yourself",
                PACKAGES.join(", ")
            );
        }
        let py = p.python();
        let mut cmd = match crate::films::on_path("uv") {
            Some(uv) => {
                let mut c = tokio::process::Command::new(uv);
                c.args(["pip", "install", "--python"]).arg(&py).arg(package);
                c
            }
            None => {
                let mut c = tokio::process::Command::new(&py);
                c.args(["-m", "pip", "install", package]);
                c
            }
        };
        gamma_core::process::quiet(cmd.as_std_mut());
        cmd.current_dir(&p.root).kill_on_drop(true);
        let t0 = Instant::now();
        let out = tokio::time::timeout(Duration::from_secs(1200), cmd.output())
            .await
            .map_err(|_| anyhow::anyhow!("installing {package} took longer than 20 minutes"))?
            .map_err(|e| python_missing(p, e))?;
        self.forget_list(p);
        let text = format!("{}\n{}", tail(&out.stdout, 15), tail(&out.stderr, 15));
        if !out.status.success() {
            bail!(
                "installing {package} into {} failed:\n{}",
                py.display(),
                text.trim()
            );
        }
        // the workers of this project loaded the kits as they were
        let root = format!("{}\n", p.root.display());
        self.workers.lock().unwrap().retain(|k, w| {
            let keep = !k.starts_with(&root);
            if !keep {
                w.kill();
            }
            keep
        });
        Ok(
            json!({"package": package, "python": py, "seconds": t0.elapsed().as_secs_f64(), "output": text.trim()}),
        )
    }
}

/// Cells of a kit's information, filtered by a word in the name or the documentation.
pub fn filter_cells(info: &Value, word: Option<&str>) -> Vec<Value> {
    let w = word.map(|s| s.to_ascii_lowercase());
    info["cells"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|c| match &w {
                    Some(w) => {
                        c["name"]
                            .as_str()
                            .is_some_and(|n| n.to_ascii_lowercase().contains(w))
                            || c["doc"]
                                .as_str()
                                .is_some_and(|d| d.to_ascii_lowercase().contains(w))
                    }
                    None => true,
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// A cell's parameters in one line: `width=0.5, length=10, cross_section='strip'`.
pub fn params_line(c: &Value) -> String {
    c["params"]
        .as_array()
        .map(|ps| {
            ps.iter()
                .map(|x| {
                    let n = x["name"].as_str().unwrap_or("?");
                    if x["required"] == true {
                        format!("{n} (required)")
                    } else {
                        format!("{n}={}", x["default"])
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_module("cspdk.si220"));
        assert!(valid_module("gdsfactory.gpdk"));
        assert!(!valid_module("cspdk..si220"));
        assert!(!valid_module("os; rm"));
        assert!(!valid_module("../x"));
        assert!(!valid_module("1abc"));
        assert!(valid_cell("mmi1x2"));
        assert!(!valid_cell("mmi/../x"));
    }

    #[test]
    fn lines() {
        let info = json!({"cells": [
            {"name": "mmi1x2", "doc": "An MMI.", "params": [{"name": "width_mmi", "default": 6.0}, {"name": "cross_section", "default": "strip"}]},
            {"name": "ring_single", "doc": "A ring resonator.", "params": [{"name": "radius", "required": true}]},
        ]});
        assert_eq!(filter_cells(&info, Some("RING")).len(), 1);
        assert_eq!(filter_cells(&info, Some("mmi")).len(), 1);
        assert_eq!(filter_cells(&info, None).len(), 2);
        assert_eq!(
            params_line(&info["cells"][0]),
            "width_mmi=6.0, cross_section=\"strip\""
        );
        assert_eq!(params_line(&info["cells"][1]), "radius (required)");
    }
}
