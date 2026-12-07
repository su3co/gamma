// PDKs: the open gdsfactory process design kits installed in the project's
// Python, every cell of one drawn with its defaults, one cell with its
// parameters and ports, and the kit the project uses. An agent opens this view
// on what it picked (the tool pdk_show).

import { store } from "../lib/store";
import { enc } from "../lib/api";
import { el, fmt, toast } from "../lib/util";

const input = { background: "var(--ground-2)", border: "1px solid var(--rule)", borderRadius: "3px", padding: "2px 6px" };

export class PdksView {
  root = el("div", { class: "page" });
  private module = "";
  private cell = "";
  private settings: Record<string, any> = {};
  private info: any = null;
  private thumbs = new Map<string, HTMLImageElement>();
  private progress: HTMLElement | null = null;
  private loading = 0;

  constructor() {
    store.on("event", (e) => {
      if (e.kind === "pdk.show") {
        this.module = e.data.pdk; this.cell = e.data.cell ?? ""; this.settings = e.data.settings ?? {};
        if (e.actor !== "person") toast(`The agent shows ${e.data.cell ? `${e.data.cell} of ` : ""}${e.data.pdk}`, "ok", 4000);
        if (store.tab === "pdks") this.load(); else store.setTab("pdks");
      } else if (e.kind === "pdk.built" && e.data.pdk === this.module) {
        const img = this.thumbs.get(e.data.cell);
        if (img && e.data.ok) this.thumb(img, e.data.cell);
        else if (img) img.replaceWith(el("div", { class: "muted small", style: thumbBox, title: e.data.error ?? "" }, "does not build with its defaults"));
        if (this.progress) this.progress.textContent = `drawing the cells: ${e.data.done} of ${e.data.of}`;
      } else if (e.kind === "pdk.thumbnails" && e.data.pdk === this.module) {
        if (this.progress) this.progress.textContent = e.data.error ? `the cells could not be drawn: ${e.data.error}` : `${e.data.built} cells drawn${e.data.failed ? `, ${e.data.failed} need parameters` : ""}`;
      } else if ((e.kind === "pdk.used" || e.kind === "pdk.installed") && store.tab === "pdks") {
        this.load();
      }
    });
  }

  async load() {
    const n = ++this.loading;
    let list: any;
    try { list = await store.hub.get(store.p("/pdks")); } catch (e: any) { this.root.replaceChildren(el("h1", {}, "PDKs"), el("p", { class: "serif" }, e.message)); return; }
    if (n !== this.loading) return;
    const installed = list.pdks.filter((k: any) => k.installed);
    if (!this.module || !list.pdks.some((k: any) => k.module === this.module)) this.module = installed.some((k: any) => k.module === list.active) ? list.active : installed[0]?.module ?? "";
    const kits = el("div", { class: "actions", style: { alignItems: "center", gap: "8px 16px" } },
      el("span", { class: "muted small" }, "Kits"),
      ...installed.map((k: any) => el("button", { class: `link${k.module === this.module ? " accent" : ""}`, title: `${k.module} ${k.version ?? ""}`, onclick: () => { this.module = k.module; this.cell = ""; this.settings = {}; this.load(); } },
        k.title, k.module === list.active ? el("span", { class: "pill", style: { marginLeft: "6px" } }, "in use") : null)));
    const missing = list.pdks.filter((k: any) => !k.installed);
    const packages = [...new Set(missing.map((k: any) => k.package))] as string[];
    const install = packages.length ? el("p", { class: "muted small" }, "Not installed: ",
      ...packages.flatMap((pkg, i) => [i ? ", " : "", el("button", { class: "link small", title: `pip install ${pkg} in ${list.interpreter}`, onclick: () => this.install(pkg) }, pkg)]),
      " (click to install into the project's Python).") : null;
    this.root.replaceChildren(
      el("h1", {}, "PDKs"),
      el("p", { class: "lede" }, "The open process design kits of gdsfactory in this project's Python, every cell drawn with its defaults. Pick a cell to change its parameters and see its ports; use a kit in the project to build its netlists with it. The agent has the same kits through its pdk tools."),
      list.gdsfactory ? kits : el("p", { class: "serif" }, `gdsfactory is not installed in ${list.interpreter}: pip install gdsfactory (or set [python] interpreter in gamma.toml).`),
      install ?? "",
      el("div", { id: "pdk-body" }));
    if (this.module) await this.loadKit(list);
  }

  private async install(pkg: string) {
    if (!confirm(`Install ${pkg} into the project's Python environment? It can take a few minutes.`)) return;
    toast(`Installing ${pkg}…`, "warn", 4000);
    try { const r = await store.hub.post(store.p("/pdks/install"), { package: pkg }); toast(`${pkg} installed in ${fmt(r.seconds, 2)} s`, "ok"); this.load(); } catch (e: any) { toast(e.message, "err", 15000); }
  }

  private async loadKit(list: any) {
    const body = this.root.querySelector("#pdk-body") as HTMLElement;
    const m = this.module;
    body.replaceChildren(el("p", { class: "muted serif" }, `Loading ${m}… (the first time a kit is opened its Python loads, a few seconds)`));
    let info: any;
    try { info = await store.hub.get(store.p(`/pdks/${enc(m)}`)); } catch (e: any) { body.replaceChildren(el("p", { class: "serif" }, e.message)); return; }
    if (m !== this.module) return;
    this.info = info;
    const kit = list.pdks.find((k: any) => k.module === m);
    const use = el("button", { class: "link accent", onclick: () => this.use(m) }, "Use in this project");
    const ask = el("button", { class: "link", onclick: () => store.emit("ask", { reference: `pdk:${m}`, description: `PDK ${info.name} (${m} ${info.version ?? ""}, ${info.cells.length} cells)` }) }, "Ask the agent about this");
    const filter = el("input", { type: "search", placeholder: "filter cells", "aria-label": "Filter cells", class: "mono small", style: { ...input, width: "200px" } }) as HTMLInputElement;
    this.progress = el("span", { class: "muted small mono" });
    const grid = el("div", { style: { display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(168px, 1fr))", gap: "12px", marginTop: "12px" } });
    const detail = el("div");
    this.thumbs.clear();
    const built = new Set<string>(info.thumbnails?.built ?? []);
    const failed = info.thumbnails?.failed ?? {};
    const cards = info.cells.map((c: any) => {
      const needs = c.params.some((p: any) => p.required);
      const img = el("img", { alt: `${c.name}`, loading: "lazy", style: { ...thumbBox, display: "block", objectFit: "contain", background: "var(--ground-2)" } }) as HTMLImageElement;
      this.thumbs.set(c.name, img);
      if (built.has(c.name)) this.thumb(img, c.name);
      const pic = failed[c.name] || needs ? el("div", { class: "muted small", style: thumbBox, title: failed[c.name] ?? "" }, needs ? "needs parameters" : "does not build with its defaults") : img;
      const card = el("button", { class: "pdk-cell", title: c.doc, style: { textAlign: "left", background: "none", border: `1px solid ${c.name === this.cell ? "var(--accent)" : "var(--rule)"}`, borderRadius: "3px", padding: "6px", cursor: "pointer" }, onclick: () => { this.cell = c.name; this.settings = {}; this.showCell(detail, c); grid.querySelectorAll(".pdk-cell").forEach((x) => ((x as HTMLElement).style.borderColor = "var(--rule)")); card.style.borderColor = "var(--accent)"; } },
        pic, el("div", { class: "mono small", style: { marginTop: "4px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, c.name),
        el("div", { class: "muted", style: { fontSize: "11px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, c.doc || " "));
      (card as any).dataset.search = `${c.name} ${c.doc}`.toLowerCase();
      return card;
    });
    grid.append(...cards);
    filter.addEventListener("input", () => { const w = filter.value.toLowerCase(); cards.forEach((c: HTMLElement) => (c.style.display = !w || c.dataset.search!.includes(w) ? "" : "none")); });
    const layers = info.stack?.layer?.length ? `${info.stack.layer.length} levels in its layer stack` : "no layer stack";
    body.replaceChildren(
      el("h2", {}, kit?.title ?? info.name),
      el("p", { class: "muted mono small" }, [m, info.version, `${info.cells.length} cells`, layers, `${info.cross_sections.length} cross-sections`].filter(Boolean).join(" · ")),
      kit?.description ? el("p", { class: "serif", style: { maxWidth: "70ch" } }, kit.description) : el("span"),
      el("div", { class: "actions", style: { alignItems: "center" } }, info.active ? el("span", { class: "pill done" }, "used by this project") : use, ask, filter, this.progress),
      detail, grid);
    if (info.thumbnails && !info.thumbnails.building && built.size + Object.keys(failed).length < info.cells.filter((c: any) => !c.params.some((p: any) => p.required)).length) {
      store.hub.post(store.p(`/pdks/${enc(m)}/thumbnails`), {}).catch(() => {});
      this.progress.textContent = "drawing the cells…";
    } else if (info.thumbnails?.building) this.progress.textContent = "drawing the cells…";
    const sel = info.cells.find((c: any) => c.name === this.cell);
    if (sel) this.showCell(detail, sel);
  }

  private thumb(img: HTMLImageElement, cell: string) {
    img.src = store.hub.imageUrl(store.p(`/pdks/${enc(this.module)}/cells/${enc(cell)}/render?width=336&height=200&title=0&theme=${store.theme}`));
  }

  private async use(m: string) {
    if (!confirm(`Use ${m} in this project? gamma.toml gets [layout] pdk = "${m}" and stack.toml is replaced by the kit's layer stack (the checkpoint keeps the old one).`)) return;
    try {
      const r = await store.hub.post(store.p("/pdks/use"), { pdk: m, stack: true });
      toast(`The project uses ${r.name}${r.stack ? `; ${r.stack} is its layer stack` : ""}. ${r.note}`, "ok", 9000);
      this.load();
    } catch (e: any) { toast(e.message, "err", 12000); }
  }

  private showCell(box: HTMLElement, c: any) {
    const m = this.module;
    const pic = el("img", { alt: `${c.name} of ${m}`, style: { width: "100%", maxWidth: "900px", aspectRatio: "16 / 10", objectFit: "contain", border: "1px solid var(--rule)", borderRadius: "3px", display: "block", background: "var(--ground-2)" } }) as HTMLImageElement;
    const facts = el("div", { class: "mono small" });
    const fields: [any, HTMLInputElement][] = [];
    const form = el("div", { style: { display: "grid", gridTemplateColumns: "max-content 1fr", gap: "6px 12px", alignItems: "center", maxWidth: "560px" } });
    for (const p of c.params) {
      const v = this.settings[p.name] ?? p.default;
      const f = el("input", { class: "mono small", style: { ...input, width: "100%" }, "aria-label": p.name, title: p.type || "" }) as HTMLInputElement;
      if (typeof p.default === "boolean") { f.type = "checkbox"; f.checked = !!v; f.style.width = "auto"; }
      else { f.type = "text"; f.value = v === null || v === undefined ? "" : typeof v === "string" ? v : JSON.stringify(v); f.placeholder = p.required ? "required" : p.default === null ? "default" : ""; }
      if (p.editable === false) f.disabled = true;
      fields.push([p, f]);
      form.append(el("label", { class: "mono small muted" }, p.name), f);
    }
    const values = (): Record<string, any> => {
      const out: Record<string, any> = {};
      for (const [p, f] of fields) {
        if (f.disabled) continue;
        let v: any;
        if (f.type === "checkbox") v = f.checked;
        else if (f.value.trim() === "") { if (p.required) throw new Error(`${p.name} needs a value`); continue; }
        else { try { v = JSON.parse(f.value); } catch { v = f.value; } }
        if (JSON.stringify(v) !== JSON.stringify(p.default)) out[p.name] = v;
      }
      return out;
    };
    const draw = async () => {
      let s: Record<string, any>;
      try { s = values(); } catch (e: any) { toast(e.message, "err"); return; }
      this.settings = s;
      const q = Object.keys(s).length ? `settings=${enc(JSON.stringify(s))}&` : "";
      facts.textContent = "building…";
      try {
        const v = await store.hub.get(store.p(`/pdks/${enc(m)}/cells/${enc(c.name)}?${q}`));
        const b = v.bbox;
        facts.replaceChildren(
          el("div", {}, `${fmt(b[2] - b[0], 4)} × ${fmt(b[3] - b[1], 4)} µm (ports in µm) · layers ${v.layers.map((l: number[]) => l.join("/")).join(", ") || "none"} · built in ${fmt(v.seconds * 1000, 3)} ms`),
          v.ports.length ? el("table", { class: "data", style: { marginTop: "6px" } },
            el("tr", {}, ...["port", "x", "y", "width", "facing", "type"].map((h) => el("th", {}, h))),
            ...v.ports.map((p: any) => el("tr", {}, el("td", {}, p.name), el("td", {}, fmt(p.x, 4)), el("td", {}, fmt(p.y, 4)), el("td", {}, fmt(p.width, 3)), el("td", {}, `${fmt(p.orientation, 3)}°`), el("td", {}, p.type || "")))) : el("div", { class: "muted" }, "no ports"));
        pic.src = store.hub.imageUrl(store.p(`/pdks/${enc(m)}/cells/${enc(c.name)}/render?${q}width=1200&height=750&theme=${store.theme}`));
      } catch (e: any) { facts.textContent = e.message; }
    };
    const name = el("input", { type: "text", value: c.name.replace(/[^a-z0-9_]/gi, "_").slice(0, 24), "aria-label": "Instance name", class: "mono small", style: { ...input, width: "140px" } }) as HTMLInputElement;
    const place = el("button", { class: "link", disabled: !this.info?.active, title: this.info?.active ? "Add it to layout/top.pic.yml and rebuild the layout" : "Use this kit in the project first: netlists are built with the project's kit" }, "Place in layout");
    place.addEventListener("click", async () => {
      let s: Record<string, any>;
      try { s = values(); } catch (e: any) { toast(e.message, "err"); return; }
      try {
        const r = await store.hub.post(store.p("/netlist/place"), { name: name.value.trim(), component: c.name, settings: Object.keys(s).length ? s : null });
        toast(`Placed ${r.placed} (${r.component}) in ${r.netlist}${r.note ? `: ${r.note}` : ""}${r.built ? "" : `; the build failed: ${r.error}`}`, r.built ? "ok" : "err", 9000);
      } catch (e: any) { toast(e.message, "err", 10000); }
    });
    const ask = el("button", { class: "link", onclick: () => store.emit("ask", { reference: `pdk:${m}/${c.name}`, description: `cell ${c.name} of ${m}${Object.keys(this.settings).length ? ` with ${JSON.stringify(this.settings)}` : ""}` }) }, "Ask the agent about this");
    box.replaceChildren(el("div", { style: { border: "1px solid var(--rule)", borderRadius: "3px", padding: "14px 16px", margin: "14px 0" } },
      el("div", { class: "actions", style: { alignItems: "baseline", marginTop: "0" } }, el("strong", { style: { fontSize: "16px" } }, c.name), el("span", { class: "muted serif", style: { flex: "1" } }, c.doc),
        el("button", { class: "link", onclick: () => { this.cell = ""; box.replaceChildren(); } }, "Close")),
      el("div", { style: { display: "grid", gridTemplateColumns: "minmax(0, 3fr) minmax(240px, 2fr)", gap: "18px", marginTop: "10px" } },
        el("div", {}, pic, facts),
        el("div", {}, form, el("div", { class: "actions", style: { alignItems: "center" } }, el("button", { class: "link accent", onclick: draw }, "Draw"), ask),
          el("div", { class: "actions", style: { alignItems: "center" } }, el("span", { class: "muted small" }, "as"), name, place)))));
    draw();
    box.scrollIntoView({ block: "nearest" });
  }
}

const thumbBox = { width: "100%", aspectRatio: "336 / 200", display: "grid", placeItems: "center", textAlign: "center" as const, fontSize: "11px" };
