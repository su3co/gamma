//! The solvers gamma knows, across its engines.
//!
//! * A `[[simulation]]` names a lightsim field solver (`solver = "fdtd"`,
//!   the default). gamma runs lightsim's FDTD solver in process; lightsim's
//!   finite-element solver (heat, electrostatics, modes), eigenmode
//!   expansion and S-parameter circuits are not wired into gamma yet.
//! * A `[[circuit]]` is a circuit of quantum light, run by lightsim's
//!   quantum engine (`lightsim quantum`).
//! * A `[[study]]` names its engine: `atomsim` (structures and MEMS) or
//!   `electronsim` (electronic circuits).
//!
//! The engines of circuits and studies are separate programs: gamma reads
//! their files always and runs them when the program is installed. The hub
//! reports which are (`/api/engines`).

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct SolverInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub engine: &'static str,
    /// The `gamma.toml` entry that uses it: `simulation`, `circuit` or `study`.
    pub entry: &'static str,
    /// gamma can run it (for an external engine: when its program is installed).
    pub available: bool,
    /// The engine is a separate program, found in the project's Python
    /// environment, next to gamma or on PATH.
    pub external: bool,
    /// What it simulates, in a few words.
    pub domain: &'static str,
    /// Result kinds the results view can show for this solver.
    pub results: &'static [&'static str],
}

pub const SOLVERS: &[SolverInfo] = &[
    SolverInfo {
        id: "fdtd",
        name: "FDTD",
        engine: "lightsim",
        entry: "simulation",
        available: true,
        external: false,
        domain: "light in integrated optics: fields, spectra, S-parameters",
        results: &[
            "sparams",
            "spectrum",
            "field_map",
            "time_series",
            "far_field",
            "decay",
        ],
    },
    SolverInfo {
        id: "fem",
        name: "Finite elements (heat, electrostatics, modes)",
        engine: "lightsim",
        entry: "simulation",
        available: false,
        external: false,
        domain: "heaters, electrodes and waveguide modes",
        results: &[],
    },
    SolverInfo {
        id: "eme",
        name: "Eigenmode expansion",
        engine: "lightsim",
        entry: "simulation",
        available: false,
        external: false,
        domain: "long, slowly varying devices",
        results: &[],
    },
    SolverInfo {
        id: "circuit",
        name: "Circuit (S-parameter networks)",
        engine: "lightsim",
        entry: "simulation",
        available: false,
        external: false,
        domain: "photonic circuits of S-parameter blocks",
        results: &[],
    },
    SolverInfo {
        id: "quantum",
        name: "Quantum light in circuits",
        engine: "lightsim",
        entry: "circuit",
        available: true,
        external: true,
        domain: "single photons, squeezed light, interference, detection statistics",
        results: &["plots", "bars", "tables"],
    },
    SolverInfo {
        id: "dft",
        name: "Crystal and film materials",
        engine: "Quantum ESPRESSO + phonopy",
        entry: "study",
        available: true,
        external: true,
        domain: "electronic structure, dielectric response and phonons",
        results: &["tables", "plots", "material"],
    },
    SolverInfo {
        id: "atomsim",
        name: "Structures and MEMS",
        engine: "atomsim",
        entry: "study",
        available: true,
        external: true,
        domain: "mechanics, vibration modes, electrostatic actuation and pull-in, piezoelectricity, heat, acoustics, reduced-order models for circuits",
        results: &["tables", "plots", "fields"],
    },
    SolverInfo {
        id: "electronsim",
        name: "Electronic circuits",
        engine: "electronsim",
        entry: "study",
        available: true,
        external: true,
        domain: "SPICE netlists: operating point, sweeps, small-signal, transient, noise, transmission lines, S-parameter blocks",
        results: &["tables", "plots"],
    },
];

pub fn get(id: &str) -> Option<&'static SolverInfo> {
    SOLVERS.iter().find(|s| s.id == id)
}

/// Check that a `[[simulation]]`'s solver can run in this build.
pub fn require(id: &str) -> anyhow::Result<&'static SolverInfo> {
    match get(id) {
        Some(s) if s.entry != "simulation" => anyhow::bail!(
            "{} ({}) is not the solver of a [[simulation]]: it runs a [[{}]] entry of gamma.toml",
            s.name,
            s.engine,
            s.entry
        ),
        Some(s) if s.available => Ok(s),
        Some(s) => anyhow::bail!(
            "the {} solver ({}) is not available in gamma {} yet",
            s.name,
            s.engine,
            gamma_core::VERSION
        ),
        None => anyhow::bail!(
            "unknown solver '{id}'; known: {}",
            SOLVERS
                .iter()
                .filter(|s| s.entry == "simulation")
                .map(|s| s.id)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simulation_names_a_field_solver() {
        assert_eq!(require("fdtd").unwrap().engine, "lightsim");
        assert!(
            require("fem")
                .unwrap_err()
                .to_string()
                .contains("not available")
        );
        let e = require("atomsim").unwrap_err().to_string();
        assert!(e.contains("[[study]]"), "{e}");
        let e = require("spice").unwrap_err().to_string();
        assert!(e.contains("fdtd") && !e.contains("electronsim"), "{e}");
        let mut ids: Vec<&str> = SOLVERS.iter().map(|s| s.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), SOLVERS.len());
    }
}
