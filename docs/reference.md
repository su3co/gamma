# Command and tool reference

The `gamma` program's commands and the tools of its MCP server, generated from their definitions in `crates/gamma-cli` (do not edit by hand: run `GAMMA_UPDATE_REFERENCE=1 cargo test -p gamma-cli reference`). How to connect an agent: [agents.md](agents.md).

## Command line

Every command that works on a project takes these options:

| Option | Meaning |
|---|---|
| `-C, --project <PROJECT>` | Project folder (default: the current folder or a parent with gamma.toml) |
| `--json` | Print JSON instead of text |

### `gamma hub`

Run the hub (one per machine and user)

```text
gamma hub [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `--port <PORT>` | Port on 127.0.0.1 (0: any free port) (default: `0`) |
| `--ui <UI>` | Folder of the built interface to serve to browsers |
| `--idle-exit-min <IDLE_EXIT_MIN>` | Exit after this many idle minutes (0: never) (default: `0`) |
| `--print-url` | Print the browser address and keep running even if a hub is already up |
| `--public-host <PUBLIC_HOST>` | Also answer to this host name: your own reverse proxy serves gamma there to other devices, after its own login, and adds the token to every request (repeatable). The hub still listens on 127.0.0.1 only |
| `--token-file <TOKEN_FILE>` | Read the token from this file (created, readable by you only, if missing), so that it stays the same across restarts (for a proxy's configuration) |
| `--service` | Run as a service: wait for another hub to end instead of exiting, and end when gamma is updated and nothing runs, for the service manager to start the new version |

### `gamma mcp`

MCP server for agents on standard input/output

```text
gamma mcp
```

### `gamma worker`

Run one simulation and stream progress as JSON lines (used by the hub, locally or on a remote host)

```text
gamma worker <COMMAND>
```

#### `gamma worker run`

Run a lightsim spec

```text
gamma worker run <SPEC> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<SPEC>` | lightsim JSON spec |
| `--device <DEVICE>` | cpu, cuda:0, cuda:0,1, vulkan:0 or metal:0 (default: `cpu`) |
| `--out <OUT>` | Results file (default: results.json next to the spec) |
| `--slice <SLICE>` | auto, none, or COMPONENT,AXIS,COORDINATE (default: `auto`) |
| `--every <EVERY>` | Seconds between progress messages (default: `1`) |

#### `gamma worker info`

Version and devices of this machine

```text
gamma worker info
```

### `gamma init`

Create a project in a folder (empty, or around a GDS file from any design tool)

```text
gamma init [<DIR>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<DIR>` | Project folder (default: the current folder) |
| `--name <NAME>` | Project name (default: the folder or GDS file name) |
| `--gds <GDS>` | Start from this GDS file (copied into layout/) |
| `--stack <STACK>` | Layer stack (stack.toml); default: generic 220 nm SOI |
| `--ports <PORTS>` | Ports (JSON or CSV: name,x,y,width,orientation,layer,datatype); default: from the GDS metadata if any |

### `gamma export`

Export a run's S-parameters (Touchstone .sNp or Lumerical INTERCONNECT .dat)

```text
gamma export <SIM> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<SIM>` | Simulation name |
| `--run <RUN>` | Run id (default: the latest finished run) |
| `--format <FORMAT>` | touchstone or lumerical (default: `touchstone`) |
| `-o, --out <OUT>` | Also copy the file here |

### `gamma open`

Open a project in the hub and print its id and address

```text
gamma open [<DIR>]
```

| Argument | Meaning |
|---|---|
| `<DIR>` | Project folder (default: the current folder) |

### `gamma examples`

List bundled example projects or open an editable copy

```text
gamma examples <COMMAND>
```

#### `gamma examples open`

Open a fresh copy in the projects folder

```text
gamma examples open <NAME>
```

| Argument | Meaning |
|---|---|
| `<NAME>` |  |

### `gamma info`

Project overview

```text
gamma info
```

### `gamma build`

Regenerate files from their sources (all, layout, sim:<name>)

```text
gamma build [<TARGET>]
```

| Argument | Meaning |
|---|---|
| `<TARGET>` | all, layout or sim:<name> (default: `all`) |

### `gamma setup`

What a simulation describes, the grid and run-time estimates

```text
gamma setup <SIM> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<SIM>` | Simulation name |
| `--preview` | The coarse preview variant |

### `gamma run`

Run a simulation

```text
gamma run <SIM> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<SIM>` | Simulation name |
| `--device <DEVICE>` | cpu, cuda:0, cuda:0,1, vulkan:0 or metal:0 |
| `--host <HOST>` | Remote host name |
| `--preview` | Run the coarse preview variant |
| `--detach` | Return at once instead of following the job |

### `gamma jobs`

List jobs, or follow/cancel one

```text
gamma jobs [<ID>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<ID>` | Job id: follow it (default: list all jobs) |
| `--cancel` | Cancel the job |

### `gamma results`

Results of a run (latest by default)

```text
gamma results <SIM> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<SIM>` | Simulation name |
| `--run <RUN>` | Run id (default: the latest finished run) |
| `--what <WHAT>` | overview, sparams, spectrum, field, time, decay or farfield (default: `overview`) |
| `--monitor <MONITOR>` | Monitor (for spectrum, field, time and farfield) |

### `gamma check`

Design-rule and consistency checks

```text
gamma check
```

### `gamma engines`

Solvers gamma knows, the gamma.toml entry each one runs, and which engines are installed

```text
gamma engines
```

### `gamma study`

List, inspect and run studies of structures, electronic circuits and crystal materials

```text
gamma study [<NAME>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Study name (default: list the studies) |
| `--run` | Run the study and print a summary of its results |
| `--device <DEVICE>` | Device of an atomsim run (cpu, cuda:0, vulkan:0, metal:0, auto); default: the study's own |
| `--results` | Print the summary of the latest run instead of what the study contains |
| `--material <MATERIAL>` | Fit the dielectric response and write this material to the project stack |
| `--min-nm <MIN_NM>` | Shortest wavelength in the material fit (nm) |
| `--max-nm <MAX_NM>` | Longest wavelength in the material fit (nm) |
| `--run-id <RUN_ID>` | Finished DFT run to fit (default is the latest) |
| `--field <FIELD>` | Cut a field of the latest atomsim run (u, modes, temperature, ...): its range on one plane |
| `--cut <KEY=VALUE>` | With --field: key=value among index (a mode, from 0), part (magnitude, x, y, z, re, im), normal (x, y, z), position (node or element along the normal), run |

### `gamma film`

Films of the chip with light travelling through it (pic4D in Blender): list them, make one, render one

```text
gamma film [<NAME>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Film name (default: list the films and their renders) |
| `--new` | Make the film: write its pic4D scene from the layout and stack and add [[film]] to gamma.toml |
| `--field <FIELD>` | With --new: the simulation whose latest run gives the field (else light drawn along the guides) |
| `--render` | Render the film |
| `--preview` | With --render: a quick preview (640x360, 2 s) instead of the final render |
| `--style <STYLE>` | Style: dark, white, black, blueprint or terminal |
| `--camera <CAMERA>` | Camera move: orbit, turntable, topdown, flyalong, push or still |
| `--size <SIZE>` | Frame size, e.g. 1920x1080 |
| `--seconds <SECONDS>` | Length in seconds |
| `--host <HOST>` | With --render: render on this remote host |
| `--detach` | With --render: return at once instead of following the render |

### `gamma pdk`

gdsfactory PDKs: the open kits and which are installed, a kit's cells, one cell, using a kit

```text
gamma pdk [<PDK>] [<CELL>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<PDK>` | PDK module, e.g. cspdk.si220 (default: list the kits) |
| `<CELL>` | A cell of the kit: build it and show its ports and size |
| `--filter <FILTER>` | With a kit: only cells whose name or documentation contains this word |
| `--settings <SETTINGS>` | With a cell: parameter values as JSON, e.g. '{"width_mmi": 8}' |
| `--png <PNG>` | With a cell: write a picture of it to this PNG file |
| `--use` | Use the kit in the project ([layout] pdk) and write its layer stack as stack.toml |
| `--keep-stack` | With --use: keep the project's stack.toml |
| `--install <INSTALL>` | Install one of the open kits' packages (cspdk, ubcpdk, qpdk, ...) into the project's Python |

### `gamma view`

Render a viewer to PNG: gamma view layout -o out.png [key=value ...]

```text
gamma view <VIEW> [<PARAMS>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<VIEW>` | layout, 3d, setup, field, live, spectrum, sparams, decay or time |
| `-o, --out <OUT>` | PNG file to write |
| `<PARAMS>` | View parameters as key=value (sim, run, monitor, quantity, f, axis, coord, preview, job, highlight, window, theme, width, height) |

### `gamma checkpoint`

Create a checkpoint, or list them

```text
gamma checkpoint [<MESSAGE>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<MESSAGE>` | Checkpoint message |
| `--list` | List the checkpoints instead |

### `gamma diff`

Compare two checkpoints (or one with the current state)

```text
gamma diff <A> [<B>]
```

| Argument | Meaning |
|---|---|
| `<A>` | Checkpoint number |
| `<B>` | Second checkpoint (default: the current state) |

### `gamma remote`

Remote simulation hosts

```text
gamma remote <COMMAND>
```

#### `gamma remote add`

Add (or replace) a host

```text
gamma remote add <NAME> <SSH> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Name to refer to the host by |
| `<SSH>` | user@host or an SSH config alias |
| `--launcher <LAUNCHER>` | Command prefix for a job queue; with {host} it runs locally and reaches the host itself |
| `--program <PROGRAM>` | Path of gamma on the host |
| `--renumber-gpus` | The launcher exposes only the GPUs it grants (they are cuda:0.. inside the job) |

#### `gamma remote list`

List the hosts

```text
gamma remote list
```

#### `gamma remote remove`

Remove a host

```text
gamma remote remove <NAME>
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Host name |

#### `gamma remote test`

Check the connection, the installed gamma and its GPUs

```text
gamma remote test <NAME>
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Host name |

#### `gamma remote install`

Copy a gamma build for the host's platform to the host

```text
gamma remote install <NAME> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<NAME>` | Host name |
| `--binary <BINARY>` | gamma program built for the host (e.g. gamma-linux-x86_64-cuda) |

### `gamma agent`

Connect an agent (Claude Code, Codex, omp, OpenCode, ...) to this project

```text
gamma agent <COMMAND>
```

#### `gamma agent setup`

Write the MCP configuration an agent CLI reads in this project (.mcp.json for Claude Code; prints what to add for Codex or another agent)

```text
gamma agent setup [<PROVIDER>]
```

| Argument | Meaning |
|---|---|
| `<PROVIDER>` | claude, codex, or the name of another agent (default: `claude`) |

#### `gamma agent send`

Send a message to the in-app agent session

```text
gamma agent send <TEXT>
```

| Argument | Meaning |
|---|---|
| `<TEXT>` | The message |

### `gamma project`

A project as one file (.gm): export it, import one, look inside one

```text
gamma project <COMMAND>
```

#### `gamma project export`

Write the project into a .gm file (its files, generated GDS and specs, history)

```text
gamma project export [<FILE>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<FILE>` | The file to write (default: <project folder name>.gm in the current folder) |
| `--results` | Include the large result files runs keep out of git (fields, raw outputs) |
| `--no-build` | Leave out gamma's generated files under build/ |
| `--no-history` | Leave out the history (checkpoints) |

#### `gamma project import`

Unpack a .gm file into a new project folder (automatic builds stay off until you turn them on)

```text
gamma project import <FILE> [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<FILE>` | The .gm file |
| `--to <TO>` | The new project folder (default: named after the project, in gamma's projects folder) |
| `--open` | Open it in the hub afterwards |

#### `gamma project inspect`

Show what a .gm file holds without unpacking it

```text
gamma project inspect <FILE>
```

| Argument | Meaning |
|---|---|
| `<FILE>` | The .gm file |

### `gamma connect`

Connect an agent or app on this computer to gamma, for every project: adds gamma's MCP server to Claude Code, the Claude desktop app, Codex, Cursor, VS Code, OpenCode or Gemini CLI, or says what to add to another

```text
gamma connect [<HARNESS>] [OPTIONS]
```

| Argument | Meaning |
|---|---|
| `<HARNESS>` | claude, claude-desktop, codex, cursor, vscode, opencode, gemini, or another name (shows what to add). Without one: which of them are installed and how each connects |
| `--print` | Show the command, or the file it would change, instead of doing it |
| `--remove` | Take gamma out of the harness again |
| `--http` | The address and token of the running hub's MCP endpoint, for apps that connect to an address instead of starting a program |

### `gamma stop`

Stop the hub

```text
gamma stop
```

## MCP tools

gamma serves 62 tools to an agent: `gamma mcp` over standard input and output, and the hub over HTTP at `/mcp` (JSON-RPC, MCP). Each forwards to the hub, so the person sees the agent's actions as it makes them. A session works in one project (`project_open`, `example_open`, `project_new`, or the folder `gamma mcp` starts in); every tool that acts on a project also takes `project`, the name or folder of another one, for that call. Lengths are in µm unless a description says otherwise.

### `projects_list`

The gamma projects on this machine: the ones open now, the ones in gamma's projects folder (name, description, folder), recent ones elsewhere, and the one this session works in. Start here when no project is open.

No parameters.

### `project_open`

Open a project by its name (as projects_list gives it) or its folder and work in it from now on: the other tools then act on it. It comes up in the person's gamma window too unless show is false. Returns its overview (as project_info).

| Parameter | Type | Meaning |
|---|---|---|
| `project` | string, required | project name or folder |
| `show` | boolean | bring it up in the person's window (default true) |

### `project_new`

Create an empty project and work in it from now on: gamma.toml, a layer stack (stack.toml, 220 nm silicon on insulator) and folders for the layout, simulations, circuits and studies. It goes in gamma's projects folder unless `folder` names another place. Read guide topic=gamma for what to write next.

| Parameter | Type | Meaning |
|---|---|---|
| `folder` | string | the new project's folder (default: one named after it in the projects folder) |
| `name` | string, required | project name |
| `show` | boolean | bring it up in the person's window (default true) |

### `guide`

gamma's working instructions for agents, by topic: gamma (the project format and the way of working: read it first), gdsfactory-pic (layout generators and netlists), lightsim-fdtd (simulation scripts), lightsim-quantum (circuits of quantum light), atomsim (structures and MEMS), electronsim (electronic circuits), dft (materials), pic4d (films). Without a topic: the list.

| Parameter | Type | Meaning |
|---|---|---|
| `topic` | string | one of the topics |

### `examples_list`

List bundled examples with their descriptions, picture URLs and installed engines.

No parameters.

### `example_open`

Open a fresh editable copy of a bundled example in the projects folder. Subsequent tools in this session work in the copy.

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | example name from examples_list |

### `project_info`

Overview of the open gamma project: manifest, layout summary (cells, layers, ports, size), simulations, latest runs, circuits, checkpoints and what the person has selected.

No parameters.

### `layout_summary`

Cells, layers (with stack names, materials, z range, polygon counts), ports (position, width, orientation) and bounding box of the layout. Units: um.

No parameters.

### `layout_query`

Polygons of one layer inside a box (um): references, owning cell, bounding boxes, vertex counts, areas.

| Parameter | Type | Meaning |
|---|---|---|
| `layer` | string, required | GDS layer/datatype, e.g. 1/0 |
| `limit` | number | max polygons (default 200) |
| `x0` | number | um |
| `x1` | number | um |
| `y0` | number | um |
| `y1` | number | um |

### `layout_pick`

What is at a point of the layout (um): a port, else the top-most polygon, with a description.

| Parameter | Type | Meaning |
|---|---|---|
| `tol` | number | tolerance um (default 0.05) |
| `x` | number, required | um |
| `y` | number, required | um |

### `layout_measure`

Edge-to-edge distance between two polygons given as references (poly:1/0#3), e.g. a coupling gap.

| Parameter | Type | Meaning |
|---|---|---|
| `a` | string, required | poly:L/D#i |
| `b` | string, required | poly:L/D#i |

### `stack_get`

The layer stack: layers (GDS layer, z range, material, colour, design rules) and materials (index, lightsim model).

No parameters.

### `stack_set`

Replace the layer stack (same structure as stack_get returns). Prefer editing stack.toml for small changes.

| Parameter | Type | Meaning |
|---|---|---|
| `stack` | object, required | the whole stack as stack_get returns it: layers (name, gds, zmin, thickness, material, ...) and materials |

### `place_component`

Place (or replace) a gdsfactory component instance in a YAML netlist (layout/*.pic.yml), then rebuild. Example: component mmi1x2, settings {length_mmi: 5.5}.

| Parameter | Type | Meaning |
|---|---|---|
| `component` | string, required | gdsfactory cell name |
| `mirror` | boolean | mirror |
| `name` | string, required | instance name |
| `netlist` | string | netlist file, default layout/top.pic.yml |
| `rotation` | number | degrees |
| `settings` | object | parameters of the cell, e.g. {"length": 10} |
| `x` | number | um |
| `y` | number | um |

### `route`

Route between two instance ports in a YAML netlist with a gdsfactory router (routes section), then rebuild. Ports as instance,port (e.g. mmi,o2).

| Parameter | Type | Meaning |
|---|---|---|
| `bundle` | string | route bundle name (default r_<from>) |
| `cross_section` | string | e.g. strip |
| `from` | string, required | instance,port |
| `netlist` | string | netlist file, default layout/top.pic.yml |
| `to` | string, required | instance,port |

### `remove_component`

Remove an instance (and its connections) from a YAML netlist, then rebuild.

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | instance name |
| `netlist` | string | netlist file |

### `expose_port`

Make an instance port a port of the top cell in a YAML netlist.

| Parameter | Type | Meaning |
|---|---|---|
| `instance_port` | string, required | instance,port |
| `netlist` | string | netlist file |
| `port` | string, required | top-level port name |

### `build`

Regenerate files from their sources: the GDS and ports from the layout generator, and simulation specs from their generators. target: all, layout or sim:<name>. Returns the scripts' output.

| Parameter | Type | Meaning |
|---|---|---|
| `target` | string | all \| layout \| sim:<name> |

### `sim_list`

Simulations of the project (name, spec file, generator, built or not).

No parameters.

### `sim_setup`

What a simulation describes as lightsim builds it: grid (cells, steps, time step, memory), media, structures, sources, monitors, boundaries, wavelength range, and run-time estimates per device. preview: the coarse variant.

| Parameter | Type | Meaning |
|---|---|---|
| `preview` | boolean | coarse preview variant |
| `sim` | string, required | simulation name |

### `sim_run`

Start a simulation on a device: cpu, cuda:0, cuda:0,1, vulkan:0, metal:0 (this machine; the estimates of sim_setup name the devices it has) or on a remote host (host + device). Returns the job; wait_s waits up to that many seconds for it to finish.

| Parameter | Type | Meaning |
|---|---|---|
| `device` | string | cpu \| cuda:0 \| cuda:0,1 \| vulkan:0 \| metal:0 |
| `host` | string | remote host name |
| `preview` | boolean | run the coarse preview |
| `sim` | string, required | simulation name |
| `wait_s` | number | seconds to wait (0 = return at once) |

### `job_status`

Status, plan, progress (step, energy decay, throughput) and log of a job; without job: all jobs.

| Parameter | Type | Meaning |
|---|---|---|
| `job` | string | job id |

### `job_cancel`

Cancel a queued or running job (a running job keeps the results so far).

| Parameter | Type | Meaning |
|---|---|---|
| `job` | string, required | job id |

### `results`

Results of a run (latest finished run by default): overview (stats, monitors, S-parameters, metrics), or a monitor's spectrum, time series, energy decay or field-map statistics.

| Parameter | Type | Meaning |
|---|---|---|
| `f` | number | frequency index |
| `monitor` | string | monitor name |
| `quantity` | string | for field: \|E\|2, Ey, abs(Ey), phase(Ey) |
| `run` | string | run id |
| `sim` | string, required | simulation |
| `what` | string | overview \| spectrum \| sparams \| time \| decay \| field |

### `check`

Design-rule check (min width and spacing per layer from the stack) and consistency checks (stale or missing generated files, unmapped layers, mesh resolution, absorbing layers, sources and monitors outside the region, spec vs layout).

No parameters.

### `view_render`

Render a viewer to an image to look at it: layout (highlight=refs separated by ;, window=x0,y0,x1,y1), 3d, setup (sim, axis, coord, preview), field (sim, monitor, quantity, f, run), live (job), spectrum, sparams, decay, time.

| Parameter | Type | Meaning |
|---|---|---|
| `axis` | number | 0, 1, 2 |
| `coord` | number | m |
| `f` | number | frequency index |
| `height` | number | px |
| `highlight` | string | references to highlight, separated by ; |
| `job` | string | job id (view live) |
| `monitor` | string | monitor name |
| `preview` | boolean | the coarse preview variant |
| `quantity` | string | field quantity, e.g. \|E\|2, Ey (default \|E\|2) |
| `run` | string | run id (default: the latest) |
| `sim` | string | simulation name |
| `theme` | string | dark \| light |
| `view` | string, required | layout \| 3d \| setup \| field \| live \| spectrum \| sparams \| decay \| time |
| `width` | number | px |
| `window` | string | x0,y0,x1,y1 in um |

### `view_show`

Show a view of the project in the person's gamma window: the window changes to it (to this project too, and a window opens if none is), and you get the same picture back. Views with a picture: layout (highlight, window), 3d, setup (sim), field, spectrum, sparams, decay, time (sim, run, monitor), live (job). Pages of the window without one: results, circuit, study, film (name picks which), pdk, history, notes. Use it whenever the person should look at something; view_render only renders for you.

| Parameter | Type | Meaning |
|---|---|---|
| `axis` | number | 0, 1, 2 |
| `coord` | number | m |
| `f` | number | frequency index |
| `height` | number | px (of the picture) |
| `highlight` | string | references to highlight, separated by ; |
| `job` | string | job id (view live) |
| `monitor` | string | monitor name |
| `name` | string | the circuit, study or film to show |
| `preview` | boolean | the coarse preview variant |
| `quantity` | string | field quantity, e.g. \|E\|2, Ey (default \|E\|2) |
| `run` | string | run id (default: the latest) |
| `sim` | string | simulation name |
| `theme` | string | dark \| light (of the picture) |
| `view` | string, required | layout \| 3d \| setup \| field \| live \| spectrum \| sparams \| decay \| time \| results \| circuit \| study \| film \| pdk \| history \| notes |
| `width` | number | px (of the picture) |
| `window` | string | x0,y0,x1,y1 in um: the part of the layout to show |

### `file_list`

Files of the project with their sizes: gamma.toml, stack.toml, the layout generator and netlists, simulation scripts and specs, circuits, studies, films, notes. Results are left out unless `under` names their folder.

| Parameter | Type | Meaning |
|---|---|---|
| `under` | string | a folder inside the project, e.g. sims or results/splitter |

### `file_read`

Read a text file of the project (a script, a spec, gamma.toml, stack.toml, a netlist, a log), 400 lines at a time. For agents without file access of their own.

| Parameter | Type | Meaning |
|---|---|---|
| `from` | number | first line (default 1) |
| `lines` | number | how many lines (default 400) |
| `path` | string, required | path inside the project |

### `file_write`

Write a text file of the project: the whole file, or with `find` only that exact text (which must be in the file once) replaced by `content`. gamma then rebuilds what depends on the file and the person's views follow; call build to see the scripts' output.

| Parameter | Type | Meaning |
|---|---|---|
| `content` | string, required | the file's text, or the text that replaces `find` |
| `find` | string | exact text to replace, in the file once |
| `path` | string, required | path inside the project |

### `selection_get`

The object the person selected in a viewer (reference and description), if any.

No parameters.

### `checkpoint_create`

Commit the project and tag it as a checkpoint with a message (gamma also checkpoints at the end of every agent turn).

| Parameter | Type | Meaning |
|---|---|---|
| `message` | string | what changed |

### `checkpoint_list`

Checkpoints (number, commit, time, actor, message) and review comments.

No parameters.

### `checkpoint_diff`

Compare checkpoint a with b (or the current state): files changed, layout diff (polygons added/removed per layer, ports moved) and result diff (metrics of the latest runs).

| Parameter | Type | Meaning |
|---|---|---|
| `a` | number, required | checkpoint |
| `b` | number | checkpoint (default: current state) |

### `comment_add`

Add a review comment, optionally anchored to an object reference and a checkpoint.

| Parameter | Type | Meaning |
|---|---|---|
| `checkpoint` | number | checkpoint number it refers to (default: the current state) |
| `object` | string | e.g. port:o1 |
| `text` | string, required | the comment |

### `remotes_list`

Remote simulation hosts known to gamma.

No parameters.

### `export_sparams`

Write a run's S-parameters to a file in the run's folder, in a format other tools read: Touchstone (.sNp, exp(+jwt), as lightsim writes it) or Lumerical INTERCONNECT text (.dat, exp(-iwt)). Returns the path.

| Parameter | Type | Meaning |
|---|---|---|
| `format` | string | file format (default touchstone) (`touchstone`, `lumerical`) |
| `run` | string | run id (default: the latest finished run) |
| `sim` | string, required | simulation name |

### `engines_list`

Every solver gamma knows and the gamma.toml entry that runs it: lightsim FDTD ([[simulation]]), quantum light in circuits ([[circuit]]), atomsim for structures and MEMS, electronsim for electronic circuits and DFT for materials ([[study]]). For each: what it simulates, whether gamma can run it, whether its program is installed here, and its version.

No parameters.

### `study_list`

Studies of the project run by other engines: atomsim (structures and MEMS: a JSON study file), electronsim (electronic circuits: a SPICE netlist) and DFT (a crystal or film in TOML). For each: engine, file, whether the file exists, number of runs; and whether each engine is installed.

No parameters.

### `study_view`

What one study contains, without running it. atomsim: study type and settings, grid, bodies and materials, terminals. electronsim: title, element counts, subcircuits, models, parameters, included files and analyses. DFT: structure, calculations and settings.

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | study name |

### `study_run`

Run a study with its engine (when installed) and wait for it; returns the run id and a summary of the results as tables and plots (atomsim: frequencies, masses, capacitances, bias sweeps; electronsim: operating point, sweeps, frequency responses in dB, transients, noise. DFT: electronic bands, DOS, optics and phonons). Fields of an atomsim run are kept as .npy and VTK files in the run's folder.

| Parameter | Type | Meaning |
|---|---|---|
| `device` | string | device of an atomsim run: cpu, cuda:0, vulkan:0, metal:0 or auto (default: the study's own) |
| `name` | string, required | study name |

### `study_results`

Results of a study's run (the latest by default), summarised as tables and plots, with the files the run left in its folder (results.json, log.txt; for atomsim the fields as .npy and a VTK file).

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | study name |
| `run` | string | run id (default: the latest) |

### `study_material`

Fit a passive Lorentz medium to the mean diagonal dielectric response of a DFT run. Write the named material in the project stack and return the fit error. Existing materials with that name are updated. Wavelengths are in nm.

| Parameter | Type | Meaning |
|---|---|---|
| `material` | string, required | stack material name |
| `max_nm` | number, required | longest fit wavelength in nm |
| `min_nm` | number, required | shortest fit wavelength in nm |
| `name` | string, required | DFT study |
| `run` | string | finished run id, defaults to the latest |

### `study_field`

One plane of a field that an atomsim run kept on its grid (the `fields` of study_results list them: displacement u, mode shapes, temperature, potential, pressure, fill, material). Returns the plane's axes and extent, the range of the values and where the largest magnitude is; with values=true also the values themselves (values[v][u], null outside the structure). `index` picks a mode, `part` one of the field's parts (magnitude, x, y, z, re, im), `normal` the axis the cut is normal to and `position` the node or element along it (default: the middle).

| Parameter | Type | Meaning |
|---|---|---|
| `field` | string, required | field name, as listed in the fields of study_results |
| `index` | integer | which field of the array (a mode), from 0 |
| `name` | string, required | study name |
| `normal` | string | x, y or z (default z) |
| `part` | string | magnitude, x, y, z, re, im or value |
| `position` | integer | node or element along the normal (default: the middle) |
| `run` | string | run id (default: the latest) |
| `values` | boolean | include the values of the plane |

### `film_list`

Films of the project (the chip with light travelling through it, rendered in Blender by pic4D), their renders (frames, video, settings) and renders running now, with whether pic4D, Blender and ffmpeg are installed here, the styles and camera moves, the remote hosts and the simulations a field can come from.

No parameters.

### `film_create`

Make a film: write a pic4D scene file films/<name>.toml from the layout and the layer stack (core, slab, metal and cladding layers, the input port) and add [[film]] to gamma.toml. With `field` the light is the simulated wave (Re E e^-iwt) recorded by a frequency-domain monitor on a plane in that simulation's latest run, filmed as it travels; without it, pulses are drawn along the guides from the input port (an illustration, captioned as such). The scene file can be edited afterwards (pic4D's keys: frame, display, light, camera).

| Parameter | Type | Meaning |
|---|---|---|
| `camera` | string | orbit, turntable, topdown, flyalong, push or still (default orbit) |
| `component` | string | field component, e.g. Ey (default: the strongest electric one) |
| `description` | string | what the film shows |
| `field` | string | simulation whose run gives the field (or sim/run); omit for light drawn along the guides |
| `fps` | number | frames a second (default 30) |
| `monitor` | string | frequency-domain monitor of that run (default: its first plane parallel to the chip) |
| `name` | string, required | film name (letters, digits, - _ .) |
| `overwrite` | boolean | write the scene file of an existing film again |
| `seconds` | number | length of a final render (default 6) |
| `size` | string | frame size of a final render, e.g. 1920x1080 (default 1280x720) |
| `source` | string | port where the light enters, for light drawn along the guides (default o1) |
| `style` | string | dark, white, black, blueprint or terminal (default dark) |

### `film_render`

Render a film with pic4D in Blender, on this machine or a remote host; returns the render (a job). quality=preview (640x360, 2 s, quick: check the framing and the light first) or final (the film's size and length). Frames appear in the Films view as Blender writes them; follow with film_status, look with film_view. EEVEE takes about a second a frame at 1440x1080 on a GPU, much longer without one: state the time before long renders.

| Parameter | Type | Meaning |
|---|---|---|
| `camera` | string | override the camera move |
| `fps` | number | override frames a second |
| `host` | string | remote host (default: this machine) |
| `name` | string, required | film name |
| `quality` | string | preview or final (default final) |
| `samples` | number | render samples (default 48, preview 16) |
| `seconds` | number | override the length |
| `size` | string | override the frame size |
| `style` | string | override the film's style |
| `wait_s` | number | wait up to this many seconds for the render to finish |

### `film_status`

Film renders: status (queued, staging, running, fetching, done, failed, cancelled), frames rendered of how many, the last lines of the render's output and its error. One render with `job`, else all.

| Parameter | Type | Meaning |
|---|---|---|
| `job` | string | render job id (default: all) |

### `film_cancel`

Cancel a film render (it ends Blender too).

| Parameter | Type | Meaning |
|---|---|---|
| `job` | string, required | render job id |

### `film_view`

Look at a frame of a film's render as an image: the middle one by default (poster), or first, latest, or a frame number. The latest render with frames unless `run` names one.

| Parameter | Type | Meaning |
|---|---|---|
| `frame` | string | poster, first, latest or a frame number |
| `name` | string, required | film name |
| `run` | string | render id (default: the latest) |

### `pdk_list`

The open gdsfactory PDKs (process design kits) gamma knows: CORNERSTONE (cspdk.si220, si340, si500, sin200, sin300, ge_on_si), SiEPIC EBeam (ubcpdk), gdsfactory's generic kit (gdsfactory.gpdk), the quantum kit (qpdk) and open CMOS processes (sky130, gf180, ihp), whether each is installed in the project's Python environment, and the one the project uses ([layout] pdk).

No parameters.

### `pdk_cells`

Cells of a PDK: name, what it is (first line of its documentation) and parameters with defaults; with `filter`, only cells whose name or documentation contains the word (mmi, ring, grating, heater...). Also the kit's layers and cross-sections. The first call for a kit loads it (seconds).

| Parameter | Type | Meaning |
|---|---|---|
| `filter` | string | a word in the cell's name or documentation |
| `pdk` | string | PDK module, e.g. cspdk.si220 (default: the project's) |

### `pdk_cell`

Build one cell of a PDK with these settings (else its defaults) and look at it: its ports (name, position, width, direction), size, layers, and a picture of it.

| Parameter | Type | Meaning |
|---|---|---|
| `cell` | string, required | cell name, from pdk_cells |
| `pdk` | string | PDK module (default: the project's) |
| `settings` | object | parameter values, e.g. {"width_mmi": 8} |

### `pdk_show`

Show a PDK, and a cell of it with settings, in the person's PDK view (it opens there): use it to point at what you picked or propose.

| Parameter | Type | Meaning |
|---|---|---|
| `cell` | string | cell to show |
| `pdk` | string | PDK module (default: the project's) |
| `settings` | object | parameter values to show it with |

### `pdk_use`

Use a PDK in the project: sets [layout] pdk in gamma.toml (netlists built with gamma_pic.build_netlist, and place_component, then take its cells) and, unless stack is false, writes its layer stack as stack.toml (replacing the project's; the checkpoint keeps the old one). Tell the person before replacing a stack they made.

| Parameter | Type | Meaning |
|---|---|---|
| `pdk` | string, required | PDK module, e.g. cspdk.si220 |
| `stack` | boolean | write the kit's layer stack as stack.toml (default true) |

### `pdk_install`

Install one of the open PDK packages (cspdk, ubcpdk, qpdk, sky130, gf180, ihp-gdsfactory, or gdsfactory) into the project's Python environment with uv or pip. Ask the person first; it can take minutes.

| Parameter | Type | Meaning |
|---|---|---|
| `package` | string, required | package name |

### `project_export`

Write the project into a .gm file (one file that gamma opens anywhere): its files, the GDS and specs gamma generated, and its history; with results=true also the large result files runs keep out of git. Without path it goes to the person's Downloads folder. Returns the path and size.

| Parameter | Type | Meaning |
|---|---|---|
| `build` | boolean | include generated files under build/ (default true) |
| `history` | boolean | include the checkpoints (default true) |
| `path` | string | file to write (.gm); default: the Downloads folder |
| `results` | boolean | include the large result files (default false) |

### `project_import`

Unpack a .gm file into a new project folder (default: gamma's projects folder) and open it in the person's gamma. Its scripts do not run by themselves: automatic builds stay off until the person turns them on. Returns the new project's folder and id.

| Parameter | Type | Meaning |
|---|---|---|
| `file` | string, required | the .gm file |
| `to` | string | the new project folder (optional) |

### `circuit_list`

Quantum circuits of the project (run by lightsim's quantum engine) and whether the engine is installed.

No parameters.

### `circuit_view`

One quantum circuit: its components, connections, external ports, inputs and outputs, frequencies and tasks.

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | circuit name |

### `circuit_run`

Run a quantum circuit with lightsim's quantum engine (when installed) and wait for it; returns the run id and a summary of the results (plots, bar charts, tables).

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | circuit name |

### `circuit_results`

Results of a quantum circuit's latest run, summarised as plots, bar charts and tables (HOM dips, output distributions, |T|^2, click statistics).

| Parameter | Type | Meaning |
|---|---|---|
| `name` | string, required | circuit name |
