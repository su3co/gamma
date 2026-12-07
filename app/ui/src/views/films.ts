// Films: the chip with light travelling through it, rendered in Blender by
// pic4D. Make a film from the layout (light drawn along the guides) or from a
// simulation's field (the simulated wave), render a quick preview or the
// final film here or on a remote host, watch the frames arrive, play it.

import { store } from "../lib/store";
import { enc } from "../lib/api";
import { el, fmt, fmtTime, toast } from "../lib/util";

const LIVE = new Set(["queued", "staging", "running", "fetching"]);

export class FilmsView {
  root = el("div", { class: "page" });
  private cards = new Map<string, { progress: HTMLElement; bar: HTMLElement; live: HTMLImageElement; status: HTMLElement; reload: () => void }>();
  private data: any = null;

  constructor() {
    store.on("event", (e) => {
      if (e.kind === "film.progress" || e.kind === "film.frame") {
        const c = this.cards.get(e.data.film);
        if (!c) return;
        if (e.kind === "film.progress") {
          c.progress.textContent = `frame ${e.data.rendered} of ${e.data.frames}`;
          (c.bar.firstChild as HTMLElement).style.width = `${(100 * e.data.rendered / Math.max(1, e.data.frames)).toFixed(1)}%`;
        }
        // the newest frame, at most twice a second (a remote render sends one now and then)
        const now = Date.now();
        if (now - Number(c.live.dataset.at || 0) > 500) {
          c.live.dataset.at = String(now);
          c.live.src = store.hub.imageUrl(store.p(`/films/${enc(e.data.film)}/frame?run=${enc(e.data.run)}&n=${e.data.frame}`));
          c.live.style.display = "";
        }
      } else if (e.kind === "film.queued" || e.kind === "film.done" || e.kind === "film.created") {
        if (e.kind === "film.done") {
          if (e.data.status === "failed") toast(`Film ${e.data.film} failed: ${e.data.error ?? ""}`, "err", 12000);
          else if (e.data.status === "done") toast(`Film ${e.data.film}: ${e.data.frames} frames rendered${e.data.host ? ` on ${e.data.host}` : ""}`, "ok", 5000);
        }
        if (store.tab === "films") this.load();
      }
    });
  }

  async load() {
    let d: any;
    try { d = await store.hub.get(store.p("/films")); } catch (e: any) { this.root.replaceChildren(el("h1", {}, "Films"), el("p", { class: "serif" }, e.message)); return; }
    this.data = d;
    this.cards.clear();
    const tools: string[] = [];
    tools.push(d.pic4d ? "pic4D is installed" : "pic4D is not installed");
    tools.push(d.blender?.path ? `Blender ${d.blender.version ?? ""} is installed` : "Blender is not installed");
    tools.push(d.ffmpeg ? "ffmpeg makes the video" : "without ffmpeg the render is frames only");
    const missing = !d.pic4d || !d.blender?.path;
    this.root.replaceChildren(
      el("h1", {}, "Films"),
      el("p", { class: "lede" }, "The chip with light travelling through it, rendered in Blender by pic4D: the simulated wave where a run recorded a field, pulses along the guides where it did not. A preview takes seconds on a GPU; check the framing and the light before the final film."),
      el("p", { class: "serif" }, tools.join("; ") + ".",
        missing ? el("span", {}, " Install pic4D in the project's Python environment (", el("code", { class: "mono small" }, "pip install \"pic4d @ git+https://github.com/su3co/pic4D\""), ") and Blender 4.2 or later, or render on a remote host that has them.") : null),
      this.newForm(d),
      ...(d.films.length ? d.films.map((f: any) => this.card(f, d)) : [el("p", { class: "serif muted" }, "This project has no films yet. Make one above, or ask the agent: it has the film tools and pic4D's skill.")]),
    );
  }

  private newForm(d: any): HTMLElement {
    const name = el("input", { type: "text", placeholder: "name", "aria-label": "Film name", class: "mono small", style: { width: "140px", background: "var(--ground-2)", border: "1px solid var(--rule)", borderRadius: "3px", padding: "2px 6px" } }) as HTMLInputElement;
    const light = el("select", { "aria-label": "Light", class: "mono small" },
      el("option", { value: "" }, "light along the guides"),
      ...d.simulations.map((s: string) => el("option", { value: s }, `simulated field of ${s}`))) as HTMLSelectElement;
    const style = el("select", { "aria-label": "Style", class: "mono small" }, ...d.styles.map((s: string) => el("option", { value: s }, s))) as HTMLSelectElement;
    const camera = el("select", { "aria-label": "Camera", class: "mono small" }, ...d.cameras.map((s: string) => el("option", { value: s }, s))) as HTMLSelectElement;
    const make = el("button", { class: "link accent" }, "Make film");
    make.addEventListener("click", async () => {
      if (!name.value.trim()) { name.focus(); return; }
      try {
        await store.hub.post(store.p("/films"), { name: name.value.trim(), field: light.value || null, style: style.value, camera: camera.value });
        toast(`Film ${name.value.trim()} made: films/${name.value.trim()}.toml`, "ok", 3000);
        this.load();
      } catch (e: any) { toast(e.message, "err", 10000); }
    });
    return el("div", { class: "actions", style: { alignItems: "center" } }, el("span", { class: "muted small" }, "New film"), name, light, style, camera, make);
  }

  private card(f: any, d: any): HTMLElement {
    const runs: any[] = f.runs ?? [];
    const job = (d.jobs ?? []).filter((j: any) => j.film === f.name).pop();
    const active = job && LIVE.has(job.status) ? job : null;
    const box = el("div");
    const desc = [f.scene, f.field ? `field of ${f.field}` : "light along the guides", f.style ?? "dark", f.size ?? "1280x720", `${f.seconds ?? 6} s`, f.camera ?? "orbit"].join(" · ");
    const quality = el("select", { "aria-label": "Quality", class: "mono small" },
      el("option", { value: "preview" }, "preview (640×360, 2 s)"),
      el("option", { value: "final" }, `final (${f.size ?? "1280x720"}, ${f.seconds ?? 6} s)`)) as HTMLSelectElement;
    const host = el("select", { "aria-label": "Where", class: "mono small" },
      el("option", { value: "" }, "this machine"), ...d.remotes.map((r: string) => el("option", { value: r }, r))) as HTMLSelectElement;
    const render = el("button", { class: "link accent", disabled: !!active }, "Render");
    const cancel = el("button", { class: "link", style: { display: active ? "" : "none" } }, "Cancel");
    const status = el("span", { class: "muted small mono" });
    const progress = el("span", { class: "mono small" });
    const bar = el("div", { class: "bar", style: { width: "220px", display: active ? "" : "none" } }, el("div", { style: { width: active ? `${(100 * active.rendered / Math.max(1, active.frames)).toFixed(1)}%` : "0%" } }));
    const live = el("img", { alt: `Newest frame of ${f.name}`, style: { maxWidth: "100%", maxHeight: "300px", borderRadius: "3px", display: "none", marginTop: "10px" } }) as HTMLImageElement;
    render.addEventListener("click", async () => {
      try {
        const j = await store.hub.post(store.p(`/films/${enc(f.name)}/render`), { quality: quality.value, host: host.value || null });
        status.textContent = `queued ${j.id}: ${j.frames} frames`;
        render.setAttribute("disabled", "");
        cancel.style.display = ""; bar.style.display = "";
      } catch (e: any) { toast(e.message, "err", 12000); }
    });
    cancel.addEventListener("click", async () => {
      const j = (this.data?.jobs ?? []).filter((x: any) => x.film === f.name).pop() ?? active;
      const id = j?.id ?? (await store.hub.get(`/api/films/jobs?project=${store.project}`)).filter((x: any) => x.film === f.name && LIVE.has(x.status)).pop()?.id;
      if (id) store.hub.post(`/api/films/jobs/${enc(id)}/cancel`).catch((e) => toast(e.message, "err"));
    });
    if (active) {
      status.textContent = `${active.status} (${active.quality}${active.host ? ` on ${active.host}` : ""})`;
      progress.textContent = `frame ${active.rendered} of ${active.frames}`;
      if (active.last_frame) { live.src = store.hub.imageUrl(store.p(`/films/${enc(f.name)}/frame?run=${enc(active.run)}&n=${active.last_frame}`)); live.style.display = ""; }
    } else if (job?.status === "failed") {
      status.textContent = "the last render failed";
      box.append(el("pre", { class: "mono small muted", style: { whiteSpace: "pre-wrap", maxHeight: "160px", overflow: "auto" } }, job.error ?? ""));
    }
    const player = el("div", { style: { marginTop: "12px" } });
    const withFrames = runs.filter((r) => r.frames_on_disk > 0);
    const runSel = el("select", { "aria-label": "Render", class: "mono small", style: { display: withFrames.length > 1 ? "" : "none" } },
      ...withFrames.slice().reverse().map((r) => el("option", { value: r.id }, `${r.id} · ${r.quality ?? ""} · ${r.frames_on_disk} frames${r.video ? " · video" : ""}`))) as HTMLSelectElement;
    const show = () => { const r = withFrames.find((x) => x.id === runSel.value) ?? withFrames[withFrames.length - 1]; player.replaceChildren(); if (r) play(player, f.name, r); };
    runSel.onchange = show;
    const ask = el("button", { class: "link small", onclick: () => store.emit("ask", { reference: `film:${f.name}`, description: `film ${f.name} (${desc})` }) }, "Ask the agent about this");
    box.append(
      el("div", { class: "actions", style: { alignItems: "center" } }, quality, host, render, cancel, bar, progress, status),
      live, el("div", { class: "actions", style: { alignItems: "center" } }, runSel, ask), player);
    show();
    this.cards.set(f.name, { progress, bar, live, status, reload: () => this.load() });
    return el("div", {}, el("h2", {}, f.name), el("p", { class: "muted mono small" }, desc), f.description ? el("p", { class: "serif" }, f.description) : el("span"),
      f.scene_exists ? box : el("p", { class: "serif" }, `The scene file ${f.scene} is missing: make the film again.`));
  }
}

/** A render: the video where this window plays MP4, else its frames as a flipbook. */
function play(box: HTMLElement, film: string, r: any) {
  const info = el("p", { class: "muted small mono" }, [r.settings ? `${r.settings.size} · ${r.settings.fps} fps · ${r.settings.style}` : "", r.seconds ? `rendered in ${fmtTime(r.seconds)}${r.host ? ` on ${r.host}` : ""}` : "", r.field ? `field: ${r.field.simulation} run ${r.field.run}, ${r.field.component} at ${fmt(r.field.wavelength_nm, 1)} nm` : "light along the guides (illustration)"].filter(Boolean).join(" · "));
  const canMp4 = !!document.createElement("video").canPlayType('video/mp4; codecs="avc1.640028"');
  if (r.video && canMp4) {
    const v = el("video", { controls: true, loop: true, muted: true, autoplay: true, playsinline: true, "aria-label": `Film ${film}`, style: { maxWidth: "100%", maxHeight: "62vh", borderRadius: "3px", background: "#000" } }) as HTMLVideoElement;
    v.src = store.hub.imageUrl(store.p(`/films/${enc(film)}/video?run=${enc(r.id)}`));
    box.append(v, info);
    return;
  }
  const first = r.first_frame ?? 1, last = r.last_frame ?? first;
  const fps = r.settings?.fps ?? 24;
  const img = el("img", { alt: `Film ${film}`, style: { maxWidth: "100%", maxHeight: "62vh", borderRadius: "3px", background: "#000", display: "block" } }) as HTMLImageElement;
  const slider = el("input", { type: "range", min: String(first), max: String(last), value: String(r.poster ?? first), "aria-label": "Frame", style: { width: "260px" } }) as HTMLInputElement;
  const label = el("span", { class: "mono small muted" });
  const url = (n: number) => store.hub.imageUrl(store.p(`/films/${enc(film)}/frame?run=${enc(r.id)}&n=${n}`));
  const cache = new Map<number, HTMLImageElement>();
  const at = (n: number) => { img.src = url(n); label.textContent = `frame ${n} of ${last}`; slider.value = String(n); };
  let timer: number | undefined;
  const toggle = el("button", { class: "link" }, "Play");
  toggle.addEventListener("click", () => {
    if (timer) { clearInterval(timer); timer = undefined; toggle.textContent = "Play"; return; }
    // load every frame first so the flipbook does not stutter
    for (let n = first; n <= last; n++) if (!cache.has(n)) { const im = new Image(); im.src = url(n); cache.set(n, im); }
    toggle.textContent = "Pause";
    let n = Number(slider.value);
    timer = window.setInterval(() => { if (!img.isConnected) { clearInterval(timer); return; } n = n >= last ? first : n + 1; at(n); }, 1000 / fps);
  });
  slider.oninput = () => at(Number(slider.value));
  at(Number(slider.value));
  box.append(img, el("div", { class: "actions", style: { alignItems: "center" } }, toggle, slider, label,
    r.video ? el("span", { class: "muted small" }, "(this window cannot play the MP4; the video is in the render's folder)") : null), info);
}
