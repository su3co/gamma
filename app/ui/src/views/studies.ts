// Studies of the other engines: atomsim (structures and MEMS) and
// electronsim (electronic circuits). What each study file contains, a run
// through the engine's program, and tables and plots of the results.

import { store } from "../lib/store";
import { enc } from "../lib/api";
import { debounce, el, fmt, toast } from "../lib/util";
import { MapView, canvasFromImageData } from "../lib/plot";
import { paintMap } from "../lib/colormap";
import { renderSummary } from "./circuit";

const ABOUT: Record<string, string> = {
  dft: "crystal and film materials with Quantum ESPRESSO and phonopy",
  atomsim: "structures and MEMS: mechanics, modes, electrostatic actuation, piezoelectricity, heat, acoustics",
  electronsim: "electronic circuits: SPICE analyses, transmission lines, S-parameter blocks",
};

export class StudiesView {
  root = el("div", { class: "page" });
  private status = new Map<string, HTMLElement>();
  constructor() {
    store.on("event", (e) => {
      if (e.kind === "study.started") { const s = this.status.get(e.data.study); if (s && e.actor !== "person") s.textContent = `running (${e.actor})…`; }
      else if (e.kind === "study.done" && e.actor !== "person" && store.tab === "studies") this.load();
    });
  }
  async load() {
    const c = await store.hub.get(store.p("/studies")).catch(() => null);
    const engines: any[] = c?.engines ?? [];
    // the GPUs of the machine gamma runs on (cuda:0, vulkan:0, metal:0, ...)
    const gpus: string[] = c?.gpus ?? [];
    const installed = (name: string) => engines.find((e) => e.engine === name)?.available;
    const items: HTMLElement[] = [];
    for (const k of c?.studies ?? []) {
      const v = await store.hub.get(store.p(`/studies/${enc(k.name)}`)).catch((e) => ({ error: e.message }));
      const box = el("div");
      items.push(el("h2", {}, k.name), el("p", { class: "muted mono small" }, `${k.file} · ${k.engine}${k.device ? " · " + k.device : ""}`), k.description ? el("p", { class: "serif" }, k.description) : el("span"), box);
      if (v.error) { box.append(el("p", { class: "serif" }, v.error)); continue; }
      const view = v.view ?? {};
      if (!view.recognised) { box.append(el("p", { class: "serif" }, `gamma cannot read this study file${view.keys ? ` (top-level keys: ${view.keys.join(", ")})` : ""}.`)); continue; }
      const status = el("span", { class: "muted small mono" });
      this.status.set(k.name, status);
      const results = el("div");
      const can = installed(k.engine);
      const device = el("select", { class: "mono small", "aria-label": "Device", title: "Device of the run" },
        el("option", { value: "" }, k.device ? `${k.device} (the study's own)` : "automatic"), ...["cpu", "auto", ...gpus].filter((d) => d !== k.device).map((d) => el("option", { value: d }, d)));
      const run = el("button", { class: "link accent", disabled: !can, title: can ? "" : `${k.engine} is not installed` }, "Run");
      run.addEventListener("click", async () => {
        const t0 = Date.now();
        const tick = window.setInterval(() => (status.textContent = `running… ${((Date.now() - t0) / 1000).toFixed(0)} s`), 500);
        status.textContent = "starting…";
        run.disabled = true;
        try {
          const r = await store.hub.post(store.p(`/studies/${enc(k.name)}/run`), k.engine === "atomsim" && device.value ? { device: device.value } : {});
          status.textContent = `done in ${fmt(r.info?.seconds ?? 0, 2)} s (${r.run})`;
          renderSummary(results, r.summary);
          fieldMaps(results, k.name, r.run, r.fields);
          if (r.optics) materialForm(results, k.name, r.run);
        } catch (e: any) { status.textContent = ""; toast(e.message, "err", 12000); }
        finally { clearInterval(tick); run.disabled = false; }
      });
      box.append(
        el("div", { class: "grid2" }, ...(k.engine === "atomsim" ? structure(k.name, view) : k.engine === "dft" ? crystal(view) : netlist(view))),
        el("div", { class: "actions" }, run, k.engine === "atomsim" ? device : null, status),
        results);
      const last = await store.hub.get(store.p(`/studies/${enc(k.name)}/results`)).catch(() => null);
      if (last?.summary) { status.textContent = `latest run ${last.run}${last.info?.seconds !== undefined ? ` · ${fmt(last.info.seconds, 2)} s` : ""}${last.info?.device ? ` · ${last.info.device}` : ""}`; renderSummary(results, last.summary); fieldMaps(results, k.name, last.run, last.fields); if (last.optics) materialForm(results, k.name, last.run); }
    }
    const state = engines.map((e) => `${e.engine} ${e.available ? (e.version ?? "") + " is installed" : "is not installed"} (${ABOUT[e.engine] ?? ""})`).join("; ");
    const missing = engines.filter((e) => !e.available).map((e) => e.engine);
    this.root.replaceChildren(
      el("h1", {}, "Studies"),
      el("p", { class: "lede" }, "Study the chip’s structures, electronics and materials. A DFT optical run can supply the material for a lightsim simulation."),
      el("p", { class: "serif" }, state ? state + "." : "", missing.length ? ` To run missing engines, install ${missing.map(m => m === "dft" ? "Quantum ESPRESSO and gamma-pic[dft]" : m).join(", ")} in the project environment.` : ""),
      ...(items.length ? items : [el("p", { class: "serif muted" }, "This project has no studies. Add one under [[study]] in gamma.toml: engine = \"atomsim\" with a JSON study file, or engine = \"electronsim\" with a SPICE netlist, or engine = \"dft\" with a TOML material study.")]));
  }
}

const row = (a: string, b: string) => el("tr", {}, el("td", {}, a), el("td", { class: "mono small" }, b));

function crystal(v: any): HTMLElement[] {
  const s = v.structure;
  const source = s.file ?? [s.element, s.prototype, s.a_angstrom && `${s.a_angstrom} Å`].filter(Boolean).join(" · ");
  return [el("table", { class: "data" }, row("Structure", source), row("Calculations", v.calculations.join(", ")),
    s.vacuum_angstrom ? row("Slab vacuum", `${s.vacuum_angstrom} Å`) : null,
    v.settings?.k_grid ? row("k-grid", v.settings.k_grid.join(" × ")) : null)];
}

function materialForm(box: HTMLElement, study: string, run: string) {
  const reference = (store.stack?.wavelength_um ?? 1.55) * 1000;
  const name = el("input", { value: study, required: true, "aria-label": "Material name" });
  const limit = (n: number) => el("input", { type: "number", min: "0", step: "any", required: true, value: String(n), style: {width: "6em"} });
  const low = limit(Math.round(reference * 0.8)), high = limit(Math.round(reference * 1.15));
  const submit = el("button", { type: "submit", class: "link accent" }, "Use as material");
  const status = el("span", { class: "mono small", role: "status" });
  const form = el("form", { class: "actions" }, el("label", {}, "Stack material ", name),
    el("label", {}, "From (nm) ", low), el("label", {}, "To (nm) ", high), submit, status);
  form.onsubmit = async e => {
    e.preventDefault();
    submit.disabled = true;
    status.textContent = "Fitting…";
    try {
      const result = await store.hub.post(store.p(`/studies/${enc(study)}/material`),
        { run, material: name.value, min_nm: low.valueAsNumber, max_nm: high.valueAsNumber });
      status.textContent = `Saved ${result.material} · RMS error in ε ${fmt(result.fit.rms_epsilon, 5)}`;
    } catch (e: any) { status.textContent = e.message; }
    finally { submit.disabled = false; }
  };
  box.append(form);
}

const PLANES: [string, string][] = [["z", "x-y plane"], ["y", "x-z plane"], ["x", "y-z plane"]];

/** Cuts through the fields an atomsim run kept on its grid: which field,
 * which of its modes, which part of a vector, and the plane. */
function fieldMaps(box: HTMLElement, study: string, run: string, fields: any[] | undefined) {
  if (!fields?.length) return;
  const c = el("canvas", { "aria-label": `Fields of ${study}` });
  const select = (label: string, options: [string, string][]) => el("select", { "aria-label": label, class: "mono small" }, ...options.map(([v, t]) => el("option", { value: v }, t))) as HTMLSelectElement;
  // the displacement or the mode shapes first: what one looks at
  const order = [...fields].sort((a, b) => Number(["material", "fill"].includes(a.name)) - Number(["material", "fill"].includes(b.name)));
  const field = select("Field", order.map((f) => [f.name, f.name.replace(/_/g, " ")]));
  const index = select("Mode", []);
  const part = select("Part", []);
  const normal = select("Plane", PLANES);
  const pos = el("input", { type: "range", min: "0", max: "0", value: "0", "aria-label": "Position of the cut", style: { width: "110px" } }) as HTMLInputElement;
  const info = el("span", { class: "mono small muted" });
  box.append(el("div", { class: "figure tall", style: { marginTop: "12px" } }, el("div", { class: "cap", style: { display: "flex", gap: "10px", alignItems: "center", flexWrap: "wrap" } }, "Fields", field, index, part, normal, pos, info), c));
  const view = new MapView(c);
  const meta = () => fields.find((f) => f.name === field.value);
  const planes = () => { const n = meta().size["xyz".indexOf(normal.value)]; pos.max = String(n - 1); pos.value = String(Math.floor(n / 2)); };
  const options = () => {
    const f = meta();
    index.replaceChildren(...Array.from({ length: f.count }, (_, i) => el("option", { value: String(i) }, `mode ${i + 1}`)));
    index.style.display = f.count > 1 ? "" : "none";
    part.replaceChildren(...f.parts.map((p: string) => el("option", { value: p }, p)));
    part.style.display = f.parts.length > 1 ? "" : "none";
    planes();
  };
  let fit = true;
  const load = async () => {
    try {
      const s = await store.hub.get(store.p(`/studies/${enc(study)}/field?run=${enc(run)}&field=${enc(field.value)}&index=${index.value || 0}&part=${enc(part.value)}&normal=${normal.value}&position=${pos.value}`));
      const [nu, nv] = [s.u.length, s.v.length];
      const data = new Float32Array(nu * nv);
      for (let iv = 0; iv < nv; iv++) for (let iu = 0; iu < nu; iu++) { const x = s.values[iv][iu]; data[iu * nv + iv] = x === null ? NaN : x; }
      const kind = ["material", "fill"].includes(s.field) ? "material" : s.min !== null && s.min < 0 ? "diverging" : "intensity";
      view.image = canvasFromImageData(paintMap(data, nu, nv, kind, store.theme === "dark"));
      view.extent = [s.u[0] * 1e6, s.v[0] * 1e6, s.u[nu - 1] * 1e6, s.v[nv - 1] * 1e6];
      const unit = s.unit ? " " + s.unit : "";
      info.textContent = `${s.normal} = ${fmt(s.at * 1e6, 3)} µm · ` + (s.max === null ? "outside the structure" : `${fmt(s.min, 3)} to ${fmt(s.max, 3)}${unit} · largest at ${s.axes[0]} = ${fmt(s.peak[s.axes[0]] * 1e6, 3)}, ${s.axes[1]} = ${fmt(s.peak[s.axes[1]] * 1e6, 3)} µm`);
      if (fit) { view.fit(64); fit = false; } else view.draw();
    } catch (e: any) { info.textContent = e.message; }
  };
  field.onchange = () => { options(); fit = true; load(); };
  normal.onchange = () => { planes(); fit = true; load(); };
  index.onchange = part.onchange = load;
  pos.oninput = debounce(load, 60);
  options();
  load();
}

/** An atomsim study: what is solved, on which grid, of which bodies. */
function structure(name: string, v: any): HTMLElement[] {
  const g = v.grid ?? {};
  const size = Array.isArray(g.min) && Array.isArray(g.max) ? g.max.map((m: number, i: number) => fmt((m - g.min[i]) * 1e6, 1)).join(" × ") + " µm" : "";
  const cell = Array.isArray(g.cell) ? g.cell.map((c: number) => fmt(c * 1e6, 2)).join(" × ") + " µm" : typeof g.cell === "number" ? fmt(g.cell * 1e6, 2) + " µm" : "";
  const count = new Map<string, number>();
  for (const b of v.bodies ?? []) count.set(b.material, (count.get(b.material) ?? 0) + 1);
  const settings = Object.entries(v.settings ?? {}).filter(([k]) => k !== "type").map(([k, x]) => `${k.replace(/_/g, " ")} ${typeof x === "number" ? fmt(x as number, 4) : x}`).join(" · ");
  return [
    el("div", {}, el("table", { class: "data" }, el("tr", {}, el("th", {}, "Study"), el("th", {}, String(v.study ?? ""))),
      settings ? row("settings", settings) : null, size ? row("region", size) : null, cell ? row("largest cell", cell) : null,
      row("constraints and loads", `${v.fixed ?? 0} fixed regions · ${v.loads ?? 0} loads`),
      (v.terminals ?? []).length ? row("terminals", v.terminals.join(", ")) : null)),
    el("div", {}, el("table", { class: "data" }, el("tr", {}, el("th", {}, "Material"), el("th", {}, "Bodies")),
      ...[...count.entries()].map(([m, n]) => el("tr", { "data-click": "1", onclick: () => store.select({ reference: `study:${name}/${m}`, description: `material ${m} of study ${name} (${n} bodies)`, data: { material: m, bodies: n } }) }, el("td", { class: "mono" }, String(m)), el("td", { class: "num" }, String(n)))))),
  ];
}

/** An electronsim study: the netlist's elements and its analyses. */
function netlist(v: any): HTMLElement[] {
  const list = (title: string, xs: string[]) => (xs ?? []).length ? el("p", { class: "small" }, el("span", { class: "muted" }, title + " "), el("span", { class: "mono" }, xs.join("   "))) : null;
  return [
    el("div", {}, el("p", { class: "small" }, v.title ?? ""), el("table", { class: "data" }, el("tr", {}, el("th", {}, "Elements"), el("th", {}, "Count")),
      ...(v.elements ?? []).map((e: any) => el("tr", {}, el("td", {}, e.kind), el("td", { class: "num" }, String(e.count)))))),
    el("div", {}, el("table", { class: "data" }, el("tr", {}, el("th", {}, "Analyses")), ...(v.analyses ?? []).map((a: string) => el("tr", {}, el("td", { class: "mono" }, a)))),
      list("subcircuits", v.subcircuits), list("models", v.models), list("includes", v.includes), list("parameters", v.parameters)),
  ];
}
