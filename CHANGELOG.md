# Changelog

All notable changes to gamma. Versions follow semantic versioning; each
section is copied into the update feed and the release notes.

## [Unreleased]

## [0.3.1] - 2026-12-12

Connect an agent without a terminal: a dialog in the window gives gamma's
tools to the agent harnesses and apps of your computer with one button, and
`gamma connect` now also reaches the Claude desktop app, Cursor and VS Code.

- *Connect an agent* in the window (start page, Settings, commands): the
  agent harnesses and apps of this computer, each with a button that gives
  it gamma's tools, and the entry for any other MCP client. No terminal is
  needed.
- `gamma connect` also connects the Claude desktop app (`claude-desktop`),
  Cursor (`cursor`) and VS Code (`vscode`): gamma adds its entry to the
  app's list of servers and leaves the rest of that file as it was.
  `gamma connect` without a name says which harnesses already have gamma.
  A gamma that runs from an AppImage connects none and says why (its
  programs are at a new place each time it starts): the `.deb` and `.rpm`
  packages do.

## [0.3.0] - 2026-12-11

Any agent drives gamma: one command connects Claude Code, Codex, OpenCode
or Gemini CLI (and any other MCP client by its settings), the agent opens
projects by name, changes and simulates them, gets the pictures, and your
window shows what it does. A terminal in the window runs your shell, or a
harness, in the project folder.

- Any agent connects to gamma with one command: `gamma connect claude`
  (also `codex`, `opencode`, `gemini`; `gamma connect` prints the entry for
  any other MCP client) adds gamma's tools to the harness for every
  project. The hub also serves them over HTTP at `/mcp`
  (`gamma connect --http`).
- An agent opens projects by name and shows you what it is doing:
  `projects_list`, `project_open` and `project_new` need no project folder,
  and `view_show` brings your gamma window to a view (the window opens if
  it is closed, and changes project if it shows another) while the agent
  gets the same picture. Every project tool takes `project` to act on
  another project.
- Agents without file access (chat apps) read and change a project with
  `file_list`, `file_read` and `file_write`, and read gamma's working
  instructions with `guide`. Tools that only read are marked read-only.
- A terminal in the window: *Terminal* (Ctrl-`) opens your shell under the
  views, in the project folder, with a button for each agent harness
  installed (Claude Code and Codex start with gamma's tools attached). It
  keeps running while hidden. A gamma served to other devices has none.
- The window's title follows a project that is renamed while it is open.
- DFT studies on NVIDIA GPUs: `packaging/qe-gpu` builds Quantum ESPRESSO
  with every program a study runs (NVIDIA's image has only `pw.x` and
  `cp.x`). Point `GAMMA_QE_PREFIX` at the image; the silicon example
  gives the same results as on the CPU.
- Changing a design from an agent, in one go: `gamma.toml` written through
  the hub is the project for the very next tool (and one that would not be a
  project is refused), a field or spectrum view draws the run's only
  monitor without being told its name, and a script that stops for a
  missing Python package says which Python the project uses and how to
  give it the package.

## [0.2.1] - 2026-12-07

Five examples come with gamma, a DFT engine (Quantum ESPRESSO and phonopy)
feeds lightsim with computed optical constants, and the start page lists
your projects by name.

- Project files (`.gm`) keep executable scripts executable. An imported
  project used to show its scripts as changed, and the next checkpoint
  recorded them as no longer executable; files written by 0.2.0 take the
  modes from their history.
- The start page lists the projects in gamma's projects folder by name and
  description, most recently changed first, with a search box when there
  are many; Recent keeps the projects opened from elsewhere.
- Five bundled example cards open editable, checkpointed project copies.
  The new three-rail photon walk explores two-photon interference and
  the heater-trimmed PDK tap pairs an optical simulation with a driver
  sweep. The CLI (`gamma examples`) and MCP (`examples_list`, `example_open`)
  share the start page's catalog.
- DFT studies run Quantum ESPRESSO and phonopy on crystals and slabs.
  Studies displays electronic bands, gaps, DOS, optical constants, phonon
  bands and Γ frequencies. The hub, CLI, MCP and Studies view can fit an
  optical run to a dispersive material for lightsim. Gapped materials use
  the clamped-ion DFPT tensor to normalize the independent-particle spectrum,
  and absorb nothing below their first vertical transition (where the
  spectrum holds only its broadening), so a transparent material reaches
  lightsim without loss. Studies reports the method, scale and raw f-sum
  ratio. Optical meshes use half-step shifts by default. Each solver log has
  a configurable size limit.
  The silicon example includes measured comparisons and a CPU FDTD run.

## [0.2.0] - 2026-12-07

The first release with installable packages: a signed and notarised app for
macOS (Apple silicon), an AppImage, `.deb` and `.rpm` for Linux (x86_64 and
aarch64) and an installer for Windows (x86_64; not yet code-signed, so
Windows warns before it runs). The app updates itself from the update feed
on GitHub; every update is checked against gamma's update key.

- Phone and tablet browsers show one project pane at a time. The header
  selects the view, the bottom bar opens the object tree, inspector and
  chat, and the layout and 3-D viewers support touch pan and pinch zoom.
- The app asks, the first time it opens, how gamma should update: install
  updates automatically, tell you when there is one, or not check. With
  automatic installs a new version installs in the background (on Windows,
  as gamma opens) and starts the next time gamma opens; gamma checks at
  start-up and every six hours. Settings has the same choices, and
  `gamma-app --auto-update` does it from a timer when automatic installs are
  on. A version installed in the background stays on probation until it has
  started itself.
- The hub can serve gamma to your other devices behind your own reverse
  proxy and login: `gamma hub --public-host NAME` answers that host name
  (and refuses requests from other sites' pages), `--token-file` keeps the
  token across restarts for the proxy to add, and `--service` runs it under
  a service manager (it waits for a hub the app started, and ends after an
  update once nothing runs, for the new version to start). The interface
  works without a token when the proxy adds it, and the app uses a service
  hub instead of replacing it.
- Projects travel as one file, `.gm`: its files, the GDS and specs gamma
  generated, its history (every checkpoint) and, on request, the full
  results of its runs, with a table of contents of sizes and checksums.
  *Export project (.gm)* among the commands (saved to Downloads in the app,
  downloaded in a browser), *Import a project file* on the start page or a
  file dropped on it, double-clicking a `.gm` file (the app registers the
  type), `gamma project export|import|inspect`, and the tools
  `project_export` and `project_import`. Imports check every name, size and
  checksum before anything lands and refuse files from a newer format. A
  project imported from a file starts with automatic builds off, so its
  scripts run only when you build, until you turn them on. New and imported
  projects go into gamma's projects folder (`projects` in gamma's config;
  default `Documents/gamma`).
- The conversation panel runs agents that speak the Agent Client Protocol
  (ACP) as well as Claude Code and Codex: omp, OpenCode, Gemini CLI, Goose
  and the ACP adapters of Claude Code and Codex, listed with whether each
  is installed, and any other one named under `[[agent.acp]]` in gamma's
  config. The agent works in the project folder with gamma's MCP server and
  gets gamma's instructions and skills with its first message; its
  messages, thoughts, plan and tool calls show in the panel, its questions
  before a tool call are answered there with the options it offers
  (gamma's own tools are allowed without asking), Stop cancels its turn, and
  each turn ends in a checkpoint as before. An agent that cannot start (no
  login, a service it needs) is reported with what it said. `gamma agent
  setup <name>` prints gamma's MCP server for an agent gamma has no set-up
  for. The panel shows bold and code in replies, names the gamma tools an
  agent calls from code, folds long thoughts, and a message sent while the
  agent is still starting waits for it instead of starting a second one.
- A Notes view: the project's Markdown files (README first) with their
  tables and pictures, links between notes, and editing in place (saved into
  the project; the next checkpoint keeps it). Pictures and documents come
  from `GET /api/p/{id}/raw`, which serves a project file as itself,
  sandboxed so that an SVG or HTML file runs nothing.
- A PDK view and tools for gdsfactory's process design kits: the open kits
  (CORNERSTONE `cspdk.si220`, `si340`, `si500`, `sin200`, `sin300`,
  `ge_on_si`, `si_sus`; SiEPIC EBeam `ubcpdk`; the generic kit; the quantum
  kit `qpdk`; SkyWater 130, GlobalFoundries 180, IHP SG13G2), which are
  installed in the project's Python, every cell of a kit drawn with its
  defaults, one cell with its parameters (change them and draw again), its
  ports and size, and "Place in layout". `[layout] pdk` in `gamma.toml` names
  the project's kit; using a kit also writes its layer stack as
  `stack.toml`. `gamma_pic.build_netlist` builds netlists with the project's
  kit (it always used the generic one) and `gamma_pic.activate_pdk()`
  activates it in a layout script: install gamma's Python helper again
  (`pip install ./python`). The tools `pdk_list`, `pdk_cells`, `pdk_cell` (a
  picture and the ports), `pdk_show` (opens the person's PDK view on a
  cell), `pdk_use` and `pdk_install`; from a terminal `gamma pdk [MODULE
  [CELL]]`, `--use`, `--install`.
- Films of the chip with [pic4D](https://github.com/su3co/pic4D): the
  layout extruded in 3-D with light travelling through it, rendered in
  Blender. gamma writes the pic4D scene from the layout and the layer stack
  (`films/<name>.toml`, `[[film]]` in `gamma.toml`); the light is the
  simulated wave of a run (a frequency-domain monitor on a plane, written as
  pic4D's field file) or pulses drawn along the guides from the input port.
  A Films view makes films, renders a preview (640 x 360, 2 s) or the final
  film on this machine or a remote host, shows each frame as Blender writes
  it and plays the video (or the frames, without ffmpeg). The same from a
  terminal (`gamma film NAME --new [--field SIM]`, `--render [--preview]`)
  and as the tools `film_list`, `film_create`, `film_render`, `film_status`,
  `film_cancel` and `film_view` (a frame as an image). A skill, `pic4d`,
  tells agents how to make a film, check a preview and render the final
  one. Renders keep `run.json` (settings, the run the field came from, host,
  frames, time) under `results/films/<name>/<render>/`.
- Windows: the release builds an installer for x86_64
  (`gamma_<version>_x64-setup.exe`, for the current user, not code-signed
  yet) and its signed update; the installer puts gamma's folder on the
  user's PATH and its uninstaller takes it off. Fixes found by installing it
  on Windows 11:
  - A hub that `gamma` started kept the output pipe of the command open, so a
    script or an agent reading `gamma`'s output waited for ever. The hub now
    starts with no console and none of the command's handles.
  - Programs that the hub or the app start (git, Python, the engines, ssh,
    agents) no longer open a console window each on the desktop.
  - `interpreter = "python3"`, the default, means `python` on Windows, where
    Python's installer puts no `python3` program on PATH.
  - Paths are shown and passed as `C:\...`, not `\\?\C:\...`.
  - `gamma stop` stops the hub on Windows (it only did on macOS and Linux,
    and said it had); it reports a hub it could not stop.
  - Claude Code and Codex are found when installed as `claude.cmd` or
    `codex.exe`.
  - Updates from Settings (and `gamma-app --self-update`) install on
    Windows: the app kept no copy of a Windows installation, so it refused
    every update, and rollback copied files with `cp`. The running version is
    kept, the signed installer of the new one runs, and rollback puts the kept
    files back (moving the running ones aside, as Windows allows) and the
    version listed under Settings → Apps with them.
  - The installer and the uninstaller stop the gamma programs running from
    gamma's folder (the hub, agents' MCP servers): Windows does not let a
    running program be replaced, so installing over a running gamma failed.
- The app's name in the header, or "Open another project" among the
  commands, leads back to the start page (open a folder, create a project,
  recent projects): the window reopened the last project every time, with no
  way to open another.
- Events reach every open window in the order of their numbers. Two parts
  of the hub logging at the same moment (an answer to an agent's question
  and the agent's next message) could reach a window out of order, and the
  window then never received the earlier one.
- The window opens no larger than the screen it opens on: at 1440 x 900 it
  ran off a 1366 x 768 or 1280 x 800 screen. The panels of the window fit at
  1280 px wide (with Windows' fonts and controls the agent panel ran past
  the edge). The folder field of the start page shows a Windows path on
  Windows.
- The hub that the desktop app starts no longer exits while a window is
  open on a project: it counted only jobs and agent sessions as activity, so
  after 30 minutes without either it ended and left the window disconnected.
  The start page asks the app for a hub again if its hub has ended.
- After an update or a rollback the desktop app replaces a running hub of
  another version, if that hub runs nothing (no job, no agent turn): the
  app went on with the hub of the version before, so going back from a
  version whose hub was broken did not help until that hub ended.
- Going back to the kept version removes the kept copy (it is the installed
  version then); it stayed in gamma's data folder until the next update.
- The numbers of a study's result tables stay on one line; a wide matrix
  (the capacitances of many conductors) scrolls sideways.
- Built with lightsim 0.1.3 (67c5507c): bodies that share a face in a cell
  (a ridge on a slab) leave no seam in the permittivity of the FDTD grid,
  which made the mode index of such a rib up to 0.02 low.

- Studies of two more engines in a project (`[[study]]` in `gamma.toml`):
  atomsim for structures and MEMS (a JSON study file) and electronsim for
  electronic circuits (a SPICE netlist). A Studies view, `gamma study` and
  the tools `study_list`, `study_view`, `study_run`, `study_results` show
  what a file contains, run it through the engine's program and reduce the
  results to tables and plots (frequencies, capacitances, pull-in curves,
  probe responses; operating points, frequency responses, transients,
  noise). A study can have a generator script (`gamma build study:<name>`).
- The fields an atomsim run keeps on its grid (displacement, mode shapes,
  temperature, potential, pressure) are cut and drawn in the Studies view:
  which field, which mode, which part of a vector and the plane. The same
  cut from a terminal (`gamma study NAME --field F --cut key=value`), over
  the hub (`/api/p/{id}/studies/{name}/field`) and as the tool
  `study_field`, which answers an agent with the range of the values and
  where the largest is.
- Simulations run on the GPU of the machine gamma is on, whatever its
  make: AMD, Intel and NVIDIA GPUs through Vulkan (`vulkan:0`) and Apple
  GPUs through Metal (`metal:0`), with the live view of the run, in every
  ordinary build. The set-up view lists the device with its estimated time;
  NVIDIA's own interface (`cuda:0`) stays the one a CUDA build lists for its
  cards. On the MMI example (4.6 million cells) an integrated Radeon takes
  15 s where its 32 CPU threads take 64 s, and an M4 Pro 31 s against 49 s.
- The device of an atomsim study offers the GPUs of the machine.
- Built with lightsim 5b0c0041 (0.1.1 and the split of large grids): a run
  split over several GPUs gives the result of one where a polygon goes
  through the cut between them (it was 2e-3 off in the transmitted flux of a
  wire); a device name (`vulkan:0`) means the same GPU for as long as the
  hub runs (one driver stopped listing its GPU after a dozen requests, and
  the name then meant the software device); an NVIDIA GB10 is refused
  through Vulkan at once, with the reason, instead of after a minute.
- A simulation whose fields do not fit one buffer of a Vulkan or Metal GPU
  (2 GiB a field on most drivers, whatever the GPU's memory) runs on that
  GPU in slabs instead of being refused: an integrated GPU that shares the
  machine's memory takes grids of billions of cells. Such a run shows its
  progress but not the live field view.
- The engines install with pip (`pip install lightsim atomsim electronsim`
  in the project's Python environment): each package carries its command,
  and gamma looks for an engine's program beside the interpreter that
  `gamma.toml` names, then next to gamma and on PATH. `gamma engines` shows
  the program it found for the project.
- The workspace builds and passes its tests on Windows (a CI job).
- `gamma engines`, `GET /api/engines` and the tool `engines_list`: every
  solver, the entry that runs it and whether its program is installed.
- Quantum circuits run through lightsim itself (`lightsim quantum`, part of
  lightsim from 0.1); the earlier separate `lightsim-quantum` program is
  still accepted.
- Example `examples/mems-gyroscope`: a vibratory rate gyroscope, its
  structure in atomsim and its board read-out in electronsim.
- Skills for atomsim and electronsim.
- Built against lightsim with the quantum engine merged (pinned revision).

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
