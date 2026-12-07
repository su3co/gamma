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
    assert!(
        list["engines"]
            .as_array()
            .unwrap()
            .iter()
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
