//! Installed examples and their editable project copies.

use crate::{Hub, git, projects::ProjectState};
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FILES: &str = include_str!("../../../examples/files.txt");

pub fn names() -> impl Iterator<Item = &'static str> {
    FILES.lines().filter_map(|p| p.strip_suffix("/gamma.toml"))
}

pub fn directory(hub: &Hub, name: &str) -> Result<PathBuf> {
    if !names().any(|n| n == name) {
        bail!("no bundled example named {name}");
    }
    Ok(hub
        .examples_dir
        .as_ref()
        .context("bundled examples not found")?
        .join(name))
}

/// Claim a new project folder exclusively, including when two clients open
/// the same example at the same time.
fn reserve(parent: &Path, name: &str) -> Result<PathBuf> {
    let mut path = parent.join(name);
    let mut suffix = 2;
    loop {
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                path = parent.join(format!("{name}-{suffix}"));
                suffix += 1;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

pub fn open(hub: &Hub, name: &str, actor: &str) -> Result<Arc<ProjectState>> {
    let source = directory(hub, name)?;
    let parent = hub.config.lock().unwrap().projects_dir();
    fs::create_dir_all(&parent)?;
    let parent = dunce::canonicalize(parent)?;
    if parent.starts_with(dunce::canonicalize(source.parent().unwrap())?) {
        bail!("choose a projects folder outside the bundled examples");
    }
    let dest = reserve(&parent, name)?;
    let result = (|| {
        // Always create a separate repository, even inside another checkout.
        git::git(&dest, &["init", "-q", "-b", "main"])?;
        fs::write(
            dest.join(".gitignore"),
            gamma_core::project::PROJECT_GITIGNORE,
        )?;
        let prefix = format!("{name}/");
        for rel in FILES.lines().filter_map(|p| p.strip_prefix(&prefix)) {
            let to = dest.join(rel);
            fs::create_dir_all(to.parent().unwrap())?;
            // Installed resources can be read-only. Create user-owned, writable files.
            fs::write(
                to,
                fs::read(source.join(rel))
                    .with_context(|| format!("reading bundled {name}/{rel}"))?,
            )?;
        }
        // Checkpoint the shipped port profiles and GDS as well as the sources.
        git::git(&dest, &["add", "-f", "."])?;
        git::checkpoint(&dest, &format!("Open example {name}"), actor)?;
        hub.open(&dest)
    })();
    if result.is_err() {
        fs::remove_dir_all(&dest)
            .with_context(|| format!("removing incomplete copy {}", dest.display()))?;
    }
    result
}
