//! Terminals in a project: the person's shell, run by the hub on a
//! pseudo-terminal in the project folder and shown in the window's terminal
//! dock, so that any agent harness (or anything else) runs next to the views
//! with gamma's tools at hand. A terminal outlives the window that opened it
//! (another window, or the same one later, shows what it printed last and
//! goes on from there) and ends with its shell or with the hub.
//!
//! A hub served to other devices runs none: a shell is not something to hand
//! to a proxy's login.

use crate::state::Hub;
use anyhow::{Context, Result, bail};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// How much of what a terminal printed last is kept for a window that connects.
const KEPT: usize = 256 << 10;
const MOST: usize = 8;

pub struct Terminal {
    pub id: String,
    pub project: String,
    pub title: String,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    input: std::sync::mpsc::Sender<Vec<u8>>,
    recent: Mutex<Vec<u8>>,
    tx: broadcast::Sender<Arc<[u8]>>,
    exited: AtomicBool,
}

#[derive(Default)]
pub struct Terminals {
    all: Mutex<HashMap<String, Arc<Terminal>>>,
}

/// Why this hub runs no terminals, if it does not.
pub fn unavailable(hub: &Hub) -> Option<&'static str> {
    (!hub.public_hosts.read().unwrap().is_empty())
        .then_some("a gamma served to other devices runs no terminals")
}

/// The person's shell and the arguments that make it read their profile (a
/// hub started by the desktop app has the system's short PATH otherwise).
fn shell() -> (String, Vec<&'static str>) {
    if cfg!(windows) {
        let s = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        (s, vec![])
    } else {
        let s = std::env::var("SHELL")
            .ok()
            .filter(|s| Path::new(s).is_file())
            .unwrap_or_else(|| "/bin/sh".into());
        (s, vec!["-l"])
    }
}

/// The agent harnesses found on PATH and the command that starts each in a
/// terminal: with gamma's tools attached by the command itself where the
/// harness has an option for it (`attached`), else as it is (it has gamma's
/// tools once `gamma connect <id>` was run).
pub fn harnesses(hub: &Hub) -> Vec<Value> {
    let gamma = hub.worker.display().to_string();
    let config = crate::config::data_dir().join("terminal-mcp.json");
    let known: [(&str, &str, Option<String>); 6] = [
        (
            "claude",
            "Claude Code",
            Some(format!("claude --mcp-config \"{}\"", config.display())),
        ),
        (
            "codex",
            "Codex",
            // (TOML literal strings: no escapes to get wrong in any shell)
            (!gamma.contains('\'')).then(|| {
                format!(
                    "codex -c \"mcp_servers.gamma.command='{gamma}'\" -c \"mcp_servers.gamma.args=['mcp']\""
                )
            }),
        ),
        ("opencode", "OpenCode", None),
        ("omp", "omp", None),
        ("gemini", "Gemini CLI", None),
        ("goose", "Goose", None),
    ];
    known
        .into_iter()
        .filter(|(id, _, _)| crate::agent::which(id).is_some())
        .map(|(id, name, with)| {
            json!({"id": id, "name": name, "attached": with.is_some(),
                "command": with.unwrap_or_else(|| id.to_string())})
        })
        .collect()
}

impl Terminals {
    /// Terminals whose shell still runs.
    pub fn live(&self) -> usize {
        self.all
            .lock()
            .unwrap()
            .values()
            .filter(|t| !t.exited.load(Ordering::Relaxed))
            .count()
    }

    pub fn list(&self, project: &str) -> Vec<Value> {
        let mut v: Vec<Value> = self
            .all
            .lock()
            .unwrap()
            .values()
            .filter(|t| t.project == project)
            .map(|t| json!({"id": t.id, "title": t.title, "exited": t.exited.load(Ordering::Relaxed)}))
            .collect();
        v.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        v
    }

    pub fn get(&self, project: &str, id: &str) -> Result<Arc<Terminal>> {
        self.all
            .lock()
            .unwrap()
            .get(id)
            .filter(|t| t.project == project)
            .cloned()
            .context("no such terminal")
    }

    /// End a terminal (its shell and what runs in it) and forget it.
    pub fn close(&self, project: &str, id: &str) -> Result<()> {
        let t = self.get(project, id)?;
        let _ = t.killer.lock().unwrap().kill();
        self.all.lock().unwrap().remove(id);
        Ok(())
    }

    /// Start the person's shell in `root`, `cols` by `rows` characters; with
    /// `run`, type that command into it.
    pub fn open(
        &self,
        hub: &Hub,
        project: &str,
        root: &Path,
        cols: u16,
        rows: u16,
        run: Option<&str>,
    ) -> Result<Arc<Terminal>> {
        if let Some(why) = unavailable(hub) {
            bail!("{why}");
        }
        // the ended ones make room first
        {
            let mut all = self.all.lock().unwrap();
            all.retain(|_, t| !t.exited.load(Ordering::Relaxed));
            if all.len() >= MOST {
                bail!("{MOST} terminals are open already: close one");
            }
        }
        // what Claude Code is given to find gamma's tools (see `harnesses`)
        let _ = gamma_core::fsutil::atomic_write(
            &crate::config::data_dir().join("terminal-mcp.json"),
            serde_json::to_string_pretty(
                &json!({"mcpServers": {"gamma": {"command": hub.worker, "args": ["mcp"]}}}),
            )?
            .as_bytes(),
        );
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows.clamp(4, 400),
                cols: cols.clamp(20, 600),
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("opening a pseudo-terminal")?;
        let (program, args) = shell();
        let mut cmd = CommandBuilder::new(&program);
        cmd.args(args);
        cmd.cwd(root);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        // `gamma` is found in the terminal even when it is not on the person's PATH
        if let (Some(dir), Some(path)) = (hub.worker.parent(), std::env::var_os("PATH")) {
            let mut dirs: Vec<_> = std::env::split_paths(&path).collect();
            if !dirs.iter().any(|d| d == dir) {
                dirs.push(dir.to_path_buf());
                if let Ok(p) = std::env::join_paths(dirs) {
                    cmd.env("PATH", p);
                }
            }
        }
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .with_context(|| format!("starting {program}"))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let (input, typed) = std::sync::mpsc::channel::<Vec<u8>>();
        let (tx, _) = broadcast::channel(1024);
        let t = Arc::new(Terminal {
            id: format!("t{:06x}", rand::random::<u32>() & 0xff_ffff),
            project: project.to_string(),
            title: Path::new(&program)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or(program),
            master: Mutex::new(pair.master),
            killer: Mutex::new(child.clone_killer()),
            input,
            recent: Mutex::new(Vec::new()),
            tx,
            exited: AtomicBool::new(false),
        });
        // what it prints: kept (the last of it) and sent to the windows that show it
        let out = t.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => out.printed(&buf[..n]),
                }
            }
            let _ = child.wait();
            out.exited.store(true, Ordering::Relaxed);
            let _ = out.tx.send(Arc::from(&[][..]));
        });
        // what is typed, in order, without a window ever waiting for the shell to read
        std::thread::spawn(move || {
            while let Ok(bytes) = typed.recv() {
                if writer
                    .write_all(&bytes)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        if let Some(run) = run.filter(|r| !r.trim().is_empty()) {
            t.write(format!("{run}{}", if cfg!(windows) { "\r\n" } else { "\n" }).into_bytes());
        }
        self.all.lock().unwrap().insert(t.id.clone(), t.clone());
        Ok(t)
    }
}

impl Terminal {
    fn printed(&self, bytes: &[u8]) {
        // (sent while the lock is held: a window that attaches misses nothing and gets nothing twice)
        let mut recent = self.recent.lock().unwrap();
        recent.extend_from_slice(bytes);
        if recent.len() > 2 * KEPT {
            let cut = recent.len() - KEPT;
            recent.drain(..cut);
        }
        let _ = self.tx.send(Arc::from(bytes));
    }

    /// What it printed last, and everything it prints from now on (an empty
    /// message when its shell has ended).
    pub fn attach(&self) -> (Vec<u8>, broadcast::Receiver<Arc<[u8]>>) {
        let recent = self.recent.lock().unwrap();
        (recent.clone(), self.tx.subscribe())
    }

    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    /// Type `bytes` into it.
    pub fn write(&self, bytes: Vec<u8>) {
        let _ = self.input.send(bytes);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.lock().unwrap().resize(PtySize {
            rows: rows.clamp(4, 400),
            cols: cols.clamp(20, 600),
            pixel_width: 0,
            pixel_height: 0,
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn hub() -> Hub {
        Hub::new("t".into(), "/nowhere/gamma".into(), None, None)
    }

    #[test]
    fn a_terminal_runs_a_command_in_the_project_folder_and_keeps_what_it_printed() {
        let hub = hub();
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let t = hub
            .terminals
            .open(
                &hub,
                "p",
                &root,
                100,
                30,
                Some("echo here:$(pwd):$((6*7)); exit"),
            )
            .unwrap();
        let want = format!("here:{}:42", root.display());
        for _ in 0..200 {
            if t.exited() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (recent, _) = t.attach();
        let text = String::from_utf8_lossy(&recent).replace("\r\n", "");
        assert!(t.exited(), "the shell did not end: {text}");
        assert!(text.contains(&want), "{text}");
        assert_eq!(hub.terminals.live(), 0);
        assert_eq!(hub.terminals.list("p").len(), 1);
        assert!(hub.terminals.get("other", &t.id).is_err());
        hub.terminals.close("p", &t.id).unwrap();
        assert!(hub.terminals.list("p").is_empty());
    }

    #[test]
    fn a_hub_served_to_other_devices_runs_none() {
        let hub = hub();
        *hub.public_hosts.write().unwrap() = vec!["gamma.example".into()];
        let dir = tempfile::tempdir().unwrap();
        assert!(unavailable(&hub).is_some());
        assert!(
            hub.terminals
                .open(&hub, "p", dir.path(), 80, 24, None)
                .is_err()
        );
    }
}
