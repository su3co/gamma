//! End to end: a hub process, a project with a GDS and a lightsim spec, the
//! HTTP API, a CPU run through a worker process, checkpoints, and the MCP
//! server as an agent would use it.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const GAMMA: &str = env!("CARGO_BIN_EXE_gamma");

struct Hub {
    child: Child,
    url: String,
    token: String,
    env: Vec<(String, PathBuf)>,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_hub(dir: &Path) -> Hub {
    start_hub_with(dir, &[])
}

/// A hub with more environment variables (the programs of the engines).
#[allow(clippy::zombie_processes)] // waited for in Drop
fn start_hub_with(dir: &Path, more: &[(&str, PathBuf)]) -> Hub {
    let mut env = vec![
        ("GAMMA_RUNTIME_DIR".to_string(), dir.join("rt")),
        ("GAMMA_DATA_DIR".to_string(), dir.join("data")),
        ("GAMMA_CONFIG_DIR".to_string(), dir.join("cfg")),
    ];
    env.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
    let mut cmd = Command::new(GAMMA);
    cmd.args(["hub", "--port", "0"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // the engines of a test are the ones it names, not this machine's
    for k in [
        "GAMMA_ATOMSIM",
        "GAMMA_ELECTRONSIM",
        "GAMMA_LIGHTSIM_QUANTUM",
        "GAMMA_PIC4D",
        "PIC4D_BLENDER",
    ] {
        cmd.env_remove(k);
    }
    for (k, v) in &env {
        cmd.env(k, v);
    }
    let child = cmd.spawn().unwrap();
    let t0 = Instant::now();
    loop {
        if let Ok(t) = std::fs::read_to_string(dir.join("rt/hub.json")) {
            let v: Value = serde_json::from_str(&t).unwrap();
            return Hub {
                child,
                url: format!("http://127.0.0.1:{}", v["port"]),
                token: v["token"].as_str().unwrap().into(),
                env,
            };
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "hub did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Hub {
    fn get(&self, p: &str) -> Value {
        let r = reqwest::blocking::Client::new()
            .get(format!("{}{p}", self.url))
            .bearer_auth(&self.token)
            .send()
            .unwrap();
        let s = r.status();
        let v: Value = r.json().unwrap_or(Value::Null);
        assert!(s.is_success(), "GET {p}: {s} {v}");
        v
    }
    fn bytes(&self, p: &str) -> Vec<u8> {
        let r = reqwest::blocking::Client::new()
            .get(format!("{}{p}", self.url))
            .bearer_auth(&self.token)
            .send()
            .unwrap();
        assert!(r.status().is_success(), "GET {p}: {}", r.status());
        r.bytes().unwrap().to_vec()
    }
    fn post(&self, p: &str, body: Value) -> Value {
        let r = reqwest::blocking::Client::new()
            .post(format!("{}{p}", self.url))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .unwrap();
        let s = r.status();
        let v: Value = r.json().unwrap_or(Value::Null);
        assert!(s.is_success(), "POST {p}: {s} {v}");
        v
    }
}

const SPEC: &str = r#"{
  "name": "wire",
  "region": {"min": [0, -1e-6, -0.6e-6], "max": [3e-6, 1e-6, 0.8e-6]},
  "mesh": {"type": "uniform", "dx": [60e-9, 60e-9, 50e-9]},
  "boundaries": {"x": [{"type": "pml", "layers": 8, "params": {"order": 3, "sigma_scale": 1, "kappa_max": 2, "alpha_max": 0, "stabilize": true}}, {"type": "pml", "layers": 8}],
                 "y": [{"type": "pml", "layers": 8}, {"type": "pml", "layers": 8}],
                 "z": [{"type": "pml", "layers": 8}, {"type": "pml", "layers": 8}]},
  "run_time": 20e-15,
  "background": "sio2",
  "media": [{"name": "sio2", "eps": [2.085, 2.085, 2.085]}, {"name": "si", "eps": [12.08, 12.08, 12.08]}],
  "structures": [{"name": "wire", "medium": "si", "shape": {"type": "poly_slab", "vertices": [[-1e-6, -0.225e-6], [4e-6, -0.225e-6], [4e-6, 0.225e-6], [-1e-6, 0.225e-6]], "slab_min": 0, "slab_max": 0.22e-6}}],
  "sources": [{"type": "point_dipole", "name": "dipole", "position": [0.6e-6, 0, 0.11e-6], "polarization": "Ey",
               "signal": {"type": "gaussian_pulse", "freq0": 1.934e14, "fwidth": 4e13}}],
  "monitors": [
    {"type": "flux", "name": "through", "axis": 0, "position": 2.4e-6, "min": [2.4e-6, -0.9e-6, -0.5e-6], "max": [2.4e-6, 0.9e-6, 0.7e-6], "freqs": [1.85e14, 1.934e14, 2.0e14]},
    {"type": "dft_field", "name": "top", "min": [0, -1e-6, 0.11e-6], "max": [3e-6, 1e-6, 0.11e-6], "components": ["Ey"], "freqs": [1.934e14]}
  ],
  "shutoff": 1e-4
}"#;

fn make_project(dir: &Path) -> PathBuf {
    let root = dir.join("proj");
    std::fs::create_dir_all(root.join("build/sims")).unwrap();
    std::fs::write(
        root.join("gamma.toml"),
        "[project]\nname = \"Wire\"\n\n[layout]\ngds = \"build/wire.gds\"\nports = \"build/wire.ports.json\"\n\n[[simulation]]\nname = \"wire\"\nspec = \"build/sims/wire.json\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("stack.toml"),
        gamma_core::Stack::soi220().to_toml(),
    )
    .unwrap();
    std::fs::write(root.join(".gitignore"), "build/\n.gamma/local/\n").unwrap();
    let mut w = gamma_core::gds::Writer::new("wire", 1e-9);
    w.begin_cell("wire");
    w.polygon(
        (1, 0),
        &[[-1.0, -0.225], [4.0, -0.225], [4.0, 0.225], [-1.0, 0.225]],
    );
    w.end_cell();
    std::fs::write(root.join("build/wire.gds"), w.finish()).unwrap();
    std::fs::write(root.join("build/wire.ports.json"), r#"[{"name":"o1","x":-1,"y":0,"width":0.45,"orientation":180,"layer":[1,0]},{"name":"o2","x":4,"y":0,"width":0.45,"orientation":0,"layer":[1,0]}]"#).unwrap();
    std::fs::write(root.join("build/sims/wire.json"), SPEC).unwrap();
    root
}

#[test]
fn hub_api_run_checkpoint_and_mcp() {
    let d = tempfile::tempdir().unwrap();
    let root = make_project(d.path());
    let hub = start_hub(d.path());
    // the token is required
    let r = reqwest::blocking::get(format!("{}/api/hub", hub.url)).unwrap();
    assert_eq!(r.status().as_u16(), 401);
    let p = hub.post("/api/open", json!({"path": root}));
    let id = p["id"].as_str().unwrap().to_string();
    let pp = |s: &str| format!("/api/p/{id}{s}");

    let l = hub.get(&pp("/layout"));
    assert_eq!(l["layout"]["ports"].as_array().unwrap().len(), 2);
    assert_eq!(l["layout"]["layers"][0]["name"], "core");
    let mesh = hub.bytes(&pp("/layout/mesh?layer=1/0"));
    assert!(mesh.len() > 8);
    let pick = hub.get(&pp("/layout/pick?x=1&y=0"));
    assert_eq!(pick["reference"], "poly:1/0#0");

    let s = hub.get(&pp("/sims/wire/setup"));
    assert!(s["grid"]["cells"].as_u64().unwrap() > 10_000);
    let sl = hub.get(&pp("/sims/wire/slice?axis=2"));
    assert_eq!(sl["axis"], 2);

    let png = hub.bytes(&pp("/render?view=layout&width=400&height=300"));
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    let png = hub.bytes(&pp("/render?view=setup&sim=wire&width=400&height=300"));
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));

    let checks = hub.get(&pp("/check"));
    assert_eq!(checks["errors"], 0, "{checks}");

    // a CPU run through a worker process
    let job = hub.post(&pp("/sims/wire/run"), json!({"device": "cpu"}));
    let jid = job["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    let j = loop {
        let j = hub.get(&format!("/api/jobs/{jid}"));
        if ["done", "failed", "cancelled"].contains(&j["status"].as_str().unwrap()) {
            break j;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(300),
            "run did not finish"
        );
        std::thread::sleep(Duration::from_millis(300));
    };
    assert_eq!(j["status"], "done", "{j}");
    let runs = hub.get(&pp("/runs?sim=wire"));
    let run = runs[0]["id"].as_str().unwrap().to_string();
    // keys this lightsim does not know reach the worker unchanged
    let copied =
        std::fs::read_to_string(root.join("results/wire").join(&run).join("spec.json")).unwrap();
    assert!(
        copied.contains("\"stabilize\": true"),
        "the spec copy dropped an unknown key"
    );
    let o = hub.get(&pp(&format!("/runs/wire/{run}/overview")));
    assert_eq!(o["monitors"].as_array().unwrap().len(), 2);
    let f = hub.get(&pp(&format!("/runs/wire/{run}/field?monitor=top&q=|E|2")));
    assert_eq!(f["axis"], 2);

    // checkpoints
    let c = hub.post(&pp("/checkpoints"), json!({"message": "first"}));
    assert_eq!(c["n"], 1);
    std::fs::write(root.join("notes.md"), "changed").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let c2 = hub.post(&pp("/checkpoints"), json!({"message": "second"}));
    assert_eq!(c2["n"], 2);
    let diff = hub.get(&pp("/checkpoints/diff?a=1&b=2"));
    assert!(
        diff["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.as_str().unwrap().contains("notes.md")),
        "{diff}"
    );

    // the event log saw it all
    let ev = hub.get(&pp("/events?limit=500"));
    let kinds: Vec<&str> = ev
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    for k in ["project.opened", "sim.queued", "sim.done", "checkpoint"] {
        assert!(kinds.contains(&k), "missing {k} in {kinds:?}");
    }

    // MCP, as an agent CLI would start it
    let mut cmd = Command::new(GAMMA);
    cmd.args(["mcp", "--project"])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in &hub.env {
        cmd.env(k, v);
    }
    let mut mcp = cmd.spawn().unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let mut out = BufReader::new(mcp.stdout.take().unwrap());
    let mut call = |id: u64, method: &str, params: Value| -> Value {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let init = call(
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "gamma");
    let tools = call(2, "tools/list", json!({}));
    assert!(tools["result"]["tools"].as_array().unwrap().len() > 20);
    let info = call(
        3,
        "tools/call",
        json!({"name": "project_info", "arguments": {}}),
    );
    let text = info["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"Wire\""), "{text}");
    let img = call(
        4,
        "tools/call",
        json!({"name": "view_render", "arguments": {"view": "layout", "width": 300, "height": 200}}),
    );
    assert_eq!(img["result"]["content"][0]["type"], "image");
    let res = call(
        5,
        "tools/call",
        json!({"name": "results", "arguments": {"sim": "wire"}}),
    );
    assert!(
        res["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("through")
    );
    let bad = call(
        6,
        "tools/call",
        json!({"name": "results", "arguments": {"sim": "nope"}}),
    );
    assert_eq!(bad["result"]["isError"], true);
    drop(stdin);
    let _ = mcp.wait();
}

/// A stand-in for an engine's program: a shell script.
#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// An engine installed with pip is a program in the project's Python
/// environment, beside the interpreter `gamma.toml` names: gamma finds it
/// there for that project, with nothing on PATH and no variable set.
#[cfg(unix)]
#[test]
fn engines_of_the_projects_python_environment() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(root.join("studies")).unwrap();
    std::fs::create_dir_all(root.join(".venv/bin")).unwrap();
    std::fs::write(
        root.join("gamma.toml"),
        r#"[project]
name = "Beam"

[python]
interpreter = ".venv/bin/python"

[[study]]
name = "beam"
engine = "atomsim"
file = "studies/beam.json"
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("studies/beam.json"),
        r#"{"model": {}, "study": {"type": "modal"}}"#,
    )
    .unwrap();
    let program = script(
        &root.join(".venv/bin"),
        "atomsim",
        r#"if [ "$1" = --version ]; then echo "atomsim 7.7.7"; exit 0; fi
mkdir -p "$4"
echo "{\"device\": \"$6 (stand-in)\", \"mass\": 4.66e-12, \"frequencies\": [270.1e3, 1.69e6], \"grid\": {\"nodes\": [11, 3, 3]}}" > "$4/meta.json""#,
    );
    script(
        &root.join(".venv/bin"),
        "lightsim",
        r#"if [ "$1 $2" = "quantum --version" ]; then echo "0.7.7"; exit 0; fi; exit 2"#,
    );
    let hub = start_hub(d.path());
    let id = hub.post("/api/open", json!({"path": root}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let engine = |list: &Value, id: &str| {
        list["engines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {list}"))
            .clone()
    };
    // asked for the project, the engines of its environment are installed
    let mine = hub.get(&format!("/api/engines?project={id}"));
    let a = engine(&mine, "atomsim");
    assert_eq!(
        (&a["installed"], &a["version"]),
        (&json!(true), &json!("7.7.7")),
        "{mine}"
    );
    // (the hub opens the project by its real path: on macOS a temporary folder is behind a link)
    assert_eq!(
        std::fs::canonicalize(a["program"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(&program).unwrap()
    );
    let q = engine(&mine, "quantum");
    assert_eq!(
        (&q["installed"], &q["version"]),
        (&json!(true), &json!("0.7.7")),
        "{mine}"
    );
    // asked for no project, they are not this machine's: whatever it has is another program
    let all = hub.get("/api/engines");
    assert_ne!(engine(&all, "atomsim")["program"], a["program"]);
    // the project's studies and circuits say the same, and a study runs
    let list = hub.get(&format!("/api/p/{id}/studies"));
    let row = list["engines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["engine"] == "atomsim")
        .unwrap();
    assert_eq!(
        (&row["available"], &row["version"]),
        (&json!(true), &json!("7.7.7")),
        "{list}"
    );
    let circuits = hub.get(&format!("/api/p/{id}/circuits"));
    assert_eq!(circuits["engine"], "lightsim quantum", "{circuits}");
    let r = hub.post(&format!("/api/p/{id}/studies/beam/run"), json!({}));
    assert!(
        r["info"]["device"]
            .as_str()
            .unwrap()
            .ends_with("(stand-in)"),
        "{r}"
    );
    // the command line asks for its project
    let out = Command::new(GAMMA)
        .args(["engines", "--json"])
        .current_dir(&root)
        .envs(hub.env.iter().map(|(k, v)| (k.clone(), v.clone())))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(engine(&v, "atomsim")["version"], "7.7.7");
}

/// Studies of the other engines through the hub, the command line and the
/// MCP server. The engines are stand-ins that write what atomsim and
/// electronsim write, so the test needs neither; `GAMMA_TEST_ATOMSIM` and
/// `GAMMA_TEST_ELECTRONSIM` name the real programs to run the same studies
/// with them.
#[cfg(unix)]
#[test]
fn studies_of_other_engines() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(root.join("studies")).unwrap();
    std::fs::write(
        root.join("gamma.toml"),
        r#"[project]
name = "Studies"

[[study]]
name = "beam"
engine = "atomsim"
file = "studies/beam.json"
device = "cpu"
description = "A cantilever and its modes."

[[study]]
name = "filter"
engine = "electronsim"
file = "studies/filter.cir"

[[study]]
name = "later"
engine = "electronsim"
file = "studies/not-written-yet.cir"
generator = "studies/later.py"
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("studies/beam.json"),
        r#"{"model": {"grid": {"min": [0, 0, 0], "max": [100e-6, 10e-6, 2e-6], "cell": [10e-6, 5e-6, 1e-6]},
  "bodies": [{"type": "box", "min": [0, 0, 0], "max": [100e-6, 10e-6, 2e-6], "material": "polysilicon"}]},
 "study": {"type": "modal", "n_modes": 2, "fixed": [{"region": {"min": [0, -1, -1], "max": [0, 1, 1]}}]}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("studies/filter.cir"),
        "rc filter\nV1 in 0 dc 1 ac 1\nR1 in out 1k\nC1 out 0 159.154943n\n.op\n.ac dec 5 100 10k\n.print ac v(out)\n.end\n",
    )
    .unwrap();
    let real = |var: &str| std::env::var_os(var).map(PathBuf::from);
    let standins = real("GAMMA_TEST_ATOMSIM").is_none();
    let atomsim = real("GAMMA_TEST_ATOMSIM").unwrap_or_else(|| {
        script(
            d.path(),
            "atomsim",
            r#"if [ "$1" = --version ]; then echo "atomsim 9.9.9"; exit 0; fi
grep -q '"model"' "$2" || { echo "error: $2 is not a valid study" >&2; exit 1; }
mkdir -p "$4"
echo "{\"device\": \"$6 (stand-in)\", \"mass\": 4.66e-12, \"frequencies\": [270.1e3, 1.69e6], \"grid\": {\"nodes\": [11, 3, 3]}}" > "$4/meta.json"
echo "wrote $4""#,
        )
    });
    let electronsim = real("GAMMA_TEST_ELECTRONSIM").unwrap_or_else(|| {
        script(
            d.path(),
            "electronsim",
            r#"if [ "$1" = --version ]; then echo "electronsim 9.9.9"; exit 0; fi
cat > "$3" <<'DOC'
{"format": "electronsim/1", "warnings": [], "outputs": ["v(out)"], "tables": [
 {"kind": "op", "sweep_name": "", "sweep": [0.0], "names": ["v(in)", "v(out)", "i(v1)"], "data": [[1.0], [1.0], [0.0]], "imag": null, "meta": {}},
 {"kind": "ac", "sweep_name": "frequency", "sweep": [100.0, 1000.0, 10000.0], "names": ["v(in)", "v(out)", "i(v1)"],
  "data": [[1.0, 1.0, 1.0], [0.990099, 0.5, 0.00990099], [0.0, 0.0, 0.0]], "imag": [[0.0, 0.0, 0.0], [-0.0990099, -0.5, -0.0990099], [0.0, 0.0, 0.0]], "meta": {}}]}
DOC"#,
        )
    });
    let hub = start_hub_with(
        d.path(),
        &[
            ("GAMMA_ATOMSIM", atomsim),
            ("GAMMA_ELECTRONSIM", electronsim),
        ],
    );
    let id = hub.post("/api/open", json!({"path": root}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pp = |s: &str| format!("/api/p/{id}{s}");

    // every solver, and which engines are installed
    let engines = hub.get("/api/engines");
    let engine = |id: &str| {
        engines["engines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {engines}"))
            .clone()
    };
    assert_eq!(engine("fdtd")["installed"], true);
    assert_eq!(engine("atomsim")["installed"], true);
    assert_eq!(engine("electronsim")["entry"], "study");
    if standins {
        assert_eq!(engine("atomsim")["version"], "9.9.9");
    }

    let list = hub.get(&pp("/studies"));
    let studies = list["studies"].as_array().unwrap();
    assert_eq!(studies.len(), 3);
    assert_eq!(
        (&studies[0]["built"], &studies[0]["runs"]),
        (&json!(true), &json!(0))
    );
    assert_eq!(studies[2]["built"], false);
    // the two engines this test provides (the others may be missing here)
    assert!(
        list["engines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["engine"] == "atomsim" || e["engine"] == "electronsim")
            .all(|e| e["available"] == true)
    );

    // what the files contain, without running them
    let beam = hub.get(&pp("/studies/beam"));
    assert_eq!(beam["view"]["study"], "modal");
    assert_eq!(beam["view"]["materials"], json!(["polysilicon"]));
    let filter = hub.get(&pp("/studies/filter"));
    assert_eq!(
        filter["view"]["analyses"],
        json!([".op", ".ac dec 5 100 10k"])
    );

    // runs: the summary comes back, the files stay in the run's folder
    let r = hub.post(&pp("/studies/beam/run"), json!({}));
    let run = r["run"].as_str().unwrap().to_string();
    let tables = r["summary"]["tables"].as_array().unwrap();
    assert_eq!(tables[1]["title"], "frequencies (Hz)", "{r}");
    assert_eq!(tables[1]["rows"].as_array().unwrap().len(), 2);
    let f1: f64 = tables[1]["rows"][0][1].as_str().unwrap().parse().unwrap();
    // a 100 um by 2 um polysilicon cantilever: 270 kHz
    assert!((f1 - 270e3).abs() < 15e3, "{f1}");
    assert!(
        r["info"]["device"].as_str().unwrap().starts_with("cpu"),
        "{r}"
    );
    let dir = root.join("results/studies/beam").join(&run);
    for f in ["results.json", "run.json", "log.txt", "fields/meta.json"] {
        assert!(dir.join(f).is_file(), "no {f} in the run folder");
    }
    // the fields a run keeps on its grid: listed with the results, cut plane by plane
    if standins {
        assert_eq!(r["fields"], json!([]));
    } else {
        let fields = r["fields"].as_array().unwrap();
        let modes = fields
            .iter()
            .find(|f| f["name"] == "modes")
            .unwrap_or_else(|| panic!("no mode shapes among {fields:?}"));
        assert_eq!(
            (&modes["count"], &modes["on"]),
            (&json!(2), &json!("nodes"))
        );
        let cut = hub.get(&pp(
            "/studies/beam/field?field=modes&index=1&part=magnitude&normal=y",
        ));
        assert_eq!(cut["axes"], json!(["x", "z"]));
        assert_eq!(
            cut["values"].as_array().unwrap().len(),
            cut["v"].as_array().unwrap().len()
        );
        // a cantilever clamped at x = 0 moves most at its free end
        let tip = cut["u"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_f64()
            .unwrap();
        assert!(cut["max"].as_f64().unwrap() > 0.0);
        assert!(
            (cut["peak"]["x"].as_f64().unwrap() - tip).abs() < 1e-9 * tip,
            "{cut}"
        );
    }
    let r = hub.post(&pp("/studies/filter/run"), json!({}));
    let plot = &r["summary"]["plots"][0];
    assert_eq!(plot["title"], "frequency response (dB)");
    // the signal the netlist asks for, 3 dB down at the corner
    assert_eq!(plot["series"].as_array().unwrap().len(), 1);
    assert_eq!(plot["series"][0]["name"], "v(out)");
    let y = plot["series"][0]["y"].as_array().unwrap();
    let corner = plot["x"]
        .as_array()
        .unwrap()
        .iter()
        .position(|x| (x.as_f64().unwrap() - 3.0).abs() < 1e-9)
        .unwrap();
    assert!((y[corner].as_f64().unwrap() + 3.0103).abs() < 1e-3, "{y:?}");

    let res = hub.get(&pp("/studies/beam/results"));
    assert_eq!(res["run"], run.as_str());
    assert!(
        res["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.as_str().unwrap().ends_with("fields/meta.json")),
        "{res}"
    );
    assert_eq!(hub.get(&pp("/studies"))["studies"][0]["runs"], 1);

    // what cannot run says why
    let get = |p: &str| {
        reqwest::blocking::Client::new()
            .post(format!("{}{}", hub.url, pp(p)))
            .bearer_auth(&hub.token)
            .send()
            .unwrap()
    };
    let r = get("/studies/later/run");
    assert_eq!(r.status().as_u16(), 404);
    let msg = r.json::<Value>().unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(msg.contains("build it first (target study:later)"), "{msg}");
    assert_eq!(get("/studies/nope/run").status().as_u16(), 404);
    std::fs::write(root.join("studies/beam.json"), "{\"study\": 1}").unwrap();
    let r = get("/studies/beam/run");
    assert_eq!(r.status().as_u16(), 400);
    let msg = r.json::<Value>().unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        msg.contains("atomsim failed") && msg.contains("not a valid study"),
        "{msg}"
    );

    let ev = hub.get(&pp("/events?limit=500"));
    let done: Vec<&Value> = ev
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "study.done")
        .collect();
    assert_eq!(done.len(), 3);
    assert_eq!(
        done.iter()
            .filter(|e| e["data"]["status"] == "failed")
            .count(),
        1
    );

    // the command line
    let cli = |args: &[&str]| -> String {
        let mut cmd = Command::new(GAMMA);
        cmd.arg("-C").arg(&root).args(args);
        for (k, v) in &hub.env {
            cmd.env(k, v);
        }
        let o = cmd.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).to_string()
    };
    let text = cli(&["engines"]);
    assert!(
        text.contains("atomsim") && text.contains("[[study]]"),
        "{text}"
    );
    let text = cli(&["study"]);
    assert!(
        text.contains("study filter (electronsim): studies/filter.cir, 1 runs"),
        "{text}"
    );
    assert!(text.contains("(not built)"), "{text}");
    let text = cli(&["study", "filter", "--run"]);
    assert!(
        text.contains("operating point") && text.contains("plot: frequency response (dB)"),
        "{text}"
    );
    let text = cli(&["study", "filter", "--results"]);
    assert!(text.contains("results.json"), "{text}");

    // an agent, through the MCP server
    let mut cmd = Command::new(GAMMA);
    cmd.args(["mcp", "--project"])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in &hub.env {
        cmd.env(k, v);
    }
    let mut mcp = cmd.spawn().unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let mut out = BufReader::new(mcp.stdout.take().unwrap());
    let mut tool = |id: u64, name: &str, args: Value| -> (String, bool) {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}})
        )
        .unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        (
            v["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_string(),
            v["result"]["isError"] == true,
        )
    };
    let (text, err) = tool(1, "engines_list", json!({}));
    assert!(!err && text.contains("\"electronsim\""), "{text}");
    let (text, _) = tool(2, "study_list", json!({}));
    assert!(
        text.contains("\"filter\"") && text.contains("\"runs\": 2"),
        "{text}"
    );
    let (text, _) = tool(3, "study_view", json!({"name": "filter"}));
    assert!(text.contains("rc filter"), "{text}");
    let (text, err) = tool(4, "study_run", json!({"name": "filter"}));
    assert!(!err && text.contains("frequency response (dB)"), "{text}");
    let (text, _) = tool(5, "study_results", json!({"name": "filter"}));
    assert!(
        text.contains("\"runs\"") && text.contains("results.json"),
        "{text}"
    );
    let (text, err) = tool(6, "study_run", json!({"name": "beam", "device": "cpu"}));
    assert!(err && text.contains("not a valid study"), "{text}");
    drop(stdin);
    let _ = mcp.wait();
}

/// Films: a scene written from the layout and the stack, a field file from a run, renders by a
/// stand-in for pic4D (Blender's `Saved:` lines, frames, a video), cancelling a render ends the
/// program it started, and the same through the CLI and the MCP server.
#[cfg(unix)]
#[test]
fn films_with_pic4d() {
    let d = tempfile::tempdir().unwrap();
    let root = make_project(d.path());
    let bin = d.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let frame = d.path().join("frame.png");
    let pic4d = script(
        &bin,
        "pic4d",
        &format!(
            r#"[ "$1" = render ] || {{ echo "unexpected: $*" >&2; exit 2; }}
scene=$2; shift 2
out=; fps=; seconds=; mp4=; blender=
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out=$2; shift;;
    --fps) fps=$2; shift;;
    --seconds) seconds=$2; shift;;
    --mp4) mp4=$2; shift;;
    --blender) blender=$2; shift;;
    --style|--size|--samples|--move) shift;;
  esac
  shift
done
mkdir -p "$out/frames"
echo $$ > "$out/pid"
if grep -q '^mode = "field"' "$scene"; then
  f=$(sed -n 's/^field = "\(.*\)"/\1/p' "$scene")
  [ -f "$(dirname "$scene")/$f" ] || {{ echo "no field file $f" >&2; exit 3; }}
  echo "field file $f"
fi
"$blender" --version
n=$((fps * seconds)); i=1
while [ $i -le $n ]; do
  f=$(printf '%s/frames/frame_%04d.png' "$out" $i)
  cp '{frame}' "$f"
  echo "Fra:$i Mem:1M | Rendering 16 / 16 samples"
  echo "Saved: '$f'"
  case "$scene" in *slow*) sleep 30;; esac
  i=$((i+1))
done
[ -z "$mp4" ] || printf 'not really an mp4' > "$mp4""#,
            frame = frame.display()
        ),
    );
    let blender = script(&bin, "blender", r#"echo "Blender 4.2.9""#);
    script(&bin, "ffmpeg", "exit 0");
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let hub = start_hub_with(
        d.path(),
        &[
            ("GAMMA_PIC4D", pic4d),
            ("PIC4D_BLENDER", blender),
            ("PATH", PathBuf::from(path)),
        ],
    );
    let id = hub.post("/api/open", json!({"path": root}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pp = |s: &str| format!("/api/p/{id}{s}");
    std::fs::write(
        &frame,
        hub.bytes(&pp("/render?view=layout&width=64&height=36")),
    )
    .unwrap();
    let wait = |jid: &str, what: &str| -> Value {
        let t0 = Instant::now();
        loop {
            let j = hub.get(&format!("/api/films/jobs/{jid}"));
            if ["done", "failed", "cancelled"].contains(&j["status"].as_str().unwrap()) {
                return j;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(300),
                "{what} did not finish: {j}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    };

    let l = hub.get(&pp("/films"));
    assert_eq!(
        l["pic4d"].as_str().map(|p| p.ends_with("pic4d")),
        Some(true),
        "{l}"
    );
    assert_eq!(l["blender"]["version"], "4.2.9", "{l}");
    assert_eq!(l["ffmpeg"], true);
    assert_eq!(l["films"].as_array().unwrap().len(), 0);

    // a film of the simulated wave needs a run with a plane monitor
    let job = hub.post(&pp("/sims/wire/run"), json!({"device": "cpu"}));
    let jid = job["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    while !["done", "failed"].contains(
        &hub.get(&format!("/api/jobs/{jid}"))["status"]
            .as_str()
            .unwrap(),
    ) {
        assert!(
            t0.elapsed() < Duration::from_secs(300),
            "run did not finish"
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    let v = hub.post(
        &pp("/films"),
        json!({"name": "wave", "field": "wire", "camera": "topdown"}),
    );
    assert_eq!(v["scene"], "films/wave.toml", "{v}");
    let scene = std::fs::read_to_string(root.join("films/wave.toml")).unwrap();
    for want in [
        "gds = \"../build/wire.gds\"",
        "cell = \"wire\"",
        "role = \"core\"",
        "material = \"si\"",
        "mode = \"field\"",
        "field = \"../build/films/wave/field.npz\"",
        "move = \"topdown\"",
    ] {
        assert!(scene.contains(want), "{want} missing in\n{scene}");
    }
    let manifest = std::fs::read_to_string(root.join("gamma.toml")).unwrap();
    assert!(
        manifest.contains("[[film]]") && manifest.contains("name = \"wave\""),
        "{manifest}"
    );
    // a name is used once; overwrite writes the scene again
    let r = reqwest::blocking::Client::new()
        .post(format!("{}{}", hub.url, pp("/films")))
        .bearer_auth(&hub.token)
        .json(&json!({"name": "wave"}))
        .send()
        .unwrap();
    assert!(r.status().is_client_error(), "{}", r.status());

    let job = hub.post(
        &pp("/films/wave/render"),
        json!({"quality": "preview", "seconds": 1, "fps": 4}),
    );
    let jid = job["id"].as_str().unwrap().to_string();
    let j = wait(&jid, "the preview");
    assert_eq!(j["status"], "done", "{j}");
    assert_eq!(
        (j["frames"].as_u64(), j["rendered"].as_u64()),
        (Some(4), Some(4)),
        "{j}"
    );
    let run = j["run"].as_str().unwrap().to_string();
    let dir = root.join("results/films/wave").join(&run);
    // the field file the scene names: pic4D's arrays in a ZIP
    let npz = std::fs::read(root.join("build/films/wave/field.npz")).unwrap();
    assert!(npz.starts_with(b"PK\x03\x04"));
    for name in [
        "E.npy",
        "u.npy",
        "v.npy",
        "wavelength_nm.npy",
        "plane.npy",
        "offset_um.npy",
    ] {
        assert!(
            npz.windows(name.len()).any(|w| w == name.as_bytes()),
            "{name} missing"
        );
    }
    let rj: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("run.json")).unwrap()).unwrap();
    assert_eq!(rj["status"], "done", "{rj}");
    assert_eq!(rj["rendered"], 4);
    assert_eq!(rj["video"], "wave.mp4");
    assert_eq!(rj["field"]["simulation"], "wire");
    assert_eq!(rj["field"]["monitor"], "top");
    assert_eq!(rj["field"]["component"], "Ey");
    assert_eq!(rj["settings"]["size"], "640x360");
    let log = std::fs::read_to_string(dir.join("log.txt")).unwrap();
    assert!(
        log.contains("field file") && log.contains("Blender 4.2.9"),
        "{log}"
    );
    let ignore = std::fs::read_to_string(dir.join(".gitignore")).unwrap();
    assert!(ignore.contains("frames/") && ignore.contains("*.mp4"));
    let png = hub.bytes(&pp("/films/wave/frame"));
    assert_eq!(png, std::fs::read(&frame).unwrap());
    let png = hub.bytes(&pp(&format!("/films/wave/frame?run={run}&n=4")));
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    let r = reqwest::blocking::Client::new()
        .get(format!(
            "{}{}",
            hub.url,
            pp(&format!("/films/wave/video?run={run}"))
        ))
        .bearer_auth(&hub.token)
        .header("Range", "bytes=4-9")
        .send()
        .unwrap();
    assert_eq!(r.status().as_u16(), 206);
    assert_eq!(r.bytes().unwrap().as_ref(), b"really");
    let l = hub.get(&pp("/films"));
    assert_eq!(l["films"][0]["runs"][0]["id"], run.as_str(), "{l}");

    // light drawn along the guides, rendered from the CLI
    let v = hub.post(&pp("/films"), json!({"name": "paths", "source": "o1"}));
    assert_eq!(v["scene"], "films/paths.toml", "{v}");
    let scene = std::fs::read_to_string(root.join("films/paths.toml")).unwrap();
    assert!(
        scene.contains("mode = \"path\"") && scene.contains("source = [-1"),
        "{scene}"
    );
    let cli = |args: &[&str]| -> (bool, String) {
        let mut cmd = Command::new(GAMMA);
        cmd.args(args).current_dir(&root);
        for (k, v) in &hub.env {
            cmd.env(k, v);
        }
        let o = cmd.output().unwrap();
        (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    };
    let (ok, text) = cli(&["film", "paths", "--render", "--preview", "--seconds", "1"]);
    assert!(ok && text.contains("frame"), "{text}");
    let (ok, text) = cli(&["film"]);
    assert!(
        ok && text.contains("wave") && text.contains("paths"),
        "{text}"
    );

    // cancelling a render ends pic4D and the processes it started
    hub.post(&pp("/films"), json!({"name": "slow"}));
    let job = hub.post(&pp("/films/slow/render"), json!({"quality": "preview"}));
    let jid = job["id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    while hub.get(&format!("/api/films/jobs/{jid}"))["rendered"].as_u64() != Some(1) {
        assert!(t0.elapsed() < Duration::from_secs(60), "no first frame");
        std::thread::sleep(Duration::from_millis(100));
    }
    hub.post(&format!("/api/films/jobs/{jid}/cancel"), json!({}));
    let j = wait(&jid, "the cancelled render");
    assert_eq!(j["status"], "cancelled", "{j}");
    let run = j["run"].as_str().unwrap();
    let pid =
        std::fs::read_to_string(root.join("results/films/slow").join(run).join("pid")).unwrap();
    let t0 = Instant::now();
    while Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
    {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "pic4D is still running"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // an agent, through the MCP server
    let mut cmd = Command::new(GAMMA);
    cmd.args(["mcp", "--project"])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in &hub.env {
        cmd.env(k, v);
    }
    let mut mcp = cmd.spawn().unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let mut out = BufReader::new(mcp.stdout.take().unwrap());
    let mut tool = |id: u64, name: &str, args: Value| -> Value {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}})
        )
        .unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    };
    let r = tool(1, "film_list", json!({}));
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("\"slow\"") && text.contains("\"4.2.9\""),
        "{text}"
    );
    let r = tool(
        2,
        "film_render",
        json!({"name": "paths", "quality": "preview", "seconds": 1, "fps": 2, "wait_s": 120}),
    );
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"done\""), "{text}");
    let r = tool(3, "film_view", json!({"name": "paths", "frame": "latest"}));
    assert_eq!(r["content"][0]["type"], "image", "{r}");
    let r = tool(4, "film_view", json!({"name": "paths", "frame": 99}));
    assert_eq!(r["isError"], true, "{r}");
    drop(stdin);
    let _ = mcp.wait();
}

/// PDKs: the kits of the project's Python, a kit's cells, one cell built and drawn, using a kit
/// (gamma.toml and stack.toml), pointing at a cell in the PDK view, placing a cell in a netlist,
/// and the same through the CLI and the MCP server. Without GAMMA_TEST_PDK_PYTHON (a Python
/// with gdsfactory and gamma_pic) only the list and the checks of names run.
#[test]
fn pdks_of_the_projects_python() {
    let d = tempfile::tempdir().unwrap();
    let root = make_project(d.path());
    let py = std::env::var("GAMMA_TEST_PDK_PYTHON")
        .ok()
        .filter(|s| !s.is_empty());
    let interpreter = py
        .clone()
        .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.to_string());
    let m = std::fs::read_to_string(root.join("gamma.toml")).unwrap();
    std::fs::write(
        root.join("gamma.toml"),
        format!(
            "[python]\ninterpreter = {}\n\n{m}",
            toml::Value::String(interpreter.replace('\\', "/"))
        ),
    )
    .unwrap();
    let hub = start_hub(d.path());
    let id = hub.post("/api/open", json!({"path": root}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pp = |s: &str| format!("/api/p/{id}{s}");
    let status = |path: &str| {
        reqwest::blocking::Client::new()
            .get(format!("{}{}", hub.url, path))
            .bearer_auth(&hub.token)
            .send()
            .unwrap()
            .status()
            .as_u16()
    };

    let l = hub.get(&pp("/pdks"));
    let kits = l["pdks"].as_array().unwrap();
    assert!(kits.len() >= 10, "{l}");
    assert!(kits.iter().all(|k| k["installed"].is_boolean()), "{l}");
    assert_eq!(l["active"], "gdsfactory.gpdk");
    assert_eq!(status(&pp("/pdks/os%3Brm")), 400);
    assert_eq!(status(&pp("/pdks/gdsfactory.gpdk/cells/a..b")), 400);
    if py.is_none() {
        return;
    }

    let info = hub.get(&pp("/pdks/gdsfactory.gpdk"));
    assert!(info["cells"].as_array().unwrap().len() > 100, "{info}");
    assert_eq!(info["active"], true);
    assert!(info["stack"]["layer"].as_array().unwrap().len() > 3);
    let cell = hub.get(&pp(
        "/pdks/gdsfactory.gpdk/cells/mmi1x2?settings=%7B%22width_mmi%22%3A6%7D",
    ));
    assert_eq!(cell["ports"].as_array().unwrap().len(), 3, "{cell}");
    assert_eq!(cell["settings"]["width_mmi"], 6);
    let png = hub.bytes(&pp("/pdks/active/cells/mmi1x2/render?width=300&height=200"));
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    assert_eq!(status(&pp("/pdks/gdsfactory.gpdk/cells/no_such_cell")), 400);
    let t = hub.post(&pp("/pdks/gdsfactory.gpdk/thumbnails"), json!({}));
    assert_eq!(t["started"], true, "{t}");

    // use the kit: [layout] pdk and its layer stack
    let u = hub.post(&pp("/pdks/use"), json!({"pdk": "gdsfactory.gpdk"}));
    assert_eq!(u["stack"], "stack.toml", "{u}");
    let manifest = std::fs::read_to_string(root.join("gamma.toml")).unwrap();
    assert!(manifest.contains("pdk = \"gdsfactory.gpdk\""), "{manifest}");
    let stack = std::fs::read_to_string(root.join("stack.toml")).unwrap();
    assert!(
        stack.contains("from the kit's LayerStack") && stack.contains("name = \"core\""),
        "{stack}"
    );

    // the agent points at a cell: an event every window follows
    hub.post(
        &pp("/pdks/show"),
        json!({"cell": "mmi1x2", "settings": {"width_mmi": 6}}),
    );
    let ev = hub.get(&pp("/events?limit=200"));
    assert!(
        ev.as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "pdk.show" && e["data"]["cell"] == "mmi1x2"),
        "{ev}"
    );
    let r = reqwest::blocking::Client::new()
        .post(format!("{}{}", hub.url, pp("/pdks/show")))
        .bearer_auth(&hub.token)
        .json(&json!({"cell": "no_such_cell"}))
        .send()
        .unwrap();
    assert_eq!(r.status().as_u16(), 400);

    // placing a cell: the project gets a script that builds the netlist with its kit
    let r = hub.post(
        &pp("/netlist/place"),
        json!({"name": "split", "component": "mmi1x2", "settings": {"width_mmi": 6}}),
    );
    assert_eq!(r["built"], true, "{r}");
    assert!(root.join("layout/top.py").is_file() && root.join("layout/top.pic.yml").is_file());
    let lay = hub.get(&pp("/layout"));
    assert!(
        lay["layout"]["top"].as_str().unwrap().starts_with("top"),
        "{lay}"
    );

    // the CLI
    let cli = |args: &[&str]| -> String {
        let mut cmd = Command::new(GAMMA);
        cmd.args(args).current_dir(&root);
        for (k, v) in &hub.env {
            cmd.env(k, v);
        }
        let o = cmd.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).to_string()
    };
    let text = cli(&["pdk"]);
    assert!(text.contains("* gdsfactory.gpdk"), "{text}");
    let text = cli(&["pdk", "gdsfactory.gpdk", "--filter", "mmi1x2"]);
    assert!(
        text.contains("mmi1x2") && text.contains("width_mmi="),
        "{text}"
    );
    let f = d.path().join("mmi.png");
    let text = cli(&[
        "pdk",
        "gdsfactory.gpdk",
        "mmi1x2",
        "--png",
        f.to_str().unwrap(),
    ]);
    assert!(text.contains("port o1") && f.is_file(), "{text}");

    // an agent, through the MCP server
    let mut cmd = Command::new(GAMMA);
    cmd.args(["mcp", "--project"])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in &hub.env {
        cmd.env(k, v);
    }
    let mut mcp = cmd.spawn().unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let mut out = BufReader::new(mcp.stdout.take().unwrap());
    let mut tool = |id: u64, name: &str, args: Value| -> Value {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}})
        )
        .unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    };
    let r = tool(1, "pdk_list", json!({}));
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("cspdk.si220"),
        "{r}"
    );
    let r = tool(2, "pdk_cells", json!({"filter": "ring"}));
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("ring_single") && !text.contains("\"mmi1x2\""),
        "{text}"
    );
    let r = tool(
        3,
        "pdk_cell",
        json!({"cell": "mmi1x2", "settings": {"length_mmi": 12}}),
    );
    assert_eq!(r["content"][1]["type"], "image", "{r}");
    assert!(
        r["content"][0]["text"].as_str().unwrap().contains("\"o3\""),
        "{r}"
    );
    let r = tool(4, "pdk_show", json!({"cell": "ring_single"}));
    assert_ne!(r["isError"], true, "{r}");
    let r = tool(5, "pdk_install", json!({"package": "requests"}));
    assert_eq!(r["isError"], true, "{r}");
    drop(stdin);
    let _ = mcp.wait();
}

#[test]
fn gamma_stop_ends_the_hub_and_removes_its_address_file() {
    let d = tempfile::tempdir().unwrap();
    let mut hub = start_hub(d.path());
    // an idle hub reports nothing that keeps it running (the desktop app replaces an idle hub of
    // another version)
    let info = hub.get("/api/hub");
    assert_eq!(info["jobs_active"], 0, "{info}");
    assert_eq!(info["agent_sessions"], 0, "{info}");
    assert_eq!(info["clients"], 0, "{info}");
    let stop = || {
        let out = Command::new(GAMMA)
            .arg("stop")
            .envs(hub.env.iter().map(|(k, v)| (k.as_str(), v.as_os_str())))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let said = stop();
    assert!(said.contains("stopped the hub"), "{said}");
    let t0 = Instant::now();
    while hub.child.try_wait().unwrap().is_none() {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "the hub is still running"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !d.path().join("rt/hub.json").exists(),
        "the address file is left"
    );
    let said = stop();
    assert!(said.contains("no hub is running"), "{said}");
}

/// A stand-in for an agent that speaks the Agent Client Protocol: it starts the
/// MCP server gamma hands it and lists its tools, streams a message, a plan and
/// tool calls, asks for permission (once for a gamma tool, once for an edit) and
/// waits for `session/cancel` when told "wait".
const FAKE_ACP: &str = r#"
import json, os, subprocess, sys
log = open(os.environ["FAKE_ACP_LOG"], "a")
def out(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def note(*a):
    log.write(" ".join(str(x) for x in a) + "\n"); log.flush()
pending = {}
n = [100]
def ask(method, params):
    n[0] += 1
    out({"jsonrpc": "2.0", "id": n[0], "method": method, "params": params})
    while True:
        m = json.loads(sys.stdin.readline())
        if m.get("id") == n[0] and "method" not in m:
            return m
        if m.get("method") == "session/cancel":
            note("cancel")
def update(sid, u):
    out({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": u}})
def tools(server):
    p = subprocess.Popen([server["command"]] + server["args"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
                         env=dict({"PATH": os.environ.get("PATH", "")}, **{e["name"]: e["value"] for e in server["env"]}))
    def rpc(i, method, params):
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n"); p.stdin.flush()
        while True:
            m = json.loads(p.stdout.readline())
            if m.get("id") == i:
                return m["result"]
    rpc(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}})
    names = [t["name"] for t in rpc(2, "tools/list", {})["tools"]]
    p.stdin.close(); p.wait()
    return names
prompts = 0
server = None
for line in sys.stdin:
    m = json.loads(line)
    method, i, p = m.get("method"), m.get("id"), m.get("params", {})
    if method == "initialize":
        note("initialize", p["clientInfo"]["name"], p["protocolVersion"])
        out({"jsonrpc": "2.0", "id": i, "result": {"protocolVersion": 1, "agentCapabilities": {}, "agentInfo": {"name": "fake-acp", "version": "1.2.3"}, "authMethods": []}})
    elif method == "session/new":
        note("cwd", p["cwd"])
        server = p["mcpServers"][0]
        out({"jsonrpc": "2.0", "id": i, "result": {"sessionId": "s1", "configOptions": [{"id": "model", "category": "model", "currentValue": "m1", "options": [{"value": "m1", "name": "Model One"}]}]}})
    elif method == "session/prompt":
        prompts += 1
        text = p["prompt"][0]["text"]
        note("prompt", prompts, "primed" if "pdk_list" in text else "plain", text.splitlines()[-1])
        sid = p["sessionId"]
        if text.endswith("wait"):
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "waiting"}})
            while True:
                c = json.loads(sys.stdin.readline())
                if c.get("method") == "session/cancel":
                    note("cancel")
                    out({"jsonrpc": "2.0", "id": i, "result": {"stopReason": "cancelled"}})
                    break
            continue
        update(sid, {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "thinking it over"}})
        update(sid, {"sessionUpdate": "plan", "entries": [{"content": "list the kits", "priority": "high", "status": "in_progress"}, {"content": "edit the layout", "priority": "medium", "status": "pending"}]})
        update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hello "}})
        update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "there."}})
        call = {"toolCallId": "t1", "title": "mcp__gamma__pdk_list", "kind": "other", "status": "pending", "rawInput": {}}
        update(sid, dict(call, sessionUpdate="tool_call"))
        r = ask("session/request_permission", {"sessionId": sid, "toolCall": call, "options": [{"optionId": "yes", "name": "Allow", "kind": "allow_once"}, {"optionId": "no", "name": "Reject", "kind": "reject_once"}]})
        note("gamma tool", r["result"]["outcome"]["outcome"], r["result"]["outcome"].get("optionId"))
        names = tools(server)
        update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "rawInput": {"kits": True}})
        call = {"toolCallId": "t2", "title": "Edit notes.md", "kind": "edit", "status": "pending", "rawInput": {"path": "notes.md"}}
        update(sid, dict(call, sessionUpdate="tool_call"))
        r = ask("session/request_permission", {"sessionId": sid, "toolCall": call, "options": [{"optionId": "once", "name": "Allow once", "kind": "allow_once"}, {"optionId": "never", "name": "Reject", "kind": "reject_once"}]})
        outcome = r["result"]["outcome"]
        note("edit", outcome["outcome"], outcome.get("optionId"))
        if outcome.get("optionId") == "once":
            open("notes.md", "w").write("written by the agent\n")
        update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": "t2", "status": "completed"})
        update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"gamma has {len(names)} tools; pdk_list is {'there' if 'pdk_list' in names else 'missing'}."}})
        out({"jsonrpc": "2.0", "id": i, "result": {"stopReason": "end_turn"}})
    elif method == "session/cancel":
        note("cancel")
    elif i is not None:
        out({"jsonrpc": "2.0", "id": i, "error": {"code": -32601, "message": "no " + str(method)}})
"#;

/// An ACP agent in the conversation panel: started from `[[agent.acp]]` in
/// gamma's config, with gamma's MCP server, gamma's instructions on the first
/// prompt only, its stream as events, gamma's own tools allowed and other
/// calls asked of the person, a checkpoint at the end of the turn, and Stop
/// sending `session/cancel`.
#[cfg(unix)]
#[test]
fn acp_agent_in_the_conversation() {
    let Some(py) = ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }) else {
        eprintln!("no Python: skipped");
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let root = make_project(d.path());
    let bin = d.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(d.path().join("fake_acp.py"), FAKE_ACP).unwrap();
    let log = d.path().join("acp.log");
    let agent = script(
        &bin,
        "fake-acp",
        &format!(
            "exec {py} {} \"$@\"",
            d.path().join("fake_acp.py").display()
        ),
    );
    std::fs::create_dir_all(d.path().join("cfg")).unwrap();
    std::fs::write(
        d.path().join("cfg/config.toml"),
        format!(
            "[agent]\n\n[[agent.acp]]\nname = \"Fake ACP\"\ncommand = \"{}\"\n",
            agent.display()
        ),
    )
    .unwrap();
    let hub = start_hub_with(d.path(), &[("FAKE_ACP_LOG", log.clone())]);
    let id = hub.post("/api/open", json!({"path": root}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pp = |s: &str| format!("/api/p/{id}{s}");
    let providers = hub.get("/api/agents/providers");
    let fake = providers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "fake-acp")
        .unwrap_or_else(|| panic!("{providers}"));
    assert_eq!(fake["protocol"], "acp");
    assert_eq!(fake["installed"], true);
    assert!(
        providers
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "omp")
    );

    let started = hub.post(&pp("/agent/start"), json!({"provider": "fake-acp"}));
    assert_eq!(started["protocol"], "acp", "{started}");
    assert_eq!(started["agent"]["name"], "fake-acp");
    assert_eq!(started["model"], "Model One");
    let events = |kind: &str| -> Vec<Value> {
        hub.get(&pp(&format!("/events?kinds={kind}&limit=500")))
            .as_array()
            .unwrap()
            .clone()
    };
    let until = |what: &str, f: &dyn Fn() -> bool| {
        let t0 = Instant::now();
        while !f() {
            assert!(t0.elapsed() < Duration::from_secs(60), "waited for {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    hub.post(&pp("/agent/send"), json!({"text": "Which kits are there?"}));
    until("the permission question", &|| {
        !events("agent.permission").is_empty()
    });
    let q = events("agent.permission").remove(0);
    let q = &q["data"];
    assert_eq!(q["title"], "Edit notes.md", "{q}");
    assert_eq!(q["kind"], "edit");
    assert_eq!(q["options"][0]["id"], "once");
    let status = hub.get(&pp("/agent"));
    assert_eq!(status["session"]["asking"][0], q["request"], "{status}");
    assert_eq!(status["session"]["busy"], true);
    // an option the agent did not offer is refused
    let r = reqwest::blocking::Client::new()
        .post(format!("{}{}", hub.url, pp("/agent/permission")))
        .bearer_auth(&hub.token)
        .json(&json!({"request": q["request"], "option": "always"}))
        .send()
        .unwrap();
    assert_eq!(r.status(), 400);
    hub.post(
        &pp("/agent/permission"),
        json!({"request": q["request"], "option": "once"}),
    );
    until("the end of the turn", &|| {
        !events("agent.turn_end").is_empty()
    });

    let messages: Vec<(String, String)> = events("agent.message")
        .iter()
        .map(|e| {
            (
                e["data"]["role"].as_str().unwrap().to_string(),
                e["data"]["text"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(
        messages.contains(&("thinking".into(), "thinking it over".into())),
        "{messages:?}"
    );
    assert!(
        messages.contains(&("assistant".into(), "Hello there.".into())),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|(r, t)| r == "assistant"
            && t.starts_with("gamma has ")
            && t.ends_with("pdk_list is there.")),
        "{messages:?}"
    );
    let tools: Vec<String> = events("agent.tool")
        .iter()
        .map(|e| e["data"]["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(tools, ["mcp__gamma__pdk_list", "Edit notes.md"]);
    let plan = events("agent.plan");
    assert_eq!(plan[0]["data"]["entries"][1]["content"], "edit the layout");
    assert_eq!(events("agent.result")[0]["data"]["stop_reason"], "end_turn");
    assert_eq!(
        events("agent.permission_answered")[0]["data"]["option"],
        "once"
    );
    // the agent's edit is a checkpoint
    until("the checkpoint", &|| {
        events("checkpoint")
            .iter()
            .any(|c| c["actor"].as_str().unwrap().starts_with("agent:"))
    });
    assert_eq!(
        std::fs::read_to_string(root.join("notes.md")).unwrap(),
        "written by the agent\n"
    );

    // gamma's instructions came with the first prompt only; Stop cancels a turn
    hub.post(&pp("/agent/send"), json!({"text": "wait"}));
    until("the second prompt", &|| {
        std::fs::read_to_string(&log).unwrap().contains("prompt 2")
    });
    hub.post(&pp("/agent/stop"), json!({}));
    until("the cancellation", &|| {
        std::fs::read_to_string(&log).unwrap().contains("cancel")
    });
    let log = std::fs::read_to_string(&log).unwrap();
    assert!(log.contains("initialize gamma 1"), "{log}");
    assert!(
        log.contains(&format!("cwd {}", root.canonicalize().unwrap().display()))
            || log.contains(&format!("cwd {}", root.display())),
        "{log}"
    );
    assert!(log.contains("gamma tool selected yes"), "{log}");
    assert!(log.contains("edit selected once"), "{log}");
    assert!(
        log.contains("prompt 1 primed Which kits are there?"),
        "{log}"
    );
    assert!(log.contains("prompt 2 plain wait"), "{log}");
    assert_eq!(hub.get(&pp("/agent"))["session"], Value::Null);
}

/// The project Python has gamma-pic[dft]. The Si UPF is supplied by the test environment.
#[test]
fn dft_run_into_a_lightsim_medium() {
    let Ok(py) = std::env::var("GAMMA_TEST_DFT_PYTHON") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = make_project(dir.path());
    let manifest = root.join("gamma.toml");
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&manifest)
        .unwrap();
    writeln!(file, "\n[python]\ninterpreter = {}\n[[study]]\nengine = \"dft\"\nname = \"crystal\"\nfile = \"si.toml\"",toml::Value::String(py)).unwrap();
    std::fs::write(
        root.join("si.toml"),
        r#"
calculations = ["bands","optics"]
[structure]
prototype = "diamond"
element = "Si"
a_angstrom = 5.43
[settings]
k_grid = [3,3,3]
nbnd = 10
ecutwfc_ry = 25
pseudos = {Si = "Si.pbe-mt_fhi.UPF"}
"#,
    )
    .unwrap();
    let hub = start_hub(dir.path());
    let id = hub.post("/api/open", json!({"path":root}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = |s: &str| format!("/api/p/{id}{s}");
    assert_eq!(
        hub.get(&path("/studies/crystal"))["view"]["recognised"],
        true
    );
    let run = hub.post(&path("/studies/crystal/run"), json!({"device":"cpu"}));
    assert_eq!(run["optics"], true);
    let mut cli = Command::new(GAMMA);
    cli.arg("-C").arg(&root).args([
        "study",
        "crystal",
        "--material",
        "si",
        "--min-nm",
        "1200",
        "--max-nm",
        "1800",
        "--run-id",
        run["run"].as_str().unwrap(),
    ]);
    for (k, v) in &hub.env {
        cli.env(k, v);
    }
    let output = cli.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stack = gamma_core::Stack::load(&root.join("stack.toml")).unwrap();
    let material = stack.material("si").unwrap();
    let model = material.dispersion.as_ref().unwrap();
    let meta: Value = serde_json::from_slice(
        &std::fs::read(
            root.join("results/studies/crystal")
                .join(&model.run)
                .join("meta.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(meta["optics"]["method"], "DFPT-normalized Kramers–Kronig");
    assert!((material.index.unwrap() - meta["nk_1550_nm"][0].as_f64().unwrap()).abs() < 0.001);
    assert_eq!(model.run, run["run"]);
    assert!(model.rms_epsilon < 0.1);
    let setup = hub.get(&path("/sims/wire/setup"));
    assert!(
        setup["media"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "si" && m["dispersive"] == true)
    );
    let job = hub.post(&path("/sims/wire/run"), json!({"device":"cpu"}));
    let job_path = format!("/api/jobs/{}", job["id"].as_str().unwrap());
    let start = Instant::now();
    loop {
        let state = hub.get(&job_path);
        if state["status"] == "done" {
            break;
        }
        assert!(
            state["status"] != "failed" && start.elapsed() < Duration::from_secs(90),
            "{state}"
        );
        std::thread::sleep(Duration::from_millis(150));
    }
    let runs = hub.get(&path("/runs?sim=wire"));
    let spec: Value = serde_json::from_slice(
        &std::fs::read(
            root.join("results/wire")
                .join(runs[0]["id"].as_str().unwrap())
                .join("spec.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let medium = spec["media"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "si")
        .unwrap();
    assert_eq!(medium["poles"], json!(model.poles));
    assert_eq!(medium["eps"], json!(vec![model.eps_inf; 3]));
}

/// A project as one .gm file: sizes, written to a path, downloaded, uploaded
/// and imported into the projects folder, imported from a path, with its
/// checkpoints; an imported project's automatic builds stay off until turned on.
#[test]
fn project_files() {
    let d = tempfile::tempdir().unwrap();
    let root = make_project(d.path());
    let hub = start_hub(d.path());
    let id = hub.post("/api/open", json!({"path": root}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pp = |s: &str| format!("/api/p/{id}{s}");
    hub.post(&pp("/checkpoints"), json!({"message": "First"}));
    let sizes = hub.get(&pp("/export"));
    assert_eq!(sizes["history"], true, "{sizes}");
    assert!(sizes["build"]["files"].as_u64().unwrap() >= 3, "{sizes}");
    let out = d.path().join("wire.gm");
    let v = hub.post(&pp("/export"), json!({"path": out}));
    assert_eq!(v["history"], true, "{v}");
    assert!(out.is_file());

    // downloaded as a browser would, then uploaded back
    let bytes = hub.bytes(&pp("/export.gm?results=0"));
    assert_eq!(&bytes[..2], b"PK");
    let r = reqwest::blocking::Client::new()
        .post(format!(
            "{}/api/import/upload?name=wire.gm&parent={}",
            hub.url,
            d.path().join("imports").display()
        ))
        .bearer_auth(&hub.token)
        .body(bytes)
        .send()
        .unwrap();
    assert!(r.status().is_success(), "{}", r.status());
    let up: Value = r.json().unwrap();
    assert_eq!(up["name"], "Wire");
    assert_eq!(up["autobuild"], false, "{up}");
    assert_eq!(up["imported"]["file"], "wire.gm");
    let up_root = PathBuf::from(up["root"].as_str().unwrap());
    // (both canonical: Windows paths may come back in their \\?\ form or not)
    assert!(
        up_root
            .canonicalize()
            .unwrap()
            .starts_with(d.path().join("imports").canonicalize().unwrap()),
        "{}",
        up_root.display()
    );
    assert!(up_root.join("build/wire.gds").is_file());
    let upid = up["id"].as_str().unwrap();
    let cps = hub.get(&format!("/api/p/{upid}/checkpoints"));
    assert_eq!(cps["checkpoints"].as_array().unwrap().len(), 1, "{cps}");
    // turning automatic builds on trusts it
    hub.post(&format!("/api/p/{upid}/autobuild"), json!({"on": true}));
    assert_eq!(hub.get(&format!("/api/p/{upid}"))["imported"], Value::Null);

    // from a path on this machine, into a named folder; a second time there: refused
    let to = d.path().join("second");
    let v = hub.post("/api/import", json!({"path": out, "to": to}));
    assert_eq!(v["name"], "Wire");
    let r = reqwest::blocking::Client::new()
        .post(format!("{}/api/import", hub.url))
        .bearer_auth(&hub.token)
        .json(&json!({"path": out, "to": to}))
        .send()
        .unwrap();
    assert!(!r.status().is_success());
    // not a project file
    std::fs::write(d.path().join("junk.gm"), b"hello").unwrap();
    let r = reqwest::blocking::Client::new()
        .post(format!("{}/api/import", hub.url))
        .bearer_auth(&hub.token)
        .json(&json!({"path": d.path().join("junk.gm")}))
        .send()
        .unwrap();
    assert!(!r.status().is_success());
}

/// A hub served to other devices through a reverse proxy: it answers its public
/// host name besides loopback, keeps the token of its token file across restarts,
/// and refuses requests that another site's page makes through the browser.
#[cfg(unix)]
#[test]
#[allow(clippy::zombie_processes)] // each hub is killed and waited for below
fn hub_behind_a_proxy() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let tf = d.path().join("secret/token");
    let start = || {
        let mut cmd = Command::new(GAMMA);
        cmd.args([
            "hub",
            "--port",
            "0",
            "--public-host",
            "gamma.example.org",
            "--token-file",
        ])
        .arg(&tf)
        .env("GAMMA_RUNTIME_DIR", d.path().join("rt"))
        .env("GAMMA_DATA_DIR", d.path().join("data"))
        .env("GAMMA_CONFIG_DIR", d.path().join("cfg"))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        let mut child = cmd.spawn().unwrap();
        let t0 = Instant::now();
        loop {
            if let Ok(t) = std::fs::read_to_string(d.path().join("rt/hub.json")) {
                let v: Value = serde_json::from_str(&t).unwrap();
                return (child, v);
            }
            if t0.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the hub did not start");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let (mut child, info) = start();
    let token = std::fs::read_to_string(&tf).unwrap();
    assert_eq!(info["token"], token.trim());
    assert_eq!(
        std::fs::metadata(&tf).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let url = format!("http://127.0.0.1:{}/api/hub", info["port"]);
    let get = |host: &str, auth: bool, origin: Option<&str>| {
        let mut r = reqwest::blocking::Client::new()
            .get(&url)
            .header("Host", host);
        if auth {
            r = r.bearer_auth(token.trim());
        }
        if let Some(o) = origin {
            r = r.header("Origin", o);
        }
        r.send().unwrap().status().as_u16()
    };
    assert_eq!(get("gamma.example.org", true, None), 200);
    assert_eq!(
        get("gamma.example.org", true, Some("https://gamma.example.org")),
        200
    );
    assert_eq!(
        get("gamma.example.org", true, Some("https://evil.example.com")),
        403
    );
    assert_eq!(get("gamma.example.org", false, None), 401);
    assert_eq!(get("other.example.org", true, None), 403);
    assert_eq!(get("127.0.0.1", true, None), 200);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(d.path().join("rt/hub.json"));
    // the same token after a restart
    let (mut child, info) = start();
    assert_eq!(info["token"], token.trim());
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn bundled_examples_open_as_independent_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let projects = tmp.path().join("projects");
    let config = tmp.path().join("cfg");
    std::fs::create_dir(&config).unwrap();
    let cfg = gamma_hub::config::UserConfig {
        projects: Some(projects.clone()),
        ..Default::default()
    };
    std::fs::write(config.join("config.toml"), toml::to_string(&cfg).unwrap()).unwrap();
    let hub = start_hub(tmp.path());

    let rows = hub.get("/api/examples");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 5);
    for row in rows {
        let name = row["name"].as_str().unwrap();
        let preview = hub.bytes(row["picture"].as_str().unwrap());
        assert!(preview.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(!row["description"].as_str().unwrap().is_empty());
        assert!(!row["engines"].as_array().unwrap().is_empty());
        for engine in row["engines"].as_array().unwrap() {
            assert!(engine["installed"].is_boolean());
        }
        let p = hub.post(&format!("/api/examples/{name}/open"), json!({}));
        let id = p["id"].as_str().unwrap();
        assert_eq!(p["autobuild"], true);
        assert!(p["imported"].is_null());
        assert_eq!(p["name"], row["title"]);
        let copy = Path::new(p["root"].as_str().unwrap());
        assert_eq!(copy, dunce::canonicalize(projects.join(name)).unwrap());
        assert!(copy.join("README.md").is_file());
        assert!(!copy.join("results").exists());
        assert_eq!(gamma_hub::git::list(copy).unwrap().len(), 1);
        let layout = hub.get(&format!("/api/p/{id}/layout"));
        assert!(layout["layout"]["polygons"].as_u64().unwrap() > 0);
        for sim in p["manifest"]["simulation"].as_array().into_iter().flatten() {
            let sim = sim["name"].as_str().unwrap();
            assert!(
                hub.get(&format!("/api/p/{id}/sims/{sim}/setup"))["grid"]["cells"]
                    .as_u64()
                    .unwrap()
                    > 0
            );
        }
    }
    let name = "quantum-walk";
    let original = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
        .join("README.md");
    let notes = std::fs::read(&original).unwrap();
    std::fs::write(projects.join(name).join("README.md"), "My experiment").unwrap();
    let second = hub.post("/api/examples/quantum-walk/open", json!({}));
    let second = Path::new(second["root"].as_str().unwrap());
    assert_eq!(second.file_name().unwrap(), "quantum-walk-2");
    assert_eq!(std::fs::read(second.join("README.md")).unwrap(), notes);
    assert_eq!(std::fs::read(original).unwrap(), notes);
}
