//! Quantum ESPRESSO discovery and study results.
use super::*;
use std::process::Command;

/// Python can live outside the QE installation (including a container).
pub fn python(folders: &[PathBuf], preferred: Option<&Path>) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["python.exe"]
    } else {
        &["python3", "python"]
    };
    let candidates = preferred
        .into_iter()
        .map(Path::to_path_buf)
        .chain(
            folders
                .iter()
                .flat_map(|dir| names.iter().map(|n| dir.join(n))),
        )
        .chain(names.iter().map(PathBuf::from));
    candidates.into_iter().find(|p| gamma_core::process::command(p)
        .args(["-c", "from importlib.util import find_spec as f; import sys; sys.exit(not all(f(m) for m in ('gamma_dft','ase','phonopy','spglib','seekpath','scipy','platformdirs')))"])
        .output().is_ok_and(|o| o.status.success()))
}

pub fn discover(folders: &[PathBuf], preferred: Option<&Path>) -> Option<Engine> {
    let prefix = std::env::var("GAMMA_QE_PREFIX")
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default();
    let bin = std::env::var_os("GAMMA_QE_BIN").map(PathBuf::from);
    let exe = if cfg!(windows) { "pw.x.exe" } else { "pw.x" };
    let path = std::env::var_os("PATH");
    // A container may supply the whole suite. An MPI launcher on the host
    // can also use the QE installation beside the project interpreter.
    let installed = bin
        .iter()
        .cloned()
        .chain(folders.iter().cloned())
        .chain(path.iter().flat_map(std::env::split_paths))
        .flat_map(|d| [d.join(exe), d.join("pw.x")])
        .find(|f| f.is_file());
    let program = if prefix.is_empty() {
        installed?
    } else if let Some(dir) = bin {
        dir.join("pw.x")
    } else if prefix.iter().any(|a| {
        matches!(
            Path::new(a).file_stem().and_then(|x| x.to_str()),
            Some("docker" | "podman")
        )
    }) {
        PathBuf::from("pw.x")
    } else {
        installed.unwrap_or_else(|| PathBuf::from("pw.x"))
    };
    Some(Engine {
        kind: Kind::Dft,
        program,
        python: Some(python(folders, preferred)?),
    })
}

pub fn helper(python: &Path) -> Command {
    let mut cmd = gamma_core::process::command(python);
    cmd.args(["-m", "gamma_dft"]);
    cmd
}

fn path_plot(title: &str, parts: &[Value]) -> Value {
    let mut x = vec![];
    let mut series: Vec<Vec<Value>> = vec![];
    let mut ticks: Vec<Value> = vec![];
    let mut breaks = vec![];
    let mut offset = 0.;
    for p in parts {
        let Some(distance) = numbers(&p["distance"]) else {
            continue;
        };
        let start = p["start"].as_str().unwrap_or("").replace("GAMMA", "Γ");
        let end = p["end"].as_str().unwrap_or("").replace("GAMMA", "Γ");
        if let Some(previous) = ticks.last_mut() {
            breaks.push(x.len());
            let label = previous["label"].as_str().unwrap_or("");
            if label != start {
                previous["label"] = json!(format!("{label}|{start}"));
            }
        } else {
            ticks.push(json!({"at":0,"label":start}));
        }
        x.extend(distance.iter().map(|d| d + offset));
        offset = *x.last().unwrap_or(&offset);
        ticks.push(json!({"at":offset,"label":end}));
        for (j, values) in p["values"].as_array().into_iter().flatten().enumerate() {
            if series.len() <= j {
                series.push(vec![]);
            }
            if let Some(v) = values.as_array() {
                series[j].extend_from_slice(v);
            }
        }
    }
    json!({"title":title,"x":x,"xticks":ticks,"breaks":breaks,"xlabel":"wave vector (Å⁻¹)",
        "series":series.into_iter().enumerate().map(|(i,y)|json!({"name":format!("{}",i+1),"y":y})).collect::<Vec<_>>()})
}

pub fn summary(r: &Value) -> Summary {
    let mut s = Summary::default();
    let mut rows = vec![];
    for (key, label) in [
        ("formula", "formula"),
        ("space_group", "space group"),
        ("functional", "functional"),
        ("qe_version", "Quantum ESPRESSO"),
    ] {
        if let Some(v) = r[key].as_str() {
            rows.push(json!([label, v]));
        }
    }
    for (key, label) in [
        ("energy_ev", "SCF energy (eV)"),
        ("scissor_ev", "scissor shift (eV)"),
    ] {
        if let Some(v) = r[key].as_f64() {
            rows.push(json!([label, num(v)]));
        }
    }
    if let Some(nk) = numbers(&r["nk_1550_nm"]).filter(|v| v.len() == 2) {
        rows.push(json!(["n at 1550 nm", num(nk[0])]));
        rows.push(json!(["k at 1550 nm", num(nk[1])]));
    }
    for note in r["notes"].as_array().into_iter().flatten() {
        rows.push(json!(["", note]));
    }
    s.tables.push(json!({"title":"Crystal","rows":rows}));
    let gap = &r["gap"];
    if let Some(kind) = gap["kind"].as_str() {
        let mut rows = vec![json!(["type", kind])];
        for (key, label) in [
            ("raw_ev", "gap (eV)"),
            ("direct_ev", "minimum direct gap (eV)"),
            ("scissor_corrected_ev", "scissor-corrected gap (eV)"),
        ] {
            if let Some(v) = gap[key].as_f64() {
                rows.push(json!([label, num(v)]));
            }
        }
        for (key, label) in [
            ("vbm_k", "valence maximum k"),
            ("cbm_k", "conduction minimum k"),
        ] {
            if let Some(v) = numbers(&gap[key]) {
                rows.push(json!([
                    label,
                    v.into_iter().map(num).collect::<Vec<_>>().join(", ")
                ]));
            }
        }
        s.tables
            .push(json!({"title":"Band gap along the sampled path","rows":rows}));
    }
    if let Some(f) = numbers(&r["gamma_thz"]) {
        s.tables.push(json!({"title":"Γ frequencies (THz)","rows":f.into_iter().enumerate().map(|(i,v)|json!([(i+1).to_string(),num(v)])).collect::<Vec<_>>()}));
    }
    for (key, title) in [
        ("bands", "Electronic bands (eV)"),
        ("phonons", "Phonon bands (THz)"),
    ] {
        if let Some(parts) = r[key].as_array() {
            s.plots.push(path_plot(title, parts));
        }
    }
    let dos = &r["dos"];
    if let Some(states) = dos["states_per_ev"].as_array() {
        s.plots.push(json!({"title":"Density of states (states/eV per cell)","xlabel":"energy (eV)","x":dos["energy_ev"],
            "series":states.iter().enumerate().map(|(i,y)|json!({"name":if states.len()==1 {"DOS"} else if i==0 {"spin up"} else {"spin down"},"y":y})).collect::<Vec<_>>()}));
    }
    let o = &r["optics"];
    if let Some(method) = o["method"].as_str() {
        let mut rows = vec![
            json!(["method", method]),
            json!(["spectrum from", o["source"]]),
        ];
        for (key, label) in [
            ("eps_inf_mean", "clamped-ion ε∞ (trace / 3)"),
            ("scale_factor", "scale factor (mean susceptibility)"),
            ("f_sum_ratio", "raw f-sum / valence f-sum"),
            ("subgap_cut_ev", "no absorption below (eV)"),
            (
                "subgap_removed_fraction",
                "broadening tail removed (static weight)",
            ),
        ] {
            if let Some(v) = o[key].as_f64() {
                rows.push(json!([label, num(v)]));
            }
        }
        for (key, label) in [
            ("scale_xyz", "scale factors (x, y, z)"),
            ("f_sum_window_ev", "f-sum energy window (eV)"),
            ("k_shift", "optical mesh shift (half steps)"),
        ] {
            if let Some(v) = numbers(&o[key]) {
                rows.push(json!([
                    label,
                    v.iter()
                        .map(|&x| if x.fract() == 0.0 {
                            x.to_string()
                        } else {
                            num(x)
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                ]));
            }
        }
        if let Some(tensor) = o["eps_inf"].as_array() {
            for (axis, row) in ["x", "y", "z"].iter().zip(tensor) {
                if let Some(v) = numbers(row) {
                    rows.push(json!([
                        format!("ε∞ ({axis} row)"),
                        v.into_iter().map(num).collect::<Vec<_>>().join(", ")
                    ]));
                }
            }
        }
        s.tables
            .push(json!({"title":"Optical response","rows":rows}));
    }
    if let Some(x) = numbers(&o["wavelength_nm"]) {
        s.plots.push(
            json!({"title":"Optical constants","xlabel":"wavelength (nm)","x":x,"log_x":true,
            "series":[{"name":"n","y":o["n"]},{"name":"k","y":o["k"]}]}),
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silicon_run_yields_band_paths_optical_constants_and_gamma_modes() {
        let meta = serde_json::from_str(include_str!("../tests/fixtures/silicon.json")).unwrap();
        let summary = summary(&meta);
        assert_eq!(summary.plots.len(), 4);
        let bands = &summary.plots[0];
        assert_eq!(bands["xticks"][0]["label"], "Γ");
        assert_eq!(bands["xticks"][1]["label"], "X");
        assert_eq!(bands["xticks"][2]["label"], "U|K");
        assert_eq!(bands["breaks"], json!([2, 4]));
        assert_eq!(bands["series"][0]["y"][0], meta["bands"][0]["values"][0][0]);
        assert_eq!(summary.plots[3]["series"][1]["y"], meta["optics"]["k"]);
        assert_eq!(summary.tables[1]["rows"][0][1], "indirect");
        assert_eq!(summary.tables[2]["rows"][5][1], "15.395349");
        let optics = &summary.tables[3];
        assert_eq!(optics["title"], "Optical response");
        let rows = optics["rows"].as_array().unwrap();
        for row in [
            json!(["method", "DFPT-normalized Kramers–Kronig"]),
            json!(["spectrum from", "epsilon.x"]),
            json!(["clamped-ion ε∞ (trace / 3)", "13.005238"]),
            json!(["scale factor (mean susceptibility)", "0.238453"]),
            json!(["raw f-sum / valence f-sum", "3.301413"]),
        ] {
            assert!(rows.contains(&row), "{row}");
        }
        assert_eq!(
            super::summary(
                &json!({"optics": {"method": "Independent-particle", "source": "epsilon.x"}})
            )
            .tables[1]["rows"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
}
