// gamma's window: top navigation, project tree, viewers, inspector and the
// agent conversation, all as clients of the hub.

import { exportProject, importButton, importedChip, importFile } from "./lib/projectfile";
import { Hub, enc, findHub, inTauri } from "./lib/api";
import { store, type Tab } from "./lib/store";
import { el, toast } from "./lib/util";
import { LayoutView } from "./views/layout";
import { View3D } from "./views/view3d";
import { SetupView } from "./views/setup";
import { RunView } from "./views/run";
import { ResultsView } from "./views/results";
import { CircuitView } from "./views/circuit";
import { StudiesView } from "./views/studies";
import { FilmsView } from "./views/films";
import { PdksView } from "./views/pdks";
import { HistoryView } from "./views/history";
import { NotesView } from "./views/notes";
import { Tree } from "./panels/tree";
import { Inspector } from "./panels/inspector";
import { AgentPanel } from "./panels/agent";
import { TerminalDock } from "./panels/terminal";
import { openConnect } from "./connect";
import { openSettings, startupUpdateCheck, markHealthy } from "./settings";

const TABS: [Tab, string][] = [["layout", "Layout"], ["3d", "3-D"], ["setup", "Set-up"], ["run", "Run"], ["results", "Results"], ["circuit", "Circuit"], ["studies", "Studies"], ["films", "Films"], ["pdks", "PDKs"], ["history", "History"], ["notes", "Notes"]];

async function boot() {
  document.documentElement.dataset.theme = store.theme;
  // Mobile keyboards can shrink and scroll the visual viewport independently of the page.
  const viewport = window.visualViewport;
  if (viewport) {
    const resize = () => {
      if (viewport.scale !== 1) return;
      document.documentElement.toggleAttribute("data-keyboard", window.innerHeight - viewport.height > 80);
      const style = document.documentElement.style;
      style.setProperty("--visible-height", `${viewport.height}px`);
      style.setProperty("--visible-top", `${viewport.offsetTop}px`);
    };
    resize();
    viewport.addEventListener("resize", resize);
    viewport.addEventListener("scroll", resize);
  }
  const app = document.getElementById("app")!;
  let addr;
  try { addr = await findHub(); } catch (e: any) { app.replaceChildren(fatal("gamma cannot reach its hub", e.message)); return; }
  store.hub = new Hub(addr);
  let info: any;
  try { info = await store.hub.get("/api/hub"); } catch (e: any) { app.replaceChildren(fatal("gamma cannot reach its hub", `${e.message}. Start it with \`gamma hub\`.`)); return; }
  // project files (.gm) the system opened with gamma: imported, and the last one opened
  if (inTauri()) {
    const imported = await importOpened();
    if (imported) { await openProject(imported, info); return; }
    import("@tauri-apps/api/event").then(({ listen }) => listen("gamma-opened", async () => {
      const p = await importOpened();
      if (p) { sessionStorage.setItem("gamma-project", p.root); location.replace(`${location.pathname}?project=${encodeURIComponent(p.root)}`); }
    })).catch(() => {});
  }
  store.hubRun = String(info.pid);
  const q = new URLSearchParams(location.search);
  // a project an agent asked to show just now comes before the one this window had last
  const asked = await shownJustNow();
  const want = q.get("project") || asked?.root || sessionStorage.getItem("gamma-project") || localStorage.getItem("gamma-last-project");
  let project = info.projects.find((p: any) => p.root === want) || null;
  if (!project && want) project = await store.hub.post("/api/open", { path: want }).catch(() => null);
  if (!project) { app.replaceChildren(startScreen(info)); markHealthy(); return; }
  await openProject(project, info);
  if (asked?.project === project.id) store.show(asked);
}

/** What an agent asked the windows to show (the tools project_open and view_show), when it asked
 * just now and this window has not gone there yet. `fromStart`: the start page asks, which also
 * tells the hub that a window is waiting for one. */
async function shownJustNow(fromStart = false): Promise<any> {
  const s = await store.hub.get(`/api/show${fromStart ? "?window=1" : ""}`).catch(() => null);
  if (!s?.request?.root || s.age_s > 30 || sessionStorage.getItem("gamma-shown") === `${store.hubRun}-${s.seq}`) return null;
  return { ...s.request, seq: s.seq };
}

/** Change this window to another project (and to the view asked for, which the new page reads). */
function goToProject(root: string) {
  sessionStorage.setItem("gamma-project", root);
  location.replace(`${location.pathname}?project=${encodeURIComponent(root)}`);
}

/** Import the project files the system opened gamma with; the last project imported, if any. */
async function importOpened(): Promise<any> {
  const { invoke } = await import("@tauri-apps/api/core");
  const files = await invoke<string[]>("opened_files").catch(() => [] as string[]);
  let last = null;
  for (const f of files) {
    try { last = await store.hub.post("/api/import", { path: f }); toast(`Imported ${f.split(/[\\/]/).pop()} into ${last.root}`, "ok", 8000); }
    catch (e: any) { toast(`${f}: ${e.message}`, "err", 10000); }
  }
  return last;
}

// Back to the start page (open a folder, create a project, recent projects): the window and
// browser tab otherwise reopen the last project every time.
function switchProject() {
  sessionStorage.removeItem("gamma-project");
  localStorage.removeItem("gamma-last-project");
  location.replace(location.pathname);
}

function fatal(title: string, text: string) {
  return el("div", { class: "empty-view", style: { gridRow: "1 / -1" } }, el("div", {}, el("h2", {}, title), el("p", {}, text)));
}

function startScreen(info: any) {
  const path = el("input", { type: "text", "aria-label": "Project folder", placeholder: navigator.userAgent.includes("Windows") ? "C:\\path\\to\\project" : "/path/to/project", style: { width: "min(460px, 80vw)", background: "var(--ground-2)", border: "1px solid var(--rule)", padding: "8px 10px", borderRadius: "3px", font: "13px var(--mono)" } }) as HTMLInputElement;
  // The start page holds no event stream, so the desktop app's hub may have ended while it was
  // shown (it exits when idle): when it cannot be reached, ask the app for a hub again (it starts
  // one) and try once more.
  const post = async (url: string, body: any) => {
    try { return await store.hub.post(url, body); }
    catch (e) {
      if (!(e instanceof TypeError) || !inTauri()) throw e;
      store.hub = new Hub(await findHub());
      return await store.hub.post(url, body);
    }
  };
  const open = async (p: string) => {
    try { const pr = await post("/api/open", { path: p }); await openProject(pr, info); }
    catch (e: any) { toast(e.message, "err", 8000); }
  };
  const create = async () => {
    try { const pr = await post("/api/init", { path: path.value }); await openProject(pr, info); }
    catch (e: any) { toast(e.message, "err", 8000); }
  };
  // recent projects outside gamma's projects folder (those inside are listed by name)
  const inFolder = new Set((info.folder?.projects ?? []).map((p: any) => p.path));
  const otherRecent: string[] = (info.recent ?? []).filter((r: string) => !inFolder.has(r));
  const cards = el("div", { class: "example-cards" });
  const examples = el("section", { class: "examples", "aria-label": "Examples" },
    el("h3", {}, "Examples"), cards);
  type Example = {
    name: string; title: string; description: string; picture: string;
    engines: { id: string; engine: string; installed: boolean }[];
  };
  store.hub.get<Example[]>("/api/examples").then((items) => {
    for (const item of items) {
      const card = el("button", { class: "example-card", type: "button", title: `Open a copy of ${item.title}` },
        el("img", { src: store.hub.imageUrl(item.picture), alt: "", width: 640, height: 400 }),
        el("strong", {}, item.title), el("span", {}, item.description));
      card.addEventListener("click", async () => {
        cards.inert = true;
        try {
          await openProject(await post(`/api/examples/${enc(item.name)}/open`, {}), info);
          const missing = item.engines.filter((engine) => !engine.installed)
            .map((engine) => engine.id === "dft" ? "Quantum ESPRESSO and gamma-pic[dft]" : engine.engine);
          if (missing.length) toast(`Install ${missing.join(" and ")} to run all experiments in this example.`, "warn", 9000);
        }
        catch (e: any) { toast(e.message, "err", 8000); }
        finally { cards.inert = false; }
      });
      cards.append(card);
    }
  }).catch((e: Error) => cards.replaceChildren(el("p", {}, e.message)));
  const page = el("div", { class: "empty-view start", style: { gridRow: "1 / -1" } });
  // an agent that opens or shows a project brings this window to it
  const follow = setInterval(async () => {
    if (!page.isConnected) { clearInterval(follow); return; }
    const asked = await shownJustNow(true);
    if (asked && page.isConnected) { clearInterval(follow); goToProject(asked.root); }
  }, 2000);
  page.addEventListener("dragover", (e) => e.preventDefault());
  page.addEventListener("drop", async (e) => {
    e.preventDefault();
    const f = [...(e.dataTransfer?.files ?? [])].find((x) => x.name.endsWith(".gm"));
    if (!f) return;
    toast(`Importing ${f.name}…`, "ok", 3000);
    try { await openProject(await importFile(f), info); } catch (err: any) { toast(err.message, "err", 9000); }
  });
  page.append(el("div", { class: "start-content" },
    el("h2", { style: { fontSize: "44px" } }, "gamma"),
    el("div", { class: "project-folder", style: { margin: "22px 0 10px", display: "flex", gap: "16px", alignItems: "center", flexWrap: "wrap" } }, path,
      el("button", { class: "link accent", onclick: () => open(path.value) }, "Open"), el("button", { class: "link", onclick: create }, "Create project here")),
    el("div", { style: { margin: "4px 0 10px", display: "flex", gap: "16px", alignItems: "center", flexWrap: "wrap" } }, importButton((pr) => openProject(pr, info)),
      el("button", { class: "link", title: "Give Claude, Codex or another agent on this computer gamma's tools", onclick: () => openConnect() }, "Connect an agent")),
    projectList(info, open),
    examples,
    otherRecent.length ? el("div", {}, el("p", { class: "muted small", style: { margin: "18px 0 6px" } }, "Recent"), ...otherRecent.map((r: string) => el("div", {}, el("button", { class: "link mono", onclick: () => open(r) }, r)))) : null));
  return page;
}

/** The projects in gamma's projects folder, by name, most recently changed first. */
function projectList(info: any, open: (path: string) => void) {
  const all: any[] = info.folder?.projects ?? [];
  if (!all.length) return null;
  const list = el("div", { class: "project-list" });
  const show = (items: any[]) => list.replaceChildren(...items.map((p) => el("button", { class: "project-row", title: p.path, onclick: () => open(p.path) },
    el("span", { class: "name" }, p.name), p.description ? el("span", { class: "desc" }, p.description) : null)));
  show(all);
  const filter = all.length > 8 ? el("input", { type: "search", placeholder: "Find a project", "aria-label": "Find a project",
    oninput: (e: Event) => { const q = (e.target as HTMLInputElement).value.toLowerCase(); show(all.filter((p) => `${p.name} ${p.description}`.toLowerCase().includes(q))); } }) : null;
  return el("div", { class: "projects-section" }, el("p", { class: "muted small", style: { margin: "18px 0 6px" } }, `Projects · ${all.length}`), filter, list);
}

async function openProject(project: any, hubInfo: any) {
  store.project = project.id;
  localStorage.setItem("gamma-last-project", project.root);
  const app = document.getElementById("app")!;
  const nav = el("nav", { class: "tabs", role: "tablist", "aria-label": "Views" });
  const tabs = TABS.map(([t, label], i) => {
    const a = el("a", { role: "tab", tabindex: "0", "aria-selected": "false", "data-tab": t, onclick: () => store.setTab(t), onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") store.setTab(t); } }, label, i < 10 ? el("span", { class: "key" }, String((i + 1) % 10)) : null);
    nav.append(a);
    return a;
  });
  const themeBtn = el("button", { class: "link opt", onclick: () => store.setTheme(store.theme === "dark" ? "light" : "dark") }, store.theme === "dark" ? "Light" : "Dark");
  store.on("theme", () => (themeBtn.textContent = store.theme === "dark" ? "Light" : "Dark"));
  const picker = el("select", { class: "view-picker", "aria-label": "Project view" },
    ...TABS.map(([t, label]) => el("option", { value: t }, label)));
  picker.onchange = () => store.setTab(picker.value as Tab);
  const menu = el("button", { class: "link menu-toggle", "aria-expanded": "false", "aria-controls": "project-actions" }, "Menu");
  const closeMenu = () => menu.setAttribute("aria-expanded", "false");
  menu.onclick = () => menu.setAttribute("aria-expanded", String(menu.getAttribute("aria-expanded") !== "true"));
  const projectName = el("span", { class: "project-name" }, project.name);
  // (the name can change under the window: gamma.toml is a file an agent or an editor writes)
  store.on("info", () => { if (store.info?.name) projectName.textContent = store.info.name; });
  // the terminal under the views (a hub served to other devices has none: the link stays hidden)
  const dock = new TerminalDock();
  const terminalLink = el("button", { class: "link opt", hidden: "", title: "A terminal in the project folder (Ctrl-`)", onclick: () => dock.toggle() }, "Terminal");
  dock.available().then((yes) => terminalLink.toggleAttribute("hidden", !yes));
  store.on("toggle-terminal", () => { if (!terminalLink.hasAttribute("hidden")) dock.toggle(); });
  const header = el("header", { class: "top" },
    el("div", { class: "name", title: project.root }, el("button", { class: "link app", title: "Open another project", onclick: switchProject }, "gamma"), projectName, importedChip(project)),
    nav, el("div", { class: "spacer" }), picker, menu,
    el("div", { class: "links", id: "project-actions", onclick: closeMenu },
      el("button", { class: "link opt", onclick: () => palette(), title: "Commands (⌘K / Ctrl-K)" }, "Commands"),
      terminalLink,
      el("button", { class: "link", onclick: runChecks }, "Check"),
      themeBtn,
      el("button", { class: "link", onclick: () => openSettings(hubInfo) }, "Settings")));
  document.addEventListener("pointerdown", (e) => { if (!header.contains(e.target as Node)) closeMenu(); });
  header.addEventListener("focusout", (e) => { if (!header.contains(e.relatedTarget as Node)) closeMenu(); });
  header.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && menu.getAttribute("aria-expanded") === "true") {
      closeMenu(); menu.focus(); e.stopPropagation();
    }
  });

  const panes = [["objects", "Objects"], ["view", "View"], ["inspector", "Inspector"], ["chat", "Chat"]] as const;
  type Pane = typeof panes[number][0];
  const bar = el("nav", { class: "pane-bar", "aria-label": "Workspace" });
  const showPane = (pane: Pane) => {
    const enteringChat = pane === "chat" && app.dataset.pane !== pane;
    app.dataset.pane = pane;
    if (enteringChat) agent.log.scrollTop = agent.log.scrollHeight;
    for (const button of bar.children) button.setAttribute("aria-pressed", String(button.getAttribute("data-pane") === pane));
    closeMenu();
  };
  for (const [pane, label] of panes) {
    bar.append(el("button", { class: "link", "data-pane": pane, onclick: () => showPane(pane) }, label));
  }
  const tree = new Tree(() => showPane("inspector"));
  const inspector = new Inspector();
  const agent = new AgentPanel(() => showPane("chat"));
  store.on("focus-agent", () => agent.focus());
  const view = el("section", { class: "view", "aria-label": "Viewer" });
  const status = el("footer", { class: "status" });
  const conn = el("span", {}, "●"), cursor = el("span", {}), msg = el("span", { class: "grow" }), job = el("span", {});
  status.append(conn, msg, job, cursor, el("span", {}, `gamma ${hubInfo.version}`));
  app.replaceChildren(header, el("main", { class: "work" }, el("aside", { class: "left" }, tree.root), el("div", { class: "center" }, view, dock.root), el("aside", { class: "right" }, inspector.root, agent.root)), status, bar);
  showPane("view");

  const views = { layout: new LayoutView(), "3d": new View3D(), setup: new SetupView(), run: new RunView(), results: new ResultsView(), circuit: new CircuitView(), studies: new StudiesView(), films: new FilmsView(), pdks: new PdksView(), history: new HistoryView(), notes: new NotesView() };
  const show = (t: Tab) => {
    picker.value = t;
    tabs.forEach((a) => a.setAttribute("aria-selected", String(a.dataset.tab === t)));
    const v = (views as any)[t];
    view.replaceChildren(v.root);
    if (t === "layout") { const e = views.layout.emptyMessage(); if (e) view.append(e); views.layout.load(); views.layout.schedule(); }
    if (t === "3d") { views["3d"].load(); views["3d"].schedule(); }
    if (t === "setup") views.setup.load();
    if (t === "run") views.run.render();
    if (t === "results") { views.results.renderRuns(); views.results.load(); }
    if (t === "circuit") views.circuit.load();
    if (t === "studies") views.studies.load();
    if (t === "films") views.films.load();
    if (t === "pdks") views.pdks.load();
    if (t === "history") views.history.load();
    if (t === "notes") views.notes.load();
    localStorage.setItem("gamma-tab", t);
  };
  store.on("open-view", () => showPane("view"));
  store.on("window-project", (r) => { toast(`The agent shows ${r.name}`, "ok", 4000); goToProject(r.root); });
  store.on("tab", show);
  store.on("layout", () => { if (store.tab === "layout") show("layout"); });
  store.on("zoom-to", (b) => setTimeout(() => views.layout.zoomTo(b), 50));
  store.on("cursor", (t) => (cursor.textContent = t));
  store.on("event", (e) => {
    if (e.kind === "build.started") msg.textContent = `building ${e.data.target}…`;
    else if (e.kind === "build.done") { msg.textContent = e.data.ok ? `built ${e.data.target} in ${e.data.seconds.toFixed(1)} s` : `build of ${e.data.target} failed`; msg.className = `grow ${e.data.ok ? "ok" : "err"}`; if (!e.data.ok) toast(`${e.data.script} failed:\n${e.data.stderr}`, "err", 12000); }
    else if (e.kind === "error") { msg.textContent = e.data.message; msg.className = "grow err"; }
    else if (e.kind === "files.changed") { msg.textContent = `changed: ${e.data.files.slice(0, 3).join(", ")}${e.data.files.length > 3 ? "…" : ""}`; msg.className = "grow"; }
    else if (e.kind === "sim.progress") { const p = e.data.progress; job.textContent = `job ${(100 * p.step / p.steps).toFixed(0)}%`; }
    else if (e.kind === "sim.done") job.textContent = "";
    else if (e.kind === "checkpoint") { msg.textContent = `checkpoint ${e.data.n}: ${e.data.message}`; msg.className = "grow"; }
  });
  store.hub.events(store.project, (e) => store.handle(e), (up) => { store.connected = up; conn.className = up ? "ok" : "err"; conn.title = up ? "connected to the hub" : "reconnecting to the hub"; });
  await Promise.all([store.refreshInfo(), store.refreshLayout(), store.refreshSims(), store.refreshRuns(), store.refreshJobs()]);
  agent.init();
  inspector.render();
  const t0 = (localStorage.getItem("gamma-tab") as Tab) || "layout";
  store.setTab(TABS.find(([t]) => t === t0) ? t0 : "layout");
  window.addEventListener("keydown", (e) => {
    const typing = (e.target as HTMLElement).matches("input, textarea, select");
    if (e.ctrlKey && e.key === "`") { e.preventDefault(); store.emit("toggle-terminal"); return; }
    // (in the terminal, Ctrl-K and the other keys belong to the shell)
    if ((e.target as HTMLElement).closest(".dock")) return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") { e.preventDefault(); palette(); return; }
    if (typing) return;
    // 1 to 9, then 0 for the tenth view
    if (/^[0-9]$/.test(e.key) && !e.metaKey && !e.ctrlKey && TABS[(Number(e.key) + 9) % 10]) store.setTab(TABS[(Number(e.key) + 9) % 10][0]);
    else if (e.key === "Escape") store.select(null);
    else if (e.key === "/") { e.preventDefault(); agent.focus(); }
  });
  markHealthy();
  startupUpdateCheck();
}

async function runChecks() {
  try {
    const r = await store.hub.get(store.p("/check"));
    const f = r.findings;
    if (!f.length) { toast("No findings: design rules and consistency checks pass.", "ok"); return; }
    toast(f.slice(0, 8).map((x: any) => `${x.severity}: ${x.message}`).join("\n") + (f.length > 8 ? `\n… ${f.length - 8} more` : ""), r.errors ? "err" : "warn", 15000);
    const first = f.find((x: any) => x.bbox);
    if (first) store.select({ reference: first.object ?? "check", description: first.message, bbox: first.bbox });
  } catch (e: any) { toast(e.message, "err"); }
}

function palette() {
  if (document.querySelector(".palette")) return;
  const cmds: [string, string, () => void][] = [
    ...TABS.map(([t, l], i) => [`Go to ${l}`, String((i + 1) % 10), () => store.setTab(t)] as [string, string, () => void]),
    ["Build everything", "", () => store.hub.post(store.p("/build"), { target: "all" }).catch((e) => toast(e.message, "err"))],
    ["Run checks", "", runChecks],
    ["Create checkpoint", "", () => store.hub.post(store.p("/checkpoints"), { message: "Checkpoint" }).then(() => toast("Checkpoint created", "ok", 2500))],
    ["Toggle theme", "", () => store.setTheme(store.theme === "dark" ? "light" : "dark")],
    ["Ask the agent", "/", () => store.emit("focus-agent")],
    ["Terminal", "Ctrl-`", () => store.emit("toggle-terminal")],
    ["Connect an agent", "", () => openConnect()],
    ["Clear selection", "Esc", () => store.select(null)],
    ["Settings", "", () => openSettings(null)],
    ["Open another project", "", switchProject],
    ["Export project (.gm)", "", exportProject],
    ...store.sims.map((s) => [`Run ${s.name} on the CPU`, "", () => store.hub.post(store.p(`/sims/${encodeURIComponent(s.name)}/run`), { device: "cpu" }).then(() => store.setTab("run")).catch((e) => toast(e.message, "err"))] as [string, string, () => void]),
  ];
  const input = el("input", { placeholder: "Type a command", "aria-label": "Command" }) as HTMLInputElement;
  const list = el("ul", { role: "listbox" });
  let idx = 0;
  const box = el("div", { class: "palette", onclick: (e: Event) => { if (e.target === box) box.remove(); } }, el("div", {}, input, list));
  const render = () => {
    const f = cmds.filter((c) => c[0].toLowerCase().includes(input.value.toLowerCase()));
    idx = Math.min(idx, Math.max(0, f.length - 1));
    list.replaceChildren(...f.map((c, i) => el("li", { role: "option", "aria-selected": String(i === idx), onclick: () => { box.remove(); c[2](); } }, c[0], el("kbd", { class: "mono" }, c[1]))));
    return f;
  };
  input.addEventListener("input", () => { idx = 0; render(); });
  input.addEventListener("keydown", (e) => {
    const f = render();
    if (e.key === "ArrowDown") { idx = Math.min(idx + 1, f.length - 1); render(); e.preventDefault(); }
    else if (e.key === "ArrowUp") { idx = Math.max(idx - 1, 0); render(); e.preventDefault(); }
    else if (e.key === "Enter") { box.remove(); f[idx]?.[2](); }
    else if (e.key === "Escape") box.remove();
  });
  document.body.append(box);
  render();
  input.focus();
}

boot();
export { inTauri };
