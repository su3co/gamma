//! # gamma-studies
//!
//! gamma's integration of external study engines, each through its command-line
//! program, so gamma builds and runs without them:
//!
//! * **atomsim**: structures and MEMS (mechanics, electrostatics,
//!   piezoelectricity, heat, acoustics). A study is a JSON file with a
//!   `model` and a `study`; `atomsim run FILE --out DIR` writes `meta.json`
//!   (scalars and small tables), the fields as `.npy` and a VTK file.
//! * **electronsim**: circuits. A study is a SPICE netlist with its
//!   analyses; `electronsim FILE --json OUT` writes every table.
//! * **dft**: crystal and slab studies in TOML. The gamma_dft helper runs
//!   Quantum ESPRESSO and phonopy and saves spectra and scalars in `meta.json`.
//!
//! [`Engine::find`] looks for a program (an environment variable, next to
//! gamma, then PATH), [`view`] says what a study file contains without
//! running it, [`Engine::run`] runs it into a folder of the project and
//! [`summarize`] turns the result into the plots and tables every gamma
//! client shows (the same shape as the quantum circuits' summaries).

pub mod dft;

use anyhow::{Context, Result, bail};
pub use gamma_quantum::Summary;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// An engine gamma runs studies with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Atomsim,
    Electronsim,
    Dft,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Kind> {
        match s {
            "atomsim" => Ok(Kind::Atomsim),
            "electronsim" => Ok(Kind::Electronsim),
            "dft" => Ok(Kind::Dft),
            other => {
                bail!("unknown engine {other:?}: a study is run by atomsim, electronsim or dft")
            }
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Atomsim => "atomsim",
            Kind::Electronsim => "electronsim",
            Kind::Dft => "dft",
        }
    }
    /// The environment variable that names the program.
    pub fn env(self) -> &'static str {
        match self {
            Kind::Atomsim => "GAMMA_ATOMSIM",
            Kind::Electronsim => "GAMMA_ELECTRONSIM",
            Kind::Dft => "GAMMA_QE_BIN",
        }
    }
    pub fn all() -> [Kind; 3] {
        [Kind::Atomsim, Kind::Electronsim, Kind::Dft]
    }
}

/// An installed engine.
#[derive(Clone, Debug)]
pub struct Engine {
    pub kind: Kind,
    pub program: PathBuf,
    python: Option<PathBuf>,
}

impl Engine {
    /// The program named by the engine's environment variable; else the one
    /// in the first of `folders` that has it (the project's Python
    /// environment, where `pip install` puts it, then gamma's own folder);
    /// else the one on PATH.
    pub fn find(kind: Kind, folders: &[PathBuf]) -> Option<Engine> {
        if kind == Kind::Dft {
            return dft::discover(folders, None);
        }
        if let Ok(p) = std::env::var(kind.env()) {
            let p = PathBuf::from(p);
            return p.is_file().then_some(Engine {
                kind,
                program: p,
                python: None,
            });
        }
        let path = std::env::var_os("PATH");
        Self::find_in(
            kind,
            folders
                .iter()
                .cloned()
                .chain(path.iter().flat_map(std::env::split_paths)),
        )
    }

    fn find_in(kind: Kind, folders: impl Iterator<Item = PathBuf>) -> Option<Engine> {
        let name = if cfg!(windows) {
            format!("{}.exe", kind.name())
        } else {
            kind.name().to_string()
        };
        folders
            .map(|d| d.join(&name))
            .find(|f| f.is_file())
            .map(|program| Engine {
                kind,
                program,
                python: None,
            })
    }

    /// The version the program reports (`atomsim 0.1.0` gives `0.1.0`).
    pub fn version(&self) -> Option<String> {
        if self.kind == Kind::Dft {
            return None;
        }
        let out = gamma_core::process::command(&self.program)
            .arg("--version")
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let first = text.lines().next()?;
        first
            .split_whitespace()
            .nth(1)
            .map(|v| v.trim_end_matches(':').to_string())
    }

    /// Run the study `file` and keep what it writes in `dir`: the result
    /// document as `results.json` (atomsim's scalars and small tables, or
    /// electronsim's tables), the program's output as `log.txt`, and for
    /// atomsim the fields under `fields/` (`.npy` arrays and a VTK file).
    /// Returns the result document.
    pub fn run(&self, file: &Path, dir: &Path, device: Option<&str>) -> Result<Value> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let results = dir.join("results.json");
        let mut cmd = gamma_core::process::command(&self.program);
        match self.kind {
            Kind::Dft => {
                if device.is_some_and(|d| !matches!(d, "cpu" | "auto" | "configured")) {
                    bail!("select the DFT execution backend with GAMMA_QE_PREFIX");
                }
                cmd = dft::helper(self.python.as_deref().context("DFT Python missing")?);
                if let Some(bin) = self.program.parent().filter(|p| !p.as_os_str().is_empty()) {
                    cmd.env("GAMMA_QE_BIN", bin);
                }
                cmd.arg("run").arg(file).arg("--out").arg(dir);
            }
            Kind::Atomsim => {
                cmd.arg("run")
                    .arg(file)
                    .arg("--out")
                    .arg(dir.join("fields"));
                if let Some(d) = device {
                    cmd.arg("--device").arg(d);
                }
            }
            Kind::Electronsim => {
                cmd.arg(file).arg("--json").arg(&results);
            }
        }
        let o = cmd
            .output()
            .with_context(|| format!("starting {}", self.program.display()))?;
        std::fs::write(
            dir.join("log.txt"),
            [o.stdout.as_slice(), o.stderr.as_slice()].concat(),
        )
        .ok();
        if !o.status.success() {
            let err = String::from_utf8_lossy(&o.stderr);
            let last = err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("no message");
            bail!(
                "{} failed: {}",
                self.kind.name(),
                last.trim().trim_start_matches("error: ")
            );
        }
        if self.kind == Kind::Atomsim {
            let meta = dir.join("fields").join("meta.json");
            std::fs::copy(&meta, &results)
                .with_context(|| format!("atomsim wrote no {}", meta.display()))?;
        }
        if self.kind == Kind::Dft {
            std::fs::copy(dir.join("meta.json"), &results).context("reading DFT metadata")?;
        }
        let text = std::fs::read_to_string(&results)
            .with_context(|| format!("{} wrote no {}", self.kind.name(), results.display()))?;
        serde_json::from_str(&text).with_context(|| format!("{} is not JSON", results.display()))
    }
}

/// What a study file contains, without running it.
pub fn view(kind: Kind, path: &Path) -> Result<Value> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(match kind {
        Kind::Atomsim => view_structure(
            &serde_json::from_str(&text)
                .with_context(|| format!("{} is not JSON", path.display()))?,
        ),
        Kind::Electronsim => view_netlist(&text),
        Kind::Dft => {
            let cfg: toml::Value = toml::from_str(&text)?;
            let v = json!(cfg);
            json!({"engine":"dft", "recognised":v["structure"].is_object(), "structure":v["structure"],
                   "calculations":v.get("calculations").cloned().unwrap_or(json!(["scf"])), "settings":v["settings"]})
        }
    })
}

fn view_structure(v: &Value) -> Value {
    let model = &v["model"];
    let study = &v["study"];
    let bodies: Vec<Value> = model["bodies"]
        .as_array()
        .map(|b| {
            b.iter()
                .map(|x| json!({"shape": x["type"], "material": x["material"]}))
                .collect()
        })
        .unwrap_or_default();
    let mut materials: Vec<String> = bodies
        .iter()
        .filter_map(|b| b["material"].as_str().map(String::from))
        .collect();
    materials.sort();
    materials.dedup();
    let names = |key: &str| -> Vec<Value> {
        study[key]
            .as_array()
            .map(|a| a.iter().filter_map(|t| t.get("name").cloned()).collect())
            .unwrap_or_default()
    };
    let count = |key: &str| study[key].as_array().map(|a| a.len()).unwrap_or(0);
    // what the study asks for, besides its boundary conditions
    let mut settings = Map::new();
    if let Some(o) = study.as_object() {
        for (k, val) in o {
            if val.is_number() || val.is_string() || val.is_boolean() {
                settings.insert(k.clone(), val.clone());
            }
        }
    }
    json!({
        "engine": "atomsim",
        "recognised": model.is_object() && study["type"].is_string(),
        "study": study["type"],
        "settings": settings,
        "grid": {"min": model["grid"]["min"], "max": model["grid"]["max"], "cell": model["grid"]["cell"]},
        "bodies": bodies,
        "materials": materials,
        "defined_materials": model["materials"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
        "terminals": names("terminals"),
        "fixed": count("fixed"),
        "loads": count("loads"),
        "keys": v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
    })
}

fn view_netlist(text: &str) -> Value {
    let mut lines: Vec<String> = vec![];
    for raw in text.lines().skip(1) {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('*') {
            continue;
        }
        if let Some(rest) = l.strip_prefix('+') {
            if let Some(last) = lines.last_mut() {
                last.push(' ');
                last.push_str(rest.trim());
                continue;
            }
        }
        lines.push(l.to_string());
    }
    let kinds = [
        ('r', "resistors"),
        ('c', "capacitors"),
        ('l', "inductors"),
        ('k', "couplings"),
        ('v', "voltage sources"),
        ('i', "current sources"),
        ('e', "controlled sources"),
        ('g', "controlled sources"),
        ('f', "controlled sources"),
        ('h', "controlled sources"),
        ('b', "formula sources"),
        ('t', "transmission lines"),
        ('y', "S-parameter blocks"),
        ('d', "diodes"),
        ('q', "bipolar transistors"),
        ('m', "MOSFETs"),
        ('s', "switches"),
        ('x', "subcircuit instances"),
    ];
    let mut counts: Vec<(&str, usize)> = vec![];
    let (mut subckts, mut models, mut analyses, mut includes, mut params) =
        (vec![], vec![], vec![], vec![], vec![]);
    let mut depth = 0usize;
    for l in &lines {
        let low = l.to_ascii_lowercase();
        let mut words = low.split_whitespace();
        let head = words.next().unwrap_or("");
        if head == ".subckt" {
            depth += 1;
            subckts.push(words.next().unwrap_or("").to_string());
        } else if head == ".ends" {
            depth = depth.saturating_sub(1);
        } else if head == ".model" {
            models.push(format!(
                "{} ({})",
                words.next().unwrap_or(""),
                words
                    .next()
                    .unwrap_or("")
                    .trim_matches(|c| c == '(' || c == ')')
            ));
        } else if head == ".include" || head == ".lib" {
            includes.push(
                l.split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .trim_matches('"')
                    .to_string(),
            );
        } else if head == ".param" {
            params.push(l[head.len()..].trim().to_string());
        } else if [".op", ".dc", ".ac", ".tran", ".noise", ".tf"].contains(&head) {
            analyses.push(l.clone());
        } else if !head.starts_with('.') && depth == 0 {
            if let Some((_, name)) = kinds.iter().find(|(c, _)| head.starts_with(*c)) {
                match counts.iter_mut().find(|(n, _)| n == name) {
                    Some(e) => e.1 += 1,
                    None => counts.push((name, 1)),
                }
            }
        }
    }
    json!({
        "engine": "electronsim",
        "recognised": !lines.is_empty(),
        "title": text.lines().next().unwrap_or("").trim(),
        "elements": counts.iter().map(|(n, c)| json!({"kind": n, "count": c})).collect::<Vec<_>>(),
        "subcircuits": subckts,
        "models": models,
        "parameters": params,
        "includes": includes,
        "analyses": analyses,
    })
}

fn num(v: f64) -> String {
    if v == 0.0 {
        "0".into()
    } else if v.abs() >= 1e5 || v.abs() < 1e-3 {
        format!("{v:.5e}")
    } else {
        format!("{v:.6}")
    }
}

/// Plots and tables of a result document. `run` is the folder of the run
/// (as [`Engine::run`] leaves it): with it, the curves kept as arrays
/// (probe responses, admittances) are drawn too.
pub fn summarize(kind: Kind, r: &Value, run: Option<&Path>) -> Summary {
    match kind {
        Kind::Atomsim => summarize_structure(r, run.map(|d| d.join("fields")).as_deref()),
        Kind::Electronsim => summarize_tables(r),
        Kind::Dft => dft::summary(r),
    }
}

fn numbers(v: &Value) -> Option<Vec<f64>> {
    let a = v.as_array()?;
    (!a.is_empty()).then_some(())?;
    a.iter().map(|x| x.as_f64()).collect()
}

/// Unit of a quantity atomsim reports, for titles and labels.
fn unit(key: &str) -> &'static str {
    match key {
        "mass" | "effective_mass" => "kg",
        "frequencies" | "frequencies_anchor" | "resonances" | "antiresonances" | "freqs" => "Hz",
        "capacitance" => "F",
        "charges" => "C",
        "currents" => "A",
        "energy" | "strain_energy" => "J",
        "max_displacement" | "displacement" | "control_position" => "m",
        "max_von_mises" => "Pa",
        "max_temperature" => "K",
        "power" | "heat" => "W",
        "resistance" => "ohm",
        "dt" | "stable_dt" | "seconds" => "s",
        "voltages" | "volts" => "V",
        "reaction" => "N",
        "film_stiffness" => "N/m",
        "participation" => "sqrt(kg)",
        _ => "",
    }
}

fn titled(key: &str) -> String {
    let label = key.replace('_', " ");
    match unit(key) {
        "" => label,
        u => format!("{label} ({u})"),
    }
}

/// A float64 array from a `.npy` file, little-endian in C order (what
/// atomsim writes): its shape and values.
pub fn read_npy(path: &Path) -> Result<(Vec<usize>, Vec<f64>)> {
    let b = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if b.len() < 12 || &b[..6] != b"\x93NUMPY" {
        bail!("{} is not a .npy file", path.display());
    }
    let (start, len) = if b[6] == 1 {
        (10, u16::from_le_bytes([b[8], b[9]]) as usize)
    } else {
        (12, u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize)
    };
    let head = String::from_utf8_lossy(b.get(start..start + len).context("short .npy header")?);
    if !head.contains("'<f8'") || !head.contains("'fortran_order': False") {
        bail!(
            "{}: only little-endian float64 arrays in C order are read",
            path.display()
        );
    }
    let shape: Vec<usize> = head
        .split("'shape': (")
        .nth(1)
        .and_then(|t| t.split(')').next())
        .context("no shape in the .npy header")?
        .split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    let data = &b[start + len..];
    let n: usize = shape.iter().product();
    if data.len() < 8 * n {
        bail!("{} is shorter than its shape says", path.display());
    }
    let values = data[..8 * n]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from_le_bytes(*c))
        .collect();
    Ok((shape, values))
}

const AXES: [&str; 3] = ["x", "y", "z"];

/// The shape of a `.npy` array and where its numbers start, from the head
/// of the file.
fn npy_header(path: &Path) -> Result<(Vec<usize>, u64)> {
    use std::io::Read;
    let mut head = vec![0u8; 4096];
    let mut f = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let got = f.read(&mut head)?;
    head.truncate(got);
    if head.len() < 12 || &head[..6] != b"\x93NUMPY" {
        bail!("{} is not a .npy file", path.display());
    }
    let (start, len) = if head[6] == 1 {
        (10, u16::from_le_bytes([head[8], head[9]]) as usize)
    } else {
        (
            12,
            u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize,
        )
    };
    let text = String::from_utf8_lossy(head.get(start..start + len).context("long .npy header")?);
    if !text.contains("'<f8'") || !text.contains("'fortran_order': False") {
        bail!(
            "{}: only little-endian float64 arrays in C order are read",
            path.display()
        );
    }
    let shape = text
        .split("'shape': (")
        .nth(1)
        .and_then(|t| t.split(')').next())
        .context("no shape in the .npy header")?
        .split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    Ok((shape, (start + len) as u64))
}

/// A field that an atomsim study left on its grid: an array with one value,
/// or one vector, per node or per element.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Field {
    /// The array (the file is `fields/<name>.npy`).
    pub name: String,
    /// `nodes` or `elements`.
    pub on: &'static str,
    /// Fields in the array: the modes of a modal study, else one.
    pub count: usize,
    /// What can be drawn of it: `value`, or `magnitude x y z` of a vector,
    /// with `re im` for a complex field.
    pub parts: Vec<&'static str>,
    pub unit: &'static str,
    /// Nodes or elements along x, y and z.
    pub size: [usize; 3],
    #[serde(skip)]
    components: usize,
    #[serde(skip)]
    complex: bool,
}

fn field_unit(name: &str) -> &'static str {
    match name {
        "u" | "displacement" | "u_re" | "u_im" => "m",
        "temperature" => "K",
        "potential" | "mode_potentials" | "phi" => "V",
        "pressure" => "Pa",
        "stress" | "von_mises" => "Pa",
        // mode shapes of unit modal mass
        "modes" => "1/sqrt(kg)",
        _ => "",
    }
}

/// The grid of a run (`fields/meta.json`): nodes along each axis and their
/// coordinates.
fn grid_of(fields: &Path) -> Result<([usize; 3], [Vec<f64>; 3])> {
    let text = std::fs::read_to_string(fields.join("meta.json")).map_err(|_| {
        anyhow::anyhow!("this run kept no fields on a grid (the runs of an atomsim study do)")
    })?;
    let meta: Value = serde_json::from_str(&text)?;
    let g = &meta["grid"];
    let coords = |k: &str| {
        numbers(&g[k]).with_context(|| format!("the grid of the run has no {k} coordinates"))
    };
    let xyz = [coords("x")?, coords("y")?, coords("z")?];
    Ok(([xyz[0].len(), xyz[1].len(), xyz[2].len()], xyz))
}

/// How an array lies on the grid: fields in it, whether on nodes, vector
/// components, complex.
fn lay(shape: &[usize], nodes: [usize; 3]) -> Option<(usize, bool, usize, bool)> {
    let elements = [
        nodes[0].checked_sub(1)?,
        nodes[1].checked_sub(1)?,
        nodes[2].checked_sub(1)?,
    ];
    for lead in 0..=1usize {
        if shape.len() < lead + 3 {
            continue;
        }
        let on_nodes = if shape[lead..lead + 3] == nodes {
            true
        } else if shape[lead..lead + 3] == elements {
            false
        } else {
            continue;
        };
        let count = if lead == 1 { shape[0] } else { 1 };
        // what follows the grid: nothing, the components of a vector, real and imaginary parts
        let (components, complex) = match shape[lead + 3..] {
            [] => (1, false),
            [3] => (3, false),
            [2] => (1, true),
            [3, 2] => (3, true),
            _ => continue,
        };
        return Some((count, on_nodes, components, complex));
    }
    None
}

/// The fields of a run of an atomsim study (`run` is the folder of the run).
pub fn fields(run: &Path) -> Vec<Field> {
    let dir = run.join("fields");
    let Ok((nodes, _)) = grid_of(&dir) else {
        return vec![];
    };
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map(|r| {
            r.flatten()
                .filter_map(|e| {
                    e.file_name()
                        .to_str()
                        .and_then(|n| n.strip_suffix(".npy"))
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut out = vec![];
    for name in names {
        let Ok((shape, _)) = npy_header(&dir.join(format!("{name}.npy"))) else {
            continue;
        };
        let Some((count, on_nodes, components, complex)) = lay(&shape, nodes) else {
            continue;
        };
        let mut parts: Vec<&'static str> = if components == 3 {
            vec!["magnitude", "x", "y", "z"]
        } else {
            vec!["value"]
        };
        if complex {
            parts = if components == 3 {
                vec!["magnitude", "x", "y", "z"]
            } else {
                vec!["magnitude", "re", "im"]
            };
        }
        let size = if on_nodes {
            nodes
        } else {
            [nodes[0] - 1, nodes[1] - 1, nodes[2] - 1]
        };
        out.push(Field {
            unit: field_unit(&name),
            name,
            on: if on_nodes { "nodes" } else { "elements" },
            count,
            parts,
            size,
            components,
            complex,
        });
    }
    out
}

/// One plane of a field: the values on a cut normal to `normal` (`x`, `y`
/// or `z`) through node or element `position` (the middle when not given),
/// of field `index` of the array (a mode), reduced to one number per point
/// by `part` (see [`Field::parts`]). Points outside the structure are
/// `null`. The document holds the two in-plane axes with their coordinates
/// (`u`, `v`), `values[v][u]`, the range and where the largest magnitude is.
pub fn field_slice(
    run: &Path,
    name: &str,
    index: usize,
    part: Option<&str>,
    normal: &str,
    position: Option<usize>,
) -> Result<Value> {
    use std::io::{Read, Seek, SeekFrom};
    let dir = run.join("fields");
    let (nodes, xyz) = grid_of(&dir)?;
    let all = fields(run);
    let field = all.iter().find(|f| f.name == name).with_context(|| {
        format!(
            "the run has no field {name:?}; its fields are {}",
            all.iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    if index >= field.count {
        bail!(
            "{name} holds {} fields: there is no number {index}",
            field.count
        );
    }
    let part = part.unwrap_or(field.parts[0]);
    if !field.parts.contains(&part) {
        bail!("{name} is drawn as one of: {}", field.parts.join(", "));
    }
    let a = AXES
        .iter()
        .position(|x| *x == normal)
        .context("the normal of a cut is x, y or z")?;
    let size = field.size;
    let k = position.unwrap_or(size[a] / 2);
    if k >= size[a] {
        bail!(
            "{name} has {} {} along {normal}: there is no number {k}",
            size[a],
            field.on
        );
    }
    // one field of the array: nx * ny * nz points of `per` numbers each
    let per = field.components * if field.complex { 2 } else { 1 };
    let points = size[0] * size[1] * size[2];
    let path = dir.join(format!("{name}.npy"));
    let (_, start) = npy_header(&path)?;
    let mut f = std::fs::File::open(&path)?;
    f.seek(SeekFrom::Start(start + (index * points * per * 8) as u64))?;
    let mut bytes = vec![0u8; points * per * 8];
    f.read_exact(&mut bytes)
        .with_context(|| format!("{} is shorter than its shape says", path.display()))?;
    let number =
        |i: usize| f64::from_le_bytes(bytes[8 * i..8 * i + 8].try_into().expect("eight bytes"));
    // the value drawn at one point
    let value = |p: usize| -> f64 {
        let c = |j: usize| -> (f64, f64) {
            if field.complex {
                (number(p * per + 2 * j), number(p * per + 2 * j + 1))
            } else {
                (number(p * per + j), 0.0)
            }
        };
        match (part, field.components) {
            ("value", _) => c(0).0,
            ("re", _) => c(0).0,
            ("im", _) => c(0).1,
            ("magnitude", n) => (0..n)
                .map(|j| c(j).0 * c(j).0 + c(j).1 * c(j).1)
                .sum::<f64>()
                .sqrt(),
            (axis, _) => {
                let j = AXES.iter().position(|x| *x == axis).unwrap_or(0);
                if field.complex {
                    (c(j).0 * c(j).0 + c(j).1 * c(j).1).sqrt()
                } else {
                    c(j).0
                }
            }
        }
    };
    // where the structure is: the fill of the elements (a node is inside when an element at it holds material)
    let fill: Option<Vec<f64>> = read_npy(&dir.join("fill.npy"))
        .ok()
        .and_then(|(shape, v)| (shape == [nodes[0] - 1, nodes[1] - 1, nodes[2] - 1]).then_some(v));
    let ne = [nodes[0] - 1, nodes[1] - 1, nodes[2] - 1];
    let inside = |i: [usize; 3]| -> bool {
        let Some(fill) = &fill else {
            return true;
        };
        let filled = |e: [usize; 3]| fill[(e[0] * ne[1] + e[1]) * ne[2] + e[2]] > 0.0;
        if field.on == "elements" {
            return filled(i);
        }
        // the up to eight elements at a node
        let span = |d: usize| (i[d].saturating_sub(1)..=i[d].min(ne[d] - 1)).collect::<Vec<_>>();
        span(0).iter().any(|&x| {
            span(1)
                .iter()
                .any(|&y| span(2).iter().any(|&z| filled([x, y, z])))
        })
    };
    // coordinates along an axis: the nodes, or the centres of the elements
    let coords = |d: usize| -> Vec<f64> {
        if field.on == "nodes" {
            xyz[d].clone()
        } else {
            xyz[d].windows(2).map(|w| 0.5 * (w[0] + w[1])).collect()
        }
    };
    let (ua, va) = match a {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let (mut lo, mut hi, mut peak) = (f64::INFINITY, f64::NEG_INFINITY, (0.0f64, [0usize; 2]));
    let mut rows = Vec::with_capacity(size[va]);
    for v in 0..size[va] {
        let mut row = Vec::with_capacity(size[ua]);
        for u in 0..size[ua] {
            let mut i = [0usize; 3];
            i[a] = k;
            i[ua] = u;
            i[va] = v;
            if !inside(i) {
                row.push(Value::Null);
                continue;
            }
            let x = value((i[0] * size[1] + i[1]) * size[2] + i[2]);
            lo = lo.min(x);
            hi = hi.max(x);
            if x.abs() >= peak.0 {
                peak = (x.abs(), [u, v]);
            }
            row.push(json!(x));
        }
        rows.push(Value::Array(row));
    }
    let (cu, cv) = (coords(ua), coords(va));
    let empty = !lo.is_finite();
    Ok(json!({
        "field": name, "index": index, "count": field.count, "part": part, "parts": field.parts, "unit": field.unit, "on": field.on,
        "normal": normal, "position": k, "positions": size[a], "at": coords(a)[k],
        "axes": [AXES[ua], AXES[va]], "u": cu, "v": cv, "values": rows,
        "min": if empty { Value::Null } else { json!(lo) }, "max": if empty { Value::Null } else { json!(hi) },
        "peak": if empty { Value::Null } else { json!({"value": peak.0, AXES[ua]: cu[peak.1[0]], AXES[va]: cv[peak.1[1]]}) },
    }))
}

/// Plots of the small arrays of a run that are curves, not fields: the
/// response at each probe of a harmonic or transient study, the admittance
/// of a piezoelectric one.
fn curves(r: &Value, fields: &Path, s: &mut Summary) {
    let freqs = numbers(&r["freqs"]);
    let mut files: Vec<PathBuf> = std::fs::read_dir(fields)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.sort();
    for f in files {
        let stem = f
            .file_stem()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_string();
        let is_curve = stem.starts_with("probe_") || stem == "admittance";
        if !is_curve || f.extension().and_then(|x| x.to_str()) != Some("npy") {
            continue;
        }
        // curves are small; a field that happens to carry such a name is not read
        if std::fs::metadata(&f)
            .map(|m| m.len() > 16 << 20)
            .unwrap_or(true)
        {
            continue;
        }
        let Ok((shape, v)) = read_npy(&f) else {
            continue;
        };
        let n = shape.first().copied().unwrap_or(0);
        if n < 2 {
            continue;
        }
        let name = stem.trim_start_matches("probe_");
        match (shape.as_slice(), &freqs) {
            // complex amplitude of the three displacement components at each frequency
            ([_, 3, 2], Some(fq)) if fq.len() == n => {
                let amp = |c: usize| -> Vec<f64> {
                    (0..n)
                        .map(|i| v[(i * 3 + c) * 2].hypot(v[(i * 3 + c) * 2 + 1]))
                        .collect()
                };
                let all: Vec<Vec<f64>> = (0..3).map(amp).collect();
                let top = all.iter().flatten().cloned().fold(0.0, f64::max);
                let series: Vec<Value> = all
                    .iter()
                    .enumerate()
                    .filter(|(_, y)| {
                        top > 0.0 && y.iter().cloned().fold(0.0, f64::max) > 1e-6 * top
                    })
                    .map(|(c, y)| json!({"name": AXES[c], "y": y}))
                    .collect();
                if !series.is_empty() {
                    s.plots.push(json!({"title": format!("probe {name}: displacement amplitude (m)"), "x": fq, "xlabel": "frequency (Hz)", "series": series}));
                }
            }
            // complex admittance at each frequency, in decibels
            ([_, 2], Some(fq)) if fq.len() == n && stem == "admittance" => {
                let y: Vec<f64> = (0..n)
                    .map(|i| 20.0 * v[2 * i].hypot(v[2 * i + 1]).max(1e-300).log10())
                    .collect();
                s.plots.push(json!({"title": "admittance (dB of 1 S)", "x": fq, "xlabel": "frequency (Hz)", "series": [{"name": "|Y|", "y": y}]}));
            }
            // the three displacement components at each time step
            ([_, 3], _) => {
                let time: Vec<f64> = match (numbers(&r["time"]), r["dt"].as_f64()) {
                    (Some(t), _) if t.len() == n => t,
                    (_, Some(dt)) => (0..n).map(|i| i as f64 * dt).collect(),
                    _ => (0..n).map(|i| i as f64).collect(),
                };
                let series: Vec<Value> = (0..3)
                    .map(|c| (c, (0..n).map(|i| v[i * 3 + c]).collect::<Vec<f64>>()))
                    .filter(|(_, y)| y.iter().any(|x| *x != 0.0))
                    .map(|(c, y)| json!({"name": AXES[c], "y": y}))
                    .collect();
                if !series.is_empty() {
                    s.plots.push(json!({"title": format!("probe {name}: displacement (m)"), "x": time, "xlabel": if r["dt"].is_number() || r["time"].is_array() { "time (s)" } else { "step" }, "series": series}));
                }
            }
            _ => {}
        }
    }
}

/// The columns of a list of records (the points of a bias sweep): numbers
/// and flags as they are, short lists and groups of numbers one level down.
fn columns(first: &Map<String, Value>) -> Vec<(String, Vec<String>)> {
    let mut cols = vec![];
    for (k, v) in first {
        if v.is_number() || v.is_boolean() {
            cols.push((k.replace('_', " "), vec![k.clone()]));
        } else if let Some(list) = numbers(v) {
            if list.len() <= 4 {
                for i in 0..list.len() {
                    cols.push((
                        format!("{} {}", k.replace('_', " "), i + 1),
                        vec![k.clone(), i.to_string()],
                    ));
                }
            }
        } else if let Some(o) = v.as_object() {
            for (kk, vv) in o {
                if vv.is_number() {
                    cols.push((
                        format!("{} {}", k.replace('_', " "), kk.replace('_', " ")),
                        vec![k.clone(), kk.clone()],
                    ));
                }
            }
        }
    }
    cols
}

fn cell(row: &Value, path: &[String]) -> String {
    let mut v = row;
    for p in path {
        v = match p.parse::<usize>() {
            Ok(i) if v.is_array() => &v[i],
            _ => &v[p.as_str()],
        };
    }
    v.as_f64().map(num).unwrap_or_else(|| match v {
        Value::Bool(b) => if *b { "yes" } else { "no" }.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn summarize_structure(r: &Value, fields: Option<&Path>) -> Summary {
    let mut s = Summary::default();
    let Some(o) = r.as_object() else { return s };
    let mut scalars: Vec<Vec<String>> = vec![];
    // the frequencies first, then the other tables in the order of their names
    let mut keys: Vec<&String> = o.keys().collect();
    keys.sort_by_key(|k| (k.as_str() != "frequencies", k.as_str()));
    for k in keys {
        let v = &o[k];
        let title = titled(k);
        // the axes of the curves, and the eigenvalues (the frequencies say the same)
        if matches!(k.as_str(), "freqs" | "time" | "lambda") {
            continue;
        }
        if k == "grid" {
            if let Some(n) = numbers(&v["nodes"]) {
                scalars.push(vec![
                    "grid nodes".into(),
                    n.iter()
                        .map(|x| format!("{x:.0}"))
                        .collect::<Vec<_>>()
                        .join(" x "),
                ]);
            }
        } else if let Some(x) = v.as_f64() {
            scalars.push(vec![title, num(x)]);
        } else if let Some(b) = v.as_bool() {
            scalars.push(vec![title, if b { "yes" } else { "no" }.to_string()]);
        } else if let Some(t) = v.as_str() {
            scalars.push(vec![title, t.to_string()]);
        } else if let Some(list) = numbers(v) {
            if list.len() <= 3 && k != "frequencies" {
                // a vector (a reaction force, a position)
                scalars.push(vec![
                    title,
                    list.iter().map(|x| num(*x)).collect::<Vec<_>>().join(", "),
                ]);
            } else if list.len() <= 24 {
                s.tables.push(json!({"title": title, "rows": list.iter().enumerate().map(|(i, x)| vec![format!("{}", i + 1), num(*x)]).collect::<Vec<_>>()}));
            } else {
                s.plots.push(json!({"title": title, "x": (0..list.len()).collect::<Vec<_>>(), "xlabel": "index", "series": [{"name": k, "y": list}]}));
            }
        } else if let Some(rows) = v.as_array() {
            if let Some(m) = rows.iter().map(numbers).collect::<Option<Vec<_>>>() {
                if m.len() > 6 && m.iter().all(|row| row.len() == 2) {
                    // a curve as pairs: the equilibrium curve of a pull-in study is (displacement, voltage factor)
                    let (xl, name) = if k == "curve" {
                        ("displacement of the control point (m)", "voltage factor")
                    } else {
                        ("first column", k.as_str())
                    };
                    s.plots.push(json!({"title": if k == "curve" { "equilibrium curve".to_string() } else { title }, "x": m.iter().map(|p| p[0]).collect::<Vec<_>>(), "xlabel": xl, "series": [{"name": name, "y": m.iter().map(|p| p[1]).collect::<Vec<_>>()}]}));
                } else if m.len() <= 12 && m.iter().all(|row| row.len() <= 12) {
                    // a matrix (capacitance, effective masses); entries that are
                    // rounding noise beside the largest are written as zero
                    let top = m.iter().flatten().fold(0.0f64, |a, x| a.max(x.abs()));
                    let clean = |x: f64| if x.abs() < 1e-12 * top { 0.0 } else { x };
                    s.tables.push(json!({"title": title, "rows": m.iter().map(|row| row.iter().map(|x| num(clean(*x))).collect::<Vec<_>>()).collect::<Vec<_>>()}));
                }
            } else if rows.iter().all(|x| x.is_string()) && rows.len() <= 16 {
                scalars.push(vec![
                    title,
                    rows.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ]);
            } else if let Some(first) = rows.first().and_then(|x| x.as_object()) {
                let cols = columns(first);
                if !cols.is_empty() && rows.iter().all(|x| x.is_object()) {
                    let mut t = vec![cols.iter().map(|c| c.0.clone()).collect::<Vec<_>>()];
                    for row in rows {
                        t.push(cols.iter().map(|c| cell(row, &c.1)).collect());
                    }
                    s.tables.push(json!({"title": title, "rows": t}));
                }
            }
        }
    }
    if !scalars.is_empty() {
        s.tables
            .insert(0, json!({"title": "result", "rows": scalars}));
    }
    if let Some(f) = fields {
        curves(r, f, &mut s);
    }
    s
}

/// The signals of a table to draw, at most eight: those the netlist asks
/// for (`.print`, `.plot`, `.save`, `.probe`) when it names any of this
/// table; else the signals of the circuit itself (not those inside
/// subcircuits or devices) whose name starts with `prefix`, the ones that
/// vary most over the sweep (`spread`) first.
fn pick(
    names: &[String],
    asked: &[String],
    prefix: &str,
    spread: &dyn Fn(usize) -> f64,
) -> Vec<usize> {
    let wanted: Vec<usize> = (0..names.len())
        .filter(|&i| names[i].starts_with(prefix))
        .filter(|&i| asked.iter().any(|a| a.eq_ignore_ascii_case(&names[i])))
        .collect();
    if !wanted.is_empty() {
        return wanted.into_iter().take(8).collect();
    }
    let mut own: Vec<(usize, f64)> = (0..names.len())
        .filter(|&i| names[i].starts_with(prefix) && !names[i].contains(['.', '#']))
        .map(|i| (i, spread(i)))
        .filter(|(_, v)| v.is_finite())
        .collect();
    if own.len() > 8 {
        own.sort_by(|a, b| b.1.total_cmp(&a.1));
        own.truncate(8);
        own.sort_by_key(|x| x.0);
    }
    own.into_iter().map(|x| x.0).collect()
}

fn summarize_tables(r: &Value) -> Summary {
    let mut s = Summary::default();
    let asked: Vec<String> = r["outputs"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    for t in r["tables"].as_array().cloned().unwrap_or_default() {
        let kind = t["kind"].as_str().unwrap_or("");
        let names: Vec<String> = t["names"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let sweep = numbers(&t["sweep"]).unwrap_or_default();
        let row = |i: usize| numbers(&t["data"][i]).unwrap_or_default();
        let imag = |i: usize| numbers(&t["imag"][i]);
        // magnitude in decibels of a complex signal
        let db = |i: usize| -> Vec<f64> {
            let (re, im) = (row(i), imag(i).unwrap_or_default());
            re.iter()
                .enumerate()
                .map(|(k, a)| {
                    20.0 * a
                        .hypot(im.get(k).copied().unwrap_or(0.0))
                        .max(1e-300)
                        .log10()
                })
                .collect()
        };
        let range = |y: &[f64]| {
            y.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
                - y.iter().cloned().fold(f64::INFINITY, f64::min)
        };
        match kind {
            "op" | "tf" => {
                // the circuit's own signals; those inside subcircuits are counted
                let inner = |n: &String| kind == "op" && n.contains(['.', '#']);
                let mut rows: Vec<Vec<String>> = names
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| !inner(n))
                    .map(|(i, n)| {
                        vec![
                            n.clone(),
                            row(i).first().map(|x| num(*x)).unwrap_or_default(),
                        ]
                    })
                    .collect();
                let hidden = names.iter().filter(|n| inner(n)).count();
                if hidden > 0 {
                    rows.push(vec![
                        "inside subcircuits".into(),
                        format!("{hidden} more signals"),
                    ]);
                }
                s.tables.push(json!({"title": if kind == "op" { "operating point" } else { "transfer function" }, "rows": rows}));
            }
            "pz" => {
                // poles and zeros of a transfer function, in rad/s, with their frequency in Hz
                let mut rows = vec![vec![
                    String::new(),
                    "real (rad/s)".to_string(),
                    "imaginary (rad/s)".to_string(),
                    "|s| / 2 pi (Hz)".to_string(),
                ]];
                for (i, n) in names.iter().enumerate() {
                    let (re, im) = (
                        row(i).first().copied().unwrap_or(0.0),
                        imag(i).and_then(|v| v.first().copied()).unwrap_or(0.0),
                    );
                    rows.push(vec![
                        n.clone(),
                        num(re),
                        num(im),
                        num(re.hypot(im) / (2.0 * std::f64::consts::PI)),
                    ]);
                }
                if let Some(g) = t["meta"]["gain"].as_f64() {
                    rows.push(vec![
                        "gain at zero frequency".into(),
                        num(g),
                        String::new(),
                        String::new(),
                    ]);
                }
                s.tables
                    .push(json!({"title": "poles and zeros", "rows": rows}));
            }
            "ac" | "sp" => {
                // magnitudes in decibels against the decimal logarithm of the frequency
                let x: Vec<f64> = sweep.iter().map(|f| f.max(1e-300).log10()).collect();
                let chosen: Vec<usize> = if kind == "sp" {
                    (0..names.len()).take(8).collect()
                } else {
                    // a signal that is zero at every frequency says nothing
                    pick(&names, &asked, "v(", &|i| {
                        let y = db(i);
                        if y.iter().all(|v| *v < -5000.0) {
                            f64::NAN
                        } else {
                            range(&y)
                        }
                    })
                };
                let series: Vec<Value> = chosen
                    .iter()
                    .map(|&i| json!({"name": names[i], "y": db(i)}))
                    .collect();
                if !series.is_empty() {
                    s.plots.push(json!({"title": if kind == "ac" { "frequency response (dB)" } else { "S-parameters (dB)" }, "x": x, "xlabel": "log10 of the frequency (Hz)", "series": series}));
                }
            }
            "noise" => {
                let x: Vec<f64> = sweep.iter().map(|f| f.max(1e-300).log10()).collect();
                let series: Vec<Value> = names.iter().enumerate().filter(|(_, n)| *n == "onoise" || *n == "inoise").map(|(i, n)| json!({"name": if n == "onoise" { "at the output" } else { "referred to the input" }, "y": row(i).iter().map(|v| v.max(1e-300).log10()).collect::<Vec<_>>()})).collect();
                s.plots.push(json!({"title": "noise density (log10 of V^2/Hz)", "x": x, "xlabel": "log10 of the frequency (Hz)", "series": series}));
                let mut rows = vec![];
                for (k, label) in [
                    ("total_output", "integrated at the output (V^2)"),
                    ("total_input", "integrated, referred to the input"),
                ] {
                    if let Some(v) = t["meta"][k].as_f64() {
                        rows.push(vec![label.to_string(), num(v)]);
                    }
                }
                if !rows.is_empty() {
                    s.tables.push(json!({"title": "noise", "rows": rows}));
                }
            }
            _ => {
                // dc and transient: voltages on one plot, currents on another
                let xlabel = t["sweep_name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .unwrap_or("point")
                    .to_string();
                for (prefix, title) in [("v(", "voltages (V)"), ("i(", "currents (A)")] {
                    let series: Vec<Value> = pick(&names, &asked, prefix, &|i| range(&row(i)))
                        .into_iter()
                        .map(|i| json!({"name": names[i], "y": row(i)}))
                        .collect();
                    if !series.is_empty() {
                        s.plots.push(json!({"title": format!("{kind}: {title}"), "x": sweep, "xlabel": xlabel, "series": series}));
                    }
                }
            }
        }
    }
    if let Some(w) = r["warnings"].as_array().filter(|w| !w.is_empty()) {
        s.tables.push(json!({"title": "warnings", "rows": w.iter().map(|x| vec![x.as_str().unwrap_or("").to_string()]).collect::<Vec<_>>()}));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_structure_study_is_described_and_its_result_summarised() {
        let spec = json!({"model": {"grid": {"min": [0, 0, 0], "max": [1e-4, 1e-5, 2e-6], "cell": [5e-6, 5e-6, 1e-6]}, "materials": {"soft": {}},
            "bodies": [{"type": "box", "min": [0, 0, 0], "max": [1e-4, 1e-5, 2e-6], "material": "polysilicon"}, {"type": "box", "material": "soft"}]},
            "study": {"type": "bias", "n_modes": 3, "fixed": [{}], "terminals": [{"name": "mass"}, {"name": "plate"}]}});
        let v = view_structure(&spec);
        assert_eq!(v["study"], "bias");
        assert_eq!(v["recognised"], true);
        assert_eq!(v["materials"], json!(["polysilicon", "soft"]));
        assert_eq!(v["terminals"], json!(["mass", "plate"]));
        assert_eq!(v["fixed"], 1);
        assert_eq!(v["settings"]["n_modes"], 3);
        let result = json!({"device": "cpu", "mass": 4.64e-12, "found": true, "reaction": [0.0, 0.0, -1e-9], "frequencies": [269839.9, 1337110.6], "lambda": [2.9e12, 7.1e13], "grid": {"nodes": [21, 3, 3]}, "capacitance": [[1e-15, -1e-15], [-1e-15, 1e-15]],
            "curve": [[0.0, 0.0], [1e-7, 46.5], [2e-7, 63.0], [3e-7, 74.1], [4e-7, 81.9], [5e-7, 87.0], [6e-7, 90.3], [7e-7, 92.1]],
            "bias": [{"scale": 5.0, "pulled_in": false, "max_displacement": 1e-9, "frequencies": [4.2e5, 1.1e6], "capacitance": [[1.0, 2.0], [3.0, 4.0]], "motional": {"rm": 2.5e6, "c0": 9e-15}},
                     {"scale": 10.0, "pulled_in": true, "max_displacement": 4e-9, "frequencies": [4.1e5, 1.1e6], "capacitance": [[1.0, 2.0], [3.0, 4.0]], "motional": {"rm": 6e5, "c0": 9e-15}}]});
        let s = summarize(Kind::Atomsim, &result, None);
        let titles: Vec<&str> = s
            .tables
            .iter()
            .map(|t| t["title"].as_str().unwrap())
            .collect();
        // the scalars, then the frequencies, then the rest by name; the eigenvalues are left out
        assert_eq!(
            titles,
            ["result", "frequencies (Hz)", "bias", "capacitance (F)"]
        );
        let scalar = |k: &str| {
            s.tables[0]["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r[0] == k)
                .map(|r| r[1].as_str().unwrap().to_string())
        };
        assert_eq!(scalar("grid nodes").as_deref(), Some("21 x 3 x 3"));
        assert_eq!(scalar("found").as_deref(), Some("yes"));
        assert_eq!(scalar("mass (kg)").as_deref(), Some("4.64000e-12"));
        assert_eq!(scalar("reaction (N)").as_deref(), Some("0, 0, -1.00000e-9"));
        // the points of the bias sweep: numbers, flags, short lists and groups; not the matrices
        let bias = &s.tables[2]["rows"];
        assert_eq!(
            bias[0],
            json!([
                "frequencies 1",
                "frequencies 2",
                "max displacement",
                "motional c0",
                "motional rm",
                "pulled in",
                "scale"
            ])
        );
        assert_eq!(bias[2][5], "yes");
        assert_eq!(bias[2][4], "6.00000e5");
        // the equilibrium curve of a pull-in study is drawn
        assert_eq!(s.plots.len(), 1);
        assert_eq!(s.plots[0]["title"], "equilibrium curve");
        assert_eq!(s.plots[0]["series"][0]["y"][7], 92.1);
    }

    fn write_npy(path: &Path, shape: &[usize], values: &[f64]) {
        let dims = shape.iter().map(|d| format!("{d}, ")).collect::<String>();
        let mut head = format!("{{'descr': '<f8', 'fortran_order': False, 'shape': ({dims}), }}");
        while (10 + head.len() + 1) % 64 != 0 {
            head.push(' ');
        }
        head.push('\n');
        let mut b = b"\x93NUMPY\x01\x00".to_vec();
        b.extend((head.len() as u16).to_le_bytes());
        b.extend(head.as_bytes());
        for v in values {
            b.extend(v.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn curves_kept_as_arrays_are_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let fields = dir.path().join("fields");
        std::fs::create_dir_all(&fields).unwrap();
        // a harmonic probe: three frequencies, the z component moves (3 + 4j, then 0, then 1)
        let mut v = vec![0.0; 18];
        v[4] = 3.0;
        v[5] = 4.0;
        v[16] = 1.0;
        write_npy(&fields.join("probe_tip.npy"), &[3, 3, 2], &v);
        write_npy(
            &fields.join("admittance.npy"),
            &[3, 2],
            &[1.0, 0.0, 0.0, 10.0, 0.1, 0.0],
        );
        write_npy(&fields.join("displacement.npy"), &[2, 2, 2, 3], &[0.0; 24]);
        let (shape, values) = read_npy(&fields.join("probe_tip.npy")).unwrap();
        assert_eq!((shape, values[5]), (vec![3, 3, 2], 4.0));
        let r = json!({"freqs": [1e3, 2e3, 3e3]});
        let s = summarize(Kind::Atomsim, &r, Some(dir.path()));
        let titles: Vec<&str> = s
            .plots
            .iter()
            .map(|p| p["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            titles,
            [
                "admittance (dB of 1 S)",
                "probe tip: displacement amplitude (m)"
            ]
        );
        assert_eq!(s.plots[0]["series"][0]["y"], json!([0.0, 20.0, -20.0]));
        // only the component that moves, as an amplitude against the frequency
        assert_eq!(
            s.plots[1]["series"],
            json!([{"name": "z", "y": [5.0, 0.0, 1.0]}])
        );
        assert_eq!(s.plots[1]["x"], json!([1e3, 2e3, 3e3]));
        // a transient probe: displacement against time
        write_npy(
            &fields.join("probe_tip.npy"),
            &[2, 3],
            &[0.0, 0.0, 0.0, 1e-9, 0.0, 0.0],
        );
        std::fs::remove_file(fields.join("admittance.npy")).unwrap();
        let s = summarize(Kind::Atomsim, &json!({"dt": 1e-8}), Some(dir.path()));
        assert_eq!(s.plots[0]["title"], "probe tip: displacement (m)");
        assert_eq!(s.plots[0]["x"], json!([0.0, 1e-8]));
        assert_eq!(
            s.plots[0]["series"],
            json!([{"name": "x", "y": [0.0, 1e-9]}])
        );
        assert!(read_npy(&dir.path().join("none.npy")).is_err());
    }

    #[test]
    fn a_netlist_is_described_and_its_tables_summarised() {
        let v = view_netlist(
            "filter\n* comment\n.param c=1n\n.subckt amp in out\nR1 in out 1k\n.ends\nV1 in 0 ac 1\nR1 in out 1k\nC1 out 0 {c}\nX1 out o2 amp\nT1 o2 0 o3 0 z0=50\n+ td=1n\n.model dm d (is=1e-14)\n.ac dec 10 1k 1meg\n.end\n",
        );
        assert_eq!(v["title"], "filter");
        assert_eq!(v["subcircuits"], json!(["amp"]));
        assert_eq!(v["analyses"], json!([".ac dec 10 1k 1meg"]));
        let count = |kind: &str| {
            v["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["kind"] == kind)
                .map(|e| e["count"].as_u64().unwrap())
        };
        // the resistor inside the subcircuit is not an element of the circuit
        assert_eq!(count("resistors"), Some(1));
        assert_eq!(count("transmission lines"), Some(1));
        assert_eq!(count("subcircuit instances"), Some(1));
        let tables = json!({"warnings": ["x"], "tables": [
            {"kind": "op", "names": ["v(out)", "v(x1.inner)", "i(v1)"], "sweep": [0.0], "sweep_name": "", "data": [[0.5], [0.1], [-1e-3]]},
            {"kind": "ac", "names": ["v(in)", "v(out)", "v(quiet)", "i(v1)"], "sweep": [1e3, 1e4], "sweep_name": "frequency", "data": [[1.0, 1.0], [1.0, 0.0], [0.0, 0.0], [0.0, 0.0]], "imag": [[0.0, 0.0], [0.0, 0.1], [0.0, 0.0], [0.0, 0.0]]},
            {"kind": "tran", "names": ["v(out)", "v(x1#anode)", "i(v1)"], "sweep": [0.0, 1e-6], "sweep_name": "time", "data": [[0.0, 1.0], [0.0, 0.0], [0.0, 1e-3]]},
            {"kind": "noise", "names": ["onoise", "inoise"], "sweep": [1e3, 1e4], "sweep_name": "frequency", "data": [[1e-16, 1e-18], [1e-14, 1e-14]], "meta": {"total_output": 2.5e-13, "total_input": 9e-11}},
            {"kind": "pz", "names": ["pole1", "zero1"], "sweep": [0.0], "sweep_name": "", "data": [[-1000.0], [5e9]], "imag": [[0.0], [0.0]], "meta": {"poles": 1, "zeros": 1, "gain": -10.0}}]});
        let s = summarize(Kind::Electronsim, &tables, None);
        assert_eq!(s.tables[0]["rows"][0], json!(["v(out)", "0.500000"]));
        assert_eq!(
            s.tables[0]["rows"][2],
            json!(["inside subcircuits", "1 more signals"])
        );
        // the node that is zero at every frequency is not drawn
        let drawn: Vec<&str> = s.plots[0]["series"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap())
            .collect();
        assert_eq!(drawn, ["v(in)", "v(out)"]);
        assert!((s.plots[0]["series"][1]["y"][1].as_f64().unwrap() + 20.0).abs() < 1e-9);
        assert_eq!(s.plots[1]["title"], "tran: voltages (V)");
        assert_eq!(
            s.plots[1]["series"].as_array().unwrap().len(),
            1,
            "internal nodes are left out"
        );
        assert_eq!(s.plots[2]["title"], "tran: currents (A)");
        assert_eq!(s.plots[3]["series"][0]["y"][0], -16.0);
        assert_eq!(s.tables[1]["title"], "noise");
        assert_eq!(s.tables[2]["title"], "poles and zeros");
        assert_eq!(s.tables[2]["rows"][1][0], "pole1");
        assert_eq!(s.tables[2]["rows"][1][3], "159.154943");
        assert_eq!(s.tables[2]["rows"][3][0], "gain at zero frequency");
        assert_eq!(s.tables.last().unwrap()["title"], "warnings");
        // a netlist that names its outputs gets those
        let mut asked = tables.clone();
        asked["outputs"] = json!(["V(OUT)", "i(v1)"]);
        let s = summarize(Kind::Electronsim, &asked, None);
        let drawn: Vec<&str> = s.plots[0]["series"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap())
            .collect();
        assert_eq!(drawn, ["v(out)"]);
        // more than eight signals: the eight that vary most, in the order of the netlist
        let names: Vec<String> = (0..12).map(|i| format!("v(n{i})")).collect();
        let data: Vec<Vec<f64>> = (0..12).map(|i| vec![0.0, i as f64]).collect();
        let many = json!({"tables": [{"kind": "tran", "names": names, "sweep": [0.0, 1.0], "sweep_name": "time", "data": data}]});
        let s = summarize(Kind::Electronsim, &many, None);
        let drawn: Vec<&str> = s.plots[0]["series"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            drawn,
            [
                "v(n4)", "v(n5)", "v(n6)", "v(n7)", "v(n8)", "v(n9)", "v(n10)", "v(n11)"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn engines_are_found_by_their_variable_and_run() {
        // a stand-in program that writes what atomsim writes (a shell script)
        let dir = tempfile::tempdir().unwrap();
        let prog = dir.path().join("atomsim");
        std::fs::write(&prog, "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'atomsim 9.9.9'; exit 0; fi\nmkdir -p \"$4\" && echo '{\"mass\": 2.5, \"device\": \"'\"$6\"'\"}' > \"$4/meta.json\"\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        // the first folder that has the program gives it: an environment without it is passed over
        let empty = tempfile::tempdir().unwrap();
        let folders = [empty.path().to_path_buf(), dir.path().to_path_buf()];
        let e = Engine::find_in(Kind::Atomsim, folders.iter().cloned()).unwrap();
        assert_eq!(e.program, prog);
        assert!(Engine::find_in(Kind::Electronsim, folders.iter().cloned()).is_none());
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("atomsim"), "").unwrap();
        let first = [other.path().to_path_buf(), dir.path().to_path_buf()];
        assert_eq!(
            Engine::find_in(Kind::Atomsim, first.iter().cloned())
                .unwrap()
                .program,
            other.path().join("atomsim")
        );
        assert_eq!(e.version().as_deref(), Some("9.9.9"));
        let study = dir.path().join("s.json");
        std::fs::write(&study, "{}").unwrap();
        let r = e.run(&study, &dir.path().join("run"), Some("cpu")).unwrap();
        assert_eq!(r["mass"], 2.5);
        assert_eq!(r["device"], "cpu");
        assert!(dir.path().join("run").join("log.txt").is_file());
        assert!(dir.path().join("run").join("results.json").is_file());
        assert!(Kind::parse("spice").is_err());
    }

    #[test]
    fn fields_of_a_run_are_listed_and_cut() {
        // a grid of 3 x 4 x 2 nodes (2 x 3 x 1 elements), one element empty
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("fields");
        std::fs::create_dir_all(&f).unwrap();
        std::fs::write(f.join("meta.json"), r#"{"grid": {"nodes": [3, 4, 2], "elements": [2, 3, 1], "x": [0, 1e-6, 2e-6], "y": [0, 1e-6, 2e-6, 3e-6], "z": [0, 5e-7]}, "mass": 1.0}"#).unwrap();
        // the element at (1, 2, 0) holds no material
        let fill: Vec<f64> = (0..6).map(|e| if e == 5 { 0.0 } else { 1.0 }).collect();
        write_npy(&f.join("fill.npy"), &[2, 3, 1], &fill);
        // a displacement u = (x index, 10 y index, 100 z index) and two modes: the second is twice the first
        let node = |i: usize| [(i / 8) as f64, ((i / 2) % 4) as f64, (i % 2) as f64];
        let u: Vec<f64> = (0..24)
            .flat_map(|i| [node(i)[0], 10.0 * node(i)[1], 100.0 * node(i)[2]])
            .collect();
        write_npy(&f.join("u.npy"), &[3, 4, 2, 3], &u);
        let modes: Vec<f64> = u
            .iter()
            .copied()
            .chain(u.iter().map(|x| -2.0 * x))
            .collect();
        write_npy(&f.join("modes.npy"), &[2, 3, 4, 2, 3], &modes);
        // a complex pressure on the nodes, and a curve that is no field
        let p: Vec<f64> = (0..24)
            .flat_map(|i| [3.0 * i as f64, 4.0 * i as f64])
            .collect();
        write_npy(&f.join("pressure.npy"), &[3, 4, 2, 2], &p);
        write_npy(&f.join("time.npy"), &[7], &[0.0; 7]);

        let all = fields(d.path());
        let names: Vec<&str> = all.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["fill", "modes", "pressure", "u"]);
        let by = |n: &str| all.iter().find(|x| x.name == n).unwrap();
        assert_eq!(
            (by("fill").on, by("fill").size, by("fill").parts.clone()),
            ("elements", [2, 3, 1], vec!["value"])
        );
        assert_eq!(
            (by("modes").count, by("modes").on, by("modes").parts.clone()),
            (2, "nodes", vec!["magnitude", "x", "y", "z"])
        );
        assert_eq!(
            (
                by("pressure").parts.clone(),
                by("pressure").unit,
                by("u").unit
            ),
            (vec!["magnitude", "re", "im"], "Pa", "m")
        );

        // the top plane of the displacement, its y component: 10 times the y index, x along u
        let s = field_slice(d.path(), "u", 0, Some("y"), "z", Some(1)).unwrap();
        assert_eq!(
            (s["axes"].clone(), s["at"].as_f64(), s["positions"].as_u64()),
            (json!(["x", "y"]), Some(5e-7), Some(2))
        );
        assert_eq!(s["u"].as_array().unwrap().len(), 3);
        assert_eq!(s["values"][2], json!([20.0, 20.0, 20.0]));
        // the node at the far corner touches only the empty element: outside the structure
        assert_eq!(s["values"][3], json!([30.0, 30.0, null]));
        assert_eq!(
            (s["min"].as_f64(), s["max"].as_f64()),
            (Some(0.0), Some(30.0))
        );
        // the magnitude by default, and where it is largest
        let s = field_slice(d.path(), "u", 0, None, "z", Some(1)).unwrap();
        assert_eq!(s["part"], "magnitude");
        assert!((s["max"].as_f64().unwrap() - (1.0f64 + 900.0 + 10000.0).sqrt()).abs() < 1e-9);
        assert_eq!(
            (s["peak"]["x"].as_f64(), s["peak"]["y"].as_f64()),
            (Some(1e-6), Some(3e-6))
        );
        // the second mode, cut normal to x in the middle
        let s = field_slice(d.path(), "modes", 1, Some("x"), "x", None).unwrap();
        assert_eq!(
            (s["position"].as_u64(), s["axes"].clone()),
            (Some(1), json!(["y", "z"]))
        );
        assert_eq!(s["values"][0][0], json!(-2.0));
        // a complex field: magnitude 5 i, real part 3 i
        let s = field_slice(d.path(), "pressure", 0, None, "y", Some(0)).unwrap();
        assert_eq!(s["values"][1][2], json!(5.0 * 17.0));
        let s = field_slice(d.path(), "pressure", 0, Some("re"), "y", Some(0)).unwrap();
        assert_eq!(s["values"][1][2], json!(3.0 * 17.0));
        // an element field: the empty element is outside
        let s = field_slice(d.path(), "fill", 0, None, "z", None).unwrap();
        assert_eq!(
            (s["on"].clone(), s["values"][2].clone()),
            (json!("elements"), json!([1.0, null]))
        );
        assert_eq!(s["u"], json!([5e-7, 1.5e-6]));
        // what is asked for and is not there
        for (name, index, part, normal, position, says) in [
            (
                "stress",
                0,
                None,
                "z",
                None,
                "no field \"stress\"; its fields are fill, modes, pressure, u",
            ),
            ("modes", 2, None, "z", None, "holds 2 fields"),
            ("u", 0, Some("re"), "z", None, "magnitude, x, y, z"),
            ("u", 0, None, "w", None, "x, y or z"),
            ("u", 0, None, "z", Some(2), "there is no number 2"),
        ] {
            let e = field_slice(d.path(), name, index, part, normal, position)
                .unwrap_err()
                .to_string();
            assert!(e.contains(says), "{e}");
        }
        // a run without fields (an electronsim study) has none
        assert!(fields(&d.path().join("elsewhere")).is_empty());
    }
}
