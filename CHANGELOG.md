# Changelog

All notable changes to gamma. Versions follow semantic versioning; each
section is copied into the update feed and the release notes.

## [0.1.0] - 2026-12-01

First release: an open-source workspace for photonic integrated circuits,
on top of the lightsim solver, meant to be driven by people and AI agents
alike.

- Projects are folders of text under git: GDS from any design tool, or
  gdsfactory Python or YAML, for layout; `stack.toml` for the layer stack;
  lightsim JSON for simulations; lightsim-quantum documents for circuits.
- Views: layout, 3-D, set-up (the permittivity from lightsim's own
  rasteriser on its own grid, mesh lines, sources, monitors, absorbing
  layers), run (progress, energy decay, live field slices), results
  (S-parameters, spectra, field maps, time series), history (checkpoints,
  layout and result diffs, review comments) and quantum circuits.
- Simulation with lightsim on the CPU, on NVIDIA GPUs under Linux (one or
  several) and on remote GPU hosts over SSH, including hosts behind a job
  queue; device, memory and time estimates before every run.
- `gamma init --gds`: a project from a plain GDS file, a stack and a ports
  file (CSV, JSON or gdsfactory metadata), with an S-parameter simulation
  set up by lightsim's tool-neutral layout layer.
- S-parameter export to Touchstone (`.sNp`, exp(+jωt), as lightsim's own
  writer) and Lumerical INTERCONNECT text, readable by lightsim's readers.
- Quantum circuits run through the lightsim-quantum program, with progress
  and plots (HOM dips, output distributions, transfer matrices, click
  statistics).
- A hub per machine (event log, file watching, git checkpoints, local and
  SSH jobs, agent sessions); an MCP server and a CLI with the same verbs;
  skills for gamma, gdsfactory, lightsim and lightsim-quantum;
  `docs/reference.md` lists every command and tool.
- Desktop app for macOS and Linux with signed automatic updates, stable and
  beta channels, and rollback.
- Built against lightsim 0.1.0, pinned by git revision in `Cargo.toml`.
