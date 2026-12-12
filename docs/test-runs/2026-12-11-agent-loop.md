# An agent changes a chip and simulates it again — 2026-12-11

Linux x86_64, a release build of this revision, a hub with its own runtime,
configuration, data and projects folders, no window. The client was a
script that speaks MCP over standard input and output to `gamma mcp` and
does what an agent would, in one session, with nothing but the tools.

| Step | Result |
|---|---|
| `example_open {name: "mmi-splitter"}` | a copy in the projects folder, with its overview |
| `view_show {view: "layout"}` | the layout as a PNG: one input taper, the multimode section, two output tapers |
| `sim_run {sim: "through", preview: true, wait_s: 240}` | 3-D FDTD on the CPU, 1.7 million cells, 30 s |
| `results {sim: "through"}` | −3.13 dB to each output and −38.9 dB reflected at 1550 nm; the monitors by name |
| `view_render {view: "sparams"}`, `{view: "field"}` | the S-parameter plot; the field in the plane of the core, the light dividing in two |
| `file_write` of `layout/mmi.py`, the multimode section from 5.5 to 9 um | written |
| `build` | the layout and both simulation files again, 4 s |
| `layout_summary` | the bounding box 3.5 um longer |
| `sim_run`, `results` | −7.26 dB to each output and −19.3 dB reflected: the longer section is off its imaging length |
| `checkpoint_create` | the change recorded in the project's history |

Three things an agent ran into, and what gamma does now:

- **`view_render {view: "field"}` without a monitor** was an error asking
  for one. A run with a single monitor that records the view is now drawn
  without being named; with several, the error names them
  (`spectrum view needs monitor=<name>: one of m_o1, m_o2, m_o3`).
- **A layout script that cannot import a Python package** (the system's
  `python3` has no gdsfactory here) ended in a bare traceback. The error now
  goes on to say which Python the project uses, how to install the package
  there, and that `[python] interpreter` in `gamma.toml` names another.
- **`file_write` of `gamma.toml` followed at once by `build`** built with the
  project as it was before: the hub read the file back a quarter of a second
  later, when its watcher saw the change. A project file written through the
  hub is now read back before the answer, and one that would not be a
  project is refused and not written.

`node tests/ui/agent-show.mjs`: 38 checks, all pass (two new ones for the
project file).

## The released package (0.3.0)

The same loop was run against the `.deb` the release workflow built, before
the release was published: the package unpacked into a scratch folder (not
installed), `usr/bin/gamma mcp` started from it, the hub confined to that
folder. The example opened from the package's own `lib/gamma/examples`, the
broken project file was refused, the layout was changed, built and simulated
with the same numbers as above, and the field picture came back.

The bare `gamma-linux-x86_64-cuda` file from the release page has no examples
beside it, so `examples_list` and `example_open` answer
`bundled examples not found` there; projects work. The packages and the
AppImage carry the examples.

## Codex through gamma's tools (2026-12-12)

One real Codex session, non-interactive, with gamma added for that run only
(`-c mcp_servers.gamma.command=<gamma> -c mcp_servers.gamma.args=['mcp']`,
the same server `gamma connect codex` adds) and the hub confined to a
scratch folder through the server's `env`. The request: "Use the gamma
tools: open the bundled example mmi-splitter, show me its layout, and say
what the picture shows and how many ports it has."

| Codex called | What came back |
|---|---|
| `projects_list` | the empty projects folder |
| `example_open {name: "mmi-splitter"}` | a copy of the example, opened |
| `view_show {view: "layout"}` | the layout as a picture (no window here: the hub ran with windows off, and the tool said so) |

Its answer, right on every point: three optical ports; the input `o1` on the
left widens into the rectangular multimode section, and two symmetric
waveguides leave to `o2` above and `o3` below. It also said that gamma's
window was off in this session. About a minute and three tool calls.

Codex has no way to show a picture it received from a tool in a
non-interactive run, so it wrote the picture to a file with its shell and
linked the file in its answer. Nothing for gamma to change: in the desktop
app `view_show` puts the view in the person's window.
