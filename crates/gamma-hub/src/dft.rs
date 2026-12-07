//! Fit a finished DFT spectrum and install its medium in the project stack.
use anyhow::{Context, Result, bail};
use gamma_core::stack::{Dispersion, Stack};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

#[derive(Deserialize)]
pub struct MaterialRequest {
    pub material: String,
    pub run: Option<String>,
    pub min_nm: f64,
    pub max_nm: f64,
}

pub fn install(
    stack_path: &Path,
    meta: &Path,
    python: &Path,
    study: &str,
    run: &str,
    req: &MaterialRequest,
) -> Result<Value> {
    let name = req.material.trim();
    if name.is_empty() {
        bail!("supply a material name");
    }
    let text = match std::fs::read_to_string(stack_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let stack: Stack = toml::from_str(&text).context("reading the project layer stack")?;
    let mut cmd = gamma_studies::dft::helper(python);
    let output = cmd
        .arg("fit")
        .arg(meta)
        .args([
            req.min_nm.to_string(),
            req.max_nm.to_string(),
            (stack.wavelength_um * 1000.).to_string(),
        ])
        .output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let mut fit: Value = serde_json::from_slice(&output.stdout)?;
    fit["study"] = json!(study);
    fit["run"] = json!(run);
    let model: Dispersion = serde_json::from_value(fit.clone())?;
    let index = fit["index"]
        .as_f64()
        .context("fit has no reference index")?;

    let mut doc: DocumentMut = text.parse()?;
    let tables = doc
        .entry("material")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .context("stack materials should be [[material]] tables")?;
    let i = tables.iter().position(|t| {
        t.get("name")
            .and_then(Item::as_str)
            .is_some_and(|v| v.eq_ignore_ascii_case(name))
    });
    let i = i.unwrap_or_else(|| {
        tables.push(Table::new());
        tables.len() - 1
    });
    let t = tables.get_mut(i).unwrap();
    if !t.contains_key("name") {
        t["name"] = value(name);
    }
    for key in ["lightsim", "nk", "nk_file"] {
        t.remove(key);
    }
    t["index"] = value(index);
    t["dispersion"] = Item::Table(
        toml::to_string(&model)?
            .parse::<DocumentMut>()?
            .into_table(),
    );
    gamma_core::fsutil::atomic_write(stack_path, doc.to_string().as_bytes())?;
    Ok(json!({"material":name, "fit":fit}))
}
