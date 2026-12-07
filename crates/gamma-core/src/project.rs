//! The project folder and its manifest, `gamma.toml`.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "gamma.toml";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub project: ProjectMeta,
    #[serde(default)]
    pub python: PythonCfg,
    #[serde(default)]
    pub layout: Option<LayoutCfg>,
    #[serde(default, rename = "simulation", skip_serializing_if = "Vec::is_empty")]
    pub simulations: Vec<SimCfg>,
    #[serde(default, rename = "circuit", skip_serializing_if = "Vec::is_empty")]
    pub circuits: Vec<CircuitCfg>,
    #[serde(default, rename = "study", skip_serializing_if = "Vec::is_empty")]
    pub studies: Vec<StudyCfg>,
    #[serde(default, rename = "film", skip_serializing_if = "Vec::is_empty")]
    pub films: Vec<FilmCfg>,
    #[serde(default, rename = "remote", skip_serializing_if = "Vec::is_empty")]
    pub remotes: Vec<RemoteCfg>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PythonCfg {
    /// Interpreter used to run generators, relative to the project or on PATH.
    #[serde(default = "default_python")]
    pub interpreter: String,
}

fn default_python() -> String {
    "python3".into()
}

impl Default for PythonCfg {
    fn default() -> Self {
        PythonCfg {
            interpreter: default_python(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LayoutCfg {
    /// GDS file the viewers read (usually generated).
    pub gds: String,
    /// Script that writes the GDS (and ports), run with the project interpreter.
    #[serde(default)]
    pub generator: Option<String>,
    /// Ports JSON written by the generator (`[{name, x, y, width, orientation, layer}]`).
    #[serde(default)]
    pub ports: Option<String>,
    /// Top cell; default: the cell no other cell references (largest if several).
    #[serde(default)]
    pub top: Option<String>,
    /// Layer stack file.
    #[serde(default = "default_stack")]
    pub stack: String,
    /// gdsfactory PDK the layout uses: the Python module that holds its `PDK`
    /// (`cspdk.si220`, `ubcpdk`); default gdsfactory's generic PDK. Netlists
    /// built with `gamma_pic.build_netlist` and `gamma_pic.pdk.activate()`
    /// activate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdk: Option<String>,
}

fn default_stack() -> String {
    "stack.toml".into()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SimCfg {
    pub name: String,
    /// Solver: `fdtd` (lightsim FDTD, the default); see gamma_sim::solvers.
    #[serde(default = "fdtd")]
    pub solver: String,
    /// lightsim simulation file.
    pub spec: String,
    /// Script that writes the spec.
    #[serde(default)]
    pub generator: Option<String>,
    /// Default device (`cpu`, `cuda:0`, `vulkan:0`, `metal:0`, `remote:<name>/cuda:0`).
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub description: String,
    /// Coarse variant for quick runs.
    #[serde(default)]
    pub preview: Option<PreviewCfg>,
}

fn fdtd() -> String {
    "fdtd".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreviewCfg {
    /// Multiply the mesh spacing by this factor.
    #[serde(default = "one")]
    pub mesh_scale: f64,
    /// Multiply the run time by this factor.
    #[serde(default = "one")]
    pub run_time_scale: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CircuitCfg {
    pub name: String,
    pub file: String,
}

/// A study run by another engine: a structure or MEMS device in atomsim (a
/// JSON study file), or an electronic circuit in electronsim (a SPICE
/// netlist with its analyses), or a DFT material study (TOML).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StudyCfg {
    pub name: String,
    /// `atomsim`, `electronsim` or `dft`.
    pub engine: String,
    /// The study file, relative to the project.
    pub file: String,
    /// Script that writes the file, run with the project interpreter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    /// Default device of an atomsim study (`cpu`, `cuda:0`, `vulkan:0`, `metal:0`, `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// A film of the chip with light travelling through it, rendered in Blender
/// by pic4D from a pic4D scene file. The light is the simulated wave of a
/// run's field when `field` names a simulation, else pulses drawn along the
/// guides from the layout alone.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FilmCfg {
    pub name: String,
    /// The pic4D scene file (TOML), relative to the project.
    pub scene: String,
    /// The simulation whose run gives the field (`through`, or `through/<run>`
    /// for one run; else its latest finished run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The frequency-domain monitor of that run (default: its first plane
    /// parallel to the chip).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// The field component (`Ey`; default: the one with the most energy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// pic4D style: dark, white, black, blueprint, terminal, or a style file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Frame size, e.g. `1280x720`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    /// Camera move: orbit, turntable, topdown, flyalong, pushin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RemoteCfg {
    pub name: String,
    /// `user@host` or an SSH config alias.
    pub ssh: String,
    /// Optional command prefix put before the worker command (a job queue).
    /// `{label}` and `{gpus}` are replaced.
    #[serde(default)]
    pub launcher: Option<String>,
    /// Path of the gamma program on the host; default: the installed one.
    #[serde(default)]
    pub program: Option<String>,
    /// Folder on the host where jobs are staged; default `~/.cache/gamma/jobs`.
    #[serde(default)]
    pub workdir: Option<String>,
    /// The launcher makes only the GPUs it grants visible to the job
    /// (`CUDA_VISIBLE_DEVICES`), so the worker numbers them from `cuda:0`.
    #[serde(default)]
    pub renumber_gpus: bool,
    /// The pic4D program on the host, for films rendered there (default:
    /// `pic4d` on the host's PATH).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pic4d: Option<String>,
}

/// An opened project: its root folder and manifest.
#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    pub manifest: Manifest,
}

impl Project {
    /// Open the project whose root is `dir` or one of its parents.
    pub fn discover(dir: &Path) -> Result<Project> {
        // (dunce: the plain C:\... form on Windows rather than \\?\C:\..., which some programs cannot read)
        let dir = dunce::canonicalize(dir)
            .with_context(|| format!("no such folder: {}", dir.display()))?;
        let mut cur: Option<&Path> = Some(&dir);
        while let Some(d) = cur {
            if d.join(MANIFEST).is_file() {
                return Project::open(d);
            }
            cur = d.parent();
        }
        bail!(
            "{} is not inside a gamma project (no {MANIFEST} here or above); create one with `gamma init`",
            dir.display()
        )
    }

    pub fn open(root: &Path) -> Result<Project> {
        let root = dunce::canonicalize(root)
            .with_context(|| format!("no such folder: {}", root.display()))?;
        let p = root.join(MANIFEST);
        let text =
            std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
        let manifest: Manifest = toml::from_str(&text)
            .with_context(|| format!("{} is not a valid gamma manifest", p.display()))?;
        manifest.validate()?;
        Ok(Project { root, manifest })
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        let p = Path::new(rel);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.root.join(p)
        }
    }

    pub fn study(&self, name: &str) -> Result<&StudyCfg> {
        self.manifest
            .studies
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| {
                let names: Vec<&str> = self
                    .manifest
                    .studies
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect();
                anyhow::anyhow!(
                    "no study named '{name}' in {MANIFEST}; studies: {}",
                    if names.is_empty() {
                        "none".into()
                    } else {
                        names.join(", ")
                    }
                )
            })
    }

    pub fn film(&self, name: &str) -> Result<&FilmCfg> {
        self.manifest
            .films
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| {
                let names: Vec<&str> = self
                    .manifest
                    .films
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect();
                anyhow::anyhow!(
                    "no film named '{name}' in {MANIFEST}; films: {}",
                    if names.is_empty() {
                        "none (make one with film_create or `gamma film new`)".into()
                    } else {
                        names.join(", ")
                    }
                )
            })
    }

    pub fn sim(&self, name: &str) -> Result<&SimCfg> {
        self.manifest
            .simulations
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| {
                let names: Vec<&str> = self
                    .manifest
                    .simulations
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect();
                anyhow::anyhow!(
                    "no simulation named '{name}' in {MANIFEST}; simulations: {}",
                    if names.is_empty() {
                        "none".into()
                    } else {
                        names.join(", ")
                    }
                )
            })
    }

    /// Folder holding gamma's local state (event log, caches): git-ignored.
    pub fn local_dir(&self) -> PathBuf {
        self.root.join(".gamma").join("local")
    }

    pub fn results_dir(&self, sim: &str) -> PathBuf {
        self.root.join("results").join(sim)
    }

    pub fn save_manifest(&self) -> Result<()> {
        let text = toml::to_string_pretty(&self.manifest)?;
        crate::fsutil::atomic_write(&self.root.join(MANIFEST), text.as_bytes())
    }

    /// The interpreter for generators: a relative path is taken from the project root.
    /// On Windows the bare name `python3`, the default, is `python`: Python's
    /// installer for Windows puts no `python3` program on PATH (the only one
    /// there is usually the Microsoft Store's placeholder).
    pub fn python(&self) -> PathBuf {
        let i = &self.manifest.python.interpreter;
        if i.contains('/') || i.contains('\\') {
            self.path(i)
        } else if cfg!(windows) && i == "python3" {
            PathBuf::from("python")
        } else {
            PathBuf::from(i)
        }
    }

    /// Where the project's Python environment keeps its programs, which is
    /// where `pip install` puts `lightsim`, `atomsim` and `electronsim`: the
    /// folder of the interpreter (a virtual environment's `bin` or
    /// `Scripts`), then `Scripts` beside it (a Python installed for the whole
    /// machine on Windows). Empty when the interpreter is a bare name: it
    /// then comes from PATH, and so do its programs.
    pub fn python_programs(&self) -> Vec<PathBuf> {
        let i = &self.manifest.python.interpreter;
        if !(i.contains('/') || i.contains('\\')) {
            return Vec::new();
        }
        // the path as it is written: a virtual environment's interpreter is a
        // link to the machine's, and the programs are beside the link
        match self.python().parent() {
            Some(d) => vec![d.to_path_buf(), d.join("Scripts")],
            None => Vec::new(),
        }
    }
}

impl Manifest {
    pub fn validate(&self) -> Result<()> {
        if self.project.name.trim().is_empty() {
            bail!("[project] name is empty");
        }
        let mut seen = std::collections::BTreeSet::new();
        for s in &self.simulations {
            if s.name.is_empty() || s.name.contains('/') || s.name.contains(' ') {
                bail!(
                    "simulation name '{}' must be non-empty and contain no '/' or spaces",
                    s.name
                );
            }
            if !seen.insert(&s.name) {
                bail!("two simulations are named '{}'", s.name);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for s in &self.studies {
            if s.name.is_empty() || s.name.contains('/') || s.name.contains(' ') {
                bail!(
                    "study name '{}' must be non-empty and contain no '/' or spaces",
                    s.name
                );
            }
            if !seen.insert(&s.name) {
                bail!("two studies are named '{}'", s.name);
            }
            if !matches!(s.engine.as_str(), "atomsim" | "electronsim" | "dft") {
                bail!(
                    "study '{}': engine '{}' is not known; a study is run by atomsim, electronsim or dft",
                    s.name,
                    s.engine
                );
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for f in &self.films {
            if !valid_name(&f.name) {
                bail!(
                    "film name '{}' must be non-empty and contain only letters, digits, '-', '_' or '.'",
                    f.name
                );
            }
            if !seen.insert(&f.name) {
                bail!("two films are named '{}'", f.name);
            }
            if f.scene.trim().is_empty() {
                bail!("film '{}' names no scene file", f.name);
            }
            if let Some(s) = &f.size {
                parse_size(s).with_context(|| format!("film '{}'", f.name))?;
            }
            if f.seconds.is_some_and(|s| !(s > 0.0 && s <= 600.0)) {
                bail!("film '{}': seconds must be above 0 and at most 600", f.name);
            }
            if f.fps.is_some_and(|r| !(1..=120).contains(&r)) {
                bail!("film '{}': fps must be 1 to 120", f.name);
            }
        }
        Ok(())
    }

    pub fn new(name: &str) -> Manifest {
        Manifest {
            project: ProjectMeta {
                name: name.into(),
                description: String::new(),
            },
            ..Default::default()
        }
    }
}

/// A name usable as a folder and in a reference: letters, digits, `-`, `_`, `.`.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A frame size `WIDTHxHEIGHT` (16 to 7680 pixels a side).
pub fn parse_size(s: &str) -> Result<(u32, u32)> {
    let (w, h) = s
        .to_ascii_lowercase()
        .split_once('x')
        .map(|(a, b)| (a.trim().parse::<u32>(), b.trim().parse::<u32>()))
        .with_context(|| format!("size '{s}' is not WIDTHxHEIGHT"))?;
    let (w, h) = (
        w.with_context(|| format!("size '{s}' is not WIDTHxHEIGHT"))?,
        h.with_context(|| format!("size '{s}' is not WIDTHxHEIGHT"))?,
    );
    if !(16..=7680).contains(&w) || !(16..=7680).contains(&h) {
        bail!("size '{s}': each side must be 16 to 7680 pixels");
    }
    Ok((w, h))
}

/// The `.gitignore` gamma writes into a new project.
pub const PROJECT_GITIGNORE: &str = "build/\n.gamma/local/\n__pycache__/\n*.pyc\n.venv/\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_manifest() {
        let m: Manifest = toml::from_str(
            r#"
[project]
name = "Ring"
[layout]
gds = "build/ring.gds"
generator = "layout/ring.py"
[[simulation]]
name = "ringdown"
spec = "build/sims/ringdown.json"
[simulation.preview]
mesh_scale = 2.0
[[remote]]
name = "gpu"
ssh = "me@host"
"#,
        )
        .unwrap();
        m.validate().unwrap();
        assert_eq!(m.simulations[0].preview.as_ref().unwrap().mesh_scale, 2.0);
        assert_eq!(m.layout.unwrap().stack, "stack.toml");
        assert_eq!(m.python.interpreter, "python3");
    }

    #[test]
    fn the_programs_of_the_projects_python() {
        let project = |interpreter: &str| Project {
            root: PathBuf::from("/work/ring"),
            manifest: Manifest {
                python: PythonCfg {
                    interpreter: interpreter.into(),
                },
                ..Manifest::new("Ring")
            },
        };
        // a virtual environment in the project: its programs are beside its interpreter
        let p = project(".venv/bin/python");
        assert_eq!(p.python(), PathBuf::from("/work/ring/.venv/bin/python"));
        assert_eq!(
            p.python_programs(),
            vec![
                PathBuf::from("/work/ring/.venv/bin"),
                PathBuf::from("/work/ring/.venv/bin/Scripts")
            ]
        );
        // one elsewhere, by its whole path
        assert_eq!(
            project("/opt/envs/photonics/bin/python3").python_programs()[0],
            PathBuf::from("/opt/envs/photonics/bin")
        );
        // a bare name comes from PATH, and so do the programs installed with it
        assert!(project("python3").python_programs().is_empty());
        // the default, python3, is a program every system has: on Windows it is called python
        let want = if cfg!(windows) { "python" } else { "python3" };
        assert_eq!(project("python3").python(), PathBuf::from(want));
        assert_eq!(project("py").python(), PathBuf::from("py"));
    }

    #[test]
    fn films() {
        let text = r#"
[project]
name = "MMI"
[[film]]
name = "splitter"
scene = "films/splitter.toml"
field = "through"
style = "white"
size = "1440x1080"
seconds = 6
[[film]]
name = "paths"
scene = "films/paths.toml"
"#;
        let m: Manifest = toml::from_str(text).unwrap();
        m.validate().unwrap();
        assert_eq!(m.films.len(), 2);
        assert_eq!(m.films[0].field.as_deref(), Some("through"));
        assert_eq!(m.films[1].field, None);
        let again: Manifest = toml::from_str(&toml::to_string_pretty(&m).unwrap()).unwrap();
        assert_eq!(again.films[0].size.as_deref(), Some("1440x1080"));
        let p = Project {
            root: PathBuf::from("/w"),
            manifest: m,
        };
        assert_eq!(p.film("paths").unwrap().scene, "films/paths.toml");
        assert!(
            p.film("other")
                .unwrap_err()
                .to_string()
                .contains("splitter, paths")
        );
        for (bad, why) in [("4x4", "16 to 7680"), ("wide", "WIDTHxHEIGHT")] {
            let m: Manifest = toml::from_str(&text.replace("1440x1080", bad)).unwrap();
            assert!(
                format!("{:#}", m.validate().unwrap_err()).contains(why),
                "{bad}"
            );
        }
        let m: Manifest =
            toml::from_str(&text.replace("name = \"paths\"", "name = \"a b\"")).unwrap();
        assert!(m.validate().is_err());
        assert_eq!(parse_size("1280X720").unwrap(), (1280, 720));
        assert!(parse_size("wide").is_err());
    }

    #[test]
    fn studies_of_other_engines() {
        let text = r#"
[project]
name = "Gyroscope"
[[study]]
name = "structure"
engine = "atomsim"
file = "studies/gyroscope.json"
device = "cpu"
[[study]]
name = "readout"
engine = "electronsim"
file = "studies/readout.cir"
"#;
        let m: Manifest = toml::from_str(text).unwrap();
        m.validate().unwrap();
        assert_eq!(m.studies.len(), 2);
        assert_eq!(m.studies[0].device.as_deref(), Some("cpu"));
        // written back as it was read
        let again: Manifest = toml::from_str(&toml::to_string_pretty(&m).unwrap()).unwrap();
        assert_eq!(again.studies[1].file, "studies/readout.cir");
        let bad = text.replace("electronsim", "spice");
        let m: Manifest = toml::from_str(&bad).unwrap();
        assert!(
            m.validate()
                .unwrap_err()
                .to_string()
                .contains("atomsim, electronsim or dft")
        );
        let twice = text.replace("readout\"", "structure\"");
        let m: Manifest = toml::from_str(&twice).unwrap();
        assert!(
            m.validate()
                .unwrap_err()
                .to_string()
                .contains("two studies")
        );
    }
}
