//! A project as one file: `.gm`, a zip archive that gamma writes and reads.
//!
//! ```text
//! gamma-project.json   what the archive holds: format, version, the project's
//!                      name, the options it was written with, and every file
//!                      with its size, SHA-256 and whether it is executable
//! project/...          the project's files, as in its folder
//! history.bundle       the project's git history (checkpoints), a git bundle
//! ```
//!
//! An archive holds the files git tracks or would track (not those
//! `.gitignore` excludes), gamma's generated files under `build/` (the GDS and
//! the simulation specs, so a project opens and shows its design where its
//! scripts cannot run), and on request the large result files that runs keep
//! out of git. Never `.gamma/local/` (the event log, caches) or `.git/`.
//!
//! Importing checks every name (no absolute paths, no `..`, no links) and every
//! checksum before anything lands in place, refuses archives written by a newer
//! format, and restores the history when the archive has it. A project imported
//! from a file starts with automatic builds off: its scripts run when the
//! person builds, or after they turn automatic builds on.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

/// The file extension of a gamma project archive.
pub const EXT: &str = "gm";
/// The archive's table of contents.
pub const MANIFEST: &str = "gamma-project.json";
const FORMAT: &str = "gamma-project";
/// The archive format this gamma writes and the newest it reads.
pub const VERSION: u32 = 1;
const PREFIX: &str = "project/";
const BUNDLE: &str = "history.bundle";
/// Written into an imported project (under `.gamma/local/`, never exported).
pub const IMPORTED: &str = "imported.json";

/// What goes into an archive besides the project's own files.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Options {
    /// gamma's generated files under `build/`.
    #[serde(default = "yes")]
    pub build: bool,
    /// The result files runs keep out of git (fields, raw outputs).
    #[serde(default)]
    pub results: bool,
    /// The git history: every checkpoint.
    #[serde(default = "yes")]
    pub history: bool,
}

fn yes() -> bool {
    true
}

impl Default for Options {
    fn default() -> Self {
        Options {
            build: true,
            results: false,
            history: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// A program or script that runs by itself (unpacked executable).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    /// The gamma that wrote it.
    pub gamma: String,
    pub name: String,
    pub exported: String,
    pub options: Options,
    /// Checkpoints in the history, if it is included.
    #[serde(default)]
    pub checkpoints: u32,
    #[serde(default)]
    pub history: bool,
    /// Whether the entries say which files are executable (archives written
    /// before 0.2.1 do not; their history's file modes stand in).
    #[serde(default)]
    pub modes: bool,
    pub files: Vec<Entry>,
}

/// Whether a project file is executable: its permission bits, or where files
/// have none (Windows) what git records.
fn is_executable(root: &Path, rel: &str, recorded: &HashSet<String>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = recorded;
        std::fs::metadata(root.join(rel)).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        recorded.contains(rel)
    }
}

/// The files git records as executable (mode 100755), relative to `root`.
fn recorded_executables(root: &Path) -> HashSet<String> {
    crate::git::git(root, &["ls-files", "-s", "-z"])
        .map(|out| {
            out.split('\0')
                .filter_map(|l| {
                    let (meta, path) = l.split_once('\t')?;
                    meta.starts_with("100755 ").then(|| path.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Let everyone who may read a file run it, as git does.
fn make_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut p = std::fs::metadata(path)?.permissions();
        p.set_mode(p.mode() | (p.mode() & 0o444) >> 2);
        std::fs::set_permissions(path, p)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Which part of an archive a file belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Project,
    Build,
    Results,
}

/// Every file an archive of the project could hold, by part (paths relative,
/// with `/`).
pub fn files(root: &Path) -> Result<BTreeMap<String, Part>> {
    let mut out = BTreeMap::new();
    let classify = |rel: &str| {
        if rel.starts_with("build/") {
            Part::Build
        } else if rel.starts_with("results/") {
            Part::Results
        } else {
            Part::Project
        }
    };
    if crate::git::is_repo(root) {
        // what git tracks or would track: the project's own files, whatever
        // their folder (results that a run puts in git belong to the project)
        let listed = crate::git::git(root, &["ls-files", "-z", "-c", "-o", "--exclude-standard"])?;
        for rel in listed.split('\0').filter(|s| !s.is_empty()) {
            if keep(rel) && root.join(rel).is_file() && !is_link(&root.join(rel)) {
                out.insert(rel.to_string(), Part::Project);
            }
        }
        // generated and large files git ignores, under build/ and results/
        for dir in ["build", "results"] {
            walk(root, Path::new(dir), &mut |rel| {
                out.entry(rel.to_string()).or_insert_with(|| classify(rel));
            })?;
        }
    } else {
        walk(root, Path::new(""), &mut |rel| {
            out.insert(rel.to_string(), classify(rel));
        })?;
    }
    Ok(out)
}

/// Files no archive holds.
fn keep(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or("");
    !(rel.starts_with(".gamma/local/")
        || first == ".git"
        || rel.split('/').any(|c| {
            matches!(
                c,
                "__pycache__" | ".venv" | "node_modules" | ".DS_Store" | ".ipynb_checkpoints"
            )
        })
        || rel.ends_with(".pyc"))
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(true)
}

fn walk(root: &Path, rel: &Path, f: &mut dyn FnMut(&str)) -> Result<()> {
    let dir = root.join(rel);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Ok(());
    };
    for e in rd {
        let e = e?;
        let t = e.file_type()?;
        if t.is_symlink() {
            continue;
        }
        let r = rel.join(e.file_name());
        let s = slash(&r);
        if !keep(&s) && !t.is_dir() {
            continue;
        }
        if t.is_dir() {
            if keep(&format!("{s}/x")) {
                walk(root, &r, f)?;
            }
        } else if t.is_file() {
            f(&s);
        }
    }
    Ok(())
}

fn slash(p: &Path) -> String {
    p.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether the project has a history of its own: it is the top of its git
/// repository (not a folder inside another one) and has a commit.
fn own_history(root: &Path) -> bool {
    let top = crate::git::git(root, &["rev-parse", "--show-toplevel"])
        .ok()
        .map(|t| PathBuf::from(t.trim()));
    let same = match (
        top.and_then(|t| dunce::canonicalize(t).ok()),
        dunce::canonicalize(root).ok(),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    };
    same && crate::git::git(root, &["rev-parse", "--verify", "HEAD"]).is_ok()
}

/// How large each part of an archive of the project would be.
pub fn sizes(root: &Path) -> Result<Value> {
    let mut parts: BTreeMap<Part, (u64, u64)> = BTreeMap::new();
    for (rel, part) in files(root)? {
        let n = std::fs::metadata(root.join(&rel))
            .map(|m| m.len())
            .unwrap_or(0);
        let e = parts.entry(part).or_default();
        e.0 += 1;
        e.1 += n;
    }
    let part = |p: Part| {
        let (files, bytes) = parts.get(&p).copied().unwrap_or_default();
        json!({"files": files, "bytes": bytes})
    };
    Ok(json!({
        "project": part(Part::Project),
        "build": part(Part::Build),
        "results": part(Part::Results),
        "history": own_history(root),
        "checkpoints": if own_history(root) { crate::git::list(root).map(|l| l.len()).unwrap_or(0) } else { 0 },
    }))
}

/// Write the project at `root` into the archive `out` (a temporary file first,
/// renamed into place when complete).
pub fn export(root: &Path, out: &Path, opts: Options) -> Result<Value> {
    let project = gamma_core::Project::open(root)?;
    let all = files(root)?;
    let chosen: Vec<String> = all
        .into_iter()
        .filter(|(_, p)| match p {
            Part::Project => true,
            Part::Build => opts.build,
            Part::Results => opts.results,
        })
        .map(|(r, _)| r)
        .collect();
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = out.with_extension(format!("{EXT}.part"));
    let file = std::fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let deflate = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(false);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut entries = Vec::with_capacity(chosen.len());
    let mut total = 0u64;
    let recorded = if cfg!(unix) {
        HashSet::new()
    } else {
        recorded_executables(root)
    };
    for rel in &chosen {
        let path = root.join(rel);
        let mut f =
            std::fs::File::open(&path).with_context(|| format!("reading {}", path.display()))?;
        let len = f.metadata()?.len();
        let executable = is_executable(root, rel, &recorded);
        let o = if compressed(rel) { stored } else { deflate };
        let o = o.unix_permissions(if executable { 0o755 } else { 0o644 });
        let o = if len >= u32::MAX as u64 {
            o.large_file(true)
        } else {
            o
        };
        zip.start_file(format!("{PREFIX}{rel}"), o)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut size = 0u64;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            zip.write_all(&buf[..n])?;
            size += n as u64;
        }
        total += size;
        entries.push(Entry {
            path: rel.clone(),
            size,
            sha256: hex::encode(h.finalize()),
            executable,
        });
    }
    let mut history = false;
    let mut checkpoints = 0;
    if opts.history && own_history(root) {
        let b = tempfile::Builder::new().suffix(".bundle").tempfile()?;
        crate::git::git(
            root,
            &[
                "bundle",
                "create",
                "-q",
                &b.path().to_string_lossy(),
                "--all",
            ],
        )?;
        zip.start_file(BUNDLE, stored)?;
        std::io::copy(&mut std::fs::File::open(b.path())?, &mut zip)?;
        history = true;
        checkpoints = crate::git::list(root).map(|l| l.len() as u32).unwrap_or(0);
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        gamma: gamma_core::VERSION.into(),
        name: project.manifest.project.name.clone(),
        exported: crate::events::now(),
        options: opts,
        checkpoints,
        history,
        modes: true,
        files: entries,
    };
    zip.start_file(MANIFEST, deflate)?;
    zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
    zip.finish()?.flush()?;
    std::fs::rename(&tmp, out)?;
    Ok(json!({
        "path": out,
        "bytes": std::fs::metadata(out)?.len(),
        "files": manifest.files.len(),
        "content_bytes": total,
        "history": history,
        "checkpoints": checkpoints,
        "options": opts,
    }))
}

/// Files that are compressed already: stored, not deflated again.
fn compressed(rel: &str) -> bool {
    let ext = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "mp4"
            | "webm"
            | "zip"
            | "gz"
            | "xz"
            | "zst"
            | "bz2"
            | "npz"
            | "gm"
            | "oas"
    )
}

/// The manifest of an archive, checked (format, version, names).
pub fn inspect(file: &Path) -> Result<Manifest> {
    let f = std::fs::File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f))
        .with_context(|| format!("{} is not a gamma project file (.{EXT})", file.display()))?;
    read_manifest(&mut zip)
}

fn read_manifest<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Result<Manifest> {
    let mut text = String::new();
    zip.by_name(MANIFEST)
        .context("not a gamma project file: it has no gamma-project.json")?
        .take(16 << 20)
        .read_to_string(&mut text)?;
    let m: Manifest = serde_json::from_str(&text).context("reading gamma-project.json")?;
    if m.format != FORMAT {
        bail!("not a gamma project file (format {:?})", m.format);
    }
    if m.version > VERSION {
        bail!(
            "this project file was written by a newer gamma ({}, format {}); update gamma to open it",
            m.gamma,
            m.version
        );
    }
    for e in &m.files {
        safe_rel(&e.path)?;
    }
    if !m.files.iter().any(|e| e.path == "gamma.toml") {
        bail!("the project file holds no gamma.toml");
    }
    Ok(m)
}

/// A relative path inside a project, or an error: no root, drive, `..`, `.`,
/// backslash or empty component.
fn safe_rel(rel: &str) -> Result<PathBuf> {
    let bad = rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.contains(':')
        || rel
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..");
    if bad {
        bail!("unsafe file name in the project file: {rel:?}");
    }
    let p = PathBuf::from(rel);
    if !p.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("unsafe file name in the project file: {rel:?}");
    }
    Ok(p)
}

/// A folder for a project called `name` in `parent` that does not exist yet:
/// `name`, else `name-2`, `name-3`, ...
pub fn free_folder(parent: &Path, name: &str) -> PathBuf {
    let base: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if base.is_empty() {
        "project".to_string()
    } else {
        base
    };
    let mut p = parent.join(&base);
    let mut i = 2;
    while p.exists() {
        p = parent.join(format!("{base}-{i}"));
        i += 1;
    }
    p
}

/// Unpack the archive `file` into the new folder `dest` (which must not exist,
/// or be empty), restoring its history when it has one. Returns the manifest.
pub fn import(file: &Path, dest: &Path) -> Result<Manifest> {
    if dest.exists() && std::fs::read_dir(dest)?.next().is_some() {
        bail!("{} exists and is not empty", dest.display());
    }
    let f = std::fs::File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f))
        .with_context(|| format!("{} is not a gamma project file (.{EXT})", file.display()))?;
    let m = read_manifest(&mut zip)?;
    let listed: BTreeMap<&str, &Entry> = m.files.iter().map(|e| (e.path.as_str(), e)).collect();
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let work = tempfile::Builder::new()
        .prefix(".gamma-import-")
        .tempdir_in(parent)
        .with_context(|| format!("writing in {}", parent.display()))?;
    let stage = work.path().join("project");
    std::fs::create_dir_all(&stage)?;
    let mut seen = 0usize;
    let mut bundle = None;
    for i in 0..zip.len() {
        let mut z = zip.by_index(i)?;
        let name = z.name()?.to_string();
        if z.is_dir() {
            continue;
        }
        if z.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            bail!("the project file holds a link ({name}); gamma does not unpack links");
        }
        if name == MANIFEST {
            continue;
        }
        if name == BUNDLE {
            let p = work.path().join(BUNDLE);
            let mut o = std::fs::File::create(&p)?;
            std::io::copy(&mut (&mut z).take(64 << 30), &mut o)?;
            bundle = Some(p);
            continue;
        }
        let rel = name
            .strip_prefix(PREFIX)
            .with_context(|| format!("unexpected entry {name:?} in the project file"))?;
        let e = listed.get(rel).with_context(|| {
            format!("{rel} is in the project file but not in its table of contents")
        })?;
        let target = stage.join(safe_rel(rel)?);
        if let Some(d) = target.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut o = std::fs::File::create(&target)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut size = 0u64;
        // never more than the table of contents says (an archive that inflates
        // to more is refused, whatever its headers claim)
        let mut r = (&mut z).take(e.size + 1);
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > e.size {
                bail!("{rel} is larger than the project file says");
            }
            h.update(&buf[..n]);
            o.write_all(&buf[..n])?;
        }
        if size != e.size || hex::encode(h.finalize()) != e.sha256 {
            bail!("{rel} is damaged in the project file (its size or checksum does not match)");
        }
        drop(o);
        if m.modes && e.executable {
            make_executable(&target)?;
        }
        seen += 1;
    }
    if seen != m.files.len() {
        bail!(
            "the project file is incomplete: {} of {} files",
            seen,
            m.files.len()
        );
    }
    gamma_core::Project::open(&stage).context("the project in the file does not open")?;
    // the history, or a first checkpoint
    let mut restored = false;
    if let Some(b) = &bundle
        && crate::git::available()
    {
        restored = restore_history(&stage, b).is_ok();
        // an archive that does not say which files are executable: as its history recorded them
        if restored && !m.modes && cfg!(unix) {
            for rel in recorded_executables(&stage) {
                let Ok(rel) = safe_rel(&rel) else { continue };
                let p = stage.join(rel);
                if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
                    make_executable(&p)?;
                }
            }
        }
    }
    if !restored && crate::git::available() {
        let _ = crate::git::checkpoint(
            &stage,
            &format!(
                "Imported from {}",
                file.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            ),
            "person",
        );
    }
    gamma_core::fsutil::atomic_write(
        &stage.join(".gamma/local").join(IMPORTED),
        serde_json::to_string_pretty(&json!({
            "file": file.file_name().map(|n| n.to_string_lossy().to_string()),
            "imported": crate::events::now(),
            "gamma": m.gamma,
            "history": restored,
            "trusted": false,
        }))?
        .as_bytes(),
    )?;
    if dest.exists() {
        std::fs::remove_dir(dest)?;
    }
    std::fs::rename(&stage, dest)
        .with_context(|| format!("moving the project to {}", dest.display()))?;
    Ok(m)
}

/// Fetch every ref of the bundle into a new repository in `root` and point HEAD
/// at the bundle's, leaving the unpacked files as they are (changes made after
/// the last checkpoint show as changes).
fn restore_history(root: &Path, bundle: &Path) -> Result<()> {
    let b = bundle.to_string_lossy().to_string();
    crate::git::git(root, &["init", "-q", "-b", "main"])?;
    crate::git::git(root, &["bundle", "verify", "-q", &b])?;
    let heads = crate::git::git(root, &["bundle", "list-heads", &b])?;
    crate::git::git(
        root,
        &["fetch", "-q", "--update-head-ok", &b, "+refs/*:refs/*"],
    )?;
    // the branch the bundle's HEAD was on
    let head = heads
        .lines()
        .find_map(|l| l.strip_suffix(" HEAD").map(|s| s.to_string()));
    let branch = heads.lines().find_map(|l| {
        let (sha, r) = l.split_once(' ')?;
        (r.starts_with("refs/heads/") && Some(sha) == head.as_deref()).then(|| r.to_string())
    });
    match branch {
        Some(r) => {
            crate::git::git(root, &["symbolic-ref", "HEAD", &r])?;
        }
        None => {
            if let Some(sha) = head {
                crate::git::git(root, &["update-ref", "--no-deref", "HEAD", &sha])?;
            }
        }
    }
    crate::git::git(root, &["reset", "-q"])?;
    Ok(())
}

/// Whether the project came from a file and its scripts have not been trusted.
pub fn untrusted(root: &Path) -> Option<Value> {
    let p = root.join(".gamma/local").join(IMPORTED);
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    (v["trusted"] != true).then_some(v)
}

/// The person trusts an imported project's scripts.
pub fn trust(root: &Path) -> Result<()> {
    let p = root.join(".gamma/local").join(IMPORTED);
    if let Ok(t) = std::fs::read_to_string(&p) {
        let mut v: Value = serde_json::from_str(&t).unwrap_or(json!({}));
        v["trusted"] = json!(true);
        gamma_core::fsutil::atomic_write(&p, serde_json::to_string_pretty(&v)?.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(dir: &Path) -> PathBuf {
        let root = dir.join("ring");
        std::fs::create_dir_all(root.join("layout")).unwrap();
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::create_dir_all(root.join("results/sims/r/run1")).unwrap();
        std::fs::write(
            root.join("gamma.toml"),
            "[project]\nname = \"Ring filter\"\n\n[layout]\ngds = \"build/ring.gds\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join(".gitignore"),
            gamma_core::project::PROJECT_GITIGNORE,
        )
        .unwrap();
        std::fs::write(root.join("results/sims/r/run1/.gitignore"), "fields.bin\n").unwrap();
        std::fs::write(root.join("results/sims/r/run1/info.json"), "{}").unwrap();
        std::fs::write(root.join("results/sims/r/run1/fields.bin"), vec![7u8; 5000]).unwrap();
        std::fs::write(root.join("layout/ring.py"), "print('ring')\n").unwrap();
        std::fs::write(root.join("build/ring.gds"), b"not really a gds").unwrap();
        std::fs::create_dir_all(root.join(".gamma/local")).unwrap();
        std::fs::write(root.join(".gamma/local/events.jsonl"), "{}\n").unwrap();
        std::fs::create_dir_all(root.join("layout/__pycache__")).unwrap();
        std::fs::write(root.join("layout/__pycache__/ring.pyc"), b"x").unwrap();
        root
    }

    #[test]
    fn names_are_checked() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "./a",
            "C:/x",
            "a\\b",
            "a/.",
        ] {
            assert!(safe_rel(bad).is_err(), "{bad}");
        }
        assert_eq!(
            safe_rel("layout/ring.py").unwrap(),
            PathBuf::from("layout/ring.py")
        );
    }

    #[test]
    fn free_folders() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(
            free_folder(d.path(), "Ring filter"),
            d.path().join("ring-filter")
        );
        std::fs::create_dir(d.path().join("ring-filter")).unwrap();
        assert_eq!(
            free_folder(d.path(), "Ring filter"),
            d.path().join("ring-filter-2")
        );
        assert_eq!(free_folder(d.path(), "../"), d.path().join("project"));
    }

    #[test]
    fn round_trip_without_git() {
        let d = tempfile::tempdir().unwrap();
        let root = project(d.path());
        let parts = files(&root).unwrap();
        assert_eq!(parts.get("layout/ring.py"), Some(&Part::Project));
        assert_eq!(parts.get("build/ring.gds"), Some(&Part::Build));
        assert_eq!(
            parts.get("results/sims/r/run1/fields.bin"),
            Some(&Part::Results)
        );
        assert!(
            !parts
                .keys()
                .any(|k| k.contains(".gamma/local") || k.contains("__pycache__"))
        );
        let out = d.path().join("ring.gm");
        let v = export(&root, &out, Options::default()).unwrap();
        assert_eq!(v["history"], false);
        let m = inspect(&out).unwrap();
        assert_eq!(m.name, "Ring filter");
        assert!(m.files.iter().any(|e| e.path == "build/ring.gds"));
        assert!(!m.files.iter().any(|e| e.path.starts_with("results/")));
        let dest = d.path().join("copy");
        import(&out, &dest).unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("layout/ring.py")).unwrap(),
            "print('ring')\n"
        );
        assert!(untrusted(&dest).is_some());
        trust(&dest).unwrap();
        assert!(untrusted(&dest).is_none());
        // into a folder that is not empty: refused
        assert!(import(&out, &dest).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn executable_files_stay_executable() {
        use std::os::unix::fs::PermissionsExt;
        if !crate::git::available() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let root = project(d.path());
        let script = root.join("layout/run.sh");
        std::fs::write(&script, "#!/bin/sh\necho run\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::git::checkpoint(&root, "First", "person").unwrap();
        let out = d.path().join("ring.gm");
        export(&root, &out, Options::default()).unwrap();
        let m = inspect(&out).unwrap();
        assert!(m.modes);
        assert!(
            m.files
                .iter()
                .any(|e| e.path == "layout/run.sh" && e.executable)
        );
        assert!(
            m.files
                .iter()
                .any(|e| e.path == "layout/ring.py" && !e.executable)
        );
        let runs = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o111 != 0;
        let changes = |p: &Path| crate::git::git(p, &["status", "--porcelain"]).unwrap();
        let dest = d.path().join("copy");
        import(&out, &dest).unwrap();
        assert!(runs(dest.join("layout/run.sh")));
        assert!(!runs(dest.join("layout/ring.py")));
        assert_eq!(changes(&dest).trim(), "");
        // an archive written before file modes were recorded: as its history has them
        let old = Manifest {
            modes: false,
            files: m
                .files
                .iter()
                .map(|e| Entry {
                    executable: false,
                    ..e.clone()
                })
                .collect(),
            ..m.clone()
        };
        let legacy = d.path().join("legacy.gm");
        {
            let mut src = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
            let mut z = zip::ZipWriter::new(std::fs::File::create(&legacy).unwrap());
            for i in 0..src.len() {
                let f = src.by_index_raw(i).unwrap();
                if f.name().unwrap() != MANIFEST {
                    z.raw_copy_file(f).unwrap();
                }
            }
            z.start_file(MANIFEST, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(serde_json::to_string(&old).unwrap().as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        let dest = d.path().join("legacy");
        import(&legacy, &dest).unwrap();
        assert!(runs(dest.join("layout/run.sh")));
        assert!(!runs(dest.join("layout/ring.py")));
        assert_eq!(changes(&dest).trim(), "");
    }

    #[test]
    fn round_trip_with_history() {
        if !crate::git::available() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let root = project(d.path());
        crate::git::checkpoint(&root, "First", "person").unwrap();
        std::fs::write(root.join("layout/ring.py"), "print('ring 2')\n").unwrap();
        crate::git::checkpoint(&root, "Second", "person").unwrap();
        // a change after the last checkpoint travels as a change
        std::fs::write(root.join("layout/ring.py"), "print('ring 3')\n").unwrap();
        let out = d.path().join("ring.gm");
        let v = export(
            &root,
            &out,
            Options {
                results: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(v["history"], true);
        assert_eq!(v["checkpoints"], 2);
        let m = inspect(&out).unwrap();
        assert!(
            m.files
                .iter()
                .any(|e| e.path == "results/sims/r/run1/fields.bin")
        );
        let dest = d.path().join("copy");
        import(&out, &dest).unwrap();
        let cps = crate::git::list(&dest).unwrap();
        assert_eq!(
            cps.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(),
            ["First", "Second"]
        );
        assert_eq!(
            std::fs::read_to_string(dest.join("layout/ring.py")).unwrap(),
            "print('ring 3')\n"
        );
        let status = crate::git::git(&dest, &["status", "--porcelain"]).unwrap();
        assert_eq!(status.trim(), "M layout/ring.py", "{status}");
        assert_eq!(
            std::fs::read(dest.join("results/sims/r/run1/fields.bin"))
                .unwrap()
                .len(),
            5000
        );
        // a project inside another repository carries none of its history
        let inner = root.join("examples/inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("gamma.toml"), "[project]\nname = \"Inner\"\n").unwrap();
        let v = export(&inner, &d.path().join("inner.gm"), Options::default()).unwrap();
        assert_eq!(v["history"], false);
        assert_eq!(v["files"], 1);
    }

    #[test]
    fn damaged_or_hostile_archives_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let root = project(d.path());
        let out = d.path().join("ring.gm");
        export(
            &root,
            &out,
            Options {
                history: false,
                ..Options::default()
            },
        )
        .unwrap();
        let m = inspect(&out).unwrap();
        // rewrite the archive with one file changed: its checksum no longer matches
        let write = |path: &Path, m: &Manifest, files: &[(&str, &[u8])]| {
            let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (n, b) in files {
                z.start_file(*n, o).unwrap();
                z.write_all(b).unwrap();
            }
            z.start_file(MANIFEST, o).unwrap();
            z.write_all(serde_json::to_string(m).unwrap().as_bytes())
                .unwrap();
            z.finish().unwrap();
        };
        let toml = std::fs::read(root.join("gamma.toml")).unwrap();
        let only = Manifest {
            files: m
                .files
                .iter()
                .filter(|e| e.path == "gamma.toml")
                .cloned()
                .collect(),
            ..m.clone()
        };
        let bad = d.path().join("bad.gm");
        write(
            &bad,
            &only,
            &[("project/gamma.toml", b"[project]\nname = \"x\"\n")],
        );
        assert!(
            format!("{:#}", import(&bad, &d.path().join("a")).unwrap_err()).contains("damaged")
        );
        write(
            &bad,
            &only,
            &[("project/gamma.toml", &toml), ("project/../evil", b"x")],
        );
        assert!(import(&bad, &d.path().join("b")).is_err());
        assert!(!d.path().join("evil").exists());
        write(
            &bad,
            &only,
            &[("project/gamma.toml", &toml), ("project/extra", b"x")],
        );
        assert!(
            format!("{:#}", import(&bad, &d.path().join("c")).unwrap_err())
                .contains("table of contents")
        );
        let newer = Manifest {
            version: VERSION + 1,
            ..only.clone()
        };
        write(&bad, &newer, &[("project/gamma.toml", &toml)]);
        assert!(format!("{:#}", inspect(&bad).unwrap_err()).contains("newer gamma"));
        // a file larger than its entry says
        let short = Manifest {
            files: vec![Entry {
                size: 3,
                ..only.files[0].clone()
            }],
            ..only.clone()
        };
        write(&bad, &short, &[("project/gamma.toml", &toml)]);
        assert!(import(&bad, &d.path().join("e")).is_err());
        write(&bad, &only, &[("project/gamma.toml", &toml)]);
        import(&bad, &d.path().join("f")).unwrap();
        // nothing left behind by the refused imports
        for n in ["a", "b", "c", "e"] {
            assert!(!d.path().join(n).exists(), "{n}");
        }
        assert!(!std::fs::read_dir(d.path()).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".gamma-import-")
        }));
    }
}
