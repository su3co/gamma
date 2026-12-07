// Projects as one file (.gm): export the open project, import one from a file.
// In the desktop app an export is written to the Downloads folder by the hub;
// in a browser (any device) it is downloaded, and an import is uploaded.

import { inTauri } from "./api";
import { store } from "./store";
import { el, toast } from "./util";

const mb = (b: number) => (b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b >= 1e6 ? `${(b / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1e3))} kB`);

/** The export dialog: what goes into the file, with sizes, then write or download it. */
export async function exportProject() {
  let sz: any;
  try { sz = await store.hub.get(store.p("/export")); } catch (e: any) { toast(e.message, "err", 8000); return; }
  const box = (checked: boolean, disabled = false) => { const c = el("input", { type: "checkbox" }) as HTMLInputElement; c.checked = checked; c.disabled = disabled; return c; };
  const build = box(sz.build.files > 0, !sz.build.files), results = box(false, !sz.results.files), history = box(!!sz.history, !sz.history);
  const close = () => modal.remove();
  const go = async () => {
    const opts = { build: build.checked, results: results.checked, history: history.checked };
    close();
    if (inTauri()) {
      toast("Writing the project file…", "ok", 3000);
      try { const v = await store.hub.post(store.p("/export"), opts); toast(`Saved ${v.path} (${mb(v.bytes)})`, "ok", 12000); }
      catch (e: any) { toast(e.message, "err", 8000); }
    } else {
      const q = new URLSearchParams(Object.entries(opts).map(([k, v]) => [k, v ? "1" : "0"]));
      const a = el("a", { href: store.hub.imageUrl(store.p(`/export.gm?${q}`)), download: "" }) as HTMLAnchorElement;
      document.body.append(a); a.click(); a.remove();
      toast("Preparing the download…", "ok", 4000);
    }
  };
  const row = (c: HTMLInputElement, label: string, size: string) => el("label", { class: "row", style: { cursor: c.disabled ? "default" : "pointer" } }, el("span", {}, c, " ", label), el("span", { class: "mono small muted" }, size));
  const modal = el("div", { class: "modal", role: "dialog", "aria-label": "Export project", onclick: (e: Event) => { if (e.target === modal) close(); } }, el("div", {},
    el("h2", {}, "Export project"),
    el("p", { class: "small serif muted" }, "One .gm file that gamma opens on any machine."),
    el("div", { class: "row" }, el("span", {}, "Project files"), el("span", { class: "mono small muted" }, `${sz.project.files} · ${mb(sz.project.bytes)}`)),
    row(build, "Generated files (GDS, specs)", sz.build.files ? `${sz.build.files} · ${mb(sz.build.bytes)}` : "none"),
    row(results, "Full results (fields, raw outputs)", sz.results.files ? `${sz.results.files} · ${mb(sz.results.bytes)}` : "none"),
    row(history, "History", sz.history ? `${sz.checkpoints} checkpoints` : "none"),
    el("div", { style: { display: "flex", gap: "16px", marginTop: "14px" } },
      el("button", { class: "link accent", onclick: go }, inTauri() ? "Save to Downloads" : "Download"),
      el("button", { class: "link", onclick: close }, "Cancel"))));
  document.body.append(modal);
}

/** Upload a .gm file to the hub, which unpacks it into the projects folder; returns the project. */
export async function importFile(file: File): Promise<any> {
  const r = await fetch(store.hub.imageUrl(`/api/import/upload?name=${encodeURIComponent(file.name)}`), { method: "POST", body: file, headers: { "Content-Type": "application/octet-stream" } });
  const v = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(v.error ?? `${r.status} ${r.statusText}`);
  return v;
}

/** A button that picks a .gm file and imports it. */
export function importButton(onProject: (p: any) => void, label = "Import a project file (.gm)") {
  const input = el("input", { type: "file", accept: ".gm", style: { display: "none" } }) as HTMLInputElement;
  input.addEventListener("change", async () => {
    const f = input.files?.[0];
    if (!f) return;
    toast(`Importing ${f.name}…`, "ok", 3000);
    try { onProject(await importFile(f)); } catch (e: any) { toast(e.message, "err", 9000); }
    input.value = "";
  });
  return el("span", {}, input, el("button", { class: "link", onclick: () => input.click() }, label));
}

/** The notice of a project imported from a file: its scripts run when you build, until you trust it. */
export function importedChip(project: any) {
  if (!project.imported) return null;
  const chip: HTMLElement = el("button", {
    class: "link small imported", title: `Imported from ${project.imported.file ?? "a file"}: automatic builds are off, so its scripts run only when you build. Click to turn them on.`,
    onclick: async () => {
      if (!confirm("Turn on automatic builds for this imported project? Its scripts will then run whenever its files change.")) return;
      try { await store.hub.post(store.p("/autobuild"), { on: true }); chip.remove(); toast("Automatic builds are on", "ok", 3000); }
      catch (e: any) { toast(e.message, "err"); }
    },
  }, "imported");
  return chip;
}
