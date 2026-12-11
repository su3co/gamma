//! Agent sessions inside a project: the person's agent of choice runs as a
//! child process of the hub with the project folder as its working directory
//! and gamma's MCP server attached. Claude Code and Codex are driven through
//! their own streaming modes; any agent that speaks the Agent Client Protocol
//! (ACP: omp, OpenCode, Gemini CLI, Goose, the ACP adapters of Claude Code and
//! Codex, or one named in the user's config) through ACP over stdio. Its
//! messages, tool calls and plans are events every client shows, the
//! permissions it asks for are answered in the conversation panel, and the end
//! of each turn is a checkpoint.

use crate::projects::ProjectState;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};

pub const SYSTEM_PROMPT: &str = "You are working inside gamma, a workspace for designing, simulating and testing photonic integrated circuits. \
The person watches the viewers (layout, 3-D, set-up, run, results) update as you work. Use the gamma MCP tools to inspect the layout and stack, \
build generated files, set up and run lightsim simulations, read results, run checks, and render any viewer as an image to look at what you made. \
Edit the project's text files (gdsfactory Python or YAML, stack.toml, simulation generators, gamma.toml) directly; the hub rebuilds and the viewers follow. \
References such as port:o1, poly:1/0#3, monitor:sim/name or point:x,y name objects the person selected; use selection_get for details. \
Prefer a quick preview run (preview: true) or the CPU for small checks and a GPU or remote host for full runs, and state estimated run times before long runs. \
A project can also hold circuits of quantum light ([[circuit]], the circuit tools) and studies of other engines ([[study]], the study tools): \
atomsim for structures and MEMS, electronsim for electronic circuits and dft for crystal and thin-film materials. The dft skill covers study_material and optical accuracy. engines_list says which are installed. \
PDKs: pdk_list, pdk_cells and pdk_cell to pick a gdsfactory kit and its cells, pdk_show to open your pick in the person's PDK view, pdk_use to make the project use a kit. \
Films ([[film]], the film tools) show the chip in 3-D with light travelling through it, rendered in Blender by pic4D: \
the simulated field of a run or light drawn along the guides; render a preview and look at it (film_view) before a final render.";

/// The skills gamma ships to agents (installed into the project's `.claude/skills/`).
pub const SKILLS: [(&str, &str); 8] = [
    ("gamma", include_str!("../../../skills/gamma/SKILL.md")),
    (
        "gdsfactory-pic",
        include_str!("../../../skills/gdsfactory-pic/SKILL.md"),
    ),
    (
        "lightsim-fdtd",
        include_str!("../../../skills/lightsim-fdtd/SKILL.md"),
    ),
    (
        "lightsim-quantum",
        include_str!("../../../skills/lightsim-quantum/SKILL.md"),
    ),
    ("dft", include_str!("../../../skills/dft/SKILL.md")),
    ("atomsim", include_str!("../../../skills/atomsim/SKILL.md")),
    (
        "electronsim",
        include_str!("../../../skills/electronsim/SKILL.md"),
    ),
    ("pic4d", include_str!("../../../skills/pic4d/SKILL.md")),
];

pub fn install_skills(root: &Path) -> Result<()> {
    for (name, text) in SKILLS {
        gamma_core::fsutil::atomic_write(
            &root.join(".claude/skills").join(name).join("SKILL.md"),
            text.as_bytes(),
        )?;
    }
    Ok(())
}

pub struct Session {
    pub provider: String,
    pub id: String,
    pub stdin: Option<ChildStdin>,
    pub child: Option<Child>,
    pub busy: bool,
    pub resume: Option<String>,
    /// An ACP agent's connection.
    pub acp: Option<Arc<Acp>>,
    /// Whether the agent has had gamma's instructions (sent with the first prompt to
    /// agents that take no system prompt).
    pub primed: bool,
}

/// Agents gamma knows that speak ACP: id, name, program, arguments.
pub const ACP_AGENTS: [(&str, &str, &str, &[&str]); 6] = [
    ("omp", "omp", "omp", &["acp"]),
    ("opencode", "OpenCode", "opencode", &["acp"]),
    ("gemini", "Gemini CLI", "gemini", &["--experimental-acp"]),
    ("goose", "Goose", "goose", &["acp"]),
    (
        "claude-code-acp",
        "Claude Code (ACP)",
        "claude-code-acp",
        &[],
    ),
    ("codex-acp", "Codex (ACP)", "codex-acp", &[]),
];

/// The skills gamma ships, written where every agent can read them (git-ignored).
const SKILLS_DIR: &str = ".gamma/local/skills";

pub fn skills_note() -> String {
    format!(
        "gamma's skills, to read before the work they cover: {}.",
        SKILLS
            .iter()
            .map(|(n, _)| format!("{SKILLS_DIR}/{n}/SKILL.md"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn write_skills(root: &Path) -> Result<()> {
    for (name, text) in SKILLS {
        let f = root.join(SKILLS_DIR).join(name).join("SKILL.md");
        if std::fs::read_to_string(&f).ok().as_deref() != Some(text) {
            gamma_core::fsutil::atomic_write(&f, text.as_bytes())?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Agents {
    pub sessions: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Session>>>>,
}

pub fn mcp_config(root: &Path, gamma: &Path) -> Value {
    json!({"mcpServers": {"gamma": {"command": gamma, "args": ["mcp", "--project", root]}}})
}

/// A program on PATH.
pub fn which(prog: &str) -> Option<PathBuf> {
    // (on Windows a program is `claude.exe`, or `claude.cmd` as npm installs it)
    let names: Vec<String> = if cfg!(windows) {
        [".exe", ".cmd", ".bat", ""]
            .iter()
            .map(|e| format!("{prog}{e}"))
            .collect()
    } else {
        vec![prog.to_string()]
    };
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>())
            .find(|f| f.is_file())
    })
}

/// The program of an agent from the user's config: a path, or a name on PATH.
fn program(cmd: &str) -> Option<PathBuf> {
    let p = PathBuf::from(cmd);
    if p.components().count() > 1 {
        return p.is_file().then_some(p);
    }
    which(cmd)
}

/// An ACP agent by id: gamma's own list, then the user's (`[[agent.acp]]`).
fn acp_agent(id: &str, cfg: &crate::config::AgentCfg) -> Option<(String, String, Vec<String>)> {
    if let Some(a) = cfg.acp.iter().find(|a| a.id() == id) {
        return Some((a.name.clone(), a.command.clone(), a.args.clone()));
    }
    ACP_AGENTS.iter().find(|a| a.0 == id).map(|a| {
        (
            a.1.to_string(),
            a.2.to_string(),
            a.3.iter().map(|s| s.to_string()).collect(),
        )
    })
}

pub fn providers(cfg: &crate::config::AgentCfg) -> Value {
    let mut v = vec![
        json!({"id": "claude", "name": "Claude Code", "protocol": "claude", "installed": which("claude").is_some()}),
        json!({"id": "codex", "name": "Codex", "protocol": "codex", "installed": which("codex").is_some()}),
    ];
    for a in &cfg.acp {
        v.push(json!({"id": a.id(), "name": a.name, "protocol": "acp", "command": a.command, "installed": program(&a.command).is_some()}));
    }
    for (id, name, prog, _) in ACP_AGENTS {
        if !cfg.acp.iter().any(|a| a.id() == id) {
            v.push(json!({"id": id, "name": name, "protocol": "acp", "command": prog, "installed": which(prog).is_some()}));
        }
    }
    json!(v)
}

impl Agents {
    pub async fn start(
        &self,
        ps: Arc<ProjectState>,
        provider: &str,
        gamma: &Path,
        cfg: &crate::config::AgentCfg,
    ) -> Result<Value> {
        let extra = &cfg.args;
        let root = ps.root();
        write_skills(&root)?;
        let cfg_path = root.join(".gamma/local/mcp.json");
        gamma_core::fsutil::atomic_write(
            &cfg_path,
            serde_json::to_string_pretty(&mcp_config(&root, gamma))?.as_bytes(),
        )?;
        let id = format!("{provider}-{:04x}", rand::random::<u16>());
        let mut session = Session {
            provider: provider.into(),
            id: id.clone(),
            stdin: None,
            child: None,
            busy: false,
            resume: None,
            acp: None,
            primed: false,
        };
        match provider {
            "claude" => {
                let prog = which("claude")
                    .context("Claude Code (`claude`) is not installed or not on PATH")?;
                let mut cmd = Command::new(prog);
                gamma_core::process::quiet(cmd.as_std_mut());
                cmd.args([
                    "-p",
                    "--input-format",
                    "stream-json",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--include-partial-messages",
                ])
                .arg("--mcp-config")
                .arg(&cfg_path)
                .arg("--append-system-prompt")
                .arg(format!("{SYSTEM_PROMPT} {}", skills_note()))
                .args([
                    "--permission-mode",
                    "acceptEdits",
                    "--allowedTools",
                    "mcp__gamma",
                ])
                .args(extra)
                .current_dir(&root)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
                let mut child = cmd.spawn().context("starting claude")?;
                session.stdin = child.stdin.take();
                let stdout = child.stdout.take().unwrap();
                let stderr = child.stderr.take().unwrap();
                session.child = Some(child);
                let ps2 = ps.clone();
                let actor = format!("agent:{id}");
                let sess_ref = Arc::new(tokio::sync::Mutex::new(session));
                self.sessions
                    .lock()
                    .unwrap()
                    .insert(ps.id.clone(), sess_ref.clone());
                let sr = sess_ref.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let Ok(v) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };
                        handle_claude(&ps2, &actor, &v, &sr).await;
                    }
                    ps2.log.push(&actor, "agent.ended", json!({}));
                });
                let ps3 = ps.clone();
                let actor2 = format!("agent:{id}");
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        ps3.log
                            .ephemeral(&actor2, "agent.stderr", json!({"line": line}));
                    }
                });
            }
            "codex" => {
                which("codex").context("Codex (`codex`) is not installed or not on PATH")?;
                self.sessions
                    .lock()
                    .unwrap()
                    .insert(ps.id.clone(), Arc::new(tokio::sync::Mutex::new(session)));
            }
            other => {
                let (name, cmd, args) = acp_agent(other, cfg).with_context(|| {
                    format!(
                        "unknown agent '{other}': use claude, codex, {} or one named in [[agent.acp]] of gamma's config",
                        ACP_AGENTS.iter().map(|a| a.0).collect::<Vec<_>>().join(", ")
                    )
                })?;
                let prog = program(&cmd)
                    .with_context(|| format!("{name} (`{cmd}`) is not installed or not on PATH"))?;
                let info = self
                    .start_acp(&ps, &mut session, &name, &prog, &args, gamma)
                    .await?;
                self.sessions
                    .lock()
                    .unwrap()
                    .insert(ps.id.clone(), Arc::new(tokio::sync::Mutex::new(session)));
                ps.log.push(
                    "person",
                    "agent.started",
                    json!({"session": id, "provider": provider, "protocol": "acp", "agent": info["agentInfo"], "model": info["model"]}),
                );
                return Ok(
                    json!({"session": id, "provider": provider, "protocol": "acp", "agent": info["agentInfo"], "model": info["model"]}),
                );
            }
        }
        ps.log.push(
            "person",
            "agent.started",
            json!({"session": id, "provider": provider}),
        );
        Ok(json!({"session": id, "provider": provider}))
    }

    pub async fn send(&self, ps: Arc<ProjectState>, text: &str, gamma: &Path) -> Result<()> {
        let s = self
            .sessions
            .lock()
            .unwrap()
            .get(&ps.id)
            .cloned()
            .context("no agent session in this project; start one first")?;
        let mut sess = s.lock().await;
        ps.log.push(
            "person",
            "agent.message",
            json!({"session": sess.id, "role": "user", "text": text}),
        );
        match sess.provider.as_str() {
            "claude" => {
                let msg = json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}});
                let stdin = sess
                    .stdin
                    .as_mut()
                    .context("the agent has exited; start a new session")?;
                stdin.write_all(format!("{msg}\n").as_bytes()).await?;
                stdin.flush().await?;
                sess.busy = true;
            }
            "codex" => {
                let root = ps.root();
                let prog = which("codex").context("codex not on PATH")?;
                let mut cmd = Command::new(prog);
                gamma_core::process::quiet(cmd.as_std_mut());
                cmd.arg("exec");
                if let Some(r) = &sess.resume {
                    cmd.args(["resume", r]);
                }
                cmd.arg("--json")
                    .arg("-c")
                    .arg(format!(
                        "mcp_servers.gamma.command={}",
                        toml_str(&gamma.to_string_lossy())
                    ))
                    .arg("-c")
                    .arg(format!(
                        "mcp_servers.gamma.args=[\"mcp\",\"--project\",{}]",
                        toml_str(&root.to_string_lossy())
                    ))
                    .args(["-s", "workspace-write"])
                    .arg(format!("{SYSTEM_PROMPT} {}\n\n{text}", skills_note()))
                    .current_dir(&root)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .kill_on_drop(true);
                let mut child = cmd.spawn()?;
                let stdout = child.stdout.take().unwrap();
                let actor = format!("agent:{}", sess.id);
                let ps2 = ps.clone();
                let sr = s.clone();
                sess.busy = true;
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let Ok(v) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };
                        if let Some(id) = v
                            .get("thread_id")
                            .or_else(|| v.get("session_id"))
                            .and_then(|x| x.as_str())
                        {
                            sr.lock().await.resume = Some(id.to_string());
                        }
                        let item = v.get("item").unwrap_or(&v);
                        let ty = item
                            .get("type")
                            .or_else(|| item.get("item_type"))
                            .and_then(|t| t.as_str())
                            .unwrap_or("");
                        if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                            if ty.contains("message") || ty.contains("reasoning") {
                                ps2.log.push(&actor, "agent.message", json!({"role": if ty.contains("reasoning") { "thinking" } else { "assistant" }, "text": t}));
                            }
                        } else if ty.contains("tool") || ty.contains("command") {
                            ps2.log.push(&actor, "agent.tool", json!({"name": item.get("tool").or_else(|| item.get("command")).cloned().unwrap_or(json!(ty)), "input": item.get("arguments").cloned().unwrap_or(Value::Null)}));
                        }
                    }
                    let _ = child.wait().await;
                    sr.lock().await.busy = false;
                    turn_end(&ps2, &actor).await;
                });
            }
            _ => {
                let acp = sess
                    .acp
                    .clone()
                    .context("the agent has exited; start a new session")?;
                if acp.ended.load(Ordering::SeqCst) == 1 {
                    bail!("the agent has exited; start a new session");
                }
                if sess.busy {
                    bail!("the agent is still working on the last message (Stop ends the session)");
                }
                let sid = acp
                    .session
                    .lock()
                    .unwrap()
                    .clone()
                    .context("the agent has no session")?;
                // ACP has no system prompt: gamma's instructions come with the first message
                let prompt = if sess.primed {
                    text.to_string()
                } else {
                    format!("{SYSTEM_PROMPT} {}\n\n{text}", skills_note())
                };
                sess.primed = true;
                sess.busy = true;
                let actor = format!("agent:{}", sess.id);
                let ps2 = ps.clone();
                let sr = s.clone();
                tokio::spawn(async move {
                    let r = acp
                        .request(
                            "session/prompt",
                            json!({"sessionId": sid, "prompt": [{"type": "text", "text": prompt}]}),
                            None,
                        )
                        .await;
                    acp.flush(&ps2, &actor);
                    // questions the agent gave up on with the turn
                    acp.permissions.lock().unwrap().clear();
                    match r {
                        Ok(v) => ps2.log.push(
                            &actor,
                            "agent.result",
                            json!({"stop_reason": v["stopReason"], "is_error": v["stopReason"] == "refusal", "usage": v["usage"]}),
                        ),
                        Err(e) => ps2.log.push(&actor, "agent.result", json!({"is_error": true, "error": format!("{e:#}")})),
                    };
                    sr.lock().await.busy = false;
                    turn_end(&ps2, &actor).await;
                });
            }
        }
        Ok(())
    }

    /// Start an ACP agent: the program, `initialize`, and a session in the
    /// project folder with gamma's MCP server.
    async fn start_acp(
        &self,
        ps: &Arc<ProjectState>,
        session: &mut Session,
        name: &str,
        prog: &Path,
        args: &[String],
        gamma: &Path,
    ) -> Result<Value> {
        let root = ps.root();
        let mut cmd = Command::new(prog);
        gamma_core::process::quiet(cmd.as_std_mut());
        cmd.args(args)
            .current_dir(&root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("starting {name} ({})", prog.display()))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let stderr = child.stderr.take().context("no stderr")?;
        let actor = format!("agent:{}", session.id);
        let acp = Arc::new(Acp {
            stdin: tokio::sync::Mutex::new(stdin),
            next: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            permissions: Mutex::new(HashMap::new()),
            session: Mutex::new(None),
            text: Mutex::new(String::new()),
            thought: Mutex::new(String::new()),
            tools: Mutex::new(HashMap::new()),
            stderr: Mutex::new(Vec::new()),
            ended: AtomicU64::new(0),
        });
        {
            let acp = acp.clone();
            let ps = ps.clone();
            let actor = actor.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(v) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    acp.dispatch(&ps, &actor, v).await;
                }
                acp.ended.store(1, Ordering::SeqCst);
                acp.fail_all("the agent exited");
                acp.flush(&ps, &actor);
                ps.log.push(&actor, "agent.ended", json!({}));
            });
        }
        {
            let acp = acp.clone();
            let ps = ps.clone();
            let actor = actor.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    {
                        let mut e = acp.stderr.lock().unwrap();
                        e.push(line.clone());
                        if e.len() > 20 {
                            e.remove(0);
                        }
                    }
                    ps.log
                        .ephemeral(&actor, "agent.stderr", json!({"line": line}));
                }
            });
        }
        session.child = Some(child);
        session.acp = Some(acp.clone());
        let why = |e: anyhow::Error, acp: &Acp| {
            let tail = acp.stderr.lock().unwrap().join("\n");
            if tail.is_empty() {
                e
            } else {
                anyhow::anyhow!("{e:#}. {name} said:\n{tail}")
            }
        };
        let init = acp
            .request(
                "initialize",
                json!({"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}, "clientInfo": {"name": "gamma", "title": "gamma", "version": gamma_core::VERSION}}),
                Some(std::time::Duration::from_secs(90)),
            )
            .await
            .map_err(|e| why(e.context(format!("{name} did not start an ACP connection")), &acp))?;
        // the hub's own folders, for agents that start MCP servers without their environment
        let env: Vec<Value> = ["GAMMA_RUNTIME_DIR", "GAMMA_DATA_DIR", "GAMMA_CONFIG_DIR"]
            .iter()
            .filter_map(|k| {
                std::env::var(k)
                    .ok()
                    .map(|v| json!({"name": k, "value": v}))
            })
            .collect();
        let mcp = json!([{"name": "gamma", "command": gamma, "args": ["mcp", "--project", root], "env": env}]);
        let new = acp
            .request(
                "session/new",
                json!({"cwd": root, "mcpServers": mcp}),
                Some(std::time::Duration::from_secs(120)),
            )
            .await
            .map_err(|e| {
                let login = init["authMethods"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| m["description"].as_str().or(m["name"].as_str()))
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                    .filter(|s| !s.is_empty());
                let e = match login {
                    Some(l) => e.context(format!(
                        "{name} did not open a session (if it needs a login: {l})"
                    )),
                    None => e.context(format!("{name} did not open a session")),
                };
                why(e, &acp)
            })?;
        let sid = new["sessionId"]
            .as_str()
            .context("the agent's session has no id")?
            .to_string();
        *acp.session.lock().unwrap() = Some(sid);
        // the model it will use, when it says
        let model = new["configOptions"]
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|o| o["category"] == "model" || o["id"] == "model")
            })
            .and_then(|o| {
                let cur = o["currentValue"].as_str()?;
                Some(
                    o["options"]
                        .as_array()
                        .and_then(|opts| opts.iter().find(|x| x["value"] == cur))
                        .and_then(|x| x["name"].as_str())
                        .unwrap_or(cur)
                        .to_string(),
                )
            })
            .or_else(|| new["models"]["currentModelId"].as_str().map(String::from));
        Ok(json!({"agentInfo": init["agentInfo"], "model": model}))
    }

    /// Answer a permission an ACP agent asked for: an option it offered, or none (cancelled).
    pub async fn answer(
        &self,
        ps: &ProjectState,
        request: &str,
        option: Option<&str>,
        actor: &str,
    ) -> Result<()> {
        let s = self
            .sessions
            .lock()
            .unwrap()
            .get(&ps.id)
            .cloned()
            .context("no agent session in this project")?;
        let acp = s
            .lock()
            .await
            .acp
            .clone()
            .context("this agent does not ask for permissions here")?;
        let (id, params) = acp
            .permissions
            .lock()
            .unwrap()
            .remove(request)
            .context("no such question (answered already, or the turn ended)")?;
        if let Some(o) = option
            && !params["options"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x["optionId"] == o))
        {
            acp.permissions
                .lock()
                .unwrap()
                .insert(request.to_string(), (id, params));
            bail!("'{o}' is not one of the options the agent offered");
        }
        let outcome = match option {
            Some(o) => json!({"outcome": "selected", "optionId": o}),
            None => json!({"outcome": "cancelled"}),
        };
        acp.respond(id, json!({"outcome": outcome})).await?;
        ps.log.push(
            actor,
            "agent.permission_answered",
            json!({"request": request, "option": option}),
        );
        Ok(())
    }

    pub async fn stop(&self, ps: &ProjectState) -> Result<()> {
        let s = self.sessions.lock().unwrap().remove(&ps.id);
        if let Some(s) = s {
            let mut sess = s.lock().await;
            if let Some(acp) = sess.acp.clone() {
                // end the turn the way ACP says (questions still open answered "cancelled",
                // then session/cancel), give the agent a moment to answer the prompt, then
                // end the program
                let waiting: Vec<(String, (Value, Value))> =
                    acp.permissions.lock().unwrap().drain().collect();
                for (_, (id, _)) in waiting {
                    let _ = acp
                        .respond(id, json!({"outcome": {"outcome": "cancelled"}}))
                        .await;
                }
                let sid = acp.session.lock().unwrap().clone();
                if let Some(sid) = sid
                    && sess.busy
                {
                    let _ = acp
                        .notify("session/cancel", json!({"sessionId": sid}))
                        .await;
                    let t0 = std::time::Instant::now();
                    while !acp.pending.lock().unwrap().is_empty()
                        && t0.elapsed() < std::time::Duration::from_secs(3)
                    {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
            }
            if let Some(c) = sess.child.as_mut() {
                let _ = c.start_kill();
            }
            ps.log
                .push("person", "agent.stopped", json!({"session": sess.id}));
        }
        Ok(())
    }

    pub fn status(&self, ps: &ProjectState) -> Value {
        match self.sessions.lock().unwrap().get(&ps.id) {
            Some(s) => match s.try_lock() {
                Ok(g) => {
                    let asking: Vec<String> = g
                        .acp
                        .as_ref()
                        .map(|a| a.permissions.lock().unwrap().keys().cloned().collect())
                        .unwrap_or_default();
                    json!({"session": g.id, "provider": g.provider, "busy": g.busy, "protocol": if g.acp.is_some() { "acp" } else { g.provider.as_str() }, "asking": asking})
                }
                Err(_) => json!({"busy": true}),
            },
            None => json!(null),
        }
    }
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

async fn turn_end(ps: &Arc<ProjectState>, actor: &str) {
    ps.log.push(actor, "agent.turn_end", json!({}));
    let root = ps.root();
    let a = actor.to_string();
    let last_prompt = ps
        .log
        .since(0, Some(&["agent.message"]))
        .into_iter()
        .rev()
        .find(|e| e.data["role"] == "user")
        .and_then(|e| e.data["text"].as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let msg = format!(
        "Agent turn: {}",
        last_prompt
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(72)
            .collect::<String>()
    );
    let res = tokio::task::spawn_blocking(move || crate::git::checkpoint(&root, &msg, &a)).await;
    if let Ok(Ok(Some(c))) = res {
        let _ = crate::projects::save_checkpoint_layout(ps, c.n);
        ps.log.push(
            actor,
            "checkpoint",
            serde_json::to_value(&c).unwrap_or_default(),
        );
    }
}

async fn handle_claude(
    ps: &Arc<ProjectState>,
    actor: &str,
    v: &Value,
    sess: &Arc<tokio::sync::Mutex<Session>>,
) {
    match v["type"].as_str() {
        Some("stream_event") => {
            // partial text for live display
            if let Some(t) = v["event"]["delta"]["text"].as_str() {
                ps.log.ephemeral(actor, "agent.delta", json!({"text": t}));
            }
        }
        Some("assistant") => {
            for c in v["message"]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default()
            {
                match c["type"].as_str() {
                    Some("text") => {
                        ps.log.push(
                            actor,
                            "agent.message",
                            json!({"role": "assistant", "text": c["text"]}),
                        );
                    }
                    Some("tool_use") => {
                        ps.log.push(
                            actor,
                            "agent.tool",
                            json!({"name": c["name"], "input": c["input"]}),
                        );
                    }
                    _ => {}
                }
            }
        }
        Some("result") => {
            sess.lock().await.busy = false;
            ps.log.push(actor, "agent.result", json!({"cost_usd": v["total_cost_usd"], "duration_ms": v["duration_ms"], "is_error": v["is_error"], "turns": v["num_turns"]}));
            turn_end(ps, actor).await;
        }
        Some("system") => {
            if v["subtype"] == "init" {
                ps.log.push(
                    actor,
                    "agent.ready",
                    json!({"model": v["model"], "tools": v["tools"].as_array().map(|a| a.len())}),
                );
            }
        }
        _ => {}
    }
}

// --- ACP (Agent Client Protocol) ----------------------------------------------------

/// gamma's own tools, which an ACP agent may call without asking the person each time.
fn is_gamma_tool(call: &Value) -> bool {
    // edits, deletions and commands are never gamma's tools, whatever their title says
    if matches!(
        call["kind"].as_str(),
        Some("edit" | "delete" | "move" | "execute")
    ) {
        return false;
    }
    let t = format!(
        "{} {}",
        call["title"].as_str().unwrap_or(""),
        call["name"].as_str().unwrap_or("")
    )
    .to_ascii_lowercase();
    t.contains("mcp__gamma__")
        || ["gamma.", "gamma_", "gamma/"]
            .iter()
            .any(|p| t.starts_with(p) && !t.starts_with("gamma.toml"))
}

/// A connection to an ACP agent: JSON-RPC 2.0, one message a line, both ways.
pub struct Acp {
    stdin: tokio::sync::Mutex<ChildStdin>,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Result<Value>>>>,
    /// Permissions asked for and not answered yet: our id → (the request's id, its params).
    permissions: Mutex<HashMap<String, (Value, Value)>>,
    session: Mutex<Option<String>>,
    /// The message and the thoughts of the turn so far, sent as one event each when a
    /// tool call or the end of the turn closes them.
    text: Mutex<String>,
    thought: Mutex<String>,
    /// Tool calls seen: id → whether gamma has shown it.
    tools: Mutex<HashMap<String, bool>>,
    stderr: Mutex<Vec<String>>,
    ended: AtomicU64,
}

impl Acp {
    async fn write(&self, v: &Value) -> Result<()> {
        let mut w = self.stdin.lock().await;
        w.write_all(format!("{v}\n").as_bytes()).await?;
        w.flush().await?;
        Ok(())
    }

    /// A request, and its result (an error the agent returns is an error here).
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<std::time::Duration>,
    ) -> Result<Value> {
        if self.ended.load(Ordering::SeqCst) == 1 {
            bail!("the agent has exited");
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        let r = match timeout {
            Some(t) => tokio::time::timeout(t, rx)
                .await
                .map_err(|_| anyhow::anyhow!("no answer to {method} within {} s", t.as_secs()))?,
            None => rx.await,
        };
        self.pending.lock().unwrap().remove(&id);
        r.map_err(|_| anyhow::anyhow!("the agent exited"))?
    }

    pub async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await
    }

    async fn respond(&self, id: Value, result: Value) -> Result<()> {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await
    }

    async fn respond_error(&self, id: Value, code: i64, message: &str) -> Result<()> {
        self.write(
            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        )
        .await
    }

    fn fail_all(&self, why: &str) {
        for (_, tx) in self.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(anyhow::anyhow!("{why}")));
        }
    }

    /// The text and thoughts gathered so far, as messages.
    fn flush(&self, ps: &ProjectState, actor: &str) {
        let thought = std::mem::take(&mut *self.thought.lock().unwrap());
        if !thought.trim().is_empty() {
            ps.log.push(
                actor,
                "agent.message",
                json!({"role": "thinking", "text": thought.trim()}),
            );
        }
        let text = std::mem::take(&mut *self.text.lock().unwrap());
        if !text.trim().is_empty() {
            ps.log.push(
                actor,
                "agent.message",
                json!({"role": "assistant", "text": text.trim()}),
            );
        }
    }

    async fn dispatch(&self, ps: &Arc<ProjectState>, actor: &str, v: Value) {
        let method = v["method"].as_str().map(String::from);
        match (method, v.get("id").cloned()) {
            // an answer to one of ours
            (None, Some(id)) => {
                let Some(n) = id.as_u64() else { return };
                if let Some(tx) = self.pending.lock().unwrap().remove(&n) {
                    let r = match v.get("error") {
                        Some(e) => Err(anyhow::anyhow!(
                            "{} ({})",
                            e["message"].as_str().unwrap_or("error"),
                            e["code"]
                        )),
                        None => Ok(v["result"].clone()),
                    };
                    let _ = tx.send(r);
                }
            }
            (Some(m), None) if m == "session/update" => {
                self.update(ps, actor, &v["params"]["update"])
            }
            (Some(m), Some(id)) if m == "session/request_permission" => {
                let p = v["params"].clone();
                let call = &p["toolCall"];
                // gamma's own tools: allowed, once at a time, as the Claude Code session allows them
                if is_gamma_tool(call)
                    && let Some(o) = p["options"]
                        .as_array()
                        .and_then(|a| a.iter().find(|o| o["kind"] == "allow_once"))
                {
                    let _ = self
                        .respond(
                            id,
                            json!({"outcome": {"outcome": "selected", "optionId": o["optionId"]}}),
                        )
                        .await;
                    return;
                }
                self.flush(ps, actor);
                let key = format!("q{}", self.next.fetch_add(1, Ordering::SeqCst));
                self.permissions
                    .lock()
                    .unwrap()
                    .insert(key.clone(), (id, p.clone()));
                ps.log.push(
                    actor,
                    "agent.permission",
                    json!({
                        "request": key,
                        "title": call["title"].as_str().or(call["name"].as_str()).unwrap_or("a tool"),
                        "kind": call["kind"], "input": call["rawInput"], "locations": call["locations"],
                        "options": p["options"].as_array().map(|a| a.iter().map(|o| json!({"id": o["optionId"], "name": o["name"], "kind": o["kind"]})).collect::<Vec<_>>()),
                    }),
                );
            }
            // files and terminals stay with the agent (gamma offers neither)
            (Some(m), Some(id)) => {
                let _ = self
                    .respond_error(id, -32601, &format!("gamma does not provide {m}"))
                    .await;
            }
            _ => {}
        }
    }

    fn update(&self, ps: &ProjectState, actor: &str, u: &Value) {
        let text_of = |c: &Value| c["text"].as_str().map(String::from);
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                if let Some(t) = text_of(&u["content"]) {
                    self.text.lock().unwrap().push_str(&t);
                    ps.log.ephemeral(actor, "agent.delta", json!({"text": t}));
                }
            }
            "agent_thought_chunk" => {
                if let Some(t) = text_of(&u["content"]) {
                    self.thought.lock().unwrap().push_str(&t);
                }
            }
            "tool_call" | "tool_call_update" => {
                let id = u["toolCallId"].as_str().unwrap_or("").to_string();
                let input = &u["rawInput"];
                let has_input =
                    input.as_object().is_some_and(|o| !o.is_empty()) || input.is_string();
                let status = u["status"].as_str().unwrap_or("");
                let shown = self
                    .tools
                    .lock()
                    .unwrap()
                    .get(&id)
                    .copied()
                    .unwrap_or(false);
                // shown once, as soon as there is something to show (some agents send the
                // arguments only with an update)
                if !shown
                    && (has_input
                        || matches!(status, "completed" | "failed")
                        || u["sessionUpdate"] == "tool_call"
                            && u["title"]
                                .as_str()
                                .is_some_and(|t| t != "execute" && !t.is_empty()))
                {
                    self.flush(ps, actor);
                    self.tools.lock().unwrap().insert(id.clone(), true);
                    ps.log.push(
                        actor,
                        "agent.tool",
                        json!({"name": u["title"].as_str().or(u["name"].as_str()).unwrap_or("tool"), "input": input, "kind": u["kind"], "id": id}),
                    );
                } else if !shown {
                    self.tools
                        .lock()
                        .unwrap()
                        .entry(id.clone())
                        .or_insert(false);
                }
                if matches!(status, "completed" | "failed") {
                    ps.log.ephemeral(
                        actor,
                        "agent.tool_status",
                        json!({"id": id, "status": status}),
                    );
                }
            }
            "plan" => {
                self.flush(ps, actor);
                ps.log
                    .push(actor, "agent.plan", json!({"entries": u["entries"]}));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamma_tools_are_recognised() {
        assert!(is_gamma_tool(&json!({"title": "mcp__gamma__pdk_list"})));
        assert!(is_gamma_tool(&json!({"title": "gamma.view_render"})));
        assert!(is_gamma_tool(&json!({"title": "gamma_build"})));
        assert!(!is_gamma_tool(
            &json!({"title": "bash", "rawInput": {"command": "gamma build"}})
        ));
        assert!(!is_gamma_tool(&json!({"title": "Edit gamma.toml"})));
        assert!(!is_gamma_tool(
            &json!({"title": "gamma.toml", "kind": "edit"})
        ));
        assert!(!is_gamma_tool(
            &json!({"title": "gamma_run", "kind": "execute"})
        ));
    }

    #[test]
    fn providers_list_acp_agents() {
        let mut cfg = crate::config::AgentCfg::default();
        cfg.acp.push(crate::config::AcpAgentCfg {
            id: None,
            name: "My Agent".into(),
            command: "/nonexistent/agent".into(),
            args: vec!["acp".into()],
        });
        let v = providers(&cfg);
        let ids: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(&ids[..3], &["claude", "codex", "my-agent"]);
        assert!(ids.contains(&"omp") && ids.contains(&"opencode"));
        assert_eq!(v[2]["installed"], false);
        assert_eq!(
            acp_agent("my-agent", &cfg).unwrap().2,
            vec!["acp".to_string()]
        );
        assert_eq!(acp_agent("omp", &cfg).unwrap().1, "omp");
    }
}
