# Agents in gamma

gamma is built so that an agent can do everything a person can, in the same
project, while the person watches. Three ways to connect one:

1. **The conversation panel** in the app runs Claude Code or Codex for you in
   the project folder with gamma's MCP server attached. Its messages and tool
   calls appear in the panel, its edits in the views, and the end of each
   turn is a checkpoint.
2. **Your own terminal session**: `gamma agent setup claude` writes the
   project's `.mcp.json` and installs gamma's skills into `.claude/skills/`;
   start `claude` in the project. `gamma agent setup codex` prints the Codex
   configuration and writes `AGENTS.md`.
3. **Any MCP client**: run `gamma mcp --project <folder>` as a stdio MCP
   server.

All three talk to the same hub, so the views follow whichever is working.

## Tools

| Tool | What it does |
|---|---|
| `project_info` | Manifest, layout summary, simulations, recent runs, the person's selection |
| `layout_summary`, `layout_query`, `layout_pick`, `layout_measure` | Cells, layers, ports, polygons in a box, what is at a point, gaps between polygons |
| `stack_get`, `stack_set` | The layer stack and materials |
| `place_component`, `route`, `expose_port`, `remove_component` | Place and route gdsfactory components in a YAML netlist, then rebuild |
| `build` | Regenerate GDS, ports and simulation specs from their scripts |
| `sim_list`, `sim_setup` | Simulations; grid, media, sources, monitors and estimates per device |
| `sim_run`, `job_status`, `job_cancel` | Run on the CPU, local GPUs or a remote host; follow and cancel |
| `results` | Overview, S-parameters, spectra, time series, decay, field statistics |
| `export_sparams` | Touchstone or Lumerical-text S-parameters next to a run's results |
| `check` | Design rules and consistency checks |
| `view_render` | Any view as an image: layout, 3d, setup, field, live, spectrum, sparams, decay, time |
| `selection_get` | What the person selected |
| `checkpoint_create`, `checkpoint_list`, `checkpoint_diff` | Design history, layout and result diffs |
| `comment_add` | Review comments anchored to objects and checkpoints |
| `remotes_list` | Remote hosts |
| `circuit_list`, `circuit_view`, `circuit_run`, `circuit_results` | Circuits of quantum light, run by lightsim's quantum engine |
| `engines_list` | Every solver, the `gamma.toml` entry that runs it, and whether its program is installed |
| `study_list`, `study_view`, `study_run`, `study_results`, `study_field` | Studies of the other engines: atomsim (structures and MEMS), electronsim (electronic circuits); `study_field` cuts a plane through a field an atomsim run kept (a mode shape, a displacement, a temperature) |
| `pdk_list`, `pdk_cells`, `pdk_cell`, `pdk_show`, `pdk_use`, `pdk_install` | gdsfactory PDKs: the open kits and which are installed, a kit's cells and parameters, one cell built and drawn with its ports, the person's PDK view opened on a cell, the project's kit and its layer stack, installing a kit |
| `film_list`, `film_create`, `film_render`, `film_status`, `film_cancel`, `film_view` | Films of the chip by pic4D: write a scene from the layout and the stack (light from a run's field, or drawn along the guides), render it in Blender here or on a remote host, look at its frames |

Every tool's parameters, and every `gamma` command, are listed in
[reference.md](reference.md), generated from the program.

## Skills

`skills/` holds the skills gamma installs for agents: `gamma` (the working
loop and the tools), `gdsfactory-pic` (layouts), `lightsim-fdtd`
(simulations), `lightsim-quantum` (circuits of quantum light), `atomsim`
(structures and MEMS: the study file, the tools, the link to circuits) and
`electronsim` (netlists, analyses, blocks from the other engines) and `pic4d`
(films: choosing the light, previews, the scene file's keys, render times).

## Referring to objects

Click a port, polygon, monitor or run in any view and press *Ask the agent
about this*: the reference (`port:o2`, `monitor:through/m_o2`, …) and a
description go into your next message. References in the agent's replies are
clickable.

A recorded session: [test-runs/2026-11-22-agent-mcp.md](test-runs/2026-11-22-agent-mcp.md).
