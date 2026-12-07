//! Films: the chip with light travelling through it, rendered in Blender by
//! pic4D, a separate program (`pip install` it into the project's Python
//! environment, with Blender 4.2 or later on the machine that renders).
//!
//! A film is a pic4D scene file in the project (`[[film]]` in gamma.toml).
//! gamma writes the scene from the layout and the layer stack, turns the field
//! a run recorded on a plane into pic4D's field file, runs `pic4d render` on
//! this machine or on a remote host, follows the frames as Blender writes them,
//! and keeps the frames and the video in `results/films/<name>/<run>/`.

use crate::events::now;
use crate::jobs::Status;
use crate::projects::ProjectState;
use crate::remote;
use anyhow::{Context, Result, bail};
use gamma_core::Project;
use gamma_core::layout::Layout;
use gamma_core::project::{FilmCfg, RemoteCfg};
use gamma_core::stack::Stack;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};

pub const STYLES: [&str; 5] = ["dark", "white", "black", "blueprint", "terminal"];
pub const CAMERAS: [&str; 6] = ["orbit", "turntable", "topdown", "flyalong", "push", "still"];

/// Render settings: the film's own (or these defaults) for a final render,
/// small and short for a preview.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Settings {
    pub style: String,
    pub size: String,
    pub seconds: f64,
    pub fps: u32,
    pub samples: u32,
    pub camera: Option<String>,
}

impl Settings {
    pub fn frames(&self) -> usize {
        ((self.fps as f64 * self.seconds).round() as usize).max(1)
    }

    /// `quality`: `preview` (640 x 360, 2 s at 24 frames a second, 16
    /// samples) or `final` (the film's settings, else 1280 x 720, 6 s, 30
    /// frames a second, 48 samples); `ask` overrides either.
    pub fn resolve(film: &FilmCfg, quality: &str, ask: &Value) -> Result<Settings> {
        let preview = match quality {
            "preview" => true,
            "final" | "" => false,
            q => bail!("quality '{q}' is not known: preview or final"),
        };
        let s = |k: &str| ask[k].as_str().map(String::from);
        let style = s("style")
            .or(film.style.clone())
            .unwrap_or_else(|| "dark".into());
        let size = s("size").unwrap_or_else(|| {
            if preview {
                "640x360".into()
            } else {
                film.size.clone().unwrap_or_else(|| "1280x720".into())
            }
        });
        gamma_core::project::parse_size(&size)?;
        let seconds = ask["seconds"].as_f64().unwrap_or(if preview {
            2.0
        } else {
            film.seconds.unwrap_or(6.0)
        });
        if !(seconds > 0.0 && seconds <= 600.0) {
            bail!("seconds must be above 0 and at most 600");
        }
        let fps = ask["fps"].as_u64().map(|v| v as u32).unwrap_or(if preview {
            24
        } else {
            film.fps.unwrap_or(30)
        });
        if !(1..=120).contains(&fps) {
            bail!("fps must be 1 to 120");
        }
        let samples = ask["samples"]
            .as_u64()
            .map(|v| v as u32)
            .unwrap_or(if preview { 16 } else { 48 })
            .clamp(1, 4096);
        let camera = s("camera").or(film.camera.clone());
        if let Some(c) = &camera {
            if !CAMERAS.contains(&c.as_str()) {
                bail!("camera '{c}' is not known: {}", CAMERAS.join(", "));
            }
        }
        Ok(Settings {
            style,
            size,
            seconds,
            fps,
            samples,
            camera,
        })
    }

    fn args(&self) -> Vec<String> {
        let mut a = vec![
            "--style".into(),
            self.style.clone(),
            "--size".into(),
            self.size.clone(),
            "--fps".into(),
            self.fps.to_string(),
            "--seconds".into(),
            self.seconds.to_string(),
            "--samples".into(),
            self.samples.to_string(),
        ];
        if let Some(c) = &self.camera {
            a.extend(["--move".into(), c.clone()]);
        }
        a
    }
}

// --- the programs --------------------------------------------------------------

pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        [".exe", ".cmd", ".bat", ""]
            .iter()
            .map(|e| format!("{name}{e}"))
            .collect()
    } else {
        vec![name.to_string()]
    };
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>())
            .find(|f| f.is_file())
    })
}

/// The pic4D program: `GAMMA_PIC4D`, else the first of `folders` that has it
/// (the project's Python environment, then gamma's own folder), else PATH.
pub fn find_pic4d(folders: &[PathBuf]) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("GAMMA_PIC4D") {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let name = if cfg!(windows) { "pic4d.exe" } else { "pic4d" };
    folders
        .iter()
        .map(|d| d.join(name))
        .find(|f| f.is_file())
        .or_else(|| on_path("pic4d"))
}

/// Blender: `PIC4D_BLENDER` (pic4D's own variable), else `blender` on PATH,
/// else where its installers put it (macOS: the Applications folders;
/// Windows: the newest under Program Files\Blender Foundation).
pub fn find_blender() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PIC4D_BLENDER") {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    if let Some(p) = on_path("blender") {
        return Some(p);
    }
    let mut candidates: Vec<PathBuf> = vec![];
    if cfg!(target_os = "macos") {
        candidates.push("/Applications/Blender.app/Contents/MacOS/Blender".into());
        if let Some(h) = dirs::home_dir() {
            candidates.push(h.join("Applications/Blender.app/Contents/MacOS/Blender"));
        }
    }
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramW6432"] {
            if let Some(pf) = std::env::var_os(var) {
                let base = PathBuf::from(pf).join("Blender Foundation");
                let mut dirs: Vec<PathBuf> = std::fs::read_dir(&base)
                    .map(|r| r.flatten().map(|e| e.path()).collect())
                    .unwrap_or_default();
                dirs.sort();
                candidates.extend(dirs.into_iter().rev().map(|d| d.join("blender.exe")));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// `Blender 5.2.2 LTS` gives `5.2.2` (asked once per program).
pub fn blender_version(p: &Path) -> Option<String> {
    static SEEN: Mutex<Option<HashMap<PathBuf, Option<String>>>> = Mutex::new(None);
    if let Some(v) = SEEN.lock().unwrap().get_or_insert_with(HashMap::new).get(p) {
        return v.clone();
    }
    let v = gamma_core::process::command(p)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find(|l| l.starts_with("Blender "))
                .and_then(|l| l.split_whitespace().nth(1).map(String::from))
        });
    SEEN.lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(p.to_path_buf(), v.clone());
    v
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    on_path("ffmpeg")
}

// --- scene files -----------------------------------------------------------------

/// What a new film shows.
#[derive(Clone, Debug, Default)]
pub struct NewFilm {
    pub name: String,
    /// `path` (pulses along the guides, from the layout alone) or `field` (the
    /// simulated wave of a run).
    pub light: String,
    /// For `field`: the simulation (or `sim/run`).
    pub field: Option<String>,
    pub monitor: Option<String>,
    pub component: Option<String>,
    /// For `path`: the port the light enters (default `o1`, else the first).
    pub source: Option<String>,
    pub style: Option<String>,
    pub camera: Option<String>,
    pub size: Option<String>,
    pub seconds: Option<f64>,
    pub fps: Option<u32>,
    pub description: String,
}

/// pic4D's material for a material of the stack.
pub fn pic4d_material(name: &str, lightsim: Option<&str>) -> Option<&'static str> {
    let keys = [
        name.to_ascii_lowercase(),
        lightsim.unwrap_or("").to_ascii_lowercase(),
    ];
    for k in keys.iter().filter(|k| !k.is_empty()) {
        let k = k.as_str();
        let m = match k {
            "si" | "silicon" | "c-si" | "a-si" | "poly" | "polysilicon" | "psi" => "si",
            "sin" | "si3n4" | "sinx" | "nitride" | "silicon_nitride" => "sin",
            "sio2" | "oxide" | "silica" | "box" | "tox" | "beol" | "glass" | "sion" => "sio2",
            "au" | "gold" => "au",
            "tin" | "titanium_nitride" | "nicr" | "heater" | "ti" | "pt" => "heater",
            "al" | "aluminium" | "aluminum" | "cu" | "copper" | "w" | "tungsten" | "metal"
            | "ag" | "silver" | "nb" | "niobium" | "nbtin" | "mo" => "metal",
            "water" | "h2o" => "water",
            "su8" | "su-8" | "polymer" | "bcb" | "pmma" | "resist" => "polymer",
            _ if k.contains("nitride") => "sin",
            _ if k.contains("oxide") => "sio2",
            _ if k.contains("doped") || k.contains("implant") => {
                if k.starts_with('p') {
                    "doped_p"
                } else {
                    "doped_n"
                }
            }
            _ if k.starts_with("metal") || k.starts_with('m') && k[1..].parse::<u8>().is_ok() => {
                "metal"
            }
            _ => continue,
        };
        return Some(m);
    }
    None
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn num(x: f64) -> String {
    let r = (x * 1e6).round() / 1e6;
    if r == r.trunc() {
        format!("{r:.1}")
    } else {
        format!("{r}")
    }
}

/// `to` (relative to the project) as seen from the folder of the scene file.
fn rel_from_scene(scene: &str, to: &str) -> String {
    let depth = Path::new(scene)
        .parent()
        .map(|p| p.components().count())
        .unwrap_or(0);
    format!("{}{to}", "../".repeat(depth))
}

/// Where gamma writes a film's field file (relative to the project).
pub fn field_file(name: &str) -> String {
    format!("build/films/{name}/field.npz")
}

/// The text of a pic4D scene file for the project's layout and stack.
pub fn scene_text(p: &Project, layout: &Layout, stack: &Stack, f: &NewFilm) -> Result<String> {
    let lcfg = p
        .manifest
        .layout
        .as_ref()
        .context("the project has no layout ([layout] in gamma.toml): a film needs one")?;
    let scene = format!("films/{}.toml", f.name);
    let mut t = String::new();
    t += &format!(
        "# pic4D scene of the layout of {}, written by gamma. Edit freely: gamma renders\n\
         # it with `pic4d render` (keys: https://github.com/su3co/pic4D#scene-file-reference).\n",
        p.manifest.project.name
    );
    t += &format!("name = {}\n", q(&p.manifest.project.name));
    let wl_nm = stack.wavelength_um * 1000.0;
    // the platform: the core layers' material and thickness
    let mut layers: Vec<(&gamma_core::stack::StackLayer, &'static str, &'static str)> = vec![];
    let high =
        |l: &gamma_core::stack::StackLayer| stack.index_of(&l.material).unwrap_or(0.0) >= 1.9;
    let core_t = stack
        .layers
        .iter()
        .filter(|l| l.gds.is_some() && high(l))
        .map(|l| l.thickness)
        .fold(0.0f64, f64::max);
    for l in stack.layers.iter().filter(|l| l.gds.is_some()) {
        let m = stack.material(&l.material);
        let mat = pic4d_material(&l.material, m.and_then(|m| m.lightsim.as_deref()));
        let role = match mat {
            Some("metal" | "au" | "heater") => "solid",
            _ if high(l) && (l.thickness - core_t).abs() < 1e-3 => "core",
            _ if high(l) => "solid",
            _ => "clad",
        };
        let mat = mat.unwrap_or(match role {
            "core" => "si",
            "solid" => "metal",
            _ => "sio2",
        });
        layers.push((l, mat, role));
    }
    if !layers.iter().any(|(_, _, r)| *r == "core") {
        if let Some(first) = layers.first_mut() {
            first.2 = "core";
        } else {
            bail!(
                "the layer stack has no layer drawn in the GDS (a layer with gds = [layer, datatype])"
            );
        }
    }
    let core = layers.iter().find(|(_, _, r)| *r == "core").unwrap();
    // whole numbers as such in the label: "si 220 nm · 1550 nm"
    let plain = |x: f64| num(x).trim_end_matches(".0").to_string();
    let subtitle = format!(
        "{} {} nm · {} nm",
        core.0.material,
        plain(core.0.thickness * 1000.0),
        plain(wl_nm)
    );
    t += &format!("subtitle = {}\n", q(&subtitle));
    t += &format!("gds = {}\n", q(&rel_from_scene(&scene, &lcfg.gds)));
    t += &format!("cell = {}\n", q(&layout.top));
    for (l, mat, role) in &layers {
        let g = l.gds.unwrap();
        t += &format!(
            "\n[[layer]]\nname = {}\ngds = [{}, {}]\nzmin = {}\nzmax = {}\nmaterial = {}\nrole = {}\n",
            q(&l.name),
            g[0],
            g[1],
            num(l.zmin),
            num(l.zmax()),
            q(mat),
            q(role)
        );
    }
    // blanket layers: the cladding over the core, the buried oxide under it
    let core_z = core.0.zmin;
    let low = |l: &gamma_core::stack::StackLayer| stack.index_of(&l.material).unwrap_or(1.5) < 1.9;
    if let Some(c) = stack
        .layers
        .iter()
        .filter(|l| {
            l.gds.is_none() && low(l) && l.zmax() > core_z + 1e-9 && l.zmin >= core_z - 1e-9
        })
        .max_by(|a, b| a.zmax().total_cmp(&b.zmax()))
    {
        let m = stack.material(&c.material);
        t += &format!(
            "\n[cladding]\nzmin = {}\nzmax = {}\nmaterial = {}\n",
            num(c.zmin),
            num(c.zmax()),
            q(
                pic4d_material(&c.material, m.and_then(|m| m.lightsim.as_deref()))
                    .unwrap_or("sio2")
            )
        );
    }
    if let Some(b) = stack
        .layers
        .iter()
        .filter(|l| l.gds.is_none() && low(l) && l.zmax() <= core_z + 1e-9)
        .max_by(|a, b| a.zmax().total_cmp(&b.zmax()))
    {
        t += &format!("\n[substrate]\nbox_um = {}\n", num(b.thickness));
    }
    t += "\n[light]\n";
    match f.light.as_str() {
        "field" => {
            let sim = f
                .field
                .as_deref()
                .context("a field film names the simulation whose run gives the field")?;
            t += "mode = \"field\"\n";
            t += &format!(
                "field = {}\n",
                q(&rel_from_scene(&scene, &field_file(&f.name)))
            );
            t += &format!(
                "caption = {}\n",
                q(&format!("Simulated field of {sim} (lightsim)"))
            );
        }
        "path" | "" => {
            let port = match &f.source {
                Some(s) => layout
                    .ports
                    .iter()
                    .find(|p| &p.name == s)
                    .with_context(|| {
                        format!(
                            "no port {s}; ports: {}",
                            layout
                                .ports
                                .iter()
                                .map(|p| p.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })?
                    .clone(),
                None => layout
                    .ports
                    .iter()
                    .find(|p| p.name == "o1")
                    .or(layout.ports.first())
                    .cloned()
                    .context("the layout has no ports: name the point where light enters (source) in the scene file")?,
            };
            t += "mode = \"path\"\n";
            t += &format!("wavelength_nm = [{}]\n", num(wl_nm));
            t += &format!(
                "source = [{}, {}]   # port {}\n",
                num(port.x),
                num(port.y),
                port.name
            );
            t += "caption = \"Illustration of the light paths.\"\n";
        }
        other => bail!("light '{other}' is not known: path or field"),
    }
    t += &format!(
        "\n[camera]\nmove = {}\n",
        q(f.camera.as_deref().unwrap_or("orbit"))
    );
    Ok(t)
}

/// Write a new film: its scene file and its `[[film]]` entry (appended to
/// gamma.toml, which keeps the person's comments).
pub fn create(ps: &ProjectState, f: &NewFilm, overwrite: bool) -> Result<Value> {
    let p = ps.snapshot();
    if !gamma_core::project::valid_name(&f.name) {
        bail!(
            "film name '{}' must be non-empty and contain only letters, digits, '-', '_' or '.'",
            f.name
        );
    }
    if let Some(s) = &f.style {
        if !STYLES.contains(&s.as_str()) && !s.ends_with(".json") {
            bail!(
                "style '{s}' is not known: {} or a style file (.json)",
                STYLES.join(", ")
            );
        }
    }
    if let Some(c) = &f.camera {
        if !CAMERAS.contains(&c.as_str()) {
            bail!("camera '{c}' is not known: {}", CAMERAS.join(", "));
        }
    }
    if let Some(s) = &f.size {
        gamma_core::project::parse_size(s)?;
    }
    let exists = p.manifest.films.iter().any(|x| x.name == f.name);
    if exists && !overwrite {
        bail!(
            "there is already a film named '{}' (pass overwrite to write its scene again)",
            f.name
        );
    }
    if f.light == "field" {
        let sim = f.field.as_deref().context("a field film names the simulation whose run gives the field (field = \"<simulation>\")")?;
        p.sim(sim.split('/').next().unwrap_or(sim))?;
    }
    let layout = ps
        .layout()?
        .context("the project has no layout yet: build it first")?;
    let stack = ps
        .stack()
        .context("the project has no layer stack (stack.toml)")?;
    let text = scene_text(&p, &layout, &stack, f)?;
    let scene = format!("films/{}.toml", f.name);
    gamma_core::fsutil::atomic_write(&p.root.join(&scene), text.as_bytes())?;
    if !exists {
        let mut e = format!("\n[[film]]\nname = {}\nscene = {}\n", q(&f.name), q(&scene));
        if let Some(v) = &f.field {
            e += &format!("field = {}\n", q(v));
        }
        if let Some(v) = &f.monitor {
            e += &format!("monitor = {}\n", q(v));
        }
        if let Some(v) = &f.component {
            e += &format!("component = {}\n", q(v));
        }
        if let Some(v) = &f.style {
            e += &format!("style = {}\n", q(v));
        }
        if let Some(v) = &f.size {
            e += &format!("size = {}\n", q(v));
        }
        if let Some(v) = f.seconds {
            e += &format!("seconds = {}\n", num(v));
        }
        if let Some(v) = f.fps {
            e += &format!("fps = {v}\n");
        }
        if let Some(v) = &f.camera {
            e += &format!("camera = {}\n", q(v));
        }
        if !f.description.is_empty() {
            e += &format!("description = {}\n", q(&f.description));
        }
        let path = p.root.join(gamma_core::project::MANIFEST);
        let mut m = std::fs::read_to_string(&path)?;
        if !m.ends_with('\n') {
            m.push('\n');
        }
        m += &e;
        // the manifest must still read
        let parsed: gamma_core::project::Manifest = toml::from_str(&m)?;
        parsed.validate()?;
        gamma_core::fsutil::atomic_write(&path, m.as_bytes())?;
    }
    ps.reload_manifest()?;
    Ok(json!({"film": f.name, "scene": scene, "text": text}))
}

// --- pic4D's field file (.npz: a zip of .npy arrays) -------------------------------

fn npy(descr: &str, shape: &[usize], data: &[u8]) -> Vec<u8> {
    let shape = match shape.len() {
        0 => "()".to_string(),
        1 => format!("({},)", shape[0]),
        _ => format!(
            "({})",
            shape
                .iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    let mut header = format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {shape}, }}");
    // magic (6) + version (2) + length (2) + header + '\n', a multiple of 64
    let total = 10 + header.len() + 1;
    header.push_str(&" ".repeat((64 - total % 64) % 64));
    header.push('\n');
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    out.extend((header.len() as u16).to_le_bytes());
    out.extend(header.as_bytes());
    out.extend(data);
    out
}

/// A zip archive of stored (uncompressed) entries, as numpy's `np.load` reads.
fn zip_stored(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![];
    let mut central = vec![];
    for (name, data) in entries {
        let crc = crc32fast::hash(data);
        let offset = out.len() as u32;
        let head = |sig: u32, central: bool| {
            let mut h = vec![];
            h.extend(sig.to_le_bytes());
            if central {
                h.extend(20u16.to_le_bytes()); // made by
            }
            h.extend(20u16.to_le_bytes()); // needed
            h.extend(0u16.to_le_bytes()); // flags
            h.extend(0u16.to_le_bytes()); // stored
            h.extend(0u16.to_le_bytes()); // time
            h.extend(0x21u16.to_le_bytes()); // 1980-01-01
            h.extend(crc.to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // extra
            if central {
                h.extend(0u16.to_le_bytes()); // comment
                h.extend(0u16.to_le_bytes()); // disk
                h.extend(0u16.to_le_bytes()); // internal attributes
                h.extend(0u32.to_le_bytes()); // external attributes
                h.extend(offset.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        out.extend(head(0x0403_4b50, false));
        out.extend(data);
        central.extend(head(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

fn f64s(v: &[f64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// pic4D's field file from a phasor: `E` (1, nu, nv) complex64, `u`, `v` in
/// µm, `wavelength_nm`, `plane`, `offset_um`, `label`. Planes with more than
/// 1600 samples a side are thinned (pic4D draws at most 1024).
pub fn field_npz(ph: &gamma_sim::results::FieldPhasor, label: &str) -> Vec<u8> {
    let (nu, nv) = (ph.u.len(), ph.v.len());
    let su = nu.div_ceil(1600).max(1);
    let sv = nv.div_ceil(1600).max(1);
    let iu: Vec<usize> = (0..nu).step_by(su).collect();
    let iv: Vec<usize> = (0..nv).step_by(sv).collect();
    let mut e = Vec::with_capacity(iu.len() * iv.len() * 8);
    for &a in &iu {
        for &b in &iv {
            let k = a * nv + b;
            e.extend(ph.re[k].to_le_bytes());
            e.extend(ph.im[k].to_le_bytes());
        }
    }
    let u: Vec<f64> = iu.iter().map(|&i| ph.u[i] * 1e6).collect();
    let v: Vec<f64> = iv.iter().map(|&i| ph.v[i] * 1e6).collect();
    let plane = match ph.axes {
        [0, 1] => "xy",
        [0, 2] => "xz",
        _ => "yz",
    };
    let utf32 = |s: &str| -> Vec<u8> { s.chars().flat_map(|c| (c as u32).to_le_bytes()).collect() };
    let n = label.chars().count().max(1);
    let mut lab = utf32(label);
    lab.resize(n * 4, 0);
    zip_stored(&[
        ("E.npy".into(), npy("<c8", &[1, iu.len(), iv.len()], &e)),
        ("u.npy".into(), npy("<f8", &[u.len()], &f64s(&u))),
        ("v.npy".into(), npy("<f8", &[v.len()], &f64s(&v))),
        (
            "wavelength_nm.npy".into(),
            npy("<f8", &[1], &f64s(&[ph.wavelength * 1e9])),
        ),
        ("plane.npy".into(), npy("<U2", &[], &utf32(plane))),
        (
            "offset_um.npy".into(),
            npy("<f8", &[], &f64s(&[ph.offset * 1e6])),
        ),
        ("label.npy".into(), npy(&format!("<U{n}"), &[1], &lab)),
    ])
}

/// Write the film's field file from the run its `field` names; returns what
/// was filmed.
pub fn write_field(ps: &ProjectState, film: &FilmCfg) -> Result<Option<Value>> {
    let Some(spec) = &film.field else {
        return Ok(None);
    };
    let (sim, run) = match spec.split_once('/') {
        Some((s, r)) => (s.to_string(), r.to_string()),
        None => {
            let runs = ps.runs(Some(spec));
            let r = runs
                .iter()
                .filter(|r| r.has_results)
                .map(|r| r.id.clone())
                .max()
                .with_context(|| {
                    format!(
                        "simulation {spec} has no finished run yet: run it, then render the film"
                    )
                })?;
            (spec.clone(), r)
        }
    };
    let spec_sim = ps.run_spec(&sim, &run)?;
    let path = ps.run_dir(&sim, &run)?.join("results.json");
    let l = gamma_sim::results::Loaded::read(&path, &spec_sim)?;
    let ph = gamma_sim::results::field_phasor(
        &l,
        film.monitor.as_deref(),
        film.component.as_deref(),
        None,
    )?;
    let label = format!(
        "{sim} run {run}: {} on {} at {:.1} nm",
        ph.component,
        ph.monitor,
        ph.wavelength * 1e9
    );
    let out = ps.root().join(field_file(&film.name));
    gamma_core::fsutil::atomic_write(&out, &field_npz(&ph, &label))?;
    let plane_name = ["yz", "xz", "xy"][ph.axis];
    Ok(Some(json!({
        "simulation": sim, "run": run, "monitor": ph.monitor, "component": ph.component,
        "plane": plane_name, "wavelength_nm": ph.wavelength * 1e9,
        "samples": [ph.u.len(), ph.v.len()], "file": field_file(&film.name),
    })))
}

// --- renders ---------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct FilmJob {
    pub id: String,
    pub project: String,
    pub film: String,
    pub run: String,
    pub host: Option<String>,
    pub actor: String,
    pub status: Status,
    pub quality: String,
    pub settings: Settings,
    pub frames: usize,
    pub rendered: usize,
    pub last_frame: Option<usize>,
    pub created: String,
    pub started: Option<String>,
    pub finished: Option<String>,
    pub error: Option<String>,
    pub log: Vec<String>,
    #[serde(skip)]
    cancel: Option<tokio::sync::watch::Sender<bool>>,
}

impl FilmJob {
    fn resource(&self) -> String {
        match &self.host {
            Some(h) => format!("remote:{h}"),
            None => "local".into(),
        }
    }
}

pub struct RenderRequest {
    pub film: String,
    pub quality: String,
    pub settings: Settings,
    pub host: Option<RemoteCfg>,
    pub actor: String,
    /// pic4D and Blender on this machine (a local render needs both).
    pub pic4d: Option<PathBuf>,
    pub blender: Option<PathBuf>,
}

#[derive(Default)]
pub struct FilmJobs {
    jobs: Mutex<Vec<FilmJob>>,
    busy: Mutex<HashMap<String, String>>,
}

/// Blender's line for a frame it wrote: `Saved: '/…/frames/frame_0012.png'`.
/// A line of Blender's output without the time and channel that Blender 5
/// puts in front of it (`00:01.388  render           | Saved: '...'`).
pub fn blender_message(line: &str) -> &str {
    let t = line.trim();
    match t.split_once(" | ") {
        Some((head, rest))
            if head.split_whitespace().next().is_some_and(|w| {
                w.contains(':')
                    && w.chars()
                        .all(|c| c.is_ascii_digit() || c == ':' || c == '.')
            }) =>
        {
            rest.trim()
        }
        _ => t,
    }
}

pub fn saved_frame(line: &str) -> Option<(usize, String)> {
    let rest = blender_message(line).strip_prefix("Saved:")?.trim();
    let path = rest.trim_matches(|c| c == '\'' || c == '"');
    let stem = Path::new(path).file_stem()?.to_str()?;
    let n = stem.rsplit('_').next()?.parse().ok()?;
    Some((n, path.to_string()))
}

pub fn frame_path(dir: &Path, n: usize) -> PathBuf {
    dir.join("frames").join(format!("frame_{n:04}.png"))
}

/// The frames a render folder holds, in order.
pub fn frames_in(dir: &Path) -> Vec<usize> {
    let mut v: Vec<usize> = std::fs::read_dir(dir.join("frames"))
        .map(|r| {
            r.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.strip_prefix("frame_")?.strip_suffix(".png")?.parse().ok()
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

pub fn film_dir(root: &Path, film: &str) -> PathBuf {
    root.join("results").join("films").join(film)
}

/// The renders of a film, oldest first, with what each left.
pub fn runs(root: &Path, film: &str) -> Vec<Value> {
    let base = film_dir(root, film);
    let mut ids: Vec<String> = std::fs::read_dir(&base)
        .map(|r| {
            r.flatten()
                .filter(|e| e.path().join("run.json").is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            let d = base.join(&id);
            let mut v: Value = std::fs::read_to_string(d.join("run.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(json!({}));
            let frames = frames_in(&d);
            v["id"] = json!(id);
            v["frames_on_disk"] = json!(frames.len());
            v["first_frame"] = json!(frames.first());
            v["last_frame"] = json!(frames.last());
            v["poster"] = json!(frames.get(frames.len() / 2));
            let video = format!("{film}.mp4");
            v["video"] = if d.join(&video).is_file() {
                json!(format!("results/films/{film}/{id}/{video}"))
            } else {
                Value::Null
            };
            v
        })
        .collect()
}

impl FilmJobs {
    pub fn list(&self) -> Vec<FilmJob> {
        self.jobs.lock().unwrap().clone()
    }

    pub fn get(&self, id: &str) -> Option<FilmJob> {
        self.jobs
            .lock()
            .unwrap()
            .iter()
            .find(|j| j.id == id)
            .cloned()
    }

    pub fn active(&self) -> usize {
        self.jobs
            .lock()
            .unwrap()
            .iter()
            .filter(|j| {
                matches!(
                    j.status,
                    Status::Queued | Status::Staging | Status::Running | Status::Fetching
                )
            })
            .count()
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut FilmJob)) -> Option<FilmJob> {
        let mut js = self.jobs.lock().unwrap();
        let j = js.iter_mut().find(|j| j.id == id)?;
        f(j);
        Some(j.clone())
    }

    pub fn cancel(&self, id: &str) -> Result<FilmJob> {
        self.update(id, |j| {
            if let Some(c) = &j.cancel {
                let _ = c.send(true);
            }
            if j.status == Status::Queued {
                j.status = Status::Cancelled;
                j.finished = Some(now());
            }
        })
        .context("no such film render")
    }

    /// Queue a render of a film of project `ps`.
    pub fn submit(self: &Arc<Self>, ps: Arc<ProjectState>, req: RenderRequest) -> Result<FilmJob> {
        let p = ps.snapshot();
        let film = p.film(&req.film)?.clone();
        if !p.path(&film.scene).is_file() {
            bail!(
                "film {}: its scene file {} does not exist (write it with film_create or `gamma film new`)",
                film.name,
                film.scene
            );
        }
        if req.host.is_none() {
            if req.pic4d.is_none() {
                bail!(
                    "pic4D is not installed: `pip install \"pic4d @ git+https://github.com/su3co/pic4D\"` in the project's Python environment (or put pic4d on PATH, or name it in GAMMA_PIC4D), or render on a remote host that has it"
                );
            }
            if req.blender.is_none() {
                bail!(
                    "Blender is not installed here: install Blender 4.2 or later (or name it in PIC4D_BLENDER), or render on a remote host that has it"
                );
            }
        }
        let (tx, rx) = tokio::sync::watch::channel(false);
        let job = FilmJob {
            id: format!("f{}", rand::random::<u32>()),
            project: ps.id.clone(),
            film: film.name.clone(),
            run: crate::jobs::run_id(),
            host: req.host.as_ref().map(|h| h.name.clone()),
            actor: req.actor.clone(),
            status: Status::Queued,
            quality: req.quality.clone(),
            frames: req.settings.frames(),
            settings: req.settings.clone(),
            rendered: 0,
            last_frame: None,
            created: now(),
            started: None,
            finished: None,
            error: None,
            log: vec![],
            cancel: Some(tx),
        };
        self.jobs.lock().unwrap().push(job.clone());
        ps.log.push(
            &req.actor,
            "film.queued",
            json!({"job": job.id, "film": job.film, "run": job.run, "host": job.host, "quality": job.quality, "frames": job.frames}),
        );
        let me = self.clone();
        let jid = job.id.clone();
        tokio::spawn(async move {
            let res = me.execute(&jid, ps.clone(), film, req, rx).await;
            let status = match res {
                Ok(s) => s,
                Err(e) => {
                    let msg = format!("{e:#}");
                    me.update(&jid, |j| {
                        j.status = Status::Failed;
                        j.error = Some(msg.clone());
                        j.finished = Some(now());
                    });
                    Status::Failed
                }
            };
            if let Some(j) = me.get(&jid) {
                me.busy.lock().unwrap().remove(&j.resource());
                ps.log.push(
                    &j.actor,
                    "film.done",
                    json!({"job": j.id, "film": j.film, "run": j.run, "status": status, "error": j.error, "frames": j.rendered, "host": j.host}),
                );
            }
        });
        Ok(job)
    }

    async fn wait_for_resource(
        &self,
        jid: &str,
        rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<()> {
        loop {
            let res = self.get(jid).context("render vanished")?.resource();
            {
                let mut b = self.busy.lock().unwrap();
                if !b.contains_key(&res) {
                    let first = self
                        .jobs
                        .lock()
                        .unwrap()
                        .iter()
                        .find(|j| j.status == Status::Queued && j.resource() == res)
                        .map(|j| j.id.clone());
                    if first.as_deref() == Some(jid) {
                        b.insert(res, jid.to_string());
                        return Ok(());
                    }
                }
            }
            if *rx.borrow() {
                bail!("cancelled while queued");
            }
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
                _ = rx.changed() => {}
            }
        }
    }

    fn line(&self, jid: &str, ps: &ProjectState, log: &mut Option<std::fs::File>, line: &str) {
        use std::io::Write;
        if let Some(f) = log.as_mut() {
            let _ = writeln!(f, "{line}");
        }
        self.update(jid, |j| {
            j.log.push(line.to_string());
            if j.log.len() > 200 {
                j.log.remove(0);
            }
        });
        ps.log
            .ephemeral("hub", "film.log", json!({"job": jid, "line": line}));
    }

    fn frame_done(&self, jid: &str, ps: &ProjectState, n: usize) {
        if let Some(j) = self.update(jid, |j| {
            j.rendered += 1;
            j.last_frame = Some(n);
        }) {
            ps.log.ephemeral(
                "hub",
                "film.progress",
                json!({"job": jid, "film": j.film, "run": j.run, "frame": n, "rendered": j.rendered, "frames": j.frames}),
            );
        }
    }

    async fn execute(
        &self,
        jid: &str,
        ps: Arc<ProjectState>,
        film: FilmCfg,
        req: RenderRequest,
        mut rx: tokio::sync::watch::Receiver<bool>,
    ) -> Result<Status> {
        if let Err(e) = self.wait_for_resource(jid, &mut rx).await {
            self.update(jid, |j| {
                j.status = Status::Cancelled;
                j.finished = Some(now());
                j.error = Some(format!("{e:#}"));
            });
            return Ok(Status::Cancelled);
        }
        let job = self.get(jid).context("render vanished")?;
        if job.status == Status::Cancelled {
            return Ok(Status::Cancelled);
        }
        self.update(jid, |j| {
            j.status = Status::Staging;
            j.started = Some(now());
        });
        let root = ps.root();
        let dir = film_dir(&root, &film.name).join(&job.run);
        tokio::fs::create_dir_all(dir.join("frames")).await?;
        // frames, the prepared bundle and the video are large: keep them out of git
        std::fs::write(dir.join(".gitignore"), "frames/\nbundle/\n*.mp4\nlog.txt\n")?;
        let mut log = std::fs::File::create(dir.join("log.txt")).ok();
        let field = {
            let ps2 = ps.clone();
            let f2 = film.clone();
            tokio::task::spawn_blocking(move || write_field(&ps2, &f2)).await??
        };
        if let Some(f) = &field {
            self.line(
                jid,
                &ps,
                &mut log,
                &format!(
                    "field: {} run {}, {} on {} at {:.1} nm",
                    f["simulation"].as_str().unwrap_or(""),
                    f["run"].as_str().unwrap_or(""),
                    f["component"].as_str().unwrap_or(""),
                    f["monitor"].as_str().unwrap_or(""),
                    f["wavelength_nm"].as_f64().unwrap_or(0.0)
                ),
            );
        }
        let mut run = json!({
            "id": job.run, "film": film.name, "scene": film.scene, "quality": job.quality, "settings": job.settings,
            "frames": job.frames, "host": job.host, "actor": job.actor, "status": "running", "started": now(),
            "field": field, "gamma": gamma_core::VERSION,
        });
        gamma_core::fsutil::atomic_write(
            &dir.join("run.json"),
            serde_json::to_string_pretty(&run)?.as_bytes(),
        )?;
        let t0 = std::time::Instant::now();
        let video = dir.join(format!("{}.mp4", film.name));
        let outcome = match &req.host {
            None => {
                self.render_local(jid, &ps, &film, &req, &dir, &video, &mut log, &mut rx)
                    .await
            }
            Some(h) => {
                self.render_remote(jid, &ps, &film, &req, h, &dir, &video, &mut log, &mut rx)
                    .await
            }
        };
        let status = match &outcome {
            Ok(true) => Status::Done,
            Ok(false) => Status::Cancelled,
            Err(_) => Status::Failed,
        };
        let j = self.get(jid).context("render vanished")?;
        run["status"] = json!(status);
        run["finished"] = json!(now());
        run["seconds"] = json!(t0.elapsed().as_secs_f64());
        // the frames on disk count too, whatever the render printed
        run["rendered"] = json!(j.rendered.max(frames_in(&dir).len()));
        run["video"] = json!(video.is_file().then(|| format!("{}.mp4", film.name)));
        if let Err(e) = &outcome {
            run["error"] = json!(format!("{e:#}"));
        }
        gamma_core::fsutil::atomic_write(
            &dir.join("run.json"),
            serde_json::to_string_pretty(&run)?.as_bytes(),
        )?;
        self.update(jid, |j| {
            j.status = status.clone();
            j.finished = Some(now());
            if let Err(e) = &outcome {
                j.error = Some(format!("{e:#}"));
            }
        });
        Ok(status)
    }

    /// Follow a render's output lines: frames as Blender writes them, the rest
    /// into the log. `Ok(None)` when cancelled; else the exit status and the
    /// last lines of the output.
    #[allow(clippy::too_many_arguments)]
    async fn follow(
        &self,
        jid: &str,
        ps: &ProjectState,
        child: &mut tokio::process::Child,
        log: &mut Option<std::fs::File>,
        rx: &mut tokio::sync::watch::Receiver<bool>,
        on_frame: &mut (dyn FnMut(usize, &str) + Send),
        on_cancel: &mut (dyn FnMut(u32) + Send),
    ) -> Result<Option<(std::process::ExitStatus, Vec<String>)>> {
        let stdout = child.stdout.take().context("no output")?;
        let stderr = child.stderr.take().context("no error output")?;
        let mut out = BufReader::new(stdout).lines();
        let mut err = BufReader::new(stderr).lines();
        let (mut out_open, mut err_open) = (true, true);
        let mut tail: Vec<String> = vec![];
        while out_open || err_open {
            let line = tokio::select! {
                l = out.next_line(), if out_open => match l? { None => { out_open = false; continue } Some(l) => l },
                l = err.next_line(), if err_open => match l? { None => { err_open = false; continue } Some(l) => l },
                _ = rx.changed() => {
                    if *rx.borrow() {
                        if let Some(pid) = child.id() { on_cancel(pid); }
                        let _ = child.start_kill();
                        let _ = child.wait().await;
                        return Ok(None);
                    }
                    continue;
                }
            };
            if let Some((n, path)) = saved_frame(&line) {
                self.frame_done(jid, ps, n);
                on_frame(n, &path);
                continue;
            }
            // Blender's per-tile chatter is noise; keep the rest
            if blender_message(&line).starts_with("Fra:") {
                continue;
            }
            tail.push(line.clone());
            if tail.len() > 30 {
                tail.remove(0);
            }
            self.line(jid, ps, log, &line);
        }
        let st = child.wait().await?;
        Ok(Some((st, tail)))
    }

    #[allow(clippy::too_many_arguments)]
    async fn render_local(
        &self,
        jid: &str,
        ps: &Arc<ProjectState>,
        film: &FilmCfg,
        req: &RenderRequest,
        dir: &Path,
        video: &Path,
        log: &mut Option<std::fs::File>,
        rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<bool> {
        let p = ps.snapshot();
        let pic4d = req.pic4d.clone().context("pic4D is not installed")?;
        let mut cmd = tokio::process::Command::new(&pic4d);
        gamma_core::process::quiet(cmd.as_std_mut());
        cmd.arg("render")
            .arg(p.path(&film.scene))
            .arg("-o")
            .arg(dir)
            .args(req.settings.args())
            .arg("--reprepare");
        if let Some(b) = &req.blender {
            cmd.arg("--blender").arg(b);
        }
        if find_ffmpeg().is_some() {
            cmd.arg("--mp4").arg(video).arg("--label");
        } else {
            self.line(
                jid,
                ps,
                log,
                "ffmpeg is not installed: frames only, no video",
            );
        }
        cmd.current_dir(&p.root)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        // its own process group, so a cancel also ends the Blender it starts
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("starting {}", pic4d.display()))?;
        self.update(jid, |j| j.status = Status::Running);
        let res = self
            .follow(jid, ps, &mut child, log, rx, &mut |_, _| {}, &mut |pid| {
                kill_tree(pid)
            })
            .await?;
        let Some((st, tail)) = res else {
            return Ok(false);
        };
        if !st.success() {
            bail!(
                "pic4d exited with {st}{}",
                if tail.is_empty() {
                    String::new()
                } else {
                    format!(":\n{}", tail.join("\n"))
                }
            );
        }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    async fn render_remote(
        &self,
        jid: &str,
        ps: &Arc<ProjectState>,
        film: &FilmCfg,
        req: &RenderRequest,
        h: &RemoteCfg,
        dir: &Path,
        video: &Path,
        log: &mut Option<std::fs::File>,
        rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<bool> {
        let p = ps.snapshot();
        let job = self.get(jid).context("render vanished")?;
        let wd = format!("{}/film-{}", remote::workdir(h), job.id);
        self.line(jid, ps, log, &format!("staging the scene on {}", h.name));
        // the scene with its files beside it on the host
        let scene_path = p.path(&film.scene);
        let mut scene: toml::Table = toml::from_str(&std::fs::read_to_string(&scene_path)?)
            .with_context(|| format!("{} is not a valid scene file", film.scene))?;
        let base = scene_path.parent().unwrap_or(&p.root).to_path_buf();
        let mut stage: Vec<(PathBuf, String)> = vec![];
        let mut relocate = |t: &mut toml::Table, key: &str, name: &str| {
            if let Some(v) = t.get(key).and_then(|v| v.as_str()).map(String::from) {
                let local = base.join(&v);
                t.insert(key.into(), toml::Value::String(name.into()));
                stage.push((local, name.to_string()));
            }
        };
        relocate(&mut scene, "gds", "layout.gds");
        if let Some(toml::Value::Table(light)) = scene.get_mut("light") {
            relocate(light, "field", "field.npz");
            relocate(light, "weight", "weight.npz");
        }
        let staged_scene = dir.join("scene.staged.toml");
        std::fs::write(&staged_scene, toml::to_string(&scene)?)?;
        remote::put(h, &staged_scene, &format!("{wd}/scene.toml")).await?;
        let _ = std::fs::remove_file(&staged_scene);
        for (local, name) in &stage {
            remote::put(h, local, &format!("{wd}/{name}"))
                .await
                .with_context(|| format!("staging {}", local.display()))?;
        }
        let pic4d = h.pic4d.clone().unwrap_or_else(|| "pic4d".into());
        let has_ffmpeg =
            remote::run_remote(h, "command -v ffmpeg >/dev/null && echo yes || echo no")
                .await
                .map(|s| s.trim() == "yes")
                .unwrap_or(false);
        let mut render = format!(
            "cd {} && PYTHONUNBUFFERED=1 {} render scene.toml -o out {}",
            remote::sh_quote(&wd),
            remote::sh_quote(&pic4d),
            req.settings
                .args()
                .iter()
                .map(|a| remote::sh_quote(a))
                .collect::<Vec<_>>()
                .join(" ")
        );
        if has_ffmpeg {
            render += &format!(
                " --mp4 out/{} --label",
                remote::sh_quote(&format!("{}.mp4", film.name))
            );
        } else {
            self.line(
                jid,
                ps,
                log,
                &format!(
                    "ffmpeg is not installed on {}: frames only, no video",
                    h.name
                ),
            );
        }
        let label = format!("gamma film {} {}", film.name, job.run);
        let cmd = match &h.launcher {
            Some(l) if l.contains("{host}") => {
                let mut parts: Vec<String> = crate::jobs::shell_split(l)
                    .into_iter()
                    .map(|t| {
                        t.replace("{host}", &h.ssh)
                            .replace("{gpus}", "0")
                            .replace("{label}", &label)
                    })
                    .collect();
                parts.extend(["bash".to_string(), "-c".to_string(), render.clone()]);
                let mut c = tokio::process::Command::new(&parts[0]);
                gamma_core::process::quiet(c.as_std_mut());
                c.args(&parts[1..]);
                c
            }
            Some(l) => {
                let line = l
                    .replace("{gpus}", "0")
                    .replace("{label}", &remote::sh_quote(&label));
                let mut c = remote::ssh(h);
                c.arg(format!("{line} {render}"));
                c
            }
            None => {
                let mut c = remote::ssh(h);
                c.arg(render.clone());
                c
            }
        };
        let mut cmd = cmd;
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().context("starting the render on the host")?;
        self.update(jid, |j| j.status = Status::Running);
        // the newest frame is fetched now and then for the live view
        let (ftx, mut frx) = tokio::sync::watch::channel::<Option<(usize, String)>>(None);
        let fetcher = {
            let h = h.clone();
            let dir = dir.to_path_buf();
            let ps2 = ps.clone();
            let job_id = jid.to_string();
            let film_name = film.name.clone();
            let run_id = job.run.clone();
            tokio::spawn(async move {
                while frx.changed().await.is_ok() {
                    let Some((n, path)) = frx.borrow_and_update().clone() else {
                        continue;
                    };
                    if remote::get(&h, &path, &frame_path(&dir, n)).await.is_ok() {
                        ps2.log.ephemeral(
                            "hub",
                            "film.frame",
                            json!({"job": job_id, "film": film_name, "run": run_id, "frame": n}),
                        );
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                }
            })
        };
        let wd2 = wd.clone();
        let h2 = h.clone();
        let res = self
            .follow(
                jid,
                ps,
                &mut child,
                log,
                rx,
                &mut |n, path| {
                    let _ = ftx.send(Some((n, path.to_string())));
                },
                &mut |_| {
                    // ending ssh does not end the render on the host: stop it there
                    let (h, wd) = (h2.clone(), wd2.clone());
                    tokio::spawn(async move {
                        let _ = remote::run_remote(
                            &h,
                            &format!("pkill -TERM -f {}", remote::sh_quote(&wd)),
                        )
                        .await;
                    });
                },
            )
            .await?;
        drop(ftx);
        let _ = fetcher.await;
        let Some((st, tail)) = res else {
            return Ok(false);
        };
        if !st.success() {
            bail!(
                "the render on {} exited with {st}{}",
                h.name,
                if tail.is_empty() {
                    String::new()
                } else {
                    format!(":\n{}", tail.join("\n"))
                }
            );
        }
        self.update(jid, |j| j.status = Status::Fetching);
        self.line(
            jid,
            ps,
            log,
            &format!("fetching the frames and the video from {}", h.name),
        );
        // the frames as one tar stream, then the video and pic4D's notes
        let out = remote::ssh(h)
            .arg(format!(
                "tar cf - -C {} frames",
                remote::sh_quote(&format!("{wd}/out"))
            ))
            .output()
            .await?;
        if out.status.success() {
            let mut tar = tokio::process::Command::new("tar");
            gamma_core::process::quiet(tar.as_std_mut());
            tar.arg("xf")
                .arg("-")
                .arg("-C")
                .arg(dir)
                .stdin(std::process::Stdio::piped());
            let mut t = tar.spawn().context("unpacking the frames (tar)")?;
            {
                use tokio::io::AsyncWriteExt;
                let mut sin = t.stdin.take().unwrap();
                sin.write_all(&out.stdout).await?;
            }
            t.wait().await?;
        } else {
            self.line(
                jid,
                ps,
                log,
                &format!(
                    "could not fetch the frames: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
            );
        }
        if has_ffmpeg {
            remote::get(h, &format!("{wd}/out/{}.mp4", film.name), video).await?;
        }
        let _ = remote::run_remote(h, &format!("rm -rf {}", remote::sh_quote(&wd))).await;
        Ok(true)
    }
}

/// End a process and the processes it started (on Unix: its process group,
/// which the render was started as the leader of).
pub fn kill_tree(pid: u32) {
    #[cfg(unix)]
    {
        // straight to the system call: a `kill` program may read `-<pid>` as an
        // option, and a wrong group (0 is our own, 1 or below all processes)
        // would end gamma or more
        if let Ok(pgid) = libc::pid_t::try_from(pid)
            && pgid > 1
            && pgid != std::process::id() as libc::pid_t
        {
            unsafe {
                libc::killpg(pgid, libc::SIGTERM);
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = gamma_core::process::command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_blender_reports() {
        assert_eq!(
            saved_frame("Saved: '/tmp/out/frames/frame_0012.png'"),
            Some((12, "/tmp/out/frames/frame_0012.png".into()))
        );
        assert_eq!(
            saved_frame(" Saved: \"C:\\r\\frames\\frame_0003.png\"").map(|f| f.0),
            Some(3)
        );
        assert_eq!(
            saved_frame("Fra:12 Mem:31.2M | Rendering 1 / 64 samples"),
            None
        );
        assert_eq!(saved_frame("Saved: 'scene.blend'"), None);
        // Blender 5 puts the time and the channel in front
        assert_eq!(
            saved_frame("00:01.388  render           | Saved: '/r/frames/frame_0007.png'")
                .map(|f| f.0),
            Some(7)
        );
        assert_eq!(
            blender_message("00:02.5  render | Fra:3 Mem:31.2M | Rendering 1 / 64 samples"),
            "Fra:3 Mem:31.2M | Rendering 1 / 64 samples"
        );
        assert_eq!(
            blender_message("Fra:3 Mem:31.2M | Rendering 1 / 64 samples"),
            "Fra:3 Mem:31.2M | Rendering 1 / 64 samples"
        );
    }

    #[test]
    fn materials_of_the_stack() {
        assert_eq!(pic4d_material("si", None), Some("si"));
        assert_eq!(pic4d_material("core", Some("Si3N4")), Some("sin"));
        assert_eq!(pic4d_material("SiO2", None), Some("sio2"));
        assert_eq!(pic4d_material("TiN", None), Some("heater"));
        assert_eq!(pic4d_material("m2", None), Some("metal"));
        assert_eq!(pic4d_material("p_doped", None), Some("doped_p"));
        assert_eq!(pic4d_material("unobtainium", None), None);
    }

    #[test]
    fn render_settings() {
        let film = FilmCfg {
            name: "f".into(),
            scene: "films/f.toml".into(),
            style: Some("white".into()),
            size: Some("1440x1080".into()),
            ..Default::default()
        };
        let fin = Settings::resolve(&film, "final", &json!({})).unwrap();
        assert_eq!(
            (fin.style.as_str(), fin.size.as_str(), fin.fps),
            ("white", "1440x1080", 30)
        );
        assert_eq!(fin.frames(), 180);
        let pre = Settings::resolve(&film, "preview", &json!({"camera": "topdown"})).unwrap();
        assert_eq!(
            (pre.size.as_str(), pre.frames(), pre.samples),
            ("640x360", 48, 16)
        );
        assert!(pre.args().windows(2).any(|w| w == ["--move", "topdown"]));
        assert!(Settings::resolve(&film, "draft", &json!({})).is_err());
        assert!(Settings::resolve(&film, "final", &json!({"camera": "dolly"})).is_err());
        assert!(Settings::resolve(&film, "final", &json!({"size": "big"})).is_err());
    }

    fn mmi_stack() -> Stack {
        toml::from_str(
            r##"wavelength_um = 1.55
[[layer]]
name = "box"
zmin = -2.0
thickness = 2.0
material = "sio2"
[[layer]]
name = "slab"
gds = [3, 0]
zmin = 0.0
thickness = 0.09
material = "si"
[[layer]]
name = "core"
gds = [1, 0]
zmin = 0.0
thickness = 0.22
material = "si"
[[layer]]
name = "heater"
gds = [47, 0]
zmin = 1.2
thickness = 0.15
material = "TiN"
[[layer]]
name = "clad"
zmin = 0.0
thickness = 1.0
material = "sio2"
[[material]]
name = "si"
index = 3.476
[[material]]
name = "sio2"
index = 1.444
"##,
        )
        .unwrap()
    }

    fn mmi_layout() -> Layout {
        let mut w = gamma_core::gds::Writer::new("mmi", 1e-9);
        w.begin_cell("mmi1x2");
        w.polygon(
            (1, 0),
            &[[-10.0, -0.25], [10.0, -0.25], [10.0, 0.25], [-10.0, 0.25]],
        );
        w.end_cell();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("mmi.gds");
        std::fs::write(&p, w.finish()).unwrap();
        let mut l = Layout::read(&p, None, None).unwrap();
        l.ports = vec![
            gamma_core::layout::Port {
                name: "o2".into(),
                x: 10.0,
                y: 0.625,
                width: 0.5,
                orientation: 0.0,
                layer: Some([1, 0]),
            },
            gamma_core::layout::Port {
                name: "o1".into(),
                x: -10.0,
                y: 0.0,
                width: 0.5,
                orientation: 180.0,
                layer: Some([1, 0]),
            },
        ];
        l
    }

    fn project() -> Project {
        let mut m = gamma_core::project::Manifest::new("MMI splitter");
        m.layout = Some(gamma_core::project::LayoutCfg {
            gds: "build/mmi.gds".into(),
            stack: "stack.toml".into(),
            ..Default::default()
        });
        Project {
            root: PathBuf::from("/w"),
            manifest: m,
        }
    }

    #[test]
    fn scene_of_the_layout_and_stack() {
        let f = NewFilm {
            name: "splitter".into(),
            light: "path".into(),
            ..Default::default()
        };
        let t = scene_text(&project(), &mmi_layout(), &mmi_stack(), &f).unwrap();
        let v: toml::Table = toml::from_str(&t).unwrap();
        assert_eq!(v["gds"].as_str(), Some("../build/mmi.gds"));
        assert_eq!(v["cell"].as_str(), Some("mmi1x2"));
        assert_eq!(v["subtitle"].as_str(), Some("si 220 nm · 1550 nm"));
        let layers = v["layer"].as_array().unwrap();
        let role = |name: &str| {
            layers
                .iter()
                .find(|l| l["name"].as_str() == Some(name))
                .map(|l| {
                    (
                        l["role"].as_str().unwrap().to_string(),
                        l["material"].as_str().unwrap().to_string(),
                    )
                })
                .unwrap()
        };
        assert_eq!(role("core"), ("core".into(), "si".into()));
        assert_eq!(role("slab"), ("solid".into(), "si".into()));
        assert_eq!(role("heater"), ("solid".into(), "heater".into()));
        assert_eq!(layers.len(), 3, "blanket layers are not drawn layers");
        assert_eq!(v["cladding"]["zmax"].as_float(), Some(1.0));
        assert_eq!(v["substrate"]["box_um"].as_float(), Some(2.0));
        assert_eq!(v["light"]["mode"].as_str(), Some("path"));
        // the light enters at o1
        let src = v["light"]["source"].as_array().unwrap();
        assert_eq!(
            (src[0].as_float(), src[1].as_float()),
            (Some(-10.0), Some(0.0))
        );
        assert_eq!(v["camera"]["move"].as_str(), Some("orbit"));

        let f = NewFilm {
            name: "wave".into(),
            light: "field".into(),
            field: Some("through".into()),
            camera: Some("topdown".into()),
            ..Default::default()
        };
        let t = scene_text(&project(), &mmi_layout(), &mmi_stack(), &f).unwrap();
        let v: toml::Table = toml::from_str(&t).unwrap();
        assert_eq!(
            v["light"]["field"].as_str(),
            Some("../build/films/wave/field.npz")
        );
        assert!(
            v["light"].get("wavelength_nm").is_none(),
            "the field file has the wavelength"
        );
        let f = NewFilm {
            name: "x".into(),
            light: "path".into(),
            source: Some("o9".into()),
            ..Default::default()
        };
        assert!(
            format!(
                "{:#}",
                scene_text(&project(), &mmi_layout(), &mmi_stack(), &f).unwrap_err()
            )
            .contains("o2, o1")
        );
    }

    #[test]
    fn field_file_is_what_numpy_reads() {
        let ph = gamma_sim::results::FieldPhasor {
            monitor: "core".into(),
            component: "Ey".into(),
            axis: 2,
            offset: 0.11e-6,
            axes: [0, 1],
            u: vec![-1e-6, 0.0, 1e-6],
            v: vec![-0.5e-6, 0.5e-6],
            re: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            im: vec![0.5, -0.5, 0.25, -0.25, 0.0, 1.0],
            freq: 1.934e14,
            wavelength: 1.55e-6,
        };
        let bytes = field_npz(&ph, "through run 1: Ey");
        // every .npy header is padded to a multiple of 64 and the zip is well formed
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], b"PK\x05\x06");
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("field.npz");
        std::fs::write(&p, &bytes).unwrap();
        // numpy, where this machine has it, reads it as pic4D does
        let py = if cfg!(windows) { "python" } else { "python3" };
        let check = "import sys, numpy as np\n\
            d = np.load(sys.argv[1], allow_pickle=False)\n\
            E = d['E']\n\
            assert E.shape == (1, 3, 2) and E.dtype == np.complex64, (E.shape, E.dtype)\n\
            assert abs(E[0, 1, 0] - (3 + 0.25j)) < 1e-6 and abs(E[0, 2, 1] - (6 + 1j)) < 1e-6\n\
            assert list(d['u']) == [-1.0, 0.0, 1.0] and abs(d['v'][1] - 0.5) < 1e-12\n\
            assert str(d['plane']) == 'xy' and abs(float(d['offset_um']) - 0.11) < 1e-9\n\
            assert abs(float(d['wavelength_nm'][0]) - 1550.0) < 1e-6\n\
            assert str(d['label'][0]) == 'through run 1: Ey'\n\
            print('ok')";
        match gamma_core::process::command(py)
            .arg("-c")
            .arg(check)
            .arg(&p)
            .output()
        {
            Ok(o) if String::from_utf8_lossy(&o.stderr).contains("No module named 'numpy'") => {}
            Ok(o) => assert!(
                String::from_utf8_lossy(&o.stdout).contains("ok"),
                "{}",
                String::from_utf8_lossy(&o.stderr)
            ),
            Err(_) => {} // no Python here
        }
    }
}
