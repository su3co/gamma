# Agents connected from outside the window — 2026-12-10

Linux x86_64, a debug build of this revision, a hub with its own runtime,
configuration, data and projects folders. Two harnesses were given gamma's
MCP server through a temporary configuration file each and asked in plain
words; nothing about gamma was in the prompt except "use the gamma tools".

## Claude Code 2.1.339, `gamma mcp` (standard input and output)

Prompt: open the bundled example mmi-splitter, show me its layout, say what
the picture shows and how many ports it has.

| Step | Result |
|---|---|
| Connection | `gamma` connected, 62 tools listed |
| `example_open {name: "mmi-splitter"}` | a copy in the projects folder, with the project's overview |
| `view_show {view: "layout"}` | the window status as text and the layout as a PNG image |
| Answer | "a 1×2 MMI splitter: one waveguide on the left tapers into a rectangular multimode section, and two tapered output waveguides leave on the right, about 25.5 × 2.5 µm overall ... 3 ports: input `o1` at (−10, 0) and outputs `o2` and `o3` at (15.5, ±0.625), each 0.5 µm wide" |

The description comes from the picture and the numbers from the overview;
both are right for the example. Four turns.

## Claude Code 2.1.339, the hub's `/mcp` (HTTP)

The same hub, configured as `{"type": "http", "url": "http://127.0.0.1:<port>/mcp"}`
with the `Authorization: Bearer` header. Prompt: list the projects, open the
first one in the projects folder, render the 3-D view and say what it shows.

| Step | Result |
|---|---|
| Connection | `gamma` connected, 62 tools listed |
| `projects_list` | the open projects and the ones in the projects folder |
| `project_open {project: "<folder>"}` | the overview |
| `view_render {view: "3d"}` | a PNG image |
| Answer | "a gold 1×2 MMI splitter: one tapered input waveguide feeding a wider rectangular mixing section, which splits into two tapered output waveguides" |

## OpenCode 2.4.3, `gamma mcp`

Prompt: call `projects_list`, open the project named MMI splitter, call
`view_show` with the layout, say how many ports it has. OpenCode called the
tools from its code-execution tool. Its first `project_open` used a
parameter called `name` (refused then, accepted since: `project_open` now
takes `name` and `folder` too); the second named a project that existed
twice, and the error listed both folders; the third opened one by its
folder. Answer: "three ports: one input (o1) and two outputs (o2, o3)".

## The window following the agent

`node tests/ui/agent-show.mjs` (36 checks, all pass; in CI from this
revision): a headless Chromium window on the start page goes to the project
an agent opens over `/mcp`, changes to the 3-D view on `view_show`, shows a
renamed project's new name after `file_write`, changes to a project made
with `project_new` and back to the first one when a tool names it with
`project`; the endpoint refuses a request without the token, a path outside
the project and an unknown session.

With no window at all, the hub starts the desktop app found next to the
`gamma` program: checked with a stand-in program in its place, which was
started once for two requests one second apart ("gamma opened the desktop
app to show it to the person", then "a window (it is coming up)"). The real
desktop app opening from this path was not run here.

## The terminal in the window

The same test opens *Terminal*, types a command before the connection is up
and reads its output in the project folder, hides the dock (the shell keeps
running), brings it back with Ctrl-` (what it printed is still there) and
ends it. The Codex button's command (`codex -c "mcp_servers.gamma.command='...'"
-c "mcp_servers.gamma.args=['mcp']"`) was checked with `codex mcp list`,
which lists gamma with it and not without it; the Claude Code button passes
the same configuration file form (`--mcp-config`) that the session above
used. No harness was driven inside the dock. Linux only: the
pseudo-terminal on Windows (ConPTY) and macOS was not run.

## Not covered

Codex (its `codex mcp add` syntax is what `gamma connect codex` runs; no
session was run), Gemini CLI (not installed here: `gamma connect gemini`
follows its documented `mcp add` and is untested), Windows and macOS for
the window opening, and chat apps that reach MCP servers from their own
cloud (they need the hub served at a public address with a login they can
pass, which this revision does not add).
