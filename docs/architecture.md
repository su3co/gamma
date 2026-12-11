# gamma architecture

gamma is a desktop workspace for designing, simulating and testing photonic
integrated circuits (PICs). It covers the working loop of the Lumerical
interface (layout and object tree, materials and layer stack, mesh, sources
and monitors, run, results, sweeps, scripting) on top of **lightsim** (GPU
FDTD, and quantum light in circuits), with **atomsim** for the chip's
structures and MEMS, **electronsim** for its electronics and **Quantum ESPRESSO and phonopy** for its materials, and it is built
so that an AI agent can do everything a person can, in the same project,
while the person watches and steers.

This page records the components, the processes, the data formats, the
choice of GUI technology and what the first release leaves out.

## 1. Principles

1. **A project is a folder of text files under git.** gdsfactory Python and
   YAML for layout, TOML for the layer stack and the project, lightsim JSON
   for simulations and circuits of quantum light, atomsim JSON and SPICE
   netlists and DFT TOML for studies. The GDS and results
   are generated files. No binary project format, nothing a text editor or an
   agent cannot change. gamma never holds state that is not on disk.
2. **One hub per machine owns everything that changes.** Event log, file
   watching, git, simulation jobs and agent processes live in one process
   (`gamma hub`). Windows, browser tabs, the MCP server and the CLI are
   clients. Two clients never disagree, because there is one writer.
3. **Agents and people use the same verbs.** Every action in the interface is
   a hub call; the MCP tools and the CLI commands are thin wrappers around
   the same calls. If a person can do it by clicking, an agent can do it by
   calling a tool, and the other way round.
4. **The solver computes what the viewers show.** The set-up view shows the
   permittivity rasterised by lightsim's own rasteriser on lightsim's own
   grid, not a re-implementation. Estimates come from the same grid builder
   and time step as the run.
5. **Rust for everything that computes.** GDS parsing, geometry,
   triangulation, rasterisation, the simulation runner, result reduction,
   rendering for agents, the hub, the MCP server and the updater logic are
   Rust. TypeScript is used only for the interface layer inside the window.

## 2. Components

```
crates/
  gamma-core     project model (gamma.toml, stack.toml), GDS reader and writer-free
                 geometry, triangulation and extrusion, layout queries and diff,
                 design-rule and consistency checks, atomic file writes
  gamma-sim      lightsim integration: spec loading, set-up slices from lightsim's
                 rasteriser, estimates, a runner with live progress and field
                 slices, result reduction (spectra, S-parameters, field maps),
                 devices (CPU, CUDA), the remote-worker stream protocol
  gamma-quantum  circuits of quantum light: the document format, lightsim's
                 quantum engine through its program (`lightsim quantum`),
                 summaries of the results
  gamma-studies  atomsim (structures, MEMS), electronsim (circuits) and DFT
                 (crystals and films) through external programs: what a file contains,
                 runs, summaries of the results
  gamma-render   headless rendering to PNG (layout, 3-D, set-up, fields, plots)
                 for agents, thumbnails and the CLI; no window needed
  gamma-hub      the hub: HTTP + WebSocket API, event log, file watcher, git,
                 jobs (local and SSH), checkpoints and comments, agent sessions
  gamma-cli      the `gamma` program: `hub`, `mcp`, `worker`, and project
                 commands (`open`, `build`, `setup`, `run`, `results`, `check`,
                 `view`, `checkpoint`, `remote`, `agent`)
app/
  src-tauri      the desktop shell (Tauri 2): window, menus, hub start-up,
                 updater with channels and rollback
  ui             the interface (TypeScript, WebGL2): viewers, panels, the agent
                 conversation; served by the hub to browsers as well
python/gamma_pic a small Python helper used by project scripts: write a layout
                 (GDS + ports JSON) and a simulation spec where gamma expects them
python/gamma_dft ASE, Quantum ESPRESSO and phonopy runner and optical fitting
skills/          skills shipped to agents (gamma, gdsfactory, lightsim,
                 lightsim-quantum, atomsim, electronsim, dft, pic4d)
packaging/       update feeds, Linux package repositories, release scripts
```

## 3. Processes

```
 person                         agent (Claude Code, Codex, ACP agents, ...)
   |                                 |  stdio MCP          | MCP over HTTP
 gamma window (Tauri) ----+     gamma mcp ----+            |  (/mcp)
 browser tab -------------+                   |            |
 gamma CLI ---------------+--- HTTP/WS ---> gamma hub  (one per machine and user)
                                               |  owns: projects, event logs, watchers,
                                               |        git, jobs, agent processes
                                               +--> local runner threads (CPU, CUDA)
                                               +--> ssh HOST [launcher] gamma worker ...
                                                       (remote GPU host, NDJSON stream)
```

An agent reaches the hub in two ways with the same tools: `gamma mcp`, a
program the harness starts (it finds the hub, or starts one), and the hub's
own `/mcp` route (MCP's Streamable HTTP transport, behind the hub's token)
for clients that connect to an address. Both are one server
(`crates/gamma-cli/src/mcp.rs`) that turns a tool call into hub calls; a
session keeps the project it works in. When an agent asks to show something
(`POST /api/p/{id}/show`), the hub sends `view.show` to the windows that
have the project open, `window.project` to a window on another project, lets
a window on the start page find it (`GET /api/show`, which that page asks
every two seconds), and opens the desktop app or the browser when no window
is there.

The window's terminal is a shell the hub runs on a pseudo-terminal in the
project folder (`crates/gamma-hub/src/terminal.rs`, `portable-pty`), streamed
over a WebSocket to xterm.js; it belongs to the hub, so it outlives the
window. A hub with public host names refuses to start one.

- **gamma hub** listens on `127.0.0.1` on a free port and writes its port,
  process id, version and a random access token to
  `<runtime dir>/gamma/hub.json` (mode 0600). A lock file makes it the only
  hub of that user. Every request carries the token (header or, for the
  WebSocket, a query parameter). The hub never listens on other interfaces;
  a remote person reaches it through an SSH tunnel.
- **The window** starts the hub if `hub.json` names no live hub (the `gamma`
  program is bundled next to the app), then loads the interface. Closing the
  window leaves the hub running while jobs or agents are active, and stops it
  after an idle period otherwise.
- **gamma mcp** is started by the agent's CLI. It finds or starts the hub and
  forwards tool calls to it, tagging events with the agent's session, so the
  viewers show who changed what.
- **Agent sessions** of the conversation panel are child processes of the
  hub in the project folder. Claude Code runs in its streaming JSON mode and
  Codex once a turn (`codex exec`); any other agent is driven over the Agent
  Client Protocol: JSON-RPC 2.0 on its stdin and stdout, `initialize`, a
  `session/new` in the project folder with `gamma mcp` as its MCP server,
  `session/prompt` per message, and its `session/update` notifications
  (message and thought chunks, tool calls, plans) turned into events. Its
  `session/request_permission` requests are allowed for gamma's own tools
  and otherwise become `agent.permission` events that a window answers
  (`POST /api/p/{id}/agent/permission`); file and terminal requests are
  declined. *Stop* answers open questions "cancelled", sends
  `session/cancel`, waits briefly for the turn to end and ends the process.
- **gamma worker** runs on a simulation host. It reads a lightsim spec, runs
  it on the requested device and writes newline-delimited JSON to stdout:
  `hello` (version, devices), `plan` (cells, steps, memory), `progress` (step,
  decay, rate), `slice` (a field plane, f32, base64), `done` (statistics) or
  `error`. The hub reads the stream over SSH and fetches the results file.
  A host entry may name a *launcher*, a command prefix such as a site's job
  queue, that the hub puts in front of the worker command; gamma ships no
  site-specific launcher.

## 4. Data formats

### Project folder

```
gamma.toml              project manifest (below)
stack.toml              layer stack and materials
layout/                 gdsfactory sources (*.py, *.pic.yml)
sims/                   simulation generators (*.py) or hand-written specs (*.json)
circuits/               circuits of quantum light (*.json)
studies/                atomsim studies (*.json), electronsim netlists (*.cir), DFT studies (*.toml)
films/                  pic4D scene files (*.toml)
build/                  generated: GDS, ports, specs (git-ignored)
results/<sim>/<run>/    results.json (lightsim format), run.json (provenance)
results/circuits/<name>/<run>/   results.json of a circuit run
results/studies/<name>/<run>/    results.json, run.json, log.txt; fields/ for atomsim
results/films/<name>/<run>/      run.json (committed); frames/, <name>.mp4, log.txt (ignored)
.gamma/comments.jsonl   review comments (committed)
.gamma/local/           event log and caches (git-ignored)
```

`gamma.toml`:

```toml
[project]
name = "Racetrack ring sensor"

[python]
interpreter = "python3"          # or a project venv

[layout]
gds = "build/ring.gds"           # what the viewers read
generator = "layout/ring.py"     # optional: regenerates the GDS and ports
ports = "build/ring.ports.json"  # optional: ports written by the generator
stack = "stack.toml"
pdk = "cspdk.si220"              # optional: the gdsfactory PDK (default gdsfactory.gpdk)

[[simulation]]
name = "ringdown"
spec = "build/sims/ringdown.json"   # a lightsim simulation file
generator = "sims/ringdown.py"      # optional: writes the spec
[simulation.preview]                # optional: a coarse variant for quick runs
mesh_scale = 2.0
run_time_scale = 0.5

[[circuit]]
name = "hom"
file = "circuits/hom.json"          # quantum light (lightsim's quantum engine)

[[study]]
name = "membrane"
engine = "atomsim"                  # structures and MEMS: a JSON study
file = "studies/membrane.json"
generator = "studies/membrane.py"   # optional: writes the file
device = "cpu"                      # optional: cpu, cuda:0, auto

[[study]]
name = "driver"
engine = "electronsim"              # electronic circuits: a SPICE netlist
file = "studies/driver.cir"

[[film]]
name = "wave"
scene = "films/wave.toml"           # a pic4D scene file, written by gamma, editable
field = "mmi"                       # optional: the simulation whose run lights it
monitor = "core"                    # optional: its frequency-domain monitor
component = "Ey"                    # optional (default: the strongest E component)
style = "dark"                      # optional: dark, white, black, blueprint, terminal
camera = "orbit"                    # optional: orbit, turntable, topdown, flyalong, push, still
size = "1280x720"                   # optional, with seconds and fps: the final render

[[remote]]                          # usually in the user's config instead
name = "gpu-server"
ssh = "user@host"
launcher = ""                       # optional command prefix (a job queue)
```

`stack.toml` lists layers (GDS layer and datatype, z range, material, colour,
minimum width and spacing for the design-rule check) and materials (a
constant index or a lightsim library name).

A simulation with a `[simulation.preview]` table also has a coarse variant.
Its script builds it when the hub runs it with `GAMMA_PREVIEW_MESH_SCALE`,
`GAMMA_PREVIEW_RUN_TIME_SCALE` and `GAMMA_SPEC_OUT` set (`gamma_pic.mesh_scale()`
and friends), because mode profiles belong to the grid they were solved on;
specs without mode profiles are coarsened by the hub itself.

Ports are read from the ports JSON when the project names one, else from the
port metadata gdsfactory writes into the GDS file.

### Simulation specs and results

The lightsim JSON format, unchanged (`docs/reference/json-spec.md` in
lightsim). gamma adds nothing to these files. Run provenance goes next to the
results in `run.json`: spec hash, git commit of the project, device, host,
lightsim version, wall time, measured throughput.

### Event log

`.gamma/local/events.jsonl`: one JSON object per line,
`{"seq", "time", "actor", "kind", "data"}`, appended and fsynced by the hub
only. Kinds: `file.changed`, `layout.built`, `sim.queued`, `sim.progress`
(not logged, streamed), `sim.done`, `selection`, `checkpoint`, `comment`,
`agent.message`, `agent.tool`, `agent.plan`, `agent.permission`,
`agent.permission_answered`, `agent.result`, `agent.turn_end`,
`project.exported`, `project.imported`, `film.queued`, `film.progress`, `film.done`,
`film.log` and `film.frame` (streamed), `pdk.used`, `pdk.show`,
`pdk.installed`, `pdk.built` (streamed), `error`. On start-up a torn last line is
dropped. Clients subscribe over a WebSocket and receive every event after the
sequence number they name, so a client that reconnects misses nothing.

### Design history

A checkpoint is a git commit of the project folder made by the hub, tagged
`gamma/checkpoint/<n>`, with a message naming the actor (person or agent
session) and what changed. The hub checkpoints at the end of each agent turn
and when a person asks. Two checkpoints compare as a **layout diff**
(polygons added and removed per layer, computed from the two GDS files) and a
**result diff** (the metrics of the runs attached to each). Comments are
anchored to a checkpoint and optionally to an object (cell, port, monitor,
point) and live in `.gamma/comments.jsonl`.

### Project files (.gm)

A project travels as one file, `.gm`: a zip archive with a table of contents
(`gamma-project.json`: format, format version, the gamma that wrote it, the
project's name, the options, and every file with its size, SHA-256 and
whether it is executable), the
project's files under `project/`, and its git history as a bundle
(`history.bundle`, every checkpoint) when the project is the top of its own
repository. It holds the files git tracks or would track, gamma's generated
files under `build/` (so the design shows where its scripts cannot run) and,
on request, the result files runs keep out of git; never `.gamma/local/` or
`.git/`. Import checks every name (no absolute path, `..`, drive or link),
every size and checksum, and the format version before anything lands, then
restores the history (changes made after the last checkpoint show as
changes) or makes a first checkpoint. An imported project is marked in
`.gamma/local/imported.json` and starts with automatic builds off; turning
them on trusts it. The hub exports to a path or as a download
(`/api/p/{id}/export.gm`), and imports from a path or an upload
(`/api/import/upload`), so a browser on another device can do both. The
desktop app registers `.gm` with the system and imports a file it is asked
to open.

### Object references

Every selectable object has a stable text reference used by the interface,
the event log, the MCP tools and the conversation: `cell:ring`,
`layer:1/0`, `port:o1`, `poly:1/0#12`, `sim:ringdown`,
`monitor:ringdown/through`, `source:ringdown/dipole`, `point:1.25,-3.0`. A
click in any viewer publishes a `selection` event; every viewer highlights
the referenced object; the conversation inserts the reference with a short
description, and the agent reads it with the `selection_get` tool.

## 5. Simulation

- **Local CPU** through `lightsim-core` linked into the hub, single or double
  precision as lightsim is built.
- **Local NVIDIA GPUs** (Linux) through `lightsim-cuda`, one or several GPUs
  per run (`cuda:0`, `cuda:0,1`), when gamma is built with the `cuda`
  feature.
- **Local GPUs of AMD, Intel, NVIDIA and Apple** through `lightsim-wgpu`
  (Vulkan and Metal, one GPU per run: `vulkan:0`, `metal:0`), in every
  ordinary build (the `wgpu` feature of `gamma-cli`, on by default). The
  drivers are opened at run time. A software rasteriser is not listed, nor
  is a card a second time that CUDA already lists.
- **Remote hosts over SSH.** `gamma remote add` records the host;
  `gamma remote install` copies the matching `gamma` program (Linux x86_64 or
  aarch64, CUDA build) to `~/.local/share/gamma/<version>/` on the host. Jobs
  are queued per host in the hub; progress and field slices stream back; the
  results file is copied into `results/<sim>/<run>/`.

Before a run the hub builds lightsim's grid for the spec and reports cells,
steps, memory and an estimated time per available device from a throughput
table that each finished run updates. During a run the runner reports step,
energy decay relative to its peak (what lightsim's shut-off compares) and
throughput, and sends a field slice of the selected component and plane about
once a second. The runner drives lightsim's backend step by step through the
public `Backend` trait (one slab); multi-GPU runs use lightsim's own
multi-slab driver without live slices until lightsim's run hook is released.

## 5a. Independent of any one design tool

gamma and lightsim do not depend on gdsfactory: it is one way to make a
layout among several. A project can start from a plain GDS file made by any
tool plus a layer-stack file (`gamma init --gds layout.gds --stack stack.toml
--ports ports.csv`); ports come from a neutral ports file (JSON, or CSV with
`name,x,y,width,orientation,layer,datatype`) or, when present, from the
gdsfactory metadata in the GDS. Results leave gamma in neutral formats:
S-parameters as Touchstone (`.sNp`) and as Lumerical INTERCONNECT text
(`.dat`), from the results view, `gamma export` or the `export_sparams` tool.
The phase convention matches lightsim's own writers, so a user gets the same
file from either tool: lightsim computes in exp(-iωt); Touchstone files are
written in exp(+jωt) (the complex conjugate, as scikit-rf, ADS and Spectre
assume; the header says so), and the INTERCONNECT text keeps exp(-iωt).

The simulation of a project made from a GDS file comes from lightsim's
tool-neutral layout layer: `gamma init --gds` writes `sims/sparams.py`, which
calls `lightsim.layout.simulation(gds, "stack.toml", ports, cell=...,
sources=[...])` and writes the spec of one mode source (the hub's usual
generator protocol, including the coarse preview variant). lightsim reads
gamma's `stack.toml` and port files as they are and keeps copies of them as
test fixtures. When the GDS carries gdsfactory port metadata and no port
file is given, gamma writes the ports it reads from the metadata as
`layout/ports.json`, so lightsim needs no gdsfactory either. Spec set-up
stays in Python because lightsim's mode solver is Python; the run itself is
gamma's Rust worker. Checked on lightsim's copy of gamma's MMI fixture (2-D,
CPU): the run through gamma and `lightsim.layout.sparameters` agree to 6e-14
over the source column.

gamma's S-parameter writers stay in Rust, laid out like lightsim's
`SParameters.to_touchstone` and `to_lumerical_dat` (port comments
`! port k = name@mode`, GHz, single-quoted INTERCONNECT block headers with
modes from 1, unwrapped phase); lightsim's readers read gamma's files, and
lightsim's writers given the same data write the same numbers. OASIS files
are read by neither yet (save them as GDS in KLayout). SiEPIC pins, KLayout
layer properties and gdsfactory layer stacks are read by lightsim's layer
(`ports="siepic"`, `read_lyp`, `technology_from_gdsfactory`); gamma does not
expose them yet.

## 5b. Solvers and engines

Each entry in `gamma.toml` selects a solver or study engine.

| Entry | Engine | How it runs |
|---|---|---|
| `[[simulation]]` (`solver = "fdtd"`, the default) | lightsim | in process, through a worker that streams progress and field slices |
| `[[circuit]]` | lightsim's quantum engine | the `lightsim` program (`lightsim quantum run --stream`) |
| `[[study]]` with `engine = "atomsim"` | atomsim: structures and MEMS | the `atomsim` program (`atomsim run FILE --out DIR`) |
| `[[study]]` with `engine = "electronsim"` | electronsim: electronic circuits | the `electronsim` program (`electronsim FILE --json OUT`) |
| `[[study]]` with `engine = "dft"` | Quantum ESPRESSO and phonopy | project Python runs `-m gamma_dft run FILE --out DIR` |

The registry (`gamma_sim::solvers`) lists each solver, the entry it belongs
to, whether this build can run it and which result kinds it produces; the hub
adds whether each external program is installed (`GET /api/engines`, `gamma
engines`, the `engines_list` tool). lightsim's finite-element solver,
eigenmode expansion and S-parameter circuits are listed as not available
yet; the hub refuses a simulation that names one with a clear message.

An external engine is found by its environment variable
(`GAMMA_LIGHTSIM_QUANTUM`, `GAMMA_ATOMSIM`, `GAMMA_ELECTRONSIM`), then in
the project's Python environment (beside the interpreter `gamma.toml`
names, where `pip install lightsim atomsim electronsim` puts the three
programs), then next to the gamma program, then on PATH. `gamma engines`
shows the program it found for each. gamma reads circuit and study files
without the engine (`gamma-quantum`, `gamma-studies`: what the file
contains), and runs them with it. Every engine's results are reduced to the
same summary of plots, bar charts and tables, which the interface, the CLI
and the agent tools all show; a run's own files stay in its folder.

For DFT the hub searches `GAMMA_QE_BIN`, the project interpreter’s program
folders, gamma’s folder and PATH for `pw.x`. It checks the project Python
and fallback interpreters for the helper and its dependencies. The runner
uses the same QE folder for `dos.x`, `ph.x` and `epsilon.x`. Set `GAMMA_QE_PREFIX`
to a JSON array of executable and arguments, such as `["mpirun","-np","4"]`.
For a container, use a prefix such as
`["podman","run","--rm","-i","-v","{run}:/work","-w","/work","IMAGE"]`
with a QE image exposing the requested programs. `packaging/qe-gpu` builds
such an image for NVIDIA GPUs: QE with OpenACC and CUDA, one process per
GPU with OpenMP threads, every program on PATH, and wavefunctions in QE's
portable files instead of HDF5. The runner substitutes
the absolute run folder for `{run}`, stages the UPFs there and passes the
solver input on stdin. `max_log_mb` limits each solver's combined stdout and
stderr (default 200 MiB). At the limit the runner stops a flooding process
and reports the first distinct error messages. The launcher and image
select the execution device.

ASE reads the cell and writes QE inputs. The runner reads SCF energies
and forces with ASE, electronic eigenvalues from QE XML, and dielectric
components from epsilon.x. seekpath produces paths in the input basis,
and phonopy uses displaced supercell forces to compute frequencies. Native
inputs, outputs, restart data and `meta.json` stay in the run folder.
`python -m gamma_dft fetch-sssp` installs the versioned PBE efficiency
library under gamma’s data directory after checking the archive and
individual UPFs against the published checksums. [SSSP archive](https://archive.materialscloud.org/records/rcyfm-68h65)

For optics, the NSCF mesh has equal weights and no symmetry reduction.
Optics and DFPT default to half-step shifts on all periodic sampling axes
(in-plane for a slab). The ground state defaults to zero shift. A
`k_shift` triplet overrides the automatic mesh shifts. The explicit band
path retains its high-symmetry points. After checking occupations and the
sampled gap, a separate SCF restart on the optical mesh supplies `ph.x`
with the ground state for an electric-field perturbation at Γ
(`epsil=.true.`, `trans=.false.`).

The `optics` object in `meta.json` records the solver, method, mesh shift
and raw finite-window f-sum ratio. This ratio is (2/π)∫ E ε₂(E) dE divided
by the squared valence plasma energy from the electron count and cell volume
in QE's XML, averaged over x, y and z. For insulators, the object also holds
the clamped-ion tensor `eps_inf`, its mean `eps_inf_mean`, and the
normalization factors. Each diagonal absorption curve is scaled so
1 + (2/π)∫ ε₂(E)/E dE equals the corresponding DFPT component. The runner
uses a principal-value Kramers–Kronig integral for ε₁, with a matched
inverse-cube ε₂ tail above the last energy. The reported scalar scale
factor is the ratio of mean static susceptibilities. `scale_xyz` gives
the three factors actually applied. Metals and smeared occupations keep
the native independent-particle response. Slab spectra include cell vacuum.

`POST /api/p/{id}/studies/{name}/material` takes `material`, `min_nm`,
`max_nm` and an optional `run`. The helper fits one or two passive Lorentz
poles to the complex mean diagonal permittivity with SciPy. The hub adds or
updates that material in the stack and records the source run, wavelength
range, scissor shift and RMS error. The stack index supplies the reference
index to layout tools. Setup and the worker spec use the fitted high-frequency
permittivity and poles in rad/s for media with the matching name. A queued
job retains the submitted spec including its material parameters.

The engines meet through files, not shared code: S-parameters as Touchstone
(lightsim writes them, electronsim reads them as blocks), a MEMS device as a
SPICE subcircuit that atomsim writes from a reduced-order model and
electronsim includes, displaced geometry from atomsim into a lightsim
simulation.

## 5c. Films

A film shows the chip in 3-D with light travelling through it, rendered by
[pic4D](https://github.com/su3co/pic4D) in Blender. gamma writes the pic4D
scene from the layout and the stack: each GDS layer of the stack becomes a
`[[layer]]` with its z range, a pic4D material (from the stack's material and
its lightsim name) and a role (the high-index layers of the core's thickness
are the core, metals and other high-index layers solid, the rest cladding);
the blanket oxide over the core becomes `[cladding]`. With `field`, the hub
reduces a frequency-domain monitor of the simulation's latest run to the
phasor of one component on that plane (`gamma_sim::results::field_phasor`)
and writes it as pic4D's field file (`build/films/<name>/field.npz`, NPY
arrays in a stored ZIP, written in Rust); pic4D animates Re E e^-iωt. Without
it, pic4D draws pulses along the guides from the input port and captions
them as an illustration.

A render runs `pic4d render scene.toml -o <run> --style --size --fps
--seconds --samples --move [--mp4 <name>.mp4 --label]`, queued per host
like the simulation jobs. pic4D is found by `GAMMA_PIC4D`, then beside the
project's interpreter, next to gamma and on PATH; Blender by `PIC4D_BLENDER`,
then on PATH and in the usual install folders. The hub reads Blender's
`Saved: '.../frame_0001.png'` lines for progress and publishes each frame,
which the Films view shows as it arrives. On a remote host the scene is
staged with its GDS and field file in the host's work folder, rendered there
through the host's launcher, and the frames and video are copied back.
`run.json` keeps the settings, the run the field came from, the host, the
frame count and the wall time; frames and video are ignored by git. A
preview render (640 x 360, 2 s, 16 samples) checks framing and light before
a final one.

## 5d. PDKs

The PDK view and the `pdk_*` tools read gdsfactory's process design kits
from the project's Python environment. `python/gamma_pic/pdk.py`, built into
the hub and written to `.gamma/local/pdk/` when it changes, runs with the
project's interpreter: `list` names the open kits gamma knows (CORNERSTONE,
SiEPIC EBeam, the generic kit, the quantum kit, open CMOS processes) and
whether each is installed, from the package metadata without importing them;
`serve MODULE` imports a kit once and answers JSON lines on stdin (`info`:
cells with their parameters and defaults, layers, cross-sections, the layer
stack in gamma's form; `build`: one cell with settings, written as GDS with
its ports). The hub keeps one such worker per project and kit and ends it
after ten minutes without requests; loading CORNERSTONE takes about 4 s,
drawing a cell with other settings a few milliseconds after that. Built
cells and the kit's information are kept under
`.gamma/local/pdk/<module>/<version>/`, drawn by `gamma-render` like the
layout, with the kit's layer colours.

Using a kit sets `[layout] pdk` (edited with `toml_edit`, so the rest of
`gamma.toml` keeps its form) and writes the kit's `LayerStack` as
`stack.toml`: each level drawn on a GDS layer becomes a layer (a derived
layer `A - B` is drawn on A), wafer levels (substrate, box, cladding) become
blanket layers, and silicon, oxide and nitride get their index and lightsim
name; metals keep their names without an index, which `check` reports.
`gamma_pic.build_netlist` and `gamma_pic.activate_pdk()` activate the kit,
so the YAML netlists that `place_component` and `route` edit are built with
its cells. A project without a layout script that places a cell gets
`layout/top.py`, which builds `layout/top.pic.yml`.

## 6. Interface

Panels: the project tree (files, cells, layers, ports, simulations with
their sources and monitors, runs, circuits, checkpoints), the viewers in tabs
(Layout, 3-D, Set-up, Run, Results, Circuit, Studies, Films, PDKs, History), an
inspector for the selected object (parameters, editable where the source is
a text value), and the conversation with the agent. Every action has a keyboard path; the command
palette (Cmd/Ctrl-K) lists them all.

On compact screens the header has a view picker and a menu. The bottom bar
switches between Objects, View, Inspector and Chat. The conversation stays
mounted when switching panes, and the composer follows the visible viewport
when the keyboard opens. In Layout and 3-D, one finger pans and a pinch zooms.

Rendering: layouts are triangulated in Rust and drawn with WebGL2 (one draw
call per layer, instanced port glyphs), so layouts with millions of vertices
pan and zoom at frame rate; field maps are float textures with the colour map
applied in a shader; the 3-D view is an extruded mesh built in Rust. The same
scenes are drawn without a window by `gamma-render` for agents and the CLI.

Typography and colour follow the lightsim site: Archivo for names and
headings, Literata for sentences, IBM Plex Mono for numbers and code; dark
and light themes; no logo mark, plain text navigation.

## 7. GUI technology: Tauri 2 with a WebGL2 interface

Considered:

| | Packaging and updates | Rendering | Typography and layout | Effort |
|---|---|---|---|---|
| **Tauri 2** (Rust shell, system web view) | signed updater with feeds for macOS, AppImage and Windows; dmg, AppImage, deb, rpm, msi/nsis bundlers | WebGL2 (GPU) in every supported web view | full CSS, web fonts | low; the interface is also servable to browsers |
| GPUI (as Backplane) | none built in; custom guard and installers | native GPU | good, custom widgets | high: widgets, text input, accessibility by hand |
| egui / eframe + wgpu | none built in (cargo-packager possible) | native GPU | immediate-mode look, limited text layout | medium |
| Qt / Slint | own installers; licence questions (Qt) | GPU | good | medium-high, C++ or DSL |

Tauri wins on the two requirements that are expensive to build and easy to
get wrong, platform-standard packaging and signed automatic updates, and the
web layer gives the typographic control the design calls for. The cost is a
TypeScript interface layer; everything that computes stays in Rust, and the
same interface is served by the hub to a browser, which gives a web client
for free (as Backplane has). WebGL2 is available in WKWebView (macOS),
WebKitGTK (Linux) and WebView2 (Windows).

## 8. Packaging, updates and release

- **macOS (arm64):** `gamma.app` in a `.dmg`, signed with a Developer ID and
  notarised (hardened runtime; the bundled `gamma` program is signed too).
  Updates through the Tauri updater: an ed25519-signed `latest.json` per
  channel (stable, beta) pointing at a signed `.app.tar.gz`.
- **Linux (x86_64, aarch64):** an AppImage that updates itself through the
  same updater, and `.deb` / `.rpm` packages served from an apt and a dnf
  repository (signed metadata) so the system updater keeps them current. An
  installed package never replaces itself; it tells the person an update is
  available.
- **Windows (later):** NSIS installer and the same updater; the code keeps
  paths, processes and the hub's runtime directory portable.
- **Channels:** stable and beta feeds; the channel is a setting.
- **Signature checks:** the updater refuses a package whose ed25519 signature
  does not verify with the public key compiled into the app.
- **Rollback:** before installing, the app keeps the current bundle
  (`.app` or AppImage) in its data folder. A newly installed version starts
  on probation; if it fails to reach a healthy state (hub reachable,
  interface loaded) on two consecutive launches, the next launch restores the
  kept bundle. A person can also go back from Settings.
- **Release notes** are `CHANGELOG.md` sections, copied into the feed and the
  release.
- **CI:** GitHub Actions runs format, lint, unit and integration tests and a
  headless UI smoke test on every push; tags `v*` build, sign and publish.
  GPU tests (CUDA runner, remote worker) run on the owner's machines; until
  self-hosted runners are approved they are run by hand and recorded in
  `docs/test-runs/`.

## 9. Security and privacy

No telemetry. The hub binds to loopback only and requires a per-start
token. Update checks are the only network traffic gamma starts by itself and
can be turned off. Agent processes run with the project folder as working
directory and the person's own agent credentials; gamma does not see or
store them. SSH uses the person's own SSH configuration and keys.

Serving gamma to other devices goes through a reverse proxy the person runs
and logs in to. The hub still binds to loopback; `--public-host` adds names
to the host check that otherwise accepts only loopback names (against DNS
rebinding), and for those names a request whose `Origin` is not the same
site is refused, so another site's page cannot drive the hub through a
logged-in browser. `--token-file` keeps the token stable (the file is
created with owner-only permissions) for the proxy to send as a bearer
token; the interface then makes its requests without a token of its own.

## 10. Left out of the first release

- A Windows installer (the workspace builds and its tests pass on Windows in CI; the installer and the updater there are configured but have not been run).
- In-process engines for circuits and studies: gamma runs circuit documents
  through the lightsim program (`lightsim quantum run --stream`) and studies
  through atomsim, electronsim and the DFT helper, which keeps gamma buildable
  without those libraries; in-process APIs can replace them later.
- Viewers for the fields of an atomsim study (displacement, stress,
  potential): a run keeps them as `.npy` arrays and a VTK file.
- Interactive drawing of arbitrary polygons in the layout view: layout is
  edited as gdsfactory Python or YAML (by the person or the agent), and the
  interface edits parameters, placements and connections in those files.
- Lumerical's INTERCONNECT-style circuit simulator, CHARGE/HEAT solvers and
  the eigenmode expansion solver.
- Multi-user collaboration on one hub, and phone clients.
- Live field slices for multi-GPU and multi-node runs (single-device runs
  have them).
