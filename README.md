# gamma

[![docs](https://img.shields.io/badge/docs-developer.su3labs.com-blue)](https://developer.su3labs.com/gamma)
[![license: MIT](https://img.shields.io/badge/license-MIT-green)](https://github.com/su3co/gamma/blob/main/LICENSE)
[![version 0.3.0](https://img.shields.io/badge/version-0.3.0-orange)](https://github.com/su3co/gamma/releases/latest)
[![CI](https://github.com/su3co/gamma/actions/workflows/ci.yml/badge.svg)](https://github.com/su3co/gamma/actions/workflows/ci.yml)

**An open-source workspace for designing, simulating and testing photonic
integrated circuits, built for AI agents.** gamma covers the working loop of
the Lumerical interface — layout and object tree, layer stack and materials,
mesh, sources and monitors, run, results — on top of
[lightsim](https://github.com/su3co/lightsim), SU3 Labs' GPU FDTD solver,
with its engine for circuits of quantum light. The same project holds what a
chip is made of besides light: its structures and MEMS, simulated by atomsim,
its electronics, simulated by electronsim, and its crystal and thin-film
materials, simulated by Quantum ESPRESSO and phonopy. The agent of your choice
(Claude Code, Codex, omp, OpenCode, any agent that speaks the Agent Client
Protocol, or any MCP client) works in the same project with the same tools
you use, and every view follows its edits as it makes them.

![Results of a 1×2 MMI splitter: S-parameters and the field in the core plane](docs/img/results-dark.png)

- **Projects are folders of text under git**: a GDS file from any design
  tool, or gdsfactory Python or YAML, for layout; `stack.toml` for the layer
  stack; lightsim JSON for simulations. Nothing is locked in a binary project
  file, and S-parameters export to Touchstone and Lumerical INTERCONNECT text.
- **Viewers**: layout (GDS layers, cells, ports, measuring), 3-D (extruded
  stack), set-up (the permittivity lightsim's own rasteriser produces on its
  own grid, mesh lines, sources, monitors, absorbing layers), run (progress,
  energy decay, live field slice), results (S-parameters, spectra, field maps,
  time series), history (checkpoints, layout and result diffs, review
  comments), quantum circuits (HOM dips, output distributions, transfer
  matrices), studies of the other engines with their tables and curves,
  films of the chip with light travelling through it (rendered by
  [pic4D](https://github.com/su3co/pic4D) in Blender), and the cells of
  gdsfactory's open PDKs (CORNERSTONE, SiEPIC EBeam, the generic kit, the
  quantum kit, open CMOS processes), and the project's notes (its Markdown
  files with their tables and pictures, editable in place). WebGL2 rendering
  keeps large layouts interactive.
- **Simulation engines**: lightsim for light (FDTD in process, and
  circuits of quantum light), atomsim for structures and MEMS (modes,
  electrostatic actuation and pull-in, piezoelectricity, heat, acoustics,
  reduced-order models), electronsim for electronic circuits (SPICE analyses,
  transmission lines, S-parameter blocks, noise), and DFT for bands, DOS,
  optical constants and phonons. A fitted dielectric response becomes a
  lightsim medium in the project stack. Their results connect as
  files: S-parameters as Touchstone, a MEMS device as a SPICE subcircuit.
  `gamma engines` lists every solver and whether it is installed.
- **Simulation anywhere**: the CPU engine locally, NVIDIA GPUs on Linux (one
  or several), and GPU servers over SSH — design on a laptop, simulate on an
  RTX PRO 6000 or a GB10, with progress and field slices streamed back.
  Device, memory and time estimates before every run.
- **Built for agents**: an MCP server with 62 tools, over standard input
  and output or HTTP, that any harness connects to with one command (open a
  project by name, show you a view in your window and see the same picture,
  inspect layout and stack, pick a PDK and its cells, place and route
  gdsfactory components, edit the project's files, set up and run
  simulations, circuits and studies, read results, design-rule and
  consistency checks, make and render films), a CLI with the same verbs,
  skills for
  gdsfactory, each engine and pic4D, a design history with a checkpoint at
  the end of every agent turn, and click-to-reference: select a port or
  monitor and ask about it.
- **A project is one file when it travels**: export it as a `.gm` file (its
  files, the GDS and specs gamma generated, its history, and on request its
  full results) and open it on any machine: double-click it, drop it on the
  start page, or `gamma project import`.
- **One hub per machine** owns the event log, file watching, git, jobs and
  agent processes; the desktop window, browser tabs, the CLI and the MCP
  server are its clients.
- **Desktop app for macOS, Linux and Windows** with signed automatic
  updates, stable and beta channels, and rollback.

On a phone or tablet, open the hub in a browser through your authenticating
reverse proxy. Pick a view in the header, tap a port in Objects to inspect
it, or open Chat to talk with the agent about the project.

| | |
|---|---|
| ![Layout](docs/img/layout-dark.png) | ![3-D](docs/img/3d-light.png) |
| ![Set-up](docs/img/setup-light.png) | ![Run](docs/img/run-dark.png) |

## Status

Early: version 0.3.0. Download it from the
[latest release](https://github.com/su3co/gamma/releases/latest): macOS
(Apple silicon, signed and notarised), Linux (AppImage, `.deb`, `.rpm`;
x86_64 and aarch64) and Windows (x86_64; the installer is not code-signed
yet, so Windows asks before running it). The app keeps itself up to date if
you let it ([docs/install.md](docs/install.md)). It is tested on macOS,
Linux and Windows in CI; simulations run on the CPU everywhere and on NVIDIA
GPUs on Linux (not yet on a Windows GPU).

## Build from source

Requirements: [Rust](https://rustup.rs) (the pinned toolchain installs itself),
Node.js 20 or newer, git, and Python 3.10+ for project scripts. On Linux also
the WebKitGTK 4.1 and GTK 3 development packages:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev   # Debian, Ubuntu
sudo dnf install webkit2gtk4.1-devel gtk3-devel libappindicator-gtk3-devel librsvg2-devel      # Fedora
```

Then:

```bash
git clone https://github.com/su3co/gamma && cd gamma
scripts/run-from-source.sh          # builds the interface, the gamma program and the app, then starts it
```

The `gamma` program on its own (hub, CLI, MCP server, simulation worker) needs
only Rust:

```bash
cargo build --release -p gamma-cli          # target/release/gamma (CPU, and GPUs through Vulkan and Metal)
scripts/build-cuda.sh                       # with NVIDIA GPUs through CUDA too (Linux, CUDA 13)
cargo test --release --workspace            # unit and end-to-end tests
```

Installers for your platform: `scripts/package.sh` (macOS `.dmg`; Linux
AppImage, `.deb`, `.rpm`) or `packaging/linux/build.sh` (Linux packages in a
Docker container). How releases are made and signed:
[docs/release.md](docs/release.md).

## Start from an example

Choose a card under **Examples** on the start page. Each opens an editable
project with its layout, inputs, notes and first checkpoint. Try the MMI
splitter for 3-D optical fields, the MEMS gyroscope for mechanical motion
and read-out, the silicon film for ab initio materials, the three-rail photon
walk for quantum interference, or the heater-trimmed tap for a PDK circuit
with electronics.

```bash
gamma examples
gamma examples open mmi-splitter
```

In the copy, run `gamma run through --preview --device cpu` or use **Set-up**.
The preview takes about a minute on a laptop. Every example opens before
you install optional engines. Its Notes give the commands, expected run
times and results. [Quick start](docs/quickstart.md)

## Start from any GDS file

```bash
gamma init my-chip --gds chip.gds --stack stack.toml --ports ports.csv
```

copies the layout into a new project; ports come from the CSV
(`name,x,y,width,orientation`) or from gdsfactory metadata in the file. The
project gets an S-parameter simulation, `sims/sparams.py`, which lightsim's
tool-neutral layout layer sets up from the GDS, the stack and the ports (it
needs the lightsim Python package, not gdsfactory). See
[docs/quickstart.md](docs/quickstart.md#start-from-a-gds-file).

## Structures, MEMS and electronics

A `[[study]]` in `gamma.toml` names a file and the engine that runs it: a
JSON study for atomsim, a SPICE netlist for electronsim, or a material
study in TOML for DFT.

```bash
cd examples/mems-gyroscope
gamma engines                       # every solver, and which engines are installed
gamma study                         # the studies of the project
gamma study structure --run         # atomsim: the two modes, their Coriolis coupling, the capacitances
gamma study readout --run           # electronsim: the structure's circuit model on its board
```

The example is a vibratory rate gyroscope: atomsim reduces the silicon
structure to a circuit model, and electronsim puts that model on a board
with its bias, drive, traces and charge amplifiers
([examples/mems-gyroscope](examples/mems-gyroscope/README.md)). gamma reads
study files always and runs them when the engine is installed:

```bash
pip install atomsim electronsim     # in the project's Python environment
```

gamma looks for the `atomsim` and `electronsim` programs beside the
interpreter that `[python] interpreter` in `gamma.toml` names, which is
where pip puts them, then next to gamma and on PATH; `GAMMA_ATOMSIM` and
`GAMMA_ELECTRONSIM` name a program outright. Quantum circuits
(`[[circuit]]`) run with the `lightsim` program, found the same way
(`pip install lightsim`).

## Materials from DFT

The DFT study engine runs Quantum ESPRESSO and phonopy in the project’s
Python environment. Studies shows electronic and phonon bands, DOS,
refractive index and extinction coefficient. For gapped materials with fixed
occupations, the optical spectrum is normalized to the clamped-ion DFPT
dielectric tensor. Studies reports the method, scale and raw f-sum ratio.
**Use as material** fits the
dielectric response over a wavelength range and saves it in `stack.toml`.

```sh
python -m pip install "./python[dft]"
cd examples/silicon-dft
python fetch_pseudo.py
gamma study silicon --run
gamma study silicon --material silicon --min-nm 1200 --max-nm 1700
gamma run film-pulse --device cpu
```

Install Quantum ESPRESSO separately. The example includes a second study
of a film and measured comparisons for the gap, Γ phonon and refractive
index. [Silicon example and accuracy checks](examples/silicon-dft/README.md)

On an NVIDIA GPU, build Quantum ESPRESSO with
[packaging/qe-gpu](packaging/qe-gpu/Dockerfile). NVIDIA's own image ships
only `pw.x` and `cp.x`; studies also need `ph.x`, `dos.x` and `epsilon.x`.
Set `CUDA_CC` to your GPUs' compute capability (the file lists common
cards). Then run studies through the container. The hub reads
`GAMMA_QE_PREFIX` when it starts, so run `gamma stop` first if a hub is
already running:

```sh
docker build -t gamma-qe-gpu --build-arg CUDA_CC=120 packaging/qe-gpu
export GAMMA_QE_PREFIX=$(printf '["docker","run","--rm","-i","--gpus","all","--user","%s","-v","{run}:{run}","-w","{run}","gamma-qe-gpu"]' "$(id -u):$(id -g)")
gamma study silicon --run
```

## PDKs and films

```bash
pip install cspdk                          # an open PDK, in the project's Python environment
gamma pdk                                  # the open kits and which are installed
gamma pdk cspdk.si220 --filter mmi         # cells and their parameters
gamma pdk cspdk.si220 mmi1x2 --settings '{"width_mmi": 8}' --png mmi.png
gamma pdk cspdk.si220 --use                # [layout] pdk, and the kit's layer stack as stack.toml

pip install "pic4d @ git+https://github.com/su3co/pic4D"   # and Blender 4.2 or later
gamma film wave --new --field through      # a pic4D scene: the simulated wave of a run
gamma film wave --render --preview         # 640x360, 2 s; then --render for the film
```

The PDKs view draws every cell of a kit and lets you change a cell's
parameters and place it; the Films view shows the frames as Blender writes
them and plays the film. An agent does the same with the `pdk_*` and
`film_*` tools.

## Project files (.gm)

```bash
gamma project export                 # <folder>.gm here: files, generated GDS and specs, history
gamma project export --results       # also the large result files runs keep out of git
gamma project import ring.gm         # a new folder in gamma's projects folder (Documents/gamma)
gamma project inspect ring.gm        # what it holds, without unpacking it
```

In the app: *Export project (.gm)* among the commands, and *Import a project
file* on the start page (or open the file with gamma). A project from a file
keeps automatic builds off until you turn them on, so its scripts run only
when you build, as you would open someone's code in an editor before running
it.

## Agents

gamma runs its own MCP server on your computer, and any agent you already
use connects to it. In the app: *Connect an agent* on the start page lists
the ones installed, with a button each. From a terminal:

```bash
gamma connect claude          # Claude Code gets gamma's tools in every project
gamma connect claude-desktop  # the Claude desktop app
gamma connect codex           # Codex; also cursor, vscode, opencode, gemini
gamma connect                 # what is installed, and the entry for any other MCP client
```

Then ask the agent, from any folder: "open the MMI splitter example in gamma
and show me its layout", "narrow the gap to 180 nm, run the preview and show
me the field". It opens the project by name, your gamma window comes up on
what it shows (the agent sees the same picture), and the views follow its
changes. Apps that connect to an address use the hub's HTTP endpoint
(`gamma connect --http`).

In the app, *Terminal* (Ctrl-`) opens your shell under the views in the
project folder, with a button for each harness installed.

Or use the conversation panel in the app, which runs the agent for you and
checkpoints every turn: Claude Code, Codex, or an agent that speaks the
Agent Client Protocol (omp, OpenCode, Gemini CLI, Goose, or one you name in
gamma's config), whose questions before a tool call you answer in the panel.
Tools, skills and ACP agents: [docs/agents.md](docs/agents.md).

## GPU servers

```bash
gamma remote add gpu user@gpu-server            # your SSH keys, no passwords
gamma remote install gpu --binary gamma-linux-x86_64-cuda
gamma run through --host gpu --device cuda:0
```

A host can name a job-queue command that runs in front of the worker:
[docs/remote.md](docs/remote.md).

## gamma on your other devices

The hub serves the same interface to a browser, so a phone or another
computer can look at the designs and talk to the agent of each project. The
hub listens on 127.0.0.1 only; put your own reverse proxy and login in front
of it and let the proxy add the hub's token:

```bash
gamma hub --service --port 7878 --public-host gamma.example.org --token-file ~/.config/gamma/hub-token
```

`--public-host` lets the hub answer requests for that name, and refuses
requests that another site's page makes through the browser. `--token-file`
keeps the token the same across restarts, for the proxy to send as
`Authorization: Bearer <token>` (the file is created readable by you only).
`--service` suits a service manager (launchd, systemd): the hub waits for a
hub the app started to end instead of exiting, and when gamma is updated it
ends once nothing runs, so that the service manager starts the new version.
The interface needs no token when the proxy adds it. Anyone who gets past
the proxy can do everything you can in gamma, including running the agent:
the proxy's login is the only lock.

## Documentation

- [Architecture](docs/architecture.md): components, processes, data formats, why Tauri
- [Install and update](docs/install.md) · [Quick start](docs/quickstart.md) · [Agents](docs/agents.md) · [Remote GPU hosts](docs/remote.md)
- [Developing gamma](docs/development.md) · [Releasing](docs/release.md) · [Test runs](docs/test-runs/)

## Limitations

Quantum circuits run through the lightsim program (0.1 or later:
`lightsim quantum`) and studies through atomsim, electronsim or the DFT helper,
when they are installed. Live field slices wait for lightsim's run hook in
runs that are split: over several GPUs, or over several slabs of one Vulkan
or Metal GPU (a grid whose fields exceed one buffer of the device, which
gamma then splits by itself); such runs show their progress only. See
[CHANGELOG.md](CHANGELOG.md).

## License

MIT; see [LICENSE](LICENSE). Bundled fonts (Archivo, Literata, IBM Plex Mono)
are under the SIL Open Font License (`assets/fonts/OFL-*.txt`).
