//! `gamma`: the hub, the MCP server, the simulation worker and the project
//! commands, in one program.

mod client;
mod mcp;
mod mcp_http;
#[cfg(test)]
mod reference;
mod worker;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use client::{Client, enc, enc_segment};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "gamma",
    version,
    about = "gamma: design, simulate and test photonic integrated circuits (hub, MCP server, worker and project commands)"
)]
struct Cli {
    /// Project folder (default: the current folder or a parent with gamma.toml)
    #[arg(long, short = 'C', global = true)]
    project: Option<PathBuf>,
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the hub (one per machine and user)
    Hub {
        /// Port on 127.0.0.1 (0: any free port)
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Folder of the built interface to serve to browsers
        #[arg(long)]
        ui: Option<PathBuf>,
        /// Exit after this many idle minutes (0: never)
        #[arg(long, default_value_t = 0)]
        idle_exit_min: u64,
        /// Print the browser address and keep running even if a hub is already up
        #[arg(long)]
        print_url: bool,
        /// Also answer to this host name: your own reverse proxy serves gamma there to
        /// other devices, after its own login, and adds the token to every request
        /// (repeatable). The hub still listens on 127.0.0.1 only.
        #[arg(long)]
        public_host: Vec<String>,
        /// Read the token from this file (created, readable by you only, if missing),
        /// so that it stays the same across restarts (for a proxy's configuration)
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// Run as a service: wait for another hub to end instead of exiting, and end when
        /// gamma is updated and nothing runs, for the service manager to start the new version
        #[arg(long)]
        service: bool,
    },
    /// MCP server for agents on standard input/output
    Mcp,
    /// Run one simulation and stream progress as JSON lines (used by the hub, locally or on a remote host)
    Worker {
        #[command(subcommand)]
        cmd: WorkerCmd,
    },
    /// Create a project in a folder (empty, or around a GDS file from any design tool)
    Init {
        /// Project folder (default: the current folder)
        dir: Option<PathBuf>,
        /// Project name (default: the folder or GDS file name)
        #[arg(long)]
        name: Option<String>,
        /// Start from this GDS file (copied into layout/)
        #[arg(long)]
        gds: Option<PathBuf>,
        /// Layer stack (stack.toml); default: generic 220 nm SOI
        #[arg(long)]
        stack: Option<PathBuf>,
        /// Ports (JSON or CSV: name,x,y,width,orientation,layer,datatype); default: from the GDS metadata if any
        #[arg(long)]
        ports: Option<PathBuf>,
    },
    /// Export a run's S-parameters (Touchstone .sNp or Lumerical INTERCONNECT .dat)
    Export {
        /// Simulation name
        sim: String,
        /// Run id (default: the latest finished run)
        #[arg(long)]
        run: Option<String>,
        /// touchstone or lumerical
        #[arg(long, default_value = "touchstone")]
        format: String,
        /// Also copy the file here
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Open a project in the hub and print its id and address
    Open {
        /// Project folder (default: the current folder)
        dir: Option<PathBuf>,
    },
    /// List bundled example projects or open an editable copy
    Examples {
        #[command(subcommand)]
        cmd: Option<ExampleCmd>,
    },
    /// Project overview
    Info,
    /// Regenerate files from their sources (all, layout, sim:<name>)
    Build {
        /// all, layout or sim:<name>
        #[arg(default_value = "all")]
        target: String,
    },
    /// What a simulation describes, the grid and run-time estimates
    Setup {
        /// Simulation name
        sim: String,
        /// The coarse preview variant
        #[arg(long)]
        preview: bool,
    },
    /// Run a simulation
    Run {
        /// Simulation name
        sim: String,
        /// cpu, cuda:0, cuda:0,1, vulkan:0 or metal:0
        #[arg(long)]
        device: Option<String>,
        /// Remote host name
        #[arg(long)]
        host: Option<String>,
        /// Run the coarse preview variant
        #[arg(long)]
        preview: bool,
        /// Return at once instead of following the job
        #[arg(long)]
        detach: bool,
    },
    /// List jobs, or follow/cancel one
    Jobs {
        /// Job id: follow it (default: list all jobs)
        id: Option<String>,
        /// Cancel the job
        #[arg(long)]
        cancel: bool,
    },
    /// Results of a run (latest by default)
    Results {
        /// Simulation name
        sim: String,
        /// Run id (default: the latest finished run)
        #[arg(long)]
        run: Option<String>,
        /// overview, sparams, spectrum, field, time, decay or farfield
        #[arg(long, default_value = "overview")]
        what: String,
        /// Monitor (for spectrum, field, time and farfield)
        #[arg(long)]
        monitor: Option<String>,
    },
    /// Design-rule and consistency checks
    Check,
    /// Solvers gamma knows, the gamma.toml entry each one runs, and which engines are installed
    Engines,
    /// List, inspect and run studies of structures, electronic circuits and crystal materials
    Study {
        /// Study name (default: list the studies)
        name: Option<String>,
        /// Run the study and print a summary of its results
        #[arg(long)]
        run: bool,
        /// Device of an atomsim run (cpu, cuda:0, vulkan:0, metal:0, auto); default: the study's own
        #[arg(long)]
        device: Option<String>,
        /// Print the summary of the latest run instead of what the study contains
        #[arg(long)]
        results: bool,
        /// Fit the dielectric response and write this material to the project stack
        #[arg(long, requires_all = ["name", "min_nm", "max_nm"], conflicts_with_all = ["run","results","field"])]
        material: Option<String>,
        /// Shortest wavelength in the material fit (nm)
        #[arg(long, requires = "material")]
        min_nm: Option<f64>,
        /// Longest wavelength in the material fit (nm)
        #[arg(long, requires = "material")]
        max_nm: Option<f64>,
        /// Finished DFT run to fit (default is the latest)
        #[arg(long, requires = "material")]
        run_id: Option<String>,
        /// Cut a field of the latest atomsim run (u, modes, temperature, ...): its range on one plane
        #[arg(long)]
        field: Option<String>,
        /// With --field: key=value among index (a mode, from 0), part (magnitude, x, y, z, re, im), normal (x, y, z), position (node or element along the normal), run
        #[arg(long = "cut", value_name = "KEY=VALUE")]
        cut: Vec<String>,
    },
    /// Films of the chip with light travelling through it (pic4D in Blender): list them, make one, render one
    Film {
        /// Film name (default: list the films and their renders)
        name: Option<String>,
        /// Make the film: write its pic4D scene from the layout and stack and add [[film]] to gamma.toml
        #[arg(long)]
        new: bool,
        /// With --new: the simulation whose latest run gives the field (else light drawn along the guides)
        #[arg(long)]
        field: Option<String>,
        /// Render the film
        #[arg(long)]
        render: bool,
        /// With --render: a quick preview (640x360, 2 s) instead of the final render
        #[arg(long)]
        preview: bool,
        /// Style: dark, white, black, blueprint or terminal
        #[arg(long)]
        style: Option<String>,
        /// Camera move: orbit, turntable, topdown, flyalong, push or still
        #[arg(long)]
        camera: Option<String>,
        /// Frame size, e.g. 1920x1080
        #[arg(long)]
        size: Option<String>,
        /// Length in seconds
        #[arg(long)]
        seconds: Option<f64>,
        /// With --render: render on this remote host
        #[arg(long)]
        host: Option<String>,
        /// With --render: return at once instead of following the render
        #[arg(long)]
        detach: bool,
    },
    /// gdsfactory PDKs: the open kits and which are installed, a kit's cells, one cell, using a kit
    Pdk {
        /// PDK module, e.g. cspdk.si220 (default: list the kits)
        pdk: Option<String>,
        /// A cell of the kit: build it and show its ports and size
        cell: Option<String>,
        /// With a kit: only cells whose name or documentation contains this word
        #[arg(long)]
        filter: Option<String>,
        /// With a cell: parameter values as JSON, e.g. '{"width_mmi": 8}'
        #[arg(long)]
        settings: Option<String>,
        /// With a cell: write a picture of it to this PNG file
        #[arg(long)]
        png: Option<PathBuf>,
        /// Use the kit in the project ([layout] pdk) and write its layer stack as stack.toml
        #[arg(long = "use")]
        use_it: bool,
        /// With --use: keep the project's stack.toml
        #[arg(long)]
        keep_stack: bool,
        /// Install one of the open kits' packages (cspdk, ubcpdk, qpdk, ...) into the project's Python
        #[arg(long)]
        install: Option<String>,
    },
    /// Render a viewer to PNG: gamma view layout -o out.png [key=value ...]
    View {
        /// layout, 3d, setup, field, live, spectrum, sparams, decay or time
        view: String,
        /// PNG file to write
        #[arg(short, long)]
        out: PathBuf,
        /// View parameters as key=value (sim, run, monitor, quantity, f, axis, coord, preview, job, highlight, window, theme, width, height)
        params: Vec<String>,
    },
    /// Create a checkpoint, or list them
    Checkpoint {
        /// Checkpoint message
        message: Option<String>,
        /// List the checkpoints instead
        #[arg(long)]
        list: bool,
    },
    /// Compare two checkpoints (or one with the current state)
    Diff {
        /// Checkpoint number
        a: u32,
        /// Second checkpoint (default: the current state)
        b: Option<u32>,
    },
    /// Remote simulation hosts
    Remote {
        #[command(subcommand)]
        cmd: RemoteCmd,
    },
    /// Connect an agent (Claude Code, Codex, omp, OpenCode, ...) to this project
    Agent {
        #[command(subcommand)]
        cmd: AgentCmd,
    },
    /// A project as one file (.gm): export it, import one, look inside one
    Project {
        #[command(subcommand)]
        cmd: ProjectCmd,
    },
    /// Connect an agent or app on this computer to gamma, for every project: adds gamma's
    /// MCP server to Claude Code, Codex, OpenCode or Gemini CLI, or says what to add to another
    Connect {
        /// claude, codex, opencode, gemini, or another name (shows what to add). Without
        /// one: which of them are installed and how each connects
        harness: Option<String>,
        /// Show the command instead of running it
        #[arg(long)]
        print: bool,
        /// Take gamma out of the harness again
        #[arg(long)]
        remove: bool,
        /// The address and token of the running hub's MCP endpoint, for apps that connect
        /// to an address instead of starting a program
        #[arg(long)]
        http: bool,
    },
    /// Stop the hub
    Stop,
}

#[derive(Subcommand)]
enum ExampleCmd {
    /// Open a fresh copy in the projects folder
    Open { name: String },
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Write the project into a .gm file (its files, generated GDS and specs, history)
    Export {
        /// The file to write (default: <project folder name>.gm in the current folder)
        file: Option<PathBuf>,
        /// Include the large result files runs keep out of git (fields, raw outputs)
        #[arg(long)]
        results: bool,
        /// Leave out gamma's generated files under build/
        #[arg(long)]
        no_build: bool,
        /// Leave out the history (checkpoints)
        #[arg(long)]
        no_history: bool,
    },
    /// Unpack a .gm file into a new project folder (automatic builds stay off until you turn them on)
    Import {
        /// The .gm file
        file: PathBuf,
        /// The new project folder (default: named after the project, in gamma's projects folder)
        #[arg(long)]
        to: Option<PathBuf>,
        /// Open it in the hub afterwards
        #[arg(long)]
        open: bool,
    },
    /// Show what a .gm file holds without unpacking it
    Inspect {
        /// The .gm file
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum WorkerCmd {
    /// Run a lightsim spec
    Run {
        /// lightsim JSON spec
        spec: PathBuf,
        /// cpu, cuda:0, cuda:0,1, vulkan:0 or metal:0
        #[arg(long, default_value = "cpu")]
        device: String,
        /// Results file (default: results.json next to the spec)
        #[arg(long)]
        out: Option<PathBuf>,
        /// auto, none, or COMPONENT,AXIS,COORDINATE
        #[arg(long, default_value = "auto")]
        slice: String,
        /// Seconds between progress messages
        #[arg(long, default_value_t = 1.0)]
        every: f64,
    },
    /// Version and devices of this machine
    Info,
}

#[derive(Subcommand)]
enum RemoteCmd {
    /// Add (or replace) a host
    Add {
        /// Name to refer to the host by
        name: String,
        /// user@host or an SSH config alias
        ssh: String,
        /// Command prefix for a job queue; with {host} it runs locally and reaches the host itself
        #[arg(long)]
        launcher: Option<String>,
        /// Path of gamma on the host
        #[arg(long)]
        program: Option<String>,
        /// The launcher exposes only the GPUs it grants (they are cuda:0.. inside the job)
        #[arg(long)]
        renumber_gpus: bool,
    },
    /// List the hosts
    List,
    /// Remove a host
    Remove {
        /// Host name
        name: String,
    },
    /// Check the connection, the installed gamma and its GPUs
    Test {
        /// Host name
        name: String,
    },
    /// Copy a gamma build for the host's platform to the host
    Install {
        /// Host name
        name: String,
        /// gamma program built for the host (e.g. gamma-linux-x86_64-cuda)
        #[arg(long)]
        binary: PathBuf,
    },
}

#[derive(Subcommand)]
enum AgentCmd {
    /// Write the MCP configuration an agent CLI reads in this project (.mcp.json for Claude Code; prints what to add for Codex or another agent)
    Setup {
        /// claude, codex, or the name of another agent
        #[arg(default_value = "claude")]
        provider: String,
    },
    /// Send a message to the in-app agent session
    Send {
        /// The message
        text: String,
    },
}

fn project_cmd(cli: &Cli, cmd: &ProjectCmd) -> Result<()> {
    use gamma_hub::archive;
    let size = |b: u64| {
        if b >= 1 << 30 {
            format!("{:.1} GB", b as f64 / 1e9)
        } else if b >= 1 << 20 {
            format!("{:.1} MB", b as f64 / 1e6)
        } else {
            format!("{:.0} kB", (b as f64 / 1e3).max(1.0))
        }
    };
    match cmd {
        ProjectCmd::Export {
            file,
            results,
            no_build,
            no_history,
        } => {
            let root = project_dir(cli)?;
            let out = match file {
                Some(f) => f.clone(),
                None => std::env::current_dir()?.join(format!(
                    "{}.{}",
                    root.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "project".into()),
                    archive::EXT
                )),
            };
            let out = if out.extension().is_none() {
                out.with_extension(archive::EXT)
            } else {
                out
            };
            let v = archive::export(
                &root,
                &out,
                archive::Options {
                    build: !no_build,
                    results: *results,
                    history: !no_history,
                },
            )?;
            print(cli, &v, |v| {
                format!(
                    "wrote {} ({}, {} files{})",
                    out.display(),
                    size(v["bytes"].as_u64().unwrap_or(0)),
                    v["files"],
                    if v["history"] == true {
                        format!(", {} checkpoints", v["checkpoints"])
                    } else {
                        String::new()
                    }
                )
            });
        }
        ProjectCmd::Import { file, to, open } => {
            let m = archive::inspect(file)?;
            let dest = match to {
                Some(t) => t.clone(),
                None => archive::free_folder(
                    &gamma_hub::config::UserConfig::load().projects_dir(),
                    &m.name,
                ),
            };
            archive::import(file, &dest)?;
            let dest = dunce::canonicalize(&dest).unwrap_or(dest);
            if *open {
                let c = Client::connect("cli")?;
                c.post("/api/open", json!({"path": dest}))?;
            }
            let v = json!({"root": dest, "name": m.name, "files": m.files.len(), "history": m.history, "checkpoints": m.checkpoints, "gamma": m.gamma});
            print(cli, &v, |_| {
                format!(
                    "imported \"{}\" into {}{}; automatic builds are off until you turn them on (its scripts run when you build)",
                    m.name,
                    dest.display(),
                    if m.history {
                        format!(
                            " with its history ({} checkpoint{})",
                            m.checkpoints,
                            if m.checkpoints == 1 { "" } else { "s" }
                        )
                    } else {
                        String::new()
                    }
                )
            });
        }
        ProjectCmd::Inspect { file } => {
            let m = archive::inspect(file)?;
            let v = json!(m);
            print(cli, &v, |_| {
                let total: u64 = m.files.iter().map(|e| e.size).sum();
                format!(
                    "\"{}\": {} files ({}), written by gamma {} on {}{}{}",
                    m.name,
                    m.files.len(),
                    size(total),
                    m.gamma,
                    m.exported,
                    if m.history {
                        format!(
                            ", history of {} checkpoint{}",
                            m.checkpoints,
                            if m.checkpoints == 1 { "" } else { "s" }
                        )
                    } else {
                        ", no history".into()
                    },
                    if m.options.results {
                        ", with full results"
                    } else {
                        ""
                    }
                )
            });
        }
    }
    Ok(())
}

fn project_dir(cli: &Cli) -> Result<PathBuf> {
    let d = cli.project.clone().unwrap_or(std::env::current_dir()?);
    Ok(gamma_core::Project::discover(&d)?.root)
}

fn print(cli: &Cli, v: &Value, human: impl FnOnce(&Value) -> String) {
    if cli.json {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    } else {
        println!("{}", human(v));
    }
}

/// A results summary (plots, bar charts, tables) as text: tables in full, a
/// line per plot.
fn summary_text(s: &Value) -> String {
    let mut o = String::new();
    for t in s["tables"].as_array().cloned().unwrap_or_default() {
        o += &format!("{}\n", t["title"].as_str().unwrap_or(""));
        for r in t["rows"].as_array().cloned().unwrap_or_default() {
            let cells: Vec<String> = r
                .as_array()
                .map(|c| {
                    c.iter()
                        .map(|x| {
                            x.as_str()
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| x.to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            match cells.as_slice() {
                [k, v] => o += &format!("  {k:<28} {v}\n"),
                _ => {
                    o += &format!(
                        "  {}\n",
                        cells
                            .iter()
                            .map(|c| format!("{c:>14}"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                }
            }
        }
    }
    for p in s["plots"].as_array().cloned().unwrap_or_default() {
        let series: Vec<&str> = p["series"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect())
            .unwrap_or_default();
        o += &format!(
            "plot: {} ({} points against {}; {})\n",
            p["title"].as_str().unwrap_or(""),
            p["x"].as_array().map(|a| a.len()).unwrap_or(0),
            p["xlabel"].as_str().unwrap_or("x"),
            series.join(", ")
        );
    }
    for b in s["bars"].as_array().cloned().unwrap_or_default() {
        o += &format!(
            "bar chart: {} ({} bars)\n",
            b["title"].as_str().unwrap_or(""),
            b["labels"].as_array().map(|a| a.len()).unwrap_or(0)
        );
    }
    o.trim_end().to_string()
}

fn fmt_s(s: f64) -> String {
    if s < 90.0 {
        format!("{s:.0} s")
    } else if s < 5400.0 {
        format!("{:.0} min", s / 60.0)
    } else {
        format!("{:.1} h", s / 3600.0)
    }
}

fn find_ui_dir(explicit: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(d) = explicit.or_else(|| std::env::var_os("GAMMA_UI_DIR").map(PathBuf::from)) {
        return Some(d);
    }
    find_resources("ui", "app/ui/dist", "index.html")
}

fn find_resources(folder: &str, source: &str, marker: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    // Prefer source resources for a checkout build. Installed applications
    // resolve resources relative to the executable, independent of the cwd.
    if dir.join(".cargo-lock").is_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(source);
        if path.join(marker).is_file() {
            return Some(path);
        }
    }
    [
        dir.join(folder),
        dir.join("../share/gamma").join(folder),
        dir.join("../Resources").join(folder),
        dir.join("../lib/gamma").join(folder),
    ]
    .into_iter()
    .find(|p| p.join(marker).is_file())
}

struct HubService {
    public_hosts: Vec<String>,
    token_file: Option<PathBuf>,
    service: bool,
}

/// The token in `path`, or a new one written there (readable by its owner only).
fn token_from_file(path: &std::path::Path) -> Result<String> {
    if let Ok(t) = std::fs::read_to_string(path) {
        let t = t.trim().to_string();
        if t.len() >= 16 {
            return Ok(t);
        }
    }
    let t: String = (0..48)
        .map(|_| format!("{:x}", rand::random::<u8>() & 0xf))
        .collect();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    gamma_core::fsutil::atomic_write(path, t.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(t)
}

/// When the program file changes (an update replaced it): its size and time.
fn exe_stamp() -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn run_hub(
    port: u16,
    ui: Option<PathBuf>,
    idle_exit_min: u64,
    print_url: bool,
    svc: HubService,
) -> Result<()> {
    loop {
        match gamma_hub::read_hub_info() {
            Some(i) if gamma_hub::discovery::alive(&i) => {
                if svc.service {
                    // a hub the desktop app started: this one starts when it has ended
                    eprintln!("waiting for the hub at {} (pid {}) to end", i.url(), i.pid);
                    std::thread::sleep(Duration::from_secs(15));
                    continue;
                }
                println!("a hub is already running at {} (pid {})", i.url(), i.pid);
                if print_url {
                    println!("{}/?token={}", i.url(), i.token);
                }
                return Ok(());
            }
            _ => break,
        }
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let token: String = match &svc.token_file {
            Some(f) => token_from_file(f)?,
            None => (0..32).map(|_| format!("{:x}", rand::random::<u8>() & 0xf)).collect(),
        };
        let worker = std::env::current_exe()?;
        let ui_dir = find_ui_dir(ui);
        let examples = find_resources("examples", "examples", "mmi-splitter/gamma.toml");
        let hub = gamma_hub::Hub::new(token.clone(), worker, ui_dir.clone(), examples);
        *hub.public_hosts.write().unwrap() = svc.public_hosts.clone();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.context("binding the hub's port")?;
        let addr = listener.local_addr()?;
        let info = gamma_hub::HubInfo { port: addr.port(), pid: std::process::id(), token: token.clone(), version: gamma_core::VERSION.into(), service: svc.service };
        gamma_hub::discovery::write_hub_info(&info)?;
        eprintln!("gamma hub {} on {}{}", gamma_core::VERSION, info.url(), if ui_dir.is_some() { "" } else { " (no interface folder: API only)" });
        if print_url {
            println!("{}/?token={}", info.url(), token);
        }
        let app = gamma_hub::api::router_with(hub.clone(), mcp_http::routes(info.clone()));
        let pid = std::process::id();
        let h2 = hub.clone();
        let h3 = hub.clone();
        let service = svc.service;
        let shutdown = async move {
            // a service ends when gamma has been updated and nothing runs; its service
            // manager starts the new version
            let updated = async {
                if !service {
                    std::future::pending::<()>().await;
                }
                let first = exe_stamp();
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    let now = exe_stamp();
                    if now.is_some() && now != first && h3.jobs.active() == 0 && h3.agents.sessions.lock().unwrap().iter().all(|(_, s)| s.try_lock().map(|g| !g.busy).unwrap_or(false)) {
                        eprintln!("gamma was updated: ending, for the new version to start");
                        break;
                    }
                }
            };
            let idle = async {
                if idle_exit_min == 0 {
                    std::future::pending::<()>().await;
                }
                let mut idle_since = std::time::Instant::now();
                loop {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    // a job, an agent session or an open window keeps the hub running
                    let busy = h2.jobs.active() > 0
                        || h2.agent_recent(Duration::from_secs(600))
                        || h2.window_waiting()
                        || h2.terminals.live() > 0
                        || !h2.agents.sessions.lock().unwrap().is_empty()
                        || h2.clients.load(std::sync::atomic::Ordering::Relaxed) > 0;
                    if busy {
                        idle_since = std::time::Instant::now();
                    } else if idle_since.elapsed() > Duration::from_secs(idle_exit_min * 60) {
                        break;
                    }
                }
            };
            #[cfg(unix)]
            {
                use tokio::signal::unix::{SignalKind, signal};
                let mut term = signal(SignalKind::terminate()).unwrap();
                tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {}, _ = idle => {}, _ = updated => {} }
            }
            #[cfg(not(unix))]
            {
                tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = idle => {}, _ = updated => {} }
            }
        };
        axum::serve(listener, app).with_graceful_shutdown(shutdown).await?;
        gamma_hub::discovery::remove_hub_info(pid);
        eprintln!("gamma hub stopped");
        Ok::<(), anyhow::Error>(())
    })
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = real_main(&cli) {
        eprintln!("gamma: {e:#}");
        std::process::exit(1);
    }
}

fn real_main(cli: &Cli) -> Result<()> {
    match &cli.cmd {
        Cmd::Hub {
            port,
            ui,
            idle_exit_min,
            print_url,
            public_host,
            token_file,
            service,
        } => run_hub(
            *port,
            ui.clone(),
            *idle_exit_min,
            *print_url,
            HubService {
                public_hosts: public_host.clone(),
                token_file: token_file.clone(),
                service: *service,
            },
        ),
        Cmd::Mcp => mcp::serve(cli.project.clone()),
        Cmd::Worker { cmd } => match cmd {
            WorkerCmd::Run {
                spec,
                device,
                out,
                slice,
                every,
            } => worker::run_worker(spec, device, out.as_deref(), slice, *every),
            WorkerCmd::Info => {
                println!("{}", worker::hello().line());
                Ok(())
            }
        },
        Cmd::Init {
            dir,
            name,
            gds,
            stack,
            ports,
        } => {
            let d = dir.clone().unwrap_or(std::env::current_dir()?);
            match gds {
                Some(g) => {
                    std::fs::create_dir_all(&d)?;
                    gamma_hub::projects::init_from_gds(
                        &d,
                        name.as_deref(),
                        g,
                        stack.as_deref(),
                        ports.as_deref(),
                    )?;
                }
                None => gamma_hub::projects::init_project(&d, name.as_deref())?,
            }
            println!("created a gamma project in {}", d.display());
            Ok(())
        }
        Cmd::Project { cmd } => project_cmd(cli, cmd),
        Cmd::Examples { cmd } => {
            let c = Client::connect("cli")?;
            match cmd {
                Some(ExampleCmd::Open { name }) => {
                    let v = c.post(
                        &format!("/api/examples/{}/open", enc_segment(name)),
                        json!({}),
                    )?;
                    print(cli, &v, |p| {
                        format!(
                            "Opened {} in {}",
                            p["name"].as_str().unwrap_or(""),
                            p["root"].as_str().unwrap_or("")
                        )
                    });
                }
                None => {
                    let v = c.get("/api/examples")?;
                    print(cli, &v, |v| {
                        v.as_array()
                            .into_iter()
                            .flatten()
                            .map(|e| {
                                format!(
                                    "{}  {} — {}",
                                    e["name"].as_str().unwrap_or(""),
                                    e["title"].as_str().unwrap_or(""),
                                    e["description"].as_str().unwrap_or("")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    });
                }
            }
            Ok(())
        }
        Cmd::Connect {
            harness,
            print,
            remove,
            http,
        } => connect(harness.as_deref(), *print, *remove, *http),
        Cmd::Stop => {
            match gamma_hub::read_hub_info() {
                Some(i) if gamma_hub::discovery::alive(&i) => {
                    gamma_hub::discovery::stop(&i)?;
                    println!("stopped the hub (pid {})", i.pid);
                }
                _ => println!("no hub is running"),
            }
            Ok(())
        }
        _ => project_command(cli),
    }
}

fn project_command(cli: &Cli) -> Result<()> {
    let c = Client::connect("cli")?;
    let root = project_dir(cli)?;
    let id = c.open(&root)?;
    let p = |rest: &str| format!("/api/p/{id}{rest}");
    match &cli.cmd {
        Cmd::Open { .. } => {
            let v = c.get(&p(""))?;
            print(cli, &v, |v| {
                format!(
                    "{} ({})\nhub: {}\nbrowser: {}/?token={}",
                    v["name"].as_str().unwrap_or(""),
                    id,
                    c.info.url(),
                    c.info.url(),
                    c.info.token
                )
            });
        }
        Cmd::Info => {
            let v = c.get(&p(""))?;
            let l = c.get(&p("/layout"))?;
            let s = c.get(&p("/sims"))?;
            let all = json!({"project": v, "layout": l["layout"], "sims": s});
            print(cli, &all, |_| {
                let mut o = format!(
                    "{}  {}\n",
                    v["name"].as_str().unwrap_or(""),
                    v["root"].as_str().unwrap_or("")
                );
                if let Some(lay) = l["layout"].as_object() {
                    o += &format!(
                        "layout: cell {} with {} polygons on {} layers, {} ports\n",
                        lay["top"].as_str().unwrap_or(""),
                        lay["polygons"],
                        lay["layers"].as_array().map(|a| a.len()).unwrap_or(0),
                        lay["ports"].as_array().map(|a| a.len()).unwrap_or(0)
                    );
                } else {
                    o += "layout: not built\n";
                }
                for x in s.as_array().cloned().unwrap_or_default() {
                    o += &format!(
                        "simulation {}: {}{}\n",
                        x["name"].as_str().unwrap_or(""),
                        x["spec"].as_str().unwrap_or(""),
                        if x["built"] == true {
                            ""
                        } else {
                            " (not built)"
                        }
                    );
                }
                o.trim_end().to_string()
            });
        }
        Cmd::Build { target } => {
            let v = c.post(&p("/build"), json!({"target": target}))?;
            print(cli, &v, |v| {
                v.as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| {
                                format!(
                                    "{}: {} in {:.1} s",
                                    x["target"].as_str().unwrap_or(""),
                                    if x["ok"] == true { "ok" } else { "failed" },
                                    x["seconds"].as_f64().unwrap_or(0.0)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Cmd::Setup { sim, preview } => {
            let v = c.get(&p(&format!(
                "/sims/{}/setup?preview={}",
                enc(sim),
                *preview as u8
            )))?;
            print(cli, &v, |v| {
                let g = &v["grid"];
                let mut o = format!(
                    "{}: {} x {} x {} = {:.2} M cells, {} steps of {:.3} fs, about {:.2} GB\n",
                    v["name"].as_str().unwrap_or(""),
                    g["n"][0],
                    g["n"][1],
                    g["n"][2],
                    g["cells"].as_f64().unwrap_or(0.0) / 1e6,
                    g["steps"],
                    g["dt"].as_f64().unwrap_or(0.0) * 1e15,
                    g["memory_bytes"].as_f64().unwrap_or(0.0) / 1e9
                );
                for e in v["estimates"].as_array().cloned().unwrap_or_default() {
                    o += &format!(
                        "  {:<10} {:<36} ~{}\n",
                        e["device"].as_str().unwrap_or(""),
                        e["name"].as_str().unwrap_or(""),
                        fmt_s(e["seconds"].as_f64().unwrap_or(0.0))
                    );
                }
                for ob in v["objects"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter(|o| o["kind"] != "structure")
                {
                    o += &format!(
                        "  {} {} ({})\n",
                        ob["kind"].as_str().unwrap_or(""),
                        ob["name"].as_str().unwrap_or(""),
                        ob["type"].as_str().unwrap_or("")
                    );
                }
                o.trim_end().to_string()
            });
        }
        Cmd::Run {
            sim,
            device,
            host,
            preview,
            detach,
        } => {
            let job = c.post(
                &p(&format!("/sims/{}/run", enc(sim))),
                json!({"device": device, "host": host, "preview": preview}),
            )?;
            let jid = job["id"].as_str().unwrap_or("").to_string();
            if *detach {
                print(cli, &job, |j| {
                    format!(
                        "queued job {} ({} on {})",
                        j["id"].as_str().unwrap_or(""),
                        j["sim"].as_str().unwrap_or(""),
                        j["host"].as_str().unwrap_or("this machine")
                    )
                });
                return Ok(());
            }
            eprintln!(
                "job {jid}: {sim} on {}{}",
                job["host"]
                    .as_str()
                    .map(|h| format!("{h} "))
                    .unwrap_or_default(),
                job["device"].as_str().unwrap_or("")
            );
            let mut last = String::new();
            let j = c.wait_job(&jid, None, |j| {
                let pr = &j["progress"];
                let line = if pr.is_null() {
                    format!("  {}", j["status"].as_str().unwrap_or(""))
                } else {
                    format!(
                        "  step {}/{}  decay {}  {} Mcells/s",
                        pr["step"],
                        pr["steps"],
                        pr["decay"]
                            .as_f64()
                            .map(|d| format!("{d:.1e}"))
                            .unwrap_or("-".into()),
                        pr["mcells_per_s"]
                            .as_f64()
                            .map(|r| format!("{r:.0}"))
                            .unwrap_or("-".into())
                    )
                };
                if line != last {
                    eprintln!("{line}");
                    last = line;
                }
            })?;
            print(cli, &j, |j| match j["status"].as_str() {
                Some("done") => format!(
                    "done: results/{}/{}",
                    j["sim"].as_str().unwrap_or(""),
                    j["run_id"].as_str().unwrap_or("")
                ),
                s => format!("{}: {}", s.unwrap_or(""), j["error"].as_str().unwrap_or("")),
            });
            if j["status"] != "done" {
                bail!("the run did not finish");
            }
        }
        Cmd::Jobs { id, cancel } => match id {
            Some(i) if *cancel => print(
                cli,
                &c.post(&format!("/api/jobs/{}/cancel", enc(i)), json!({}))?,
                |j| {
                    format!(
                        "{}: {}",
                        j["id"].as_str().unwrap_or(""),
                        j["status"].as_str().unwrap_or("")
                    )
                },
            ),
            Some(i) => print(cli, &c.get(&format!("/api/jobs/{}", enc(i)))?, |j| {
                serde_json::to_string_pretty(j).unwrap_or_default()
            }),
            None => print(cli, &c.get("/api/jobs")?, |v| {
                v.as_array()
                    .map(|a| {
                        a.iter()
                            .map(|j| {
                                format!(
                                    "{}  {:<10} {:<16} {} {}",
                                    j["id"].as_str().unwrap_or(""),
                                    j["status"].as_str().unwrap_or(""),
                                    j["sim"].as_str().unwrap_or(""),
                                    j["host"].as_str().unwrap_or("local"),
                                    j["device"].as_str().unwrap_or("")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            }),
        },
        Cmd::Results {
            sim,
            run,
            what,
            monitor,
        } => {
            let run = match run {
                Some(r) => r.clone(),
                None => {
                    let runs = c.get(&p(&format!("/runs?sim={}", enc(sim))))?;
                    runs.as_array()
                        .and_then(|a| a.iter().find(|r| r["has_results"] == true))
                        .and_then(|r| r["id"].as_str().map(|s| s.to_string()))
                        .context("no finished run")?
                }
            };
            let mut url = p(&format!("/runs/{}/{}/{}", enc(sim), enc(&run), enc(what)));
            if let Some(m) = monitor {
                url += &format!("?monitor={}", enc(m));
            }
            let v = c.get(&url)?;
            print(cli, &v, |v| {
                serde_json::to_string_pretty(v).unwrap_or_default()
            });
        }
        Cmd::Export { sim, run, format, out } => {
            let run = match run {
                Some(r) => r.clone(),
                None => {
                    let runs = c.get(&p(&format!("/runs?sim={}", enc(sim))))?;
                    runs.as_array().and_then(|a| a.iter().find(|r| r["has_results"] == true)).and_then(|r| r["id"].as_str().map(|s| s.to_string())).context("no finished run")?
                }
            };
            let v = c.post(&p(&format!("/runs/{}/{}/export", enc(sim), enc(&run))), json!({"format": format}))?;
            if let Some(o) = out {
                std::fs::write(o, v["text"].as_str().unwrap_or(""))?;
            }
            println!("wrote {}{}", v["path"].as_str().unwrap_or(""), out.as_ref().map(|o| format!(" and {}", o.display())).unwrap_or_default());
        }
        Cmd::Engines => {
            // with the project: an engine installed in its Python environment counts
            let v = c.get(&format!("/api/engines?project={id}"))?;
            print(cli, &v, |v| {
                v["engines"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|e| {
                        let state = if e["available"] != true {
                            "not in this version".to_string()
                        } else if e["installed"] == true {
                            e["version"].as_str().unwrap_or("installed").to_string()
                        } else {
                            "not installed".to_string()
                        };
                        format!(
                            "{:<12} {:<12} [[{}]]{} {:<22} {}",
                            e["id"].as_str().unwrap_or(""),
                            e["engine"].as_str().unwrap_or(""),
                            e["entry"].as_str().unwrap_or(""),
                            " ".repeat(10usize.saturating_sub(e["entry"].as_str().unwrap_or("").len())),
                            state,
                            e["domain"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Cmd::Film {
            name,
            new,
            field,
            render,
            preview,
            style,
            camera,
            size,
            seconds,
            host,
            detach,
        } => match (name, *new, *render) {
            (None, _, _) => {
                let v = c.get(&p("/films"))?;
                print(cli, &v, |v| {
                    let mut o = format!(
                        "pic4D: {}\nBlender: {}\nffmpeg: {}\n",
                        v["pic4d"].as_str().unwrap_or("not installed (pip install \"pic4d @ git+https://github.com/su3co/pic4D\")"),
                        match v["blender"]["path"].as_str() {
                            Some(b) => format!("{} ({b})", v["blender"]["version"].as_str().unwrap_or("?")),
                            None => "not installed".into(),
                        },
                        if v["ffmpeg"] == true { "installed" } else { "not installed (frames only, no video)" }
                    );
                    let films = v["films"].as_array().cloned().unwrap_or_default();
                    if films.is_empty() {
                        o += "no films (gamma film NAME --new [--field SIM])";
                    }
                    for f in films {
                        let runs = f["runs"].as_array().cloned().unwrap_or_default();
                        o += &format!(
                            "\n{}  {}{}  {} renders",
                            f["name"].as_str().unwrap_or(""),
                            f["scene"].as_str().unwrap_or(""),
                            f["field"].as_str().map(|s| format!("  field of {s}")).unwrap_or_default(),
                            runs.len()
                        );
                        if let Some(r) = runs.last() {
                            o += &format!(
                                "\n  latest {}: {} {} frames{}",
                                r["id"].as_str().unwrap_or(""),
                                r["status"].as_str().unwrap_or(""),
                                r["frames_on_disk"],
                                r["video"].as_str().map(|v| format!(", video {v}")).unwrap_or_default()
                            );
                        }
                    }
                    o
                });
            }
            (Some(n), true, _) => {
                let v = c.post(&p("/films"), json!({"name": n, "field": field, "style": style, "camera": camera, "size": size, "seconds": seconds}))?;
                print(cli, &v, |v| format!("wrote {} and added film {n} to gamma.toml", v["scene"].as_str().unwrap_or("")));
            }
            (Some(n), false, true) => {
                let body = json!({"quality": if *preview { "preview" } else { "final" }, "style": style, "camera": camera, "size": size, "seconds": seconds, "host": host});
                let job = c.post(&p(&format!("/films/{}/render", enc(n))), body)?;
                let id = job["id"].as_str().unwrap_or("").to_string();
                if *detach {
                    print(cli, &job, |j| format!("render {} of film {n} queued ({} frames)", id, j["frames"]));
                } else {
                    let mut last = 0u64;
                    let j = c.wait_film(&id, None, |j| {
                        let r = j["rendered"].as_u64().unwrap_or(0);
                        if !cli.json && r != last {
                            last = r;
                            eprint!("\rframe {r} of {}", j["frames"]);
                        }
                    })?;
                    if !cli.json {
                        eprintln!();
                    }
                    print(cli, &j, |j| {
                        format!(
                            "{} {}: {} of {} frames in results/films/{n}/{}{}",
                            j["status"].as_str().unwrap_or(""),
                            id,
                            j["rendered"],
                            j["frames"],
                            j["run"].as_str().unwrap_or(""),
                            j["error"].as_str().map(|e| format!("\n{e}")).unwrap_or_default()
                        )
                    });
                    if j["status"] != "done" {
                        std::process::exit(1);
                    }
                }
            }
            (Some(n), false, false) => {
                let v = c.get(&p("/films"))?;
                let f = v["films"]
                    .as_array()
                    .and_then(|a| a.iter().find(|f| f["name"] == n.as_str()).cloned())
                    .with_context(|| format!("no film named {n}"))?;
                print(cli, &f, |f| serde_json::to_string_pretty(f).unwrap_or_default());
            }
        },
        Cmd::Study {name: Some(n), material: Some(material), min_nm, max_nm, run_id, ..} => {
            let v = c.post(&p(&format!("/studies/{}/material", enc(n))),
                json!({"material":material,"min_nm":min_nm,"max_nm":max_nm,"run":run_id}))?;
            print(cli,&v,|v|format!("Updated material {material} from run {}. Fit RMS error in ε = {:.5}.",
                v["fit"]["run"].as_str().unwrap_or(""),v["fit"]["rms_epsilon"].as_f64().unwrap_or_default()));
        }
        Cmd::Study {
            name: Some(n),
            field: Some(field),
            cut,
            ..
        } => {
            let mut q = format!("field={}", enc(field));
            for kv in cut {
                let (k, v) = kv
                    .split_once('=')
                    .with_context(|| format!("'{kv}' should be key=value"))?;
                q += &format!("&{}={}", enc(k), enc(v));
            }
            let v = c.get(&p(&format!("/studies/{}/field?{q}", enc(n))))?;
            print(cli, &v, |v| {
                let (a, b) = (
                    v["axes"][0].as_str().unwrap_or(""),
                    v["axes"][1].as_str().unwrap_or(""),
                );
                let unit = v["unit"].as_str().unwrap_or("");
                let mut o = format!(
                    "{} ({}), {} of {}, {a}-{b} plane at {} = {:.6e} m ({} of {} along {})
",
                    v["field"].as_str().unwrap_or(""),
                    v["part"].as_str().unwrap_or(""),
                    v["index"].as_u64().map(|i| i + 1).unwrap_or(1),
                    v["count"],
                    v["normal"].as_str().unwrap_or(""),
                    v["at"].as_f64().unwrap_or(0.0),
                    v["position"],
                    v["positions"],
                    v["normal"].as_str().unwrap_or("")
                );
                match v["max"].as_f64() {
                    Some(max) => {
                        o += &format!(
                            "range {:.6e} to {max:.6e} {unit}
largest magnitude {:.6e} {unit} at {a} = {:.6e} m, {b} = {:.6e} m",
                            v["min"].as_f64().unwrap_or(0.0),
                            v["peak"]["value"].as_f64().unwrap_or(0.0),
                            v["peak"][a].as_f64().unwrap_or(0.0),
                            v["peak"][b].as_f64().unwrap_or(0.0)
                        )
                    }
                    None => o += "the plane lies outside the structure",
                }
                o
            });
        }
        Cmd::Study {
            name,
            run,
            device,
            results,
            ..
        } => match name {
            None => {
                let v = c.get(&p("/studies"))?;
                print(cli, &v, |v| {
                    let mut o = String::new();
                    for e in v["engines"].as_array().cloned().unwrap_or_default() {
                        o += &format!(
                            "{}: {}\n",
                            e["engine"].as_str().unwrap_or(""),
                            match e["version"].as_str() {
                                Some(ver) => format!("installed ({ver})"),
                                None if e["available"] == true => "installed".to_string(),
                                None => "not installed".to_string(),
                            }
                        );
                    }
                    let studies = v["studies"].as_array().cloned().unwrap_or_default();
                    if studies.is_empty() {
                        o += "no studies: add one under [[study]] in gamma.toml";
                    }
                    for x in studies {
                        o += &format!(
                            "study {} ({}): {}{}, {} runs\n",
                            x["name"].as_str().unwrap_or(""),
                            x["engine"].as_str().unwrap_or(""),
                            x["file"].as_str().unwrap_or(""),
                            if x["built"] == true { "" } else { " (not built)" },
                            x["runs"]
                        );
                    }
                    o.trim_end().to_string()
                });
            }
            Some(n) if *run => {
                let body = match device {
                    Some(d) => json!({"device": d}),
                    None => json!({}),
                };
                let v = c.post(&p(&format!("/studies/{}/run", enc(n))), body)?;
                print(cli, &v, |v| {
                    format!(
                        "run {} finished in {:.2} s\n{}",
                        v["run"].as_str().unwrap_or(""),
                        v["info"]["seconds"].as_f64().unwrap_or(0.0),
                        summary_text(&v["summary"])
                    )
                });
            }
            Some(n) if *results => {
                let v = c.get(&p(&format!("/studies/{}/results", enc(n))))?;
                print(cli, &v, |v| match v["run"].as_str() {
                    Some(r) => format!(
                        "run {r}\n{}\nfiles:\n  {}",
                        summary_text(&v["summary"]),
                        v["files"]
                            .as_array()
                            .map(|f| f.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n  "))
                            .unwrap_or_default()
                    ),
                    None => "no finished run".into(),
                });
            }
            Some(n) => {
                let v = c.get(&p(&format!("/studies/{}", enc(n))))?;
                print(cli, &v, |v| {
                    serde_json::to_string_pretty(v).unwrap_or_default()
                });
            }
        },
        Cmd::Check => {
            let v = c.get(&p("/check"))?;
            print(cli, &v, |v| {
                let f = v["findings"].as_array().cloned().unwrap_or_default();
                if f.is_empty() {
                    return "no findings".into();
                }
                f.iter()
                    .map(|x| {
                        format!(
                            "{:<8} {:<22} {}",
                            x["severity"].as_str().unwrap_or(""),
                            x["rule"].as_str().unwrap_or(""),
                            x["message"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Cmd::Pdk {
            pdk,
            cell,
            filter,
            settings,
            png,
            use_it,
            keep_stack,
            install,
        } => {
            if let Some(pkg) = install {
                eprintln!("installing {pkg} into the project's Python environment...");
                let v = c.post(&p("/pdks/install"), json!({"package": pkg}))?;
                print(cli, &v, |v| format!("installed {} in {:.0} s", v["package"].as_str().unwrap_or(""), v["seconds"].as_f64().unwrap_or(0.0)));
            } else if let Some(m) = pdk.as_deref().filter(|_| *use_it) {
                let v = c.post(&p("/pdks/use"), json!({"pdk": m, "stack": !*keep_stack}))?;
                print(cli, &v, |v| {
                    format!(
                        "the project uses {} ({} {}){}\n{}",
                        v["pdk"].as_str().unwrap_or(""),
                        v["name"].as_str().unwrap_or(""),
                        v["version"].as_str().unwrap_or(""),
                        v["stack"].as_str().map(|s| format!("; its layer stack is now {s}")).unwrap_or_default(),
                        v["note"].as_str().unwrap_or("")
                    )
                });
            } else if let (Some(m), Some(cell)) = (pdk, cell) {
                let q = settings.as_ref().map(|s| format!("?settings={}", enc(s))).unwrap_or_default();
                let base = p(&format!("/pdks/{}/cells/{}", enc(m), enc(cell)));
                let v = c.get(&format!("{base}{q}"))?;
                if let Some(f) = png {
                    let sep = if q.is_empty() { "?" } else { "&" };
                    let bytes = c.get_bytes(&format!("{base}/render{q}{sep}width=1200&height=750"))?;
                    std::fs::write(f, bytes)?;
                }
                print(cli, &v, |v| {
                    let b: Vec<f64> = v["bbox"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
                    let mut o = format!("{} ({}): ", cell, v["component"].as_str().unwrap_or(""));
                    if b.len() == 4 {
                        o += &format!("{:.2} x {:.2} um", b[2] - b[0], b[3] - b[1]);
                    }
                    for port in v["ports"].as_array().into_iter().flatten() {
                        o += &format!(
                            "\n  port {}: ({:.3}, {:.3}) um, {} um wide, facing {} deg",
                            port["name"].as_str().unwrap_or(""),
                            port["x"].as_f64().unwrap_or(0.0),
                            port["y"].as_f64().unwrap_or(0.0),
                            port["width"],
                            port["orientation"]
                        );
                    }
                    if let Some(f) = png {
                        o += &format!("\nwrote {}", f.display());
                    }
                    o
                });
            } else if let Some(m) = pdk {
                let mut q = String::new();
                if let Some(f) = filter {
                    q = format!("?filter={}", enc(f));
                }
                let info = c.get(&p(&format!("/pdks/{}{q}", enc(m))))?;
                let cells = gamma_hub::pdk::filter_cells(&info, filter.as_deref());
                print(cli, &info, |v| {
                    let mut o = format!(
                        "{} ({} {}): {} cells{}\n",
                        v["module"].as_str().unwrap_or(""),
                        v["name"].as_str().unwrap_or(""),
                        v["version"].as_str().unwrap_or(""),
                        v["cells"].as_array().map(|a| a.len()).unwrap_or(0),
                        if v["active"] == true { ", in use" } else { "" }
                    );
                    for x in &cells {
                        o += &format!("  {}  {}\n      {}\n", x["name"].as_str().unwrap_or(""), x["doc"].as_str().unwrap_or(""), gamma_hub::pdk::params_line(x));
                    }
                    o.trim_end().to_string()
                });
            } else {
                let v = c.get(&p("/pdks"))?;
                print(cli, &v, |v| {
                    let mut o = format!(
                        "gdsfactory {} in {}\n",
                        v["gdsfactory"].as_str().unwrap_or("not installed"),
                        v["interpreter"].as_str().unwrap_or("")
                    );
                    for k in v["pdks"].as_array().into_iter().flatten() {
                        let m = k["module"].as_str().unwrap_or("");
                        o += &format!(
                            "{} {:16} {:30} {}\n",
                            if v["active"] == m { "*" } else { " " },
                            m,
                            k["title"].as_str().unwrap_or(""),
                            if k["installed"] == true {
                                k["version"].as_str().unwrap_or("").to_string()
                            } else {
                                format!("not installed (pip install {})", k["package"].as_str().unwrap_or(""))
                            }
                        );
                    }
                    o.trim_end().to_string()
                });
            }
        }
        Cmd::View { view, out, params } => {
            let mut q = format!("view={}", enc(view));
            for kv in params {
                let (k, v) = kv
                    .split_once('=')
                    .with_context(|| format!("parameter '{kv}' should be key=value"))?;
                q += &format!("&{}={}", enc(k), enc(v));
            }
            let png = c.get_bytes(&p(&format!("/render?{q}")))?;
            std::fs::write(out, &png)?;
            println!("wrote {} ({} bytes)", out.display(), png.len());
        }
        Cmd::Checkpoint { message, list } => {
            if *list {
                let v = c.get(&p("/checkpoints"))?;
                print(cli, &v, |v| {
                    v["checkpoints"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|x| {
                                    format!(
                                        "{:>3}  {}  {:<20} {}",
                                        x["n"],
                                        &x["commit"].as_str().unwrap_or("")
                                            [..8.min(x["commit"].as_str().unwrap_or("").len())],
                                        x["actor"].as_str().unwrap_or(""),
                                        x["message"].as_str().unwrap_or("")
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default()
                });
            } else {
                let v = c.post(
                    &p("/checkpoints"),
                    json!({"message": message.clone().unwrap_or_else(|| "Checkpoint".into())}),
                )?;
                print(cli, &v, |v| {
                    if v.is_null() {
                        "nothing changed since the last checkpoint".into()
                    } else {
                        format!("checkpoint {}", v["n"])
                    }
                });
            }
        }
        Cmd::Diff { a, b } => {
            let mut url = p(&format!("/checkpoints/diff?a={a}"));
            if let Some(b) = b {
                url += &format!("&b={b}");
            }
            let v = c.get(&url)?;
            print(cli, &v, |v| {
                serde_json::to_string_pretty(v).unwrap_or_default()
            });
        }
        Cmd::Remote { cmd } => match cmd {
            RemoteCmd::Add {
                name,
                ssh,
                launcher,
                program,
                renumber_gpus,
            } => print(
                cli,
                &c.post(
                    "/api/remotes",
                    json!({"name": name, "ssh": ssh, "launcher": launcher, "program": program, "renumber_gpus": renumber_gpus}),
                )?,
                |v| format!("added remote {}", v["name"].as_str().unwrap_or("")),
            ),
            RemoteCmd::List => print(cli, &c.get("/api/remotes")?, |v| {
                v.as_array()
                    .map(|a| {
                        a.iter()
                            .map(|r| {
                                format!(
                                    "{:<16} {}",
                                    r["name"].as_str().unwrap_or(""),
                                    r["ssh"].as_str().unwrap_or("")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            }),
            RemoteCmd::Remove { name } => print(
                cli,
                &c.delete(&format!("/api/remotes/{}", enc(name)))?,
                |_| format!("removed {name}"),
            ),
            RemoteCmd::Test { name } => print(
                cli,
                &c.post(&format!("/api/remotes/{}/test", enc(name)), json!({}))?,
                |v| serde_json::to_string_pretty(v).unwrap_or_default(),
            ),
            RemoteCmd::Install { name, binary } => print(
                cli,
                &c.post(
                    &format!("/api/remotes/{}/install", enc(name)),
                    json!({"binary": dunce::canonicalize(binary)?}),
                )?,
                |v| serde_json::to_string_pretty(v).unwrap_or_default(),
            ),
        },
        Cmd::Agent { cmd } => match cmd {
            AgentCmd::Setup { provider } => agent_setup(&root, provider)?,
            AgentCmd::Send { text } => {
                c.post(&p("/agent/send"), json!({"text": text}))?;
                println!("sent");
            }
        },
        _ => unreachable!(),
    }
    Ok(())
}

fn agent_setup(root: &Path, provider: &str) -> Result<()> {
    let exe = std::env::current_exe()?;
    gamma_hub::agent::install_skills(root)?;
    match provider {
        "claude" => {
            let path = root.join(".mcp.json");
            let mut v: Value = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(json!({"mcpServers": {}}));
            v["mcpServers"]["gamma"] = json!({"command": exe, "args": ["mcp"]});
            gamma_core::fsutil::atomic_write(&path, serde_json::to_string_pretty(&v)?.as_bytes())?;
            println!(
                "wrote {} — start `claude` in {} and the gamma tools are available (approve the server when asked)",
                path.display(),
                root.display()
            );
        }
        "codex" => {
            println!(
                "add to ~/.codex/config.toml:\n\n[mcp_servers.gamma]\ncommand = \"{}\"\nargs = [\"mcp\"]\n\nthen run `codex` in {}",
                exe.display(),
                root.display()
            );
        }
        other => {
            println!(
                "add gamma's MCP server to {other}'s MCP servers (stdio):\n\n  command: {}\n  args: [\"mcp\"]\n\nthen start {other} in {}; gamma's skills are in {}. \
                 To have {other} work inside gamma's window instead, choose it in the agent panel (it must speak the Agent Client Protocol; \
                 one gamma does not list goes under [[agent.acp]] in {}).",
                exe.display(),
                root.display(),
                root.join(".claude/skills").display(),
                gamma_hub::config::UserConfig::path().display()
            );
        }
    }
    Ok(())
}

/// How each harness with a command for it takes an MCP server for every
/// project: its program, the arguments that add `gamma mcp` and the ones that
/// remove it.
fn harness_commands(gamma: &str) -> Vec<(&'static str, &'static str, Vec<String>, Vec<String>)> {
    let v = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    vec![
        (
            "claude",
            "Claude Code",
            v(&["mcp", "add", "--scope", "user", "gamma", "--", gamma, "mcp"]),
            v(&["mcp", "remove", "--scope", "user", "gamma"]),
        ),
        (
            "codex",
            "Codex",
            v(&["mcp", "add", "gamma", "--", gamma, "mcp"]),
            v(&["mcp", "remove", "gamma"]),
        ),
        (
            "opencode",
            "OpenCode",
            v(&["mcp", "add", "--global", "gamma", "--", gamma, "mcp"]),
            vec![],
        ),
        (
            "gemini",
            "Gemini CLI",
            v(&["mcp", "add", "--scope", "user", "gamma", gamma, "mcp"]),
            v(&["mcp", "remove", "--scope", "user", "gamma"]),
        ),
    ]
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

fn connect(harness: Option<&str>, print: bool, remove: bool, http: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    let gamma = exe.display().to_string();
    let known = harness_commands(&gamma);
    let entry = serde_json::to_string_pretty(
        &json!({"mcpServers": {"gamma": {"command": gamma, "args": ["mcp"]}}}),
    )?;
    if http {
        let c = Client::connect("cli")?;
        println!(
            "gamma's MCP endpoint (Streamable HTTP), served by the hub running now:\n\n  \
             address  {}/mcp\n  header   Authorization: Bearer {}\n\n\
             The port and the token are new each time the hub starts. For an address that stays, \
             run the hub yourself:\n\n  gamma hub --port 7421 --token-file <a file only you can read>\n\n\
             An agent on this computer connects more simply by starting `gamma mcp` \
             (`gamma connect <harness>`).",
            c.info.url(),
            c.info.token
        );
        return Ok(());
    }
    let Some(name) = harness else {
        println!(
            "gamma serves its tools to any agent that speaks MCP. The agent starts `gamma mcp` \
             (which starts gamma's hub when none runs); nothing has to be open first.\n"
        );
        for (program, title, add, _) in &known {
            let found = gamma_hub::agent::which(program).is_some();
            println!(
                "  {title}: {}\n      gamma connect {program}    (runs: {})",
                if found { "installed" } else { "not found" },
                command_line(program, add)
            );
        }
        println!(
            "\nAnother agent or app (Cursor, VS Code, Claude Desktop, omp, Goose, ...): add this to its MCP servers\n\n{entry}\n\n\
             One that connects to an address: `gamma connect --http`.\n\
             For one project only: `gamma agent setup` in its folder."
        );
        return Ok(());
    };
    let Some((program, title, add, rm)) = known.iter().find(|k| k.0 == name) else {
        println!(
            "gamma has no command for {name}: add this to its MCP servers (a program on standard input and output)\n\n{entry}"
        );
        return Ok(());
    };
    let args = if remove { rm } else { add };
    if args.is_empty() {
        bail!(
            "{title} has no command to remove a server: take `gamma` out of its configuration file"
        );
    }
    if print {
        println!("{}", command_line(program, args));
        return Ok(());
    }
    let Some(path) = gamma_hub::agent::which(program) else {
        bail!(
            "{title} (`{program}`) is not on PATH; once it is installed: {}",
            command_line(program, args)
        );
    };
    let run = |args: &[String]| gamma_core::process::command(&path).args(args).status();
    let mut status = run(args)?;
    if !status.success() && !remove && !rm.is_empty() {
        // already there from an earlier version or another folder: replace it
        let _ = run(rm);
        status = run(args)?;
    }
    if !status.success() {
        bail!("`{}` failed", command_line(program, args));
    }
    if remove {
        println!("gamma is no longer among {title}'s MCP servers");
    } else {
        println!(
            "{title} now has gamma's tools in every project: ask it to open a gamma project or example and show it to you"
        );
    }
    Ok(())
}
