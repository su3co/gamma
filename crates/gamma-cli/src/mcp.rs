//! gamma's tools for agents, as a Model Context Protocol server: `gamma mcp`
//! serves them on standard input and output (JSON-RPC 2.0, one message per
//! line) and the hub serves the same ones over HTTP at `/mcp` (see
//! `mcp_http`). Every tool forwards to the hub, so the person sees the agent's
//! actions live.

use crate::client::{Client, enc, enc_segment};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// The protocol revision this server answers with by default, and the ones it accepts.
const PROTOCOL: &str = "2025-06-18";
const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What a client is told when it connects: how to work with gamma.
const INSTRUCTIONS: &str = "gamma designs, simulates and tests photonic chips, and the person sees in their gamma window what you do. Start with projects_list, then project_open (a project by name or folder), example_open (a bundled example) or project_new; the other tools then act on that project, or on the one their `project` parameter names. Look: project_info, layout_summary, check, and view_render for a picture of any view (layout, 3d, setup, field, sparams, spectrum...). Show the person: view_show puts a view in their window (it opens one if none is) and gives you the same picture; pdk_show does it for a PDK cell. Change the design on the fly: place_component and route for netlists, or edit the project's text files (the layout generator, simulation scripts, gamma.toml, stack.toml) with file_read and file_write or your own file tools in the project folder; gamma rebuilds and the person's views follow. Simulate: sim_list, sim_setup (cost and run-time estimates: state them before long runs), sim_run (preview: true for a quick check; wait_s to wait), then results and view_show view=field or sparams. Other engines: the study tools (atomsim for structures and MEMS, electronsim for electronics, DFT for materials), the circuit tools (quantum light) and the film tools (the chip in 3-D with light travelling through it); engines_list says which are installed. guide gives the working instructions of each: read `gamma` first, and the engine's before writing its files. Lengths are in um. checkpoint_create saves a point to come back to.";

/// Tools that only read: a client may run them without asking the person.
const READ_ONLY: &[&str] = &[
    "projects_list",
    "guide",
    "examples_list",
    "project_info",
    "layout_summary",
    "layout_query",
    "layout_pick",
    "layout_measure",
    "stack_get",
    "sim_list",
    "sim_setup",
    "job_status",
    "results",
    "check",
    "view_render",
    "selection_get",
    "checkpoint_list",
    "checkpoint_diff",
    "remotes_list",
    "engines_list",
    "study_list",
    "study_view",
    "study_results",
    "study_field",
    "film_list",
    "film_status",
    "film_view",
    "pdk_list",
    "pdk_cells",
    "pdk_cell",
    "circuit_list",
    "circuit_view",
    "circuit_results",
    "file_list",
    "file_read",
];

/// Tools that act on no project (the others take an optional `project`).
const NO_PROJECT: &[&str] = &[
    "projects_list",
    "project_open",
    "project_new",
    "guide",
    "examples_list",
    "example_open",
    "project_import",
    "remotes_list",
    "job_status",
    "job_cancel",
];

/// The views view_render (and view_show) answer with a picture.
const PICTURES: &[&str] = &[
    "layout", "3d", "setup", "field", "live", "spectrum", "sparams", "decay", "time",
];

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: Value,
}

/// Name, description and input schema of every tool (for the reference page).
#[cfg(test)]
pub(crate) fn tool_list() -> Vec<(&'static str, &'static str, Value)> {
    tools()
        .into_iter()
        .map(|t| (t.name, t.description, t.schema))
        .collect()
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

fn tools() -> Vec<Tool> {
    let s = |d: &str| json!({"type": "string", "description": d});
    let n = |d: &str| json!({"type": "number", "description": d});
    let b = |d: &str| json!({"type": "boolean", "description": d});
    vec![
        Tool {
            name: "projects_list",
            description: "The gamma projects on this machine: the ones open now, the ones in gamma's projects folder (name, description, folder), recent ones elsewhere, and the one this session works in. Start here when no project is open.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "project_open",
            description: "Open a project by its name (as projects_list gives it) or its folder and work in it from now on: the other tools then act on it. It comes up in the person's gamma window too unless show is false. Returns its overview (as project_info).",
            schema: obj(
                json!({"project": s("project name or folder"), "show": b("bring it up in the person's window (default true)")}),
                &["project"],
            ),
        },
        Tool {
            name: "project_new",
            description: "Create an empty project and work in it from now on: gamma.toml, a layer stack (stack.toml, 220 nm silicon on insulator) and folders for the layout, simulations, circuits and studies. It goes in gamma's projects folder unless `folder` names another place. Read guide topic=gamma for what to write next.",
            schema: obj(
                json!({"name": s("project name"), "folder": s("the new project's folder (default: one named after it in the projects folder)"), "show": b("bring it up in the person's window (default true)")}),
                &["name"],
            ),
        },
        Tool {
            name: "guide",
            description: "gamma's working instructions for agents, by topic: gamma (the project format and the way of working: read it first), gdsfactory-pic (layout generators and netlists), lightsim-fdtd (simulation scripts), lightsim-quantum (circuits of quantum light), atomsim (structures and MEMS), electronsim (electronic circuits), dft (materials), pic4d (films). Without a topic: the list.",
            schema: obj(json!({"topic": s("one of the topics")}), &[]),
        },
        Tool {
            name: "examples_list",
            description: "List bundled examples with their descriptions, picture URLs and installed engines.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "example_open",
            description: "Open a fresh editable copy of a bundled example in the projects folder. Subsequent tools in this session work in the copy.",
            schema: obj(
                json!({"name": s("example name from examples_list")}),
                &["name"],
            ),
        },
        Tool {
            name: "project_info",
            description: "Overview of the open gamma project: manifest, layout summary (cells, layers, ports, size), simulations, latest runs, circuits, checkpoints and what the person has selected.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "layout_summary",
            description: "Cells, layers (with stack names, materials, z range, polygon counts), ports (position, width, orientation) and bounding box of the layout. Units: um.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "layout_query",
            description: "Polygons of one layer inside a box (um): references, owning cell, bounding boxes, vertex counts, areas.",
            schema: obj(
                json!({"layer": s("GDS layer/datatype, e.g. 1/0"), "x0": n("um"), "y0": n("um"), "x1": n("um"), "y1": n("um"), "limit": n("max polygons (default 200)")}),
                &["layer"],
            ),
        },
        Tool {
            name: "layout_pick",
            description: "What is at a point of the layout (um): a port, else the top-most polygon, with a description.",
            schema: obj(
                json!({"x": n("um"), "y": n("um"), "tol": n("tolerance um (default 0.05)")}),
                &["x", "y"],
            ),
        },
        Tool {
            name: "layout_measure",
            description: "Edge-to-edge distance between two polygons given as references (poly:1/0#3), e.g. a coupling gap.",
            schema: obj(
                json!({"a": s("poly:L/D#i"), "b": s("poly:L/D#i")}),
                &["a", "b"],
            ),
        },
        Tool {
            name: "stack_get",
            description: "The layer stack: layers (GDS layer, z range, material, colour, design rules) and materials (index, lightsim model).",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "stack_set",
            description: "Replace the layer stack (same structure as stack_get returns). Prefer editing stack.toml for small changes.",
            schema: obj(
                json!({"stack": json!({"type": "object", "description": "the whole stack as stack_get returns it: layers (name, gds, zmin, thickness, material, ...) and materials"})}),
                &["stack"],
            ),
        },
        Tool {
            name: "place_component",
            description: "Place (or replace) a gdsfactory component instance in a YAML netlist (layout/*.pic.yml), then rebuild. Example: component mmi1x2, settings {length_mmi: 5.5}.",
            schema: obj(
                json!({"netlist": s("netlist file, default layout/top.pic.yml"), "name": s("instance name"), "component": s("gdsfactory cell name"), "settings": json!({"type": "object", "description": "parameters of the cell, e.g. {\"length\": 10}"}), "x": n("um"), "y": n("um"), "rotation": n("degrees"), "mirror": b("mirror")}),
                &["name", "component"],
            ),
        },
        Tool {
            name: "route",
            description: "Route between two instance ports in a YAML netlist with a gdsfactory router (routes section), then rebuild. Ports as instance,port (e.g. mmi,o2).",
            schema: obj(
                json!({"netlist": s("netlist file, default layout/top.pic.yml"), "from": s("instance,port"), "to": s("instance,port"), "bundle": s("route bundle name (default r_<from>)"), "cross_section": s("e.g. strip")}),
                &["from", "to"],
            ),
        },
        Tool {
            name: "remove_component",
            description: "Remove an instance (and its connections) from a YAML netlist, then rebuild.",
            schema: obj(
                json!({"netlist": s("netlist file"), "name": s("instance name")}),
                &["name"],
            ),
        },
        Tool {
            name: "expose_port",
            description: "Make an instance port a port of the top cell in a YAML netlist.",
            schema: obj(
                json!({"netlist": s("netlist file"), "port": s("top-level port name"), "instance_port": s("instance,port")}),
                &["port", "instance_port"],
            ),
        },
        Tool {
            name: "build",
            description: "Regenerate files from their sources: the GDS and ports from the layout generator, and simulation specs from their generators. target: all, layout or sim:<name>. Returns the scripts' output.",
            schema: obj(json!({"target": s("all | layout | sim:<name>")}), &[]),
        },
        Tool {
            name: "sim_list",
            description: "Simulations of the project (name, spec file, generator, built or not).",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "sim_setup",
            description: "What a simulation describes as lightsim builds it: grid (cells, steps, time step, memory), media, structures, sources, monitors, boundaries, wavelength range, and run-time estimates per device. preview: the coarse variant.",
            schema: obj(
                json!({"sim": s("simulation name"), "preview": b("coarse preview variant")}),
                &["sim"],
            ),
        },
        Tool {
            name: "sim_run",
            description: "Start a simulation on a device: cpu, cuda:0, cuda:0,1, vulkan:0, metal:0 (this machine; the estimates of sim_setup name the devices it has) or on a remote host (host + device). Returns the job; wait_s waits up to that many seconds for it to finish.",
            schema: obj(
                json!({"sim": s("simulation name"), "device": s("cpu | cuda:0 | cuda:0,1 | vulkan:0 | metal:0"), "host": s("remote host name"), "preview": b("run the coarse preview"), "wait_s": n("seconds to wait (0 = return at once)")}),
                &["sim"],
            ),
        },
        Tool {
            name: "job_status",
            description: "Status, plan, progress (step, energy decay, throughput) and log of a job; without job: all jobs.",
            schema: obj(json!({"job": s("job id")}), &[]),
        },
        Tool {
            name: "job_cancel",
            description: "Cancel a queued or running job (a running job keeps the results so far).",
            schema: obj(json!({"job": s("job id")}), &["job"]),
        },
        Tool {
            name: "results",
            description: "Results of a run (latest finished run by default): overview (stats, monitors, S-parameters, metrics), or a monitor's spectrum, time series, energy decay or field-map statistics.",
            schema: obj(
                json!({"sim": s("simulation"), "run": s("run id"), "what": s("overview | spectrum | sparams | time | decay | field"), "monitor": s("monitor name"), "quantity": s("for field: |E|2, Ey, abs(Ey), phase(Ey)"), "f": n("frequency index")}),
                &["sim"],
            ),
        },
        Tool {
            name: "check",
            description: "Design-rule check (min width and spacing per layer from the stack) and consistency checks (stale or missing generated files, unmapped layers, mesh resolution, absorbing layers, sources and monitors outside the region, spec vs layout).",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "view_render",
            description: "Render a viewer to an image to look at it: layout (highlight=refs separated by ;, window=x0,y0,x1,y1), 3d, setup (sim, axis, coord, preview), field (sim, monitor, quantity, f, run), live (job), spectrum, sparams, decay, time.",
            schema: obj(
                json!({"view": s("layout | 3d | setup | field | live | spectrum | sparams | decay | time"), "sim": s("simulation name"), "run": s("run id (default: the latest)"), "monitor": s("monitor name"), "quantity": s("field quantity, e.g. |E|2, Ey (default |E|2)"), "f": n("frequency index"), "axis": n("0, 1, 2"), "coord": n("m"), "preview": b("the coarse preview variant"), "job": s("job id (view live)"), "highlight": s("references to highlight, separated by ;"), "window": s("x0,y0,x1,y1 in um"), "theme": s("dark | light"), "width": n("px"), "height": n("px")}),
                &["view"],
            ),
        },
        Tool {
            name: "view_show",
            description: "Show a view of the project in the person's gamma window: the window changes to it (to this project too, and a window opens if none is), and you get the same picture back. Views with a picture: layout (highlight, window), 3d, setup (sim), field, spectrum, sparams, decay, time (sim, run, monitor), live (job). Pages of the window without one: results, circuit, study, film (name picks which), pdk, history, notes. Use it whenever the person should look at something; view_render only renders for you.",
            schema: obj(
                json!({"view": s("layout | 3d | setup | field | live | spectrum | sparams | decay | time | results | circuit | study | film | pdk | history | notes"), "sim": s("simulation name"), "run": s("run id (default: the latest)"), "monitor": s("monitor name"), "quantity": s("field quantity, e.g. |E|2, Ey (default |E|2)"), "f": n("frequency index"), "axis": n("0, 1, 2"), "coord": n("m"), "preview": b("the coarse preview variant"), "job": s("job id (view live)"), "name": s("the circuit, study or film to show"), "highlight": s("references to highlight, separated by ;"), "window": s("x0,y0,x1,y1 in um: the part of the layout to show"), "theme": s("dark | light (of the picture)"), "width": n("px (of the picture)"), "height": n("px (of the picture)")}),
                &["view"],
            ),
        },
        Tool {
            name: "file_list",
            description: "Files of the project with their sizes: gamma.toml, stack.toml, the layout generator and netlists, simulation scripts and specs, circuits, studies, films, notes. Results are left out unless `under` names their folder.",
            schema: obj(
                json!({"under": s("a folder inside the project, e.g. sims or results/splitter")}),
                &[],
            ),
        },
        Tool {
            name: "file_read",
            description: "Read a text file of the project (a script, a spec, gamma.toml, stack.toml, a netlist, a log), 400 lines at a time. For agents without file access of their own.",
            schema: obj(
                json!({"path": s("path inside the project"), "from": n("first line (default 1)"), "lines": n("how many lines (default 400)")}),
                &["path"],
            ),
        },
        Tool {
            name: "file_write",
            description: "Write a text file of the project: the whole file, or with `find` only that exact text (which must be in the file once) replaced by `content`. gamma then rebuilds what depends on the file and the person's views follow; call build to see the scripts' output.",
            schema: obj(
                json!({"path": s("path inside the project"), "content": s("the file's text, or the text that replaces `find`"), "find": s("exact text to replace, in the file once")}),
                &["path", "content"],
            ),
        },
        Tool {
            name: "selection_get",
            description: "The object the person selected in a viewer (reference and description), if any.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "checkpoint_create",
            description: "Commit the project and tag it as a checkpoint with a message (gamma also checkpoints at the end of every agent turn).",
            schema: obj(json!({"message": s("what changed")}), &[]),
        },
        Tool {
            name: "checkpoint_list",
            description: "Checkpoints (number, commit, time, actor, message) and review comments.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "checkpoint_diff",
            description: "Compare checkpoint a with b (or the current state): files changed, layout diff (polygons added/removed per layer, ports moved) and result diff (metrics of the latest runs).",
            schema: obj(
                json!({"a": n("checkpoint"), "b": n("checkpoint (default: current state)")}),
                &["a"],
            ),
        },
        Tool {
            name: "comment_add",
            description: "Add a review comment, optionally anchored to an object reference and a checkpoint.",
            schema: obj(
                json!({"text": s("the comment"), "object": s("e.g. port:o1"), "checkpoint": n("checkpoint number it refers to (default: the current state)")}),
                &["text"],
            ),
        },
        Tool {
            name: "remotes_list",
            description: "Remote simulation hosts known to gamma.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "export_sparams",
            description: "Write a run's S-parameters to a file in the run's folder, in a format other tools read: Touchstone (.sNp, exp(+jwt), as lightsim writes it) or Lumerical INTERCONNECT text (.dat, exp(-iwt)). Returns the path.",
            schema: obj(
                json!({"sim": s("simulation name"), "run": s("run id (default: the latest finished run)"), "format": json!({"type": "string", "enum": ["touchstone", "lumerical"], "description": "file format (default touchstone)"})}),
                &["sim"],
            ),
        },
        Tool {
            name: "engines_list",
            description: "Every solver gamma knows and the gamma.toml entry that runs it: lightsim FDTD ([[simulation]]), quantum light in circuits ([[circuit]]), atomsim for structures and MEMS, electronsim for electronic circuits and DFT for materials ([[study]]). For each: what it simulates, whether gamma can run it, whether its program is installed here, and its version.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "study_list",
            description: "Studies of the project run by other engines: atomsim (structures and MEMS: a JSON study file), electronsim (electronic circuits: a SPICE netlist) and DFT (a crystal or film in TOML). For each: engine, file, whether the file exists, number of runs; and whether each engine is installed.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "study_view",
            description: "What one study contains, without running it. atomsim: study type and settings, grid, bodies and materials, terminals. electronsim: title, element counts, subcircuits, models, parameters, included files and analyses. DFT: structure, calculations and settings.",
            schema: obj(json!({"name": s("study name")}), &["name"]),
        },
        Tool {
            name: "study_run",
            description: "Run a study with its engine (when installed) and wait for it; returns the run id and a summary of the results as tables and plots (atomsim: frequencies, masses, capacitances, bias sweeps; electronsim: operating point, sweeps, frequency responses in dB, transients, noise. DFT: electronic bands, DOS, optics and phonons). Fields of an atomsim run are kept as .npy and VTK files in the run's folder.",
            schema: obj(
                json!({"name": s("study name"), "device": s("device of an atomsim run: cpu, cuda:0, vulkan:0, metal:0 or auto (default: the study's own)")}),
                &["name"],
            ),
        },
        Tool {
            name: "study_results",
            description: "Results of a study's run (the latest by default), summarised as tables and plots, with the files the run left in its folder (results.json, log.txt; for atomsim the fields as .npy and a VTK file).",
            schema: obj(
                json!({"name": s("study name"), "run": s("run id (default: the latest)")}),
                &["name"],
            ),
        },
        Tool {
            name: "study_material",
            description: "Fit a passive Lorentz medium to the mean diagonal dielectric response of a DFT run. Write the named material in the project stack and return the fit error. Existing materials with that name are updated. Wavelengths are in nm.",
            schema: obj(
                json!({"name":s("DFT study"),"material":s("stack material name"),"min_nm":n("shortest fit wavelength in nm"),"max_nm":n("longest fit wavelength in nm"),"run":s("finished run id, defaults to the latest")}),
                &["name", "material", "min_nm", "max_nm"],
            ),
        },
        Tool {
            name: "study_field",
            description: "One plane of a field that an atomsim run kept on its grid (the `fields` of study_results list them: displacement u, mode shapes, temperature, potential, pressure, fill, material). Returns the plane's axes and extent, the range of the values and where the largest magnitude is; with values=true also the values themselves (values[v][u], null outside the structure). `index` picks a mode, `part` one of the field's parts (magnitude, x, y, z, re, im), `normal` the axis the cut is normal to and `position` the node or element along it (default: the middle).",
            schema: obj(
                json!({"name": s("study name"), "field": s("field name, as listed in the fields of study_results"), "index": json!({"type": "integer", "description": "which field of the array (a mode), from 0"}), "part": s("magnitude, x, y, z, re, im or value"), "normal": s("x, y or z (default z)"), "position": json!({"type": "integer", "description": "node or element along the normal (default: the middle)"}), "run": s("run id (default: the latest)"), "values": json!({"type": "boolean", "description": "include the values of the plane"})}),
                &["name", "field"],
            ),
        },
        Tool {
            name: "film_list",
            description: "Films of the project (the chip with light travelling through it, rendered in Blender by pic4D), their renders (frames, video, settings) and renders running now, with whether pic4D, Blender and ffmpeg are installed here, the styles and camera moves, the remote hosts and the simulations a field can come from.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "film_create",
            description: "Make a film: write a pic4D scene file films/<name>.toml from the layout and the layer stack (core, slab, metal and cladding layers, the input port) and add [[film]] to gamma.toml. With `field` the light is the simulated wave (Re E e^-iwt) recorded by a frequency-domain monitor on a plane in that simulation's latest run, filmed as it travels; without it, pulses are drawn along the guides from the input port (an illustration, captioned as such). The scene file can be edited afterwards (pic4D's keys: frame, display, light, camera).",
            schema: obj(
                json!({"name": s("film name (letters, digits, - _ .)"), "field": s("simulation whose run gives the field (or sim/run); omit for light drawn along the guides"), "monitor": s("frequency-domain monitor of that run (default: its first plane parallel to the chip)"), "component": s("field component, e.g. Ey (default: the strongest electric one)"), "source": s("port where the light enters, for light drawn along the guides (default o1)"), "style": s("dark, white, black, blueprint or terminal (default dark)"), "camera": s("orbit, turntable, topdown, flyalong, push or still (default orbit)"), "size": s("frame size of a final render, e.g. 1920x1080 (default 1280x720)"), "seconds": n("length of a final render (default 6)"), "fps": n("frames a second (default 30)"), "description": s("what the film shows"), "overwrite": b("write the scene file of an existing film again")}),
                &["name"],
            ),
        },
        Tool {
            name: "film_render",
            description: "Render a film with pic4D in Blender, on this machine or a remote host; returns the render (a job). quality=preview (640x360, 2 s, quick: check the framing and the light first) or final (the film's size and length). Frames appear in the Films view as Blender writes them; follow with film_status, look with film_view. EEVEE takes about a second a frame at 1440x1080 on a GPU, much longer without one: state the time before long renders.",
            schema: obj(
                json!({"name": s("film name"), "quality": s("preview or final (default final)"), "style": s("override the film's style"), "camera": s("override the camera move"), "size": s("override the frame size"), "seconds": n("override the length"), "fps": n("override frames a second"), "samples": n("render samples (default 48, preview 16)"), "host": s("remote host (default: this machine)"), "wait_s": n("wait up to this many seconds for the render to finish")}),
                &["name"],
            ),
        },
        Tool {
            name: "film_status",
            description: "Film renders: status (queued, staging, running, fetching, done, failed, cancelled), frames rendered of how many, the last lines of the render's output and its error. One render with `job`, else all.",
            schema: obj(json!({"job": s("render job id (default: all)")}), &[]),
        },
        Tool {
            name: "film_cancel",
            description: "Cancel a film render (it ends Blender too).",
            schema: obj(json!({"job": s("render job id")}), &["job"]),
        },
        Tool {
            name: "film_view",
            description: "Look at a frame of a film's render as an image: the middle one by default (poster), or first, latest, or a frame number. The latest render with frames unless `run` names one.",
            schema: obj(
                json!({"name": s("film name"), "frame": s("poster, first, latest or a frame number"), "run": s("render id (default: the latest)")}),
                &["name"],
            ),
        },
        Tool {
            name: "pdk_list",
            description: "The open gdsfactory PDKs (process design kits) gamma knows: CORNERSTONE (cspdk.si220, si340, si500, sin200, sin300, ge_on_si), SiEPIC EBeam (ubcpdk), gdsfactory's generic kit (gdsfactory.gpdk), the quantum kit (qpdk) and open CMOS processes (sky130, gf180, ihp), whether each is installed in the project's Python environment, and the one the project uses ([layout] pdk).",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "pdk_cells",
            description: "Cells of a PDK: name, what it is (first line of its documentation) and parameters with defaults; with `filter`, only cells whose name or documentation contains the word (mmi, ring, grating, heater...). Also the kit's layers and cross-sections. The first call for a kit loads it (seconds).",
            schema: obj(
                json!({"pdk": s("PDK module, e.g. cspdk.si220 (default: the project's)"), "filter": s("a word in the cell's name or documentation")}),
                &[],
            ),
        },
        Tool {
            name: "pdk_cell",
            description: "Build one cell of a PDK with these settings (else its defaults) and look at it: its ports (name, position, width, direction), size, layers, and a picture of it.",
            schema: obj(
                json!({"pdk": s("PDK module (default: the project's)"), "cell": s("cell name, from pdk_cells"), "settings": json!({"type": "object", "description": "parameter values, e.g. {\"width_mmi\": 8}"})}),
                &["cell"],
            ),
        },
        Tool {
            name: "pdk_show",
            description: "Show a PDK, and a cell of it with settings, in the person's PDK view (it opens there): use it to point at what you picked or propose.",
            schema: obj(
                json!({"pdk": s("PDK module (default: the project's)"), "cell": s("cell to show"), "settings": json!({"type": "object", "description": "parameter values to show it with"})}),
                &[],
            ),
        },
        Tool {
            name: "pdk_use",
            description: "Use a PDK in the project: sets [layout] pdk in gamma.toml (netlists built with gamma_pic.build_netlist, and place_component, then take its cells) and, unless stack is false, writes its layer stack as stack.toml (replacing the project's; the checkpoint keeps the old one). Tell the person before replacing a stack they made.",
            schema: obj(
                json!({"pdk": s("PDK module, e.g. cspdk.si220"), "stack": b("write the kit's layer stack as stack.toml (default true)")}),
                &["pdk"],
            ),
        },
        Tool {
            name: "pdk_install",
            description: "Install one of the open PDK packages (cspdk, ubcpdk, qpdk, sky130, gf180, ihp-gdsfactory, or gdsfactory) into the project's Python environment with uv or pip. Ask the person first; it can take minutes.",
            schema: obj(json!({"package": s("package name")}), &["package"]),
        },
        Tool {
            name: "project_export",
            description: "Write the project into a .gm file (one file that gamma opens anywhere): its files, the GDS and specs gamma generated, and its history; with results=true also the large result files runs keep out of git. Without path it goes to the person's Downloads folder. Returns the path and size.",
            schema: obj(
                json!({"path": s("file to write (.gm); default: the Downloads folder"), "results": b("include the large result files (default false)"), "build": b("include generated files under build/ (default true)"), "history": b("include the checkpoints (default true)")}),
                &[],
            ),
        },
        Tool {
            name: "project_import",
            description: "Unpack a .gm file into a new project folder (default: gamma's projects folder) and open it in the person's gamma. Its scripts do not run by themselves: automatic builds stay off until the person turns them on. Returns the new project's folder and id.",
            schema: obj(
                json!({"file": s("the .gm file"), "to": s("the new project folder (optional)")}),
                &["file"],
            ),
        },
        Tool {
            name: "circuit_list",
            description: "Quantum circuits of the project (run by lightsim's quantum engine) and whether the engine is installed.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "circuit_view",
            description: "One quantum circuit: its components, connections, external ports, inputs and outputs, frequencies and tasks.",
            schema: obj(json!({"name": s("circuit name")}), &["name"]),
        },
        Tool {
            name: "circuit_run",
            description: "Run a quantum circuit with lightsim's quantum engine (when installed) and wait for it; returns the run id and a summary of the results (plots, bar charts, tables).",
            schema: obj(json!({"name": s("circuit name")}), &["name"]),
        },
        Tool {
            name: "circuit_results",
            description: "Results of a quantum circuit's latest run, summarised as plots, bar charts and tables (HOM dips, output distributions, |T|^2, click statistics).",
            schema: obj(json!({"name": s("circuit name")}), &["name"]),
        },
    ]
}

/// The tools as `tools/list` gives them: every tool of a project also takes
/// `project`, and tools that only read say so.
fn listed() -> Vec<Value> {
    tools()
        .into_iter()
        .map(|t| {
            let mut schema = t.schema;
            if !NO_PROJECT.contains(&t.name) {
                schema["properties"]["project"] = json!({"type": "string", "description": "another project than the one this session works in: its name or folder"});
            }
            json!({"name": t.name, "description": t.description, "inputSchema": schema,
                "annotations": {"readOnlyHint": READ_ONLY.contains(&t.name)}})
        })
        .collect()
}

#[cfg(test)]
mod tool_list_tests {
    /// Every tool the server answers is listed in tools/list, and the other way round.
    #[test]
    fn every_handled_tool_is_listed() {
        let src = include_str!("mcp.rs");
        let body = &src[src.find("\n    fn call(&mut self").unwrap()
            ..src.find("other => bail!(\"unknown tool").unwrap()];
        let mut handled: Vec<&str> = body
            .lines()
            .filter_map(|l| {
                let t = l.trim_start();
                let rest = t.strip_prefix('"')?;
                let end = rest.find('"')?;
                rest[end + 1..]
                    .trim_start()
                    .starts_with("=>")
                    .then(|| &rest[..end])
            })
            .collect();
        handled.sort();
        let mut listed: Vec<&str> = super::tools().iter().map(|t| t.name).collect();
        listed.sort();
        assert_eq!(handled, listed);
    }
}

fn text(v: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": v.into()}]})
}

fn jtext(v: &Value) -> Value {
    text(serde_json::to_string_pretty(v).unwrap_or_default())
}

fn image(png: Vec<u8>) -> Value {
    use base64::Engine;
    json!({"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(png), "mimeType": "image/png"})
}

/// What a request to show something did, in words for the agent.
fn window_note(shown: &Value) -> String {
    match shown["window"].as_str() {
        Some("open") => "The person's gamma window shows it now.".into(),
        Some("started") => format!(
            "gamma opened {} to show it to the person.",
            shown["with"].as_str().unwrap_or("a window")
        ),
        _ => {
            let mut t = format!(
                "No gamma window shows it: {}.",
                shown["reason"].as_str().unwrap_or("none is open")
            );
            if let Some(u) = shown["url"].as_str() {
                t += &format!(" The person can open {u}");
            } else if let Some(h) = shown["hint"].as_str() {
                t += &format!(" For the person: {h}.");
            }
            t
        }
    }
}

/// The text of a skill without the heading lines its file starts with.
fn instructions_of(skill: &str) -> &str {
    skill
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map(|(_, body)| body.trim_start())
        .unwrap_or(skill)
}

/// A project as the hub describes it: its id and folder.
fn id_and_root(v: &Value) -> Result<(String, PathBuf)> {
    Ok((
        v["id"].as_str().context("missing project id")?.to_string(),
        PathBuf::from(v["root"].as_str().context("missing project root")?),
    ))
}

/// One connection of an agent: the hub it talks to and the project it works in.
pub struct Server {
    client: Client,
    project: Option<(String, PathBuf)>,
    /// Name the agent in the event log after the client that connects.
    name_after_client: bool,
}

impl Server {
    pub fn new(client: Client, project: Option<(String, PathBuf)>) -> Server {
        Server {
            client,
            project,
            name_after_client: std::env::var_os("GAMMA_AGENT_SESSION").is_none(),
        }
    }

    /// Answer one JSON-RPC message: the reply, or nothing for a notification
    /// (and for a reply of the client's, which this server never asks for).
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned()?;
        let method = msg.get("method").and_then(Value::as_str)?;
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let p = &msg["params"];
                if self.name_after_client
                    && let Some(n) = p["clientInfo"]["name"].as_str()
                {
                    let n: String = n
                        .to_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .take(24)
                        .collect();
                    let n = n.trim_matches('-');
                    if !n.is_empty() {
                        self.client.actor = format!("agent:{n}-{:04x}", rand::random::<u16>());
                    }
                }
                let asked = p["protocolVersion"].as_str().unwrap_or(PROTOCOL);
                Ok(json!({
                    "protocolVersion": if PROTOCOLS.contains(&asked) { asked } else { PROTOCOL },
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "gamma", "title": "gamma", "version": gamma_core::VERSION},
                    "instructions": INSTRUCTIONS
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": listed()})),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
                Ok(match self.call_again_if_the_hub_ended(name, &args) {
                    Ok(v) => v,
                    Err(e) => {
                        json!({"content": [{"type": "text", "text": format!("error: {e:#}")}], "isError": true})
                    }
                })
            }
            "resources/list" => Ok(json!({"resources": []})),
            "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
            "prompts/list" => Ok(json!({"prompts": []})),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, m)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}})
            }
        })
    }

    /// A hub the desktop app started ends when it has been idle; `gamma mcp`
    /// then starts one, opens its project there and makes the call again.
    fn call_again_if_the_hub_ended(&mut self, name: &str, args: &Value) -> Result<Value> {
        match self.call(name, args) {
            Err(e) if self.client.reconnect().unwrap_or(false) => {
                if let Some((_, root)) = self.project.clone() {
                    self.project = Some((self.client.open(&root)?, root));
                }
                let _ = e;
                self.call(name, args)
            }
            r => r,
        }
    }

    /// The project `what` names: an open one, a folder, or a project of the
    /// projects folder or a recent one by its name. It is opened in the hub.
    fn resolve(&self, what: &str) -> Result<(String, PathBuf)> {
        let hub = self.client.get("/api/hub")?;
        let open = hub["projects"].as_array().cloned().unwrap_or_default();
        if let Some(p) = open.iter().find(|p| p["id"] == what || p["root"] == what) {
            return id_and_root(p);
        }
        if Path::new(what).is_absolute() {
            return id_and_root(&self.client.post("/api/open", json!({"path": what}))?);
        }
        // by name: (name, folder) of every project the hub knows
        let mut known: Vec<(String, String)> = vec![];
        let mut add = |name: &Value, folder: &Value| {
            if let Some(f) = folder.as_str()
                && !known.iter().any(|(_, k)| k == f)
            {
                known.push((name.as_str().unwrap_or("").to_string(), f.to_string()));
            }
        };
        for p in &open {
            add(&p["name"], &p["root"]);
        }
        for p in hub["folder"]["projects"].as_array().into_iter().flatten() {
            add(&p["name"], &p["path"]);
        }
        for r in hub["recent"].as_array().into_iter().flatten() {
            add(&Value::Null, r);
        }
        let want = what.to_lowercase();
        let folder_name = |f: &str| {
            Path::new(f)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        let mut found: Vec<&(String, String)> = known
            .iter()
            .filter(|(n, f)| n.to_lowercase() == want || folder_name(f) == want)
            .collect();
        if found.is_empty() {
            found = known
                .iter()
                .filter(|(n, f)| n.to_lowercase().contains(&want) || folder_name(f).contains(&want))
                .collect();
        }
        match found.as_slice() {
            [one] => id_and_root(&self.client.post("/api/open", json!({"path": one.1}))?),
            [] => bail!(
                "no project is named {what}: projects_list gives the ones there are, and a folder opens by its full path"
            ),
            many => bail!(
                "{what} fits several projects, name one by its folder: {}",
                many.iter()
                    .map(|(_, f)| f.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Work in `v` (a project as the hub describes it) from now on; with
    /// `show`, bring it up in the person's window. Returns what that did.
    fn work_in(&mut self, v: &Value, show: bool) -> Result<String> {
        let (id, root) = id_and_root(v)?;
        let note = if show {
            window_note(&self.client.post(&format!("/api/p/{id}/show"), json!({}))?)
        } else {
            String::new()
        };
        self.project = Some((id, root));
        Ok(note)
    }

    /// What a tool that opens a project answers: what the window did, and the
    /// project's overview (as project_info gives it).
    fn overview(&mut self, note: &str) -> Result<Value> {
        let info = self.call("project_info", &json!({}))?;
        let info = info["content"][0]["text"].as_str().unwrap_or("");
        Ok(text(format!("{note}\n\n{info}").trim().to_string()))
    }

    fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let show = args["show"].as_bool().unwrap_or(true);
        match name {
            "projects_list" => {
                let hub = self.client.get("/api/hub")?;
                let row = |p: &Value, folder: &str| json!({"name": p["name"], "description": p["description"], "folder": p[folder]});
                let inside: Vec<Value> = hub["folder"]["projects"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| row(p, "path"))
                    .collect();
                let elsewhere: Vec<&Value> = hub["recent"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| !inside.iter().any(|p| p["folder"] == **r))
                    .collect();
                return Ok(jtext(&json!({
                    "working_in": self.project.as_ref().map(|(_, root)| root),
                    "open": hub["projects"].as_array().into_iter().flatten().map(|p| row(p, "root")).collect::<Vec<_>>(),
                    "projects_folder": hub["folder"]["path"],
                    "in_projects_folder": inside,
                    "recent_elsewhere": elsewhere,
                })));
            }
            "project_open" => {
                let (id, _) = self.resolve(
                    // (agents also call it name or folder)
                    ["project", "name", "folder"]
                        .iter()
                        .find_map(|k| args[*k].as_str())
                        .context("project required: its name or folder")?,
                )?;
                let v = self.client.get(&format!("/api/p/{id}"))?;
                let note = self.work_in(&v, show)?;
                return self.overview(&note);
            }
            "project_new" => {
                let name = args["name"].as_str().context("name required")?;
                let v = self
                    .client
                    .post("/api/init", json!({"name": name, "path": args["folder"]}))?;
                let note = self.work_in(&v, show)?;
                return Ok(text(format!("Created {} in {}. {note}\nIt has gamma.toml, stack.toml and empty layout, sims, circuits and studies folders: guide topic=gamma says what to write next.", v["name"].as_str().unwrap_or(name), v["root"].as_str().unwrap_or("")).replace(". \n", ".\n")));
            }
            "guide" => {
                let skills = gamma_hub::agent::SKILLS;
                return Ok(match args["topic"].as_str() {
                    Some(t) => text(
                        skills
                            .iter()
                            .find(|(n, _)| *n == t)
                            .map(|(_, body)| instructions_of(body))
                            .with_context(|| {
                                format!(
                                    "no guide named {t}: one of {}",
                                    skills
                                        .iter()
                                        .map(|(n, _)| *n)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            })?,
                    ),
                    None => text(
                        skills
                            .iter()
                            .map(|(n, body)| {
                                format!(
                                    "{n}: {}",
                                    body.lines()
                                        .find_map(|l| l.strip_prefix("description:"))
                                        .unwrap_or("")
                                        .trim()
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n\n"),
                    ),
                });
            }
            "examples_list" => return Ok(jtext(&self.client.get("/api/examples")?)),
            "example_open" => {
                let name = args["name"].as_str().context("name required")?;
                let v = self.client.post(
                    &format!("/api/examples/{}/open", enc_segment(name)),
                    json!({}),
                )?;
                let note = self.work_in(&v, show)?;
                return self.overview(&note);
            }
            "project_import" => {
                let v = self.client.post("/api/import", json!({"path": args["file"].as_str().context("file required")?, "to": args["to"]}))?;
                let note = self.work_in(&v, show)?;
                return Ok(text(format!("{note}\n\n{}", serde_json::to_string_pretty(&json!({"root": v["root"], "id": v["id"], "name": v["name"], "imported": v["imported"]}))?).trim().to_string()));
            }
            "remotes_list" => return Ok(jtext(&self.client.get("/api/remotes")?)),
            "job_status" => {
                return Ok(jtext(&match args["job"].as_str() {
                    Some(j) => self.client.get(&format!("/api/jobs/{}", enc(j)))?,
                    None => self.client.get("/api/jobs")?,
                }));
            }
            "job_cancel" => {
                return Ok(jtext(&self.client.post(
                    &format!(
                        "/api/jobs/{}/cancel",
                        enc(args["job"].as_str().context("job required")?)
                    ),
                    json!({}),
                )?));
            }
            "engines_list" if self.project.is_none() && args["project"].is_null() => {
                return Ok(jtext(&self.client.get("/api/engines")?));
            }
            _ => {}
        }
        let named;
        let (project, root) = match args["project"].as_str() {
            Some(p) => {
                named = self.resolve(p)?;
                (&named.0, &named.1)
            }
            None => {
                let (id, root) = self.project.as_ref().context(
                    "no project is open in this session: call projects_list, then project_open (or example_open, project_new)",
                )?;
                (id, root)
            }
        };
        ProjectTools {
            client: &self.client,
            project,
            root,
        }
        .call(name, args)
    }
}

struct ProjectTools<'a> {
    client: &'a Client,
    project: &'a str,
    root: &'a std::path::Path,
}

fn q(args: &Value, keys: &[&str]) -> String {
    let mut parts = vec![];
    for k in keys {
        if let Some(v) = args.get(*k) {
            let s = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => {
                    if *b {
                        "1".into()
                    } else {
                        "0".into()
                    }
                }
                Value::Null => continue,
                other => other.to_string(),
            };
            parts.push(format!("{k}={}", enc(&s)));
        }
    }
    parts.join("&")
}

impl ProjectTools<'_> {
    fn p(&self, rest: &str) -> String {
        format!("/api/p/{}{rest}", self.project)
    }

    fn latest_run(&self, sim: &str) -> Result<String> {
        let runs = self
            .client
            .get(&self.p(&format!("/runs?sim={}", enc(sim))))?;
        runs.as_array()
            .and_then(|a| a.iter().find(|r| r["has_results"] == true))
            .and_then(|r| r["id"].as_str().map(|s| s.to_string()))
            .with_context(|| format!("simulation {sim} has no finished run yet"))
    }

    /// A view as a PNG picture.
    fn picture(&self, view: &str, args: &Value) -> Result<Vec<u8>> {
        self.client.get_bytes(&self.p(&format!(
            "/render?view={}&{}",
            enc(view),
            q(
                args,
                &[
                    "sim",
                    "run",
                    "monitor",
                    "quantity",
                    "f",
                    "axis",
                    "coord",
                    "preview",
                    "job",
                    "highlight",
                    "window",
                    "theme",
                    "width",
                    "height"
                ]
            )
        )))
    }

    fn netlist_edit(
        &self,
        args: &Value,
        f: impl FnOnce(&mut gamma_core::netlist::Netlist) -> Result<String>,
    ) -> Result<Value> {
        let rel = args["netlist"].as_str().unwrap_or("layout/top.pic.yml");
        if rel.contains("..") || rel.starts_with('/') {
            bail!("netlist path must be inside the project");
        }
        let path = self.root.join(rel);
        let mut n = if path.is_file() {
            gamma_core::netlist::Netlist::load(&path)?
        } else {
            gamma_core::netlist::Netlist::new("top")
        };
        let msg = f(&mut n)?;
        n.save(&path)?;
        let b = self
            .client
            .post(&self.p("/build"), json!({"target": "layout"}));
        Ok(match b {
            Ok(_) => text(format!("{msg}; layout rebuilt from {rel}")),
            Err(e) => text(format!("{msg}; saved {rel}, but the build failed: {e:#}")),
        })
    }

    fn call(&self, name: &str, args: &Value) -> Result<Value> {
        let c = self.client;
        Ok(match name {
            "project_info" => {
                let info = c.get(&self.p(""))?;
                let layout = c.get(&self.p("/layout"))?;
                let sims = c.get(&self.p("/sims"))?;
                let runs = c.get(&self.p("/runs"))?;
                let sel = c.get(&self.p("/selection"))?;
                let l = &layout["layout"];
                let short = if l.is_null() {
                    json!(null)
                } else {
                    json!({"top": l["top"], "bbox": l["bbox"], "polygons": l["polygons"], "layers": l["layers"].as_array().map(|a| a.iter().map(|x| json!({"layer": x["reference"], "name": x["name"], "polygons": x["polygons"]})).collect::<Vec<_>>()), "ports": l["ports"]})
                };
                let recent: Vec<Value> = runs.as_array().map(|a| a.iter().take(8).map(|r| json!({"sim": r["sim"], "id": r["id"], "status": r["run"]["status"], "device": r["run"]["device"], "host": r["run"]["host"]})).collect()).unwrap_or_default();
                jtext(&json!({"project": {"name": info["name"], "root": info["root"], "checkpoints": info["checkpoints"], "layout_error": info["layout_error"]}, "layout": short, "simulations": sims, "recent_runs": recent, "selection": sel, "manifest": info["manifest"]}))
            }
            "layout_summary" => jtext(&c.get(&self.p("/layout"))?["layout"]),
            "layout_query" => jtext(&c.get(&self.p(&format!("/layout/query?{}", q(args, &["layer", "x0", "y0", "x1", "y1", "limit"]))))?),
            "layout_pick" => jtext(&c.get(&self.p(&format!("/layout/pick?{}", q(args, &["x", "y", "tol"]))))?),
            "layout_measure" => jtext(&c.get(&self.p(&format!("/layout/gap?{}", q(args, &["a", "b"]))))?),
            "stack_get" => jtext(&c.get(&self.p("/stack"))?),
            "stack_set" => jtext(&c.put(&self.p("/stack"), args["stack"].clone())?),
            "place_component" => self.netlist_edit(args, |n| {
                let name = args["name"].as_str().context("name required")?;
                let comp = args["component"].as_str().context("component required")?;
                n.place(name, comp, args.get("settings").cloned(), args["x"].as_f64().unwrap_or(0.0), args["y"].as_f64().unwrap_or(0.0), args["rotation"].as_f64().unwrap_or(0.0), args["mirror"].as_bool().unwrap_or(false))?;
                Ok(format!("placed {name} ({comp})"))
            })?,
            "route" => self.netlist_edit(args, |n| {
                let a = args["from"].as_str().context("from required")?;
                let b = args["to"].as_str().context("to required")?;
                let bundle = args["bundle"].as_str().map(|s| s.to_string()).unwrap_or_else(|| format!("r_{}", a.replace(',', "_")));
                n.route(&bundle, a, b, args["cross_section"].as_str())?;
                Ok(format!("routed {a} -> {b}"))
            })?,
            "remove_component" => self.netlist_edit(args, |n| {
                let name = args["name"].as_str().context("name required")?;
                if !n.remove(name) {
                    bail!("no instance {name}");
                }
                Ok(format!("removed {name}"))
            })?,
            "expose_port" => self.netlist_edit(args, |n| {
                let p = args["port"].as_str().context("port required")?;
                let ip = args["instance_port"].as_str().context("instance_port required")?;
                n.expose(p, ip);
                Ok(format!("exposed {ip} as {p}"))
            })?,
            "build" => jtext(&c.post(&self.p("/build"), json!({"target": args["target"].as_str().unwrap_or("all")}))?),
            "sim_list" => jtext(&c.get(&self.p("/sims"))?),
            "sim_setup" => {
                let sim = args["sim"].as_str().context("sim required")?;
                let mut v = c.get(&self.p(&format!("/sims/{}/setup?{}", enc(sim), q(args, &["preview"]))))?;
                // structures can be many: keep the first ones
                if let Some(o) = v["objects"].as_array_mut() {
                    let n = o.len();
                    let mut kept: Vec<Value> = o.iter().filter(|x| x["kind"] != "structure").cloned().collect();
                    let st: Vec<Value> = o.iter().filter(|x| x["kind"] == "structure").take(20).cloned().collect();
                    kept.extend(st);
                    *o = kept;
                    v["objects_total"] = json!(n);
                }
                jtext(&v)
            }
            "sim_run" => {
                let sim = args["sim"].as_str().context("sim required")?;
                let body = json!({"device": args["device"], "host": args["host"], "preview": args["preview"].as_bool().unwrap_or(false)});
                let job = c.post(&self.p(&format!("/sims/{}/run", enc(sim))), body)?;
                let wait = args["wait_s"].as_f64().unwrap_or(0.0);
                if wait > 0.0 {
                    let id = job["id"].as_str().unwrap_or("").to_string();
                    let j = c.wait_job(&id, Some(std::time::Duration::from_secs_f64(wait)), |_| {})?;
                    jtext(&j)
                } else {
                    jtext(&job)
                }
            }
            "results" => {
                let sim = args["sim"].as_str().context("sim required")?;
                let run = match args["run"].as_str() {
                    Some(r) => r.to_string(),
                    None => self.latest_run(sim)?,
                };
                let what = args["what"].as_str().unwrap_or("overview");
                let mut v = c.get(&self.p(&format!("/runs/{}/{}/{}?{}", enc(sim), enc(&run), what, q(args, &["monitor", "f"]) + &args["quantity"].as_str().map(|s| format!("&q={}", enc(s))).unwrap_or_default())))?;
                if what == "field" {
                    // statistics instead of the samples; view_render shows the map
                    let dims = v["dims"].clone();
                    v["data"] = json!(format!("{} x {} samples (use view_render view=field to see it)", dims[0], dims[1]));
                    v["u"] = json!({"from": v["u"][0], "count": dims[0]});
                    v["v"] = json!({"from": v["v"][0], "count": dims[1]});
                }
                v["run"] = json!(run);
                jtext(&v)
            }
            "export_sparams" => {
                let sim = args["sim"].as_str().context("sim required")?;
                let run = match args["run"].as_str() {
                    Some(r) => r.to_string(),
                    None => self.latest_run(sim)?,
                };
                let v = c.post(&self.p(&format!("/runs/{}/{}/export", enc(sim), enc(&run))), json!({"format": args["format"].as_str().unwrap_or("touchstone")}))?;
                text(format!("wrote {}", v["path"].as_str().unwrap_or("")))
            }
            "check" => jtext(&c.get(&self.p("/check"))?),
            "view_render" => {
                let view = args["view"].as_str().unwrap_or("layout");
                json!({"content": [image(self.picture(view, args)?)]})
            }
            "view_show" => {
                let view = args["view"].as_str().unwrap_or("layout");
                let mut what = args.clone();
                if let Some(o) = what.as_object_mut() {
                    for k in ["project", "theme", "width", "height"] {
                        o.remove(k);
                    }
                }
                let shown = c.post(&self.p("/show"), what)?;
                let mut content = vec![json!({"type": "text", "text": window_note(&shown)})];
                if PICTURES.contains(&view) {
                    // the window shows it either way: a picture that cannot be made is said, not an error
                    match self.picture(view, args) {
                        Ok(png) => content.push(image(png)),
                        Err(e) => content.push(json!({"type": "text", "text": format!("No picture of it for you: {e:#}")})),
                    }
                }
                json!({"content": content})
            }
            "file_list" => {
                let under = args["under"].as_str().map(|u| u.trim_matches('/').to_string()).filter(|u| !u.is_empty());
                let files = c.get(&self.p("/files"))?;
                let rows: Vec<String> = files.as_array().into_iter().flatten()
                    .filter(|f| f["dir"] != true)
                    .filter_map(|f| Some((f["path"].as_str()?.replace('\\', "/"), f["size"].as_u64().unwrap_or(0))))
                    .filter(|(p, _)| match &under {
                        Some(u) => p.strip_prefix(u.as_str()).is_some_and(|rest| rest.starts_with('/')),
                        None => !p.starts_with("results/"),
                    })
                    .map(|(p, size)| format!("{p}  {size}"))
                    .collect();
                text(if rows.is_empty() { "no files".to_string() } else { format!("{}\n(path  bytes)", rows.join("\n")) })
            }
            "file_read" => {
                let path = args["path"].as_str().context("path required")?;
                let all = c.get_text(&self.p(&format!("/file?path={}", enc(path))))?;
                let from = args["from"].as_u64().unwrap_or(1).max(1) as usize;
                let count = args["lines"].as_u64().unwrap_or(400).clamp(1, 5000) as usize;
                let total = all.lines().count();
                let part: Vec<&str> = all.lines().skip(from - 1).take(count).collect();
                let last = from - 1 + part.len();
                text(if from > 1 || last < total {
                    format!("{}\n(lines {from} to {last} of {total} of {path})", part.join("\n"))
                } else {
                    all
                })
            }
            "file_write" => {
                let path = args["path"].as_str().context("path required")?;
                let content = args["content"].as_str().context("content required")?;
                let url = self.p(&format!("/file?path={}", enc(path)));
                let new = match args["find"].as_str().filter(|f| !f.is_empty()) {
                    Some(find) => {
                        let old = c.get_text(&url)?;
                        match old.matches(find).count() {
                            1 => old.replacen(find, content, 1),
                            0 => bail!("the text to replace is not in {path}"),
                            n => bail!("the text to replace is in {path} {n} times: give more of it"),
                        }
                    }
                    None => content.to_string(),
                };
                let bytes = new.len();
                c.put_bytes(&url, new.into_bytes())?;
                text(format!("wrote {path} ({bytes} bytes)"))
            }
            "selection_get" => jtext(&c.get(&self.p("/selection"))?),
            "checkpoint_create" => jtext(&c.post(&self.p("/checkpoints"), json!({"message": args["message"].as_str().unwrap_or("Checkpoint")}))?),
            "checkpoint_list" => jtext(&c.get(&self.p("/checkpoints"))?),
            "checkpoint_diff" => jtext(&c.get(&self.p(&format!("/checkpoints/diff?{}", q(args, &["a", "b"]))))?),
            "comment_add" => jtext(&c.post(&self.p("/comments"), json!({"text": args["text"], "object": args["object"], "checkpoint": args["checkpoint"]}))?),
            "engines_list" => jtext(&c.get(&format!("/api/engines?project={}", self.project))?),
            "study_list" => jtext(&c.get(&self.p("/studies"))?),
            "study_view" => jtext(&c.get(&self.p(&format!("/studies/{}", enc(args["name"].as_str().context("name required")?))))?),
            "study_run" => jtext(&c.post(&self.p(&format!("/studies/{}/run", enc(args["name"].as_str().context("name required")?))), match args["device"].as_str() { Some(d) => json!({"device": d}), None => json!({}) })?),
            "study_results" => jtext(&c.get(&self.p(&format!("/studies/{}/results?{}", enc(args["name"].as_str().context("name required")?), q(args, &["run"]))))?),
            "study_material" => jtext(&c.post(&self.p(&format!("/studies/{}/material", enc(args["name"].as_str().context("name required")?))), args.clone())?),
            "study_field" => {
                let mut v = c.get(&self.p(&format!("/studies/{}/field?{}", enc(args["name"].as_str().context("name required")?), q(args, &["field", "index", "part", "normal", "position", "run"]))))?;
                if args["values"] != true {
                    // the plane as numbers is long: its size and extent instead
                    let (nu, nv) = (v["u"].as_array().map(|a| a.len()).unwrap_or(0), v["v"].as_array().map(|a| a.len()).unwrap_or(0));
                    let ends = |a: &Value| json!([a.as_array().and_then(|x| x.first()).cloned(), a.as_array().and_then(|x| x.last()).cloned()]);
                    let (eu, ev) = (ends(&v["u"]), ends(&v["v"]));
                    if let Some(o) = v.as_object_mut() {
                        o.remove("values");
                        o.insert("u".into(), eu);
                        o.insert("v".into(), ev);
                        o.insert("points".into(), json!([nu, nv]));
                    }
                }
                jtext(&v)
            }
            "film_list" => {
                let mut v = c.get(&self.p("/films"))?;
                // the last three renders of each film are enough to read
                if let Some(fs) = v["films"].as_array_mut() {
                    for f in fs {
                        if let Some(r) = f["runs"].as_array_mut() {
                            let n = r.len();
                            if n > 3 {
                                r.drain(..n - 3);
                            }
                        }
                    }
                }
                jtext(&v)
            }
            "film_create" => {
                let v = c.post(&self.p("/films"), args.clone())?;
                text(format!("wrote {} and added film {} to gamma.toml:\n\n{}", v["scene"].as_str().unwrap_or(""), v["film"].as_str().unwrap_or(""), v["text"].as_str().unwrap_or("")))
            }
            "film_render" => {
                let name = args["name"].as_str().context("name required")?;
                let mut body = args.clone();
                if let Some(o) = body.as_object_mut() {
                    o.remove("name");
                    o.remove("wait_s");
                }
                let job = c.post(&self.p(&format!("/films/{}/render", enc(name))), body)?;
                let wait = args["wait_s"].as_f64().unwrap_or(0.0);
                if wait > 0.0 {
                    let id = job["id"].as_str().unwrap_or("").to_string();
                    jtext(&c.wait_film(&id, Some(std::time::Duration::from_secs_f64(wait)), |_| {})?)
                } else {
                    jtext(&job)
                }
            }
            "film_status" => match args["job"].as_str() {
                Some(j) => jtext(&c.get(&format!("/api/films/jobs/{}", enc(j)))?),
                None => jtext(&c.get(&format!("/api/films/jobs?project={}", self.project))?),
            },
            "film_cancel" => jtext(&c.post(&format!("/api/films/jobs/{}/cancel", enc(args["job"].as_str().context("job required")?)), json!({}))?),
            "film_view" => {
                let name = args["name"].as_str().context("name required")?;
                let mut qs = vec![format!("n={}", enc(&match &args["frame"] { Value::Number(n) => n.to_string(), Value::String(s) => s.clone(), _ => "poster".into() }))];
                if let Some(r) = args["run"].as_str() {
                    qs.push(format!("run={}", enc(r)));
                }
                json!({"content": [image(c.get_bytes(&self.p(&format!("/films/{}/frame?{}", enc(name), qs.join("&"))))?)]})
            }
            "circuit_list" => jtext(&c.get(&self.p("/circuits"))?),
            "pdk_list" => jtext(&c.get(&self.p("/pdks"))?),
            "pdk_cells" => {
                let m = args["pdk"].as_str().unwrap_or("active");
                let info = c.get(&self.p(&format!("/pdks/{}", enc(m))))?;
                let cells: Vec<Value> = gamma_hub::pdk::filter_cells(&info, args["filter"].as_str())
                    .iter()
                    .map(|x| json!({"name": x["name"], "doc": x["doc"], "params": gamma_hub::pdk::params_line(x)}))
                    .collect();
                jtext(&json!({"pdk": info["module"], "name": info["name"], "version": info["version"], "in_use": info["active"], "cells": cells, "of": info["cells"].as_array().map(|a| a.len()), "layers": info["layers"], "cross_sections": info["cross_sections"]}))
            }
            "pdk_cell" => {
                let m = args["pdk"].as_str().unwrap_or("active");
                let cell = args["cell"].as_str().context("cell required")?;
                let settings = match &args["settings"] {
                    Value::Object(o) if !o.is_empty() => format!("&settings={}", enc(&args["settings"].to_string())),
                    _ => String::new(),
                };
                let base = format!("/pdks/{}/cells/{}", enc(m), enc(cell));
                let v = c.get(&self.p(&format!("{base}?x=1{settings}")))?;
                let png = c.get_bytes(&self.p(&format!("{base}/render?width=900&height=560{settings}")))?;
                json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&v)?}, image(png)]})
            }
            "pdk_show" => jtext(&c.post(&self.p("/pdks/show"), json!({"pdk": args["pdk"], "cell": args["cell"], "settings": args["settings"]}))?),
            "pdk_use" => jtext(&c.post(&self.p("/pdks/use"), json!({"pdk": args["pdk"], "stack": args["stack"].as_bool().unwrap_or(true)}))?),
            "pdk_install" => jtext(&c.post(&self.p("/pdks/install"), json!({"package": args["package"]}))?),
            "project_export" => {
                let mut body = json!({"results": args["results"].as_bool().unwrap_or(false), "build": args["build"].as_bool().unwrap_or(true), "history": args["history"].as_bool().unwrap_or(true)});
                if let Some(p) = args["path"].as_str() {
                    body["path"] = json!(p);
                }
                jtext(&c.post(&self.p("/export"), body)?)
            }
            "circuit_view" => jtext(&c.get(&self.p(&format!("/circuits/{}", enc(args["name"].as_str().context("name required")?))))?),
            "circuit_run" => jtext(&c.post(&self.p(&format!("/circuits/{}/run", enc(args["name"].as_str().context("name required")?))), json!({}))?),
            "circuit_results" => jtext(&c.get(&self.p(&format!("/circuits/{}/results", enc(args["name"].as_str().context("name required")?))))?),
            other => bail!("unknown tool {other}"),
        })
    }
}

pub fn serve(project: Option<PathBuf>) -> Result<()> {
    let session = std::env::var("GAMMA_AGENT_SESSION")
        .unwrap_or_else(|_| format!("mcp-{:04x}", rand::random::<u16>()));
    let client = Client::connect(&format!("agent:{session}"))?;
    let dir = std::env::current_dir()?;
    let dir = project.or_else(|| {
        dir.ancestors()
            .any(|p| p.join(gamma_core::project::MANIFEST).is_file())
            .then_some(dir)
    });
    let project = dir
        .map(|dir| -> Result<_> {
            let root = gamma_core::Project::discover(&dir)?.root;
            Ok((client.open(&root)?, root))
        })
        .transpose()?;
    let mut server = Server::new(client, project);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => server.handle(&msg),
            Err(_) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}),
            ),
        };
        if let Some(reply) = reply {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_schemas_are_objects() {
        let t = tools();
        assert!(t.len() > 20);
        let mut names: Vec<&str> = t.iter().map(|x| x.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), t.len());
        for x in &t {
            assert_eq!(x.schema["type"], "object", "{}", x.name);
        }
    }

    #[test]
    fn the_lists_of_tools_name_tools() {
        let names: Vec<&str> = tools().iter().map(|t| t.name).collect();
        for n in READ_ONLY.iter().chain(NO_PROJECT) {
            assert!(names.contains(n), "{n}");
        }
        for t in listed() {
            let name = t["name"].as_str().unwrap();
            // (project_open's own `project` is the one it opens)
            assert_eq!(
                t["inputSchema"]["properties"]["project"].is_object(),
                !NO_PROJECT.contains(&name) || name == "project_open",
                "{name}"
            );
        }
    }

    #[test]
    fn the_guide_has_every_topic_its_description_names() {
        let t = tools();
        let d = t.iter().find(|t| t.name == "guide").unwrap().description;
        for (name, _) in gamma_hub::agent::SKILLS {
            assert!(d.contains(name), "{name}");
        }
    }
}
