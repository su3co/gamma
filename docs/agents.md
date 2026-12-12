# Agents in gamma

gamma is built so that an agent can do everything a person can, in the same
project, while the person watches. The agent connects through the
[Model Context Protocol](https://modelcontextprotocol.io) (MCP): gamma's hub
on your computer serves the tools, and any harness or app that speaks MCP
uses them. It opens projects by name, shows the person a view in their gamma
window (the window opens if it is closed) and gets the same picture back,
changes the design, runs simulations and reads the results.

## Connecting an agent

**An agent on this computer, for every project.** In gamma's window,
*Connect an agent* (on the start page, in Settings and among the commands)
lists the harnesses and apps of this computer with a *Connect* button each.
From a terminal it is one command:

```
gamma connect claude          # Claude Code
gamma connect claude-desktop  # the Claude desktop app
gamma connect codex           # Codex
gamma connect cursor          # Cursor
gamma connect vscode          # VS Code
gamma connect opencode        # OpenCode
gamma connect gemini          # Gemini CLI
gamma connect                 # which are installed, which have gamma, and what to add to any other
```

Everything stays on your computer: the harness starts `gamma mcp` when it
needs it, and `gamma mcp` starts gamma's hub when none runs, so nothing has
to be open first and nothing is served to the network. Ask the agent for
what you want ("open the MMI splitter example in gamma and show me its
layout", "run the preview and show me the field"): it finds the project with
`projects_list` and `project_open`, and `view_show` brings your gamma window
to what it shows.

Claude Code, Codex, OpenCode and Gemini CLI have a command that adds a
server, and gamma runs it. The Claude desktop app, Cursor and VS Code read
their servers from a file (`claude_desktop_config.json`, `~/.cursor/mcp.json`,
VS Code's user `mcp.json`): gamma adds its entry there and leaves the rest
of the file as it was; the app has gamma's tools the next time it starts. A
file gamma cannot read as plain JSON (one with comments) is left alone, with
the entry to add by hand. `--print` shows the command or the file instead of
doing it, and `--remove` takes gamma out again. For any other harness or app
(Windsurf, Zed, omp, Goose, ...), add a server that runs the program `gamma`
with the argument `mcp`; `gamma connect` and the dialog give the entry. A
gamma served to other devices (`--public-host`) connects nothing: it does
not change the settings of the computer it runs on for whoever reaches it.
Neither does a gamma that runs from an AppImage: the programs inside one are
at a new place each time it starts, so a harness could not find gamma later.
Install the `.deb` or `.rpm` package to connect agents on Linux, or run the
harness in gamma's terminal.

**An app that connects to an address.** The hub serves the same tools over
HTTP (MCP's Streamable HTTP transport) at `/mcp`, behind its token:
`gamma connect --http` prints the address and the `Authorization` header of
the hub running now. Both change each time the hub starts; run
`gamma hub --port <port> --token-file <file>` for ones that stay. The hub
listens on this computer only. A hub served to other devices
(`--public-host`, behind your own proxy and its login) serves `/mcp` there
too, to clients that can pass that login.

**Inside gamma's window.** The conversation panel runs the agent you choose
in the project folder with gamma's MCP server attached: Claude Code or
Codex, or any agent that speaks the
[Agent Client Protocol](https://agentclientprotocol.com) (ACP): omp,
OpenCode, Gemini CLI, Goose, and the ACP adapters of Claude Code
(`claude-code-acp`) and Codex (`codex-acp`). Its messages, thoughts, plan
and tool calls appear in the panel, its edits in the views, and the end of
each turn is a checkpoint. When an ACP agent asks before a tool call, the
question and the agent's options (allow once, always, reject) appear in the
panel; gamma's own tools are allowed without asking, as they are for Claude
Code.

**The terminal in gamma's window.** *Terminal* in the header (Ctrl-`) opens
your shell under the views, in the project folder: run any harness there
and watch the views while you talk to it. The buttons in its header start
the harnesses installed on this computer: Claude Code and Codex with
gamma's tools attached by the command itself, the others as they are (they
have gamma's tools once `gamma connect <name>` was run). `gamma mcp` started
there works in the open project. The terminal keeps running when it is
hidden or the window closes, and comes back with what it printed; *New*
ends it and starts another. It is the hub that runs the shell, on a
pseudo-terminal; a hub served to other devices (`--public-host`) runs none.

**One project only.** `gamma agent setup claude` in a project folder writes
its `.mcp.json` and installs gamma's skills into `.claude/skills/`;
`gamma agent setup codex` prints the Codex configuration, and
`gamma agent setup <name>` gamma's MCP server for any other agent.
`gamma mcp --project <folder>` is the server itself, working in that
project from the start.

All of them talk to the same hub, so the views follow whichever is working.

## How a session goes

A session works in one project. `gamma mcp` started in a project folder (or
with `--project`) works in that one; otherwise the agent picks:
`projects_list` gives the projects open now, the ones in gamma's projects
folder and recent ones, `project_open` takes a name or a folder,
`example_open` a bundled example and `project_new` makes an empty project.
Every tool that acts on a project also takes `project` (a name or folder)
to act on another one for that call.

- **Looking.** `project_info`, `layout_summary`, `check`, and `view_render`
  for a picture of any view. Pictures come back as images the model sees.
- **Showing the person.** `view_show` puts a view in the person's gamma
  window and returns the same picture. A window that has the project open
  changes to the view; a window on another project or on the start page
  changes to the project; with no window, the hub opens the desktop app (or,
  without it, the browser). The tool's answer says which happened. Set
  `GAMMA_NO_WINDOW=1` for a hub that must open none.
- **Changing the design.** `place_component` and `route` for netlists, or the
  project's text files: with the agent's own file tools in the project
  folder, or `file_list`, `file_read` and `file_write` for an agent that has
  none (a chat app). The hub rebuilds what depends on a changed file and the
  views follow.
- **Simulating.** `sim_setup` for the cost, `sim_run` (with `wait_s` to
  wait), `results`, then `view_show` of the field or the S-parameters.
- **Knowing how.** `guide` returns gamma's working instructions by topic
  (the skills below), for agents that are given no skills.

Tools that only read are marked as such (`readOnlyHint`), so a harness can
run them without asking.

## Agents that speak ACP

The panel lists the ACP agents gamma knows and whether each is installed
(on PATH): `omp acp`, `opencode acp`, `gemini --experimental-acp`,
`goose acp`, `claude-code-acp`, `codex-acp`. Another one goes in gamma's
config, `config.toml` in gamma's folder of the system's configuration
folder (`~/.config/gamma/` on Linux, `~/Library/Application Support/gamma/`
on macOS, `%APPDATA%\gamma\` on Windows; `gamma agent setup <name>` prints
the path):

```toml
[[agent.acp]]
name = "My agent"            # chosen as "my-agent" (or set id = "...")
command = "my-agent"         # a program on PATH, or its path
args = ["acp"]
```

`[agent] provider` names the agent the panel starts by default. gamma starts
the agent with the project folder as its working directory, opens an ACP
session there with gamma's MCP server, and sends gamma's instructions and
the paths of its skills (written to `.gamma/local/skills/`) with the first
message. The agent's own login, model and settings are its own: an agent
that needs a login says so when it starts, and the panel shows what it
said. Files and terminals stay with the agent (gamma offers neither to it
over ACP). *Stop* cancels the turn (`session/cancel`) and ends the agent.

## Tools

| Tool | What it does |
|---|---|
| `projects_list`, `project_open`, `project_new`, `examples_list`, `example_open` | The projects on this computer and the one the session works in; open one by name or folder, make an empty one, open a copy of a bundled example |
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
| `view_show` | The same, shown in the person's gamma window too (it opens if it is closed); also the pages without a picture: results, circuit, study, film, pdk, history, notes |
| `file_list`, `file_read`, `file_write` | The project's text files, for an agent without file access of its own: list, read, write a whole file or replace one exact text |
| `guide` | gamma's working instructions by topic (the skills) |
| `selection_get` | What the person selected |
| `checkpoint_create`, `checkpoint_list`, `checkpoint_diff` | Design history, layout and result diffs |
| `comment_add` | Review comments anchored to objects and checkpoints |
| `remotes_list` | Remote hosts |
| `circuit_list`, `circuit_view`, `circuit_run`, `circuit_results` | Circuits of quantum light, run by lightsim's quantum engine |
| `engines_list` | Every solver, the `gamma.toml` entry that runs it, and whether its program is installed |
| `study_list`, `study_view`, `study_run`, `study_results`, `study_field` | Studies of structures and MEMS (atomsim), electronic circuits (electronsim), and crystal or film materials (DFT). `study_field` cuts a plane through a field an atomsim run kept (a mode shape, a displacement, a temperature) |
| `study_material` | Fit a finished DFT optical spectrum (DFPT-normalized for gapped, fixed-occupation runs) over `min_nm` to `max_nm` and write the named stack material for lightsim. Returns the source run, reference index, Lorentz poles and RMS fit error. |
| `pdk_list`, `pdk_cells`, `pdk_cell`, `pdk_show`, `pdk_use`, `pdk_install` | gdsfactory PDKs: the open kits and which are installed, a kit's cells and parameters, one cell built and drawn with its ports, the person's PDK view opened on a cell, the project's kit and its layer stack, installing a kit |
| `project_export`, `project_import` | The project as one `.gm` file (files, generated GDS and specs, history, optionally full results), and a `.gm` file unpacked into a new project that opens in the person's gamma with automatic builds off |
| `film_list`, `film_create`, `film_render`, `film_status`, `film_cancel`, `film_view` | Films of the chip by pic4D: write a scene from the layout and the stack (light from a run's field, or drawn along the guides), render it in Blender here or on a remote host, look at its frames |

Every tool's parameters, and every `gamma` command, are listed in
[reference.md](reference.md), generated from the program.

## Skills

`skills/` holds the skills gamma installs for agents: `gamma` (the working
loop and the tools), `gdsfactory-pic` (layouts), `lightsim-fdtd`
(simulations), `lightsim-quantum` (circuits of quantum light), `atomsim`
(structures and MEMS: the study file, the tools, the link to circuits) and
`electronsim` (netlists, analyses, blocks from the other engines), `dft`
(crystal structures, convergence and optical fitting), and `pic4d`
(films: choosing the light, previews, the scene file's keys, render times).

## Referring to objects

Click a port, polygon, monitor or run in any view and press *Ask the agent
about this*: the reference (`port:o2`, `monitor:through/m_o2`, …) and a
description go into your next message. References in the agent's replies are
clickable.

Recorded sessions: [test-runs/2026-11-22-agent-mcp.md](test-runs/2026-11-22-agent-mcp.md),
and harnesses connected from outside the window over both transports:
[test-runs/2026-12-10-mcp-connect.md](test-runs/2026-12-10-mcp-connect.md).
