//! Connecting an agent on this computer to gamma. Every harness and app that
//! speaks MCP starts `gamma mcp` itself, so connecting one is adding that
//! command to its list of servers: a harness with a command for it is asked
//! to do it, and an app that keeps the list in a file gets the entry written
//! there, with everything else in the file left as it was.

use crate::agent::which;
use anyhow::{Context, Result, bail};
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Where this user's programs keep their settings.
#[derive(Clone, Debug)]
pub struct Places {
    pub home: PathBuf,
    /// Per-user application settings: `~/.config`, `~/Library/Application
    /// Support`, `%APPDATA%`.
    pub settings: PathBuf,
}

impl Places {
    pub fn of_this_user() -> Result<Places> {
        Ok(Places {
            home: dirs::home_dir().context("this user has no home folder")?,
            settings: dirs::config_dir().context("this user has no settings folder")?,
        })
    }
}

/// Why this gamma connects no agents, when it does not: one served to other
/// devices changes nothing in the settings of the computer it runs on for
/// whoever reaches it, and one that runs from an AppImage has no place a
/// harness could start it from later.
pub fn unavailable(hub: &crate::Hub) -> Option<&'static str> {
    if !hub.public_hosts.read().unwrap().is_empty() {
        return Some(
            "a gamma served to other devices connects no agents: run `gamma connect` on that computer",
        );
    }
    moves(&hub.worker)
}

/// An AppImage is mounted at a new folder each time it starts, so the path
/// of the `gamma` inside it is gone when it closes: a harness given that
/// path would find nothing there the next day.
pub fn moves(gamma: &Path) -> Option<&'static str> {
    inside(gamma, std::env::var_os("APPDIR").as_deref()).then_some(
        "gamma runs from an AppImage here, and the programs inside one are at a new place each time it starts, so a harness cannot be told where to find gamma later. Install gamma's .deb or .rpm package to connect agents; the terminal in this window runs a harness with gamma's tools meanwhile",
    )
}

fn inside(gamma: &Path, mounted_at: Option<&std::ffi::OsStr>) -> bool {
    mounted_at.is_some_and(|dir| !dir.is_empty() && gamma.starts_with(dir))
}

enum How {
    /// The harness has commands that add and remove a server (no command to
    /// remove: empty).
    Command {
        add: Vec<String>,
        remove: Vec<String>,
    },
    /// The app reads its servers from the object `key` of a JSON file;
    /// `typed`: an entry says that it is a program (`"type": "stdio"`).
    File {
        path: PathBuf,
        key: &'static str,
        typed: bool,
    },
}

struct Target {
    id: &'static str,
    name: &'static str,
    how: How,
    /// The file that shows whether gamma is among the servers, and the keys
    /// down to them.
    listed: (PathBuf, &'static [&'static str]),
}

fn targets(gamma: &str, at: &Places) -> Vec<Target> {
    let v = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| at.home.join(".codex"));
    let file = |id, name, path: PathBuf, key: &'static str, typed| Target {
        id,
        name,
        listed: (
            path.clone(),
            match key {
                "servers" => &["servers"],
                _ => &["mcpServers"],
            },
        ),
        how: How::File { path, key, typed },
    };
    vec![
        Target {
            id: "claude",
            name: "Claude Code",
            how: How::Command {
                add: v(&["mcp", "add", "--scope", "user", "gamma", "--", gamma, "mcp"]),
                remove: v(&["mcp", "remove", "--scope", "user", "gamma"]),
            },
            listed: (at.home.join(".claude.json"), &["mcpServers"]),
        },
        file(
            "claude-desktop",
            "Claude (desktop app)",
            at.settings
                .join("Claude")
                .join("claude_desktop_config.json"),
            "mcpServers",
            false,
        ),
        Target {
            id: "codex",
            name: "Codex",
            how: How::Command {
                add: v(&["mcp", "add", "gamma", "--", gamma, "mcp"]),
                remove: v(&["mcp", "remove", "gamma"]),
            },
            listed: (codex_home.join("config.toml"), &["mcp_servers"]),
        },
        file(
            "cursor",
            "Cursor",
            at.home.join(".cursor").join("mcp.json"),
            "mcpServers",
            false,
        ),
        file(
            "vscode",
            "VS Code",
            at.settings.join("Code").join("User").join("mcp.json"),
            "servers",
            true,
        ),
        Target {
            id: "opencode",
            name: "OpenCode",
            how: How::Command {
                add: v(&["mcp", "add", "--global", "gamma", "--", gamma, "mcp"]),
                remove: vec![],
            },
            listed: (
                at.home
                    .join(".config")
                    .join("opencode")
                    .join("opencode.json"),
                &["mcp"],
            ),
        },
        Target {
            id: "gemini",
            name: "Gemini CLI",
            how: How::Command {
                add: v(&["mcp", "add", "--scope", "user", "gamma", gamma, "mcp"]),
                remove: v(&["mcp", "remove", "--scope", "user", "gamma"]),
            },
            listed: (
                at.home.join(".gemini").join("settings.json"),
                &["mcpServers"],
            ),
        },
    ]
}

/// What any other MCP client adds to its servers.
pub fn entry(gamma: &Path) -> Value {
    json!({"mcpServers": {"gamma": {"command": gamma.display().to_string(), "args": ["mcp"]}}})
}

fn command_line(program: &str, args: &[String]) -> String {
    std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .map(|a| {
            if a.contains([' ', '"', '\\']) {
                format!("\"{}\"", a.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                a.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Target {
    fn installed(&self) -> bool {
        match &self.how {
            How::Command { .. } => which(self.id).is_some(),
            // (the app made its settings folder the first time it ran)
            How::File { path, .. } => path.parent().is_some_and(Path::is_dir),
        }
    }

    /// Whether gamma is among the servers; `None` when the file that would
    /// say cannot be read as what it should be.
    fn connected(&self) -> Option<bool> {
        let (path, keys) = &self.listed;
        let Ok(text) = std::fs::read_to_string(path) else {
            return Some(false);
        };
        let mut at: Value = if path.extension().is_some_and(|e| e == "toml") {
            toml::from_str(&text).ok()?
        } else {
            serde_json::from_str(&text).ok()?
        };
        for k in *keys {
            at = at.get(k).cloned().unwrap_or(Value::Null);
        }
        Some(at.get("gamma").is_some())
    }

    /// What connecting does, in words: the command run, or the file written.
    fn does(&self) -> String {
        match &self.how {
            How::Command { add, .. } => command_line(self.id, add),
            How::File { path, key, .. } => {
                format!("adds gamma to \"{key}\" in {}", path.display())
            }
        }
    }

    fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "installed": self.installed(),
            "connected": self.connected(),
            "does": self.does(),
            "by": match self.how { How::Command { .. } => "command", How::File { .. } => "file" },
            "removable": !matches!(&self.how, How::Command { remove, .. } if remove.is_empty()),
        })
    }
}

/// Every harness and app gamma connects by name: whether it is installed
/// here, whether it has gamma's tools, and what connecting does.
pub fn list(gamma: &Path, at: &Places) -> Vec<Value> {
    targets(&gamma.display().to_string(), at)
        .iter()
        .map(Target::describe)
        .collect()
}

/// The command or the change of a file that connects `id`, without doing it.
pub fn plan(id: &str, gamma: &Path, at: &Places, remove: bool) -> Result<Option<String>> {
    let all = targets(&gamma.display().to_string(), at);
    let Some(t) = all.iter().find(|t| t.id == id) else {
        return Ok(None);
    };
    Ok(Some(match &t.how {
        How::Command { remove: rm, .. } if remove => {
            if rm.is_empty() {
                bail!(
                    "{} has no command to remove a server: take `gamma` out of its configuration file",
                    t.name
                );
            }
            command_line(t.id, rm)
        }
        How::File { path, key, .. } if remove => {
            format!("takes gamma out of \"{key}\" in {}", path.display())
        }
        _ => t.does(),
    }))
}

/// Give `id` gamma's tools (or, with `remove`, take them away again). The
/// answer says what the person does next. `Ok(None)`: gamma has no name
/// for this harness.
pub fn connect(id: &str, gamma: &Path, at: &Places, remove: bool) -> Result<Option<String>> {
    let program = gamma.display().to_string();
    let all = targets(&program, at);
    let Some(t) = all.iter().find(|t| t.id == id) else {
        return Ok(None);
    };
    match &t.how {
        How::Command { add, remove: rm } => {
            let args = if remove { rm } else { add };
            if args.is_empty() {
                bail!(
                    "{} has no command to remove a server: take `gamma` out of its configuration file",
                    t.name
                );
            }
            let Some(path) = which(t.id) else {
                bail!(
                    "{} (`{}`) is not on PATH; once it is installed: {}",
                    t.name,
                    t.id,
                    command_line(t.id, args)
                );
            };
            // (the harness prints what it did; the answer below says it in gamma's words)
            let run = |args: &[String]| {
                gamma_core::process::command(&path)
                    .args(args)
                    .stdin(std::process::Stdio::null())
                    .output()
            };
            let mut out = run(args)?;
            if !out.status.success() && !remove && !rm.is_empty() {
                // already there from an earlier version or another folder: replace it
                let _ = run(rm);
                out = run(args)?;
            }
            if !out.status.success() {
                bail!(
                    "`{}` failed: {}",
                    command_line(t.id, args),
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
        }
        How::File { path, key, typed } => {
            let mut server = vec![("command", json!(program)), ("args", json!(["mcp"]))];
            if *typed {
                server.insert(0, ("type", json!("stdio")));
            }
            let server = (!remove).then(|| {
                let fields: Vec<String> = server
                    .iter()
                    .map(|(k, v)| format!("{}: {v}", json!(k)))
                    .collect();
                format!("{{{}}}", fields.join(", "))
            });
            set_server(path, key, server.as_deref())
                .with_context(|| format!("{}: {}", t.name, path.display()))?;
        }
    }
    Ok(Some(if remove {
        format!("gamma is no longer among the servers of {}", t.name)
    } else if matches!(t.how, How::File { .. }) {
        format!(
            "{} has gamma's tools the next time it starts: close it completely and open it again, then ask it to open a gamma project or example and show it to you",
            t.name
        )
    } else {
        format!(
            "{} now has gamma's tools in every project: ask it to open a gamma project or example and show it to you",
            t.name
        )
    }))
}

/// A JSON object with its members in the order of the file and each value
/// as its own text, so that writing it back changes only what was changed.
#[derive(Default)]
struct Members(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Members, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Members;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Members, A::Error> {
                let mut all = vec![];
                while let Some(member) = map.next_entry::<String, Box<RawValue>>()? {
                    all.push(member);
                }
                Ok(Members(all))
            }
        }
        d.deserialize_map(V)
    }
}

impl Serialize for Members {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl Members {
    fn set(&mut self, key: &str, value: Box<RawValue>) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(member) => member.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }
}

/// Put the server `gamma` (the text of its entry) into the object `key` of
/// the JSON file at `path`, or take it out (`None`). The file and its
/// folder are made when they are missing; a file that is not a JSON object
/// (one with comments, say) is left alone and the error says so.
fn set_server(path: &Path, key: &str, server: Option<&str>) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let unreadable = "this file is not plain JSON (it may have comments), so gamma leaves it alone: add the entry by hand";
    let mut file: Members = if text.trim().is_empty() {
        Members::default()
    } else {
        serde_json::from_str(&text).context(unreadable)?
    };
    let mut servers: Members = match file.0.iter().find(|(k, _)| k == key) {
        Some((_, v)) => serde_json::from_str(v.get()).context(unreadable)?,
        None => Members::default(),
    };
    match server {
        Some(entry) => servers.set("gamma", RawValue::from_string(entry.to_string())?),
        None => {
            let before = servers.0.len();
            servers.0.retain(|(k, _)| k != "gamma");
            if servers.0.len() == before {
                return Ok(());
            }
        }
    }
    file.set(key, serde_json::value::to_raw_value(&servers)?);
    // (the whole file is laid out again, two spaces a level: what was not
    // changed keeps its content, its order and the text of its numbers)
    let mut out = pretty(&file)?;
    out.push('\n');
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // written beside the file and moved over it, so the app never reads half of it
    let beside = path.with_extension("json.gamma-new");
    std::fs::write(&beside, out)?;
    std::fs::rename(&beside, path)?;
    Ok(())
}

/// The file's text, two spaces a level, members in their order.
fn pretty(file: &Members) -> Result<String> {
    fn write(out: &mut String, v: &Ordered, depth: usize) {
        let pad = "  ".repeat(depth + 1);
        match v {
            Ordered::Object(members) if !members.is_empty() => {
                out.push_str("{\n");
                for (i, (k, v)) in members.iter().enumerate() {
                    out.push_str(&pad);
                    out.push_str(&json!(k).to_string());
                    out.push_str(": ");
                    write(out, v, depth + 1);
                    out.push_str(if i + 1 < members.len() { ",\n" } else { "\n" });
                }
                out.push_str(&"  ".repeat(depth));
                out.push('}');
            }
            Ordered::Object(_) => out.push_str("{}"),
            Ordered::Array(items) if !items.is_empty() => {
                out.push_str("[\n");
                for (i, v) in items.iter().enumerate() {
                    out.push_str(&pad);
                    write(out, v, depth + 1);
                    out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
                }
                out.push_str(&"  ".repeat(depth));
                out.push(']');
            }
            Ordered::Array(_) => out.push_str("[]"),
            Ordered::Other(text) => out.push_str(text),
        }
    }
    let tree: Ordered = serde_json::from_str(&serde_json::to_string(file)?)?;
    let mut out = String::new();
    write(&mut out, &tree, 0);
    Ok(out)
}

/// JSON with the members of its objects in their order; numbers, strings
/// and the rest as their own text.
enum Ordered {
    Object(Vec<(String, Ordered)>),
    Array(Vec<Ordered>),
    Other(String),
}

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Ordered, D::Error> {
        let raw = Box::<RawValue>::deserialize(d)?;
        let text = raw.get().trim_start();
        let failed = serde::de::Error::custom;
        if text.starts_with('{') {
            let members: Members = serde_json::from_str(text).map_err(failed)?;
            let mut all = vec![];
            for (k, v) in members.0 {
                all.push((k, serde_json::from_str(v.get()).map_err(failed)?));
            }
            Ok(Ordered::Object(all))
        } else if text.starts_with('[') {
            let items: Vec<Box<RawValue>> = serde_json::from_str(text).map_err(failed)?;
            let mut all = vec![];
            for v in items {
                all.push(serde_json::from_str(v.get()).map_err(failed)?);
            }
            Ok(Ordered::Array(all))
        } else {
            Ok(Ordered::Other(text.trim_end().to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(dir: &Path) -> Places {
        Places {
            home: dir.join("home"),
            settings: dir.join("home").join("settings"),
        }
    }

    #[test]
    fn an_app_that_reads_a_file_gets_the_entry_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let at = places(dir.path());
        let gamma = Path::new("/opt/gamma/bin/gamma");
        let file = at.settings.join("Claude/claude_desktop_config.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"zeta": {"b": 1, "a": [1, 2.50, "x"]}, "mcpServers": {"other": {"command": "other", "args": []}}, "alpha": true}"#,
        )
        .unwrap();
        let listed = |id: &str| {
            list(gamma, &at)
                .into_iter()
                .find(|t| t["id"] == id)
                .unwrap()
        };
        assert_eq!(listed("claude-desktop")["installed"], true);
        assert_eq!(listed("claude-desktop")["connected"], false);
        assert_eq!(listed("cursor")["installed"], false);

        let said = connect("claude-desktop", gamma, &at, false)
            .unwrap()
            .unwrap();
        assert!(said.contains("the next time it starts"), "{said}");
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            text,
            r#"{
  "zeta": {
    "b": 1,
    "a": [
      1,
      2.50,
      "x"
    ]
  },
  "mcpServers": {
    "other": {
      "command": "other",
      "args": []
    },
    "gamma": {
      "command": "/opt/gamma/bin/gamma",
      "args": [
        "mcp"
      ]
    }
  },
  "alpha": true
}
"#
        );
        assert_eq!(listed("claude-desktop")["connected"], true);

        // a newer gamma elsewhere replaces its own entry and nothing else
        connect("claude-desktop", Path::new("/usr/bin/gamma"), &at, false).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["gamma"]["command"], "/usr/bin/gamma");
        assert_eq!(v["mcpServers"]["other"]["command"], "other");

        connect("claude-desktop", gamma, &at, true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(v["mcpServers"].get("gamma").is_none() && v["mcpServers"].get("other").is_some());
        assert_eq!(listed("claude-desktop")["connected"], false);
    }

    #[test]
    fn a_missing_file_is_made_and_an_editor_gets_its_own_form() {
        let dir = tempfile::tempdir().unwrap();
        let at = places(dir.path());
        let gamma = Path::new(r"C:\Program Files\gamma\gamma.exe");
        connect("vscode", gamma, &at, false).unwrap();
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(at.settings.join("Code/User/mcp.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            json!({"servers": {"gamma": {"type": "stdio", "command": r"C:\Program Files\gamma\gamma.exe", "args": ["mcp"]}}})
        );
        connect("cursor", gamma, &at, false).unwrap();
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(at.home.join(".cursor/mcp.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(v, entry(gamma));
        // taking gamma out of a file that never had it changes nothing
        std::fs::write(at.home.join(".cursor/mcp.json"), "{ \"mcpServers\": {} }").unwrap();
        connect("cursor", gamma, &at, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(at.home.join(".cursor/mcp.json")).unwrap(),
            "{ \"mcpServers\": {} }"
        );
    }

    #[test]
    fn a_file_gamma_cannot_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let at = places(dir.path());
        let file = at.home.join(".cursor/mcp.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let with_comment = "{\n  // my servers\n  \"mcpServers\": {}\n}\n";
        std::fs::write(&file, with_comment).unwrap();
        let e = connect("cursor", Path::new("/usr/bin/gamma"), &at, false).unwrap_err();
        assert!(format!("{e:#}").contains("add the entry by hand"), "{e:#}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), with_comment);
        assert!(!file.with_extension("json.gamma-new").exists());
        let cursor = list(Path::new("/usr/bin/gamma"), &at)
            .into_iter()
            .find(|t| t["id"] == "cursor")
            .unwrap();
        assert_eq!(cursor["connected"], Value::Null);
    }

    #[test]
    fn a_gamma_inside_a_mounted_image_is_not_given_to_a_harness() {
        let mount = std::ffi::OsStr::new("/tmp/.mount_gammaAb12");
        assert!(inside(
            Path::new("/tmp/.mount_gammaAb12/usr/bin/gamma"),
            Some(mount)
        ));
        assert!(!inside(Path::new("/usr/bin/gamma"), Some(mount)));
        assert!(!inside(Path::new("/usr/bin/gamma"), None));
        assert!(!inside(
            Path::new("/usr/bin/gamma"),
            Some(std::ffi::OsStr::new(""))
        ));
    }

    #[test]
    fn a_name_gamma_does_not_know_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let at = places(dir.path());
        assert!(
            connect("goose", Path::new("/usr/bin/gamma"), &at, false)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            plan("codex", Path::new("/usr/bin/gamma"), &at, false)
                .unwrap()
                .unwrap(),
            "codex mcp add gamma -- /usr/bin/gamma mcp"
        );
        assert!(plan("opencode", Path::new("/usr/bin/gamma"), &at, true).is_err());
    }
}
