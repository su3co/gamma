//! # gamma-sim
//!
//! gamma's integration of the lightsim FDTD solver:
//!
//! * [`setup`] — what a simulation file describes, the grid lightsim builds
//!   for it, permittivity slices from lightsim's own rasteriser, estimates,
//! * [`devices`] — CPU and CUDA devices and their measured throughput,
//! * [`runner`] — runs with live progress, energy decay and field slices,
//! * [`stream`] — the newline-delimited JSON a worker writes while it runs,
//! * [`results`] — reduction of lightsim results to spectra, S-parameters
//!   and field maps,
//! * [`checks`] — consistency checks of a simulation against the layout.

pub mod checks;
pub mod devices;
pub mod export;
pub mod results;
pub mod runner;
pub mod setup;
pub mod solvers;
pub mod stream;

pub use lightsim_core;
pub use lightsim_core::Simulation;

/// Version of lightsim gamma is built with (the pinned git revision).
pub const LIGHTSIM_REV: &str = "05c1855b0950e10e406b3aee8a5b339d4b331ecf";

#[cfg(test)]
mod rev_tests {
    /// The revision gamma reports is the one the workspace builds lightsim from.
    #[test]
    fn the_reported_lightsim_revision_is_the_pinned_one() {
        let manifest = include_str!("../../../Cargo.toml");
        let pins: Vec<&str> = manifest
            .lines()
            .filter(|l| l.starts_with("lightsim-"))
            .filter_map(|l| l.split("rev = \"").nth(1)?.split('"').next())
            .collect();
        assert!(!pins.is_empty());
        for p in pins {
            assert_eq!(p, super::LIGHTSIM_REV);
        }
    }
}
