// Connect an agent: the harnesses and apps on this computer that gamma gives
// its tools to, one button each, and the entry for any other MCP client. The
// hub does the connecting (it runs the harness's own command, or writes the
// entry into the app's list of servers), so it works the same from the
// desktop app and from a browser tab on this computer.

import { store } from "./lib/store";
import { el, toast } from "./lib/util";

interface Target { id: string; name: string; installed: boolean; connected: boolean | null; does: string; by: "command" | "file"; removable: boolean }
interface Listing { available: boolean; reason: string | null; targets: Target[]; entry: string }

export async function openConnect() {
  if (document.querySelector(".modal.connect")) return;
  let listing: Listing;
  try { listing = await store.hub.get<Listing>("/api/connect"); }
  catch (e: any) { toast(e.message, "err", 8000); return; }
  const close = () => box.remove();
  const rows = el("div", { class: "connect-list" });
  const said = el("p", { class: "small serif connect-said", role: "status" });
  const change = async (t: Target, remove: boolean) => {
    rows.inert = true;
    said.textContent = remove ? `Removing gamma from ${t.name}…` : `Connecting ${t.name}…`;
    try {
      const path = `/api/connect/${encodeURIComponent(t.id)}`;
      const r = remove ? await store.hub.del(path) : await store.hub.post(path);
      said.textContent = r.message;
      render(r.targets);
    } catch (e: any) { said.textContent = e.message; }
    finally { rows.inert = false; }
  };
  const row = (t: Target) => el("div", { class: "connect-row", "data-harness": t.id },
    el("span", { class: "name" }, t.name),
    t.connected ? el("span", { class: "small ok-text" }, "Connected") : !t.installed ? el("span", { class: "small muted" }, "Not installed") : null,
    t.connected
      ? (t.removable ? el("button", { class: "link small", onclick: () => change(t, true) }, "Remove") : null)
      : el("button", { class: "link accent", title: t.does, disabled: !t.installed && t.by === "command", onclick: () => change(t, false) }, "Connect"));
  // the ones installed here first, in gamma's order
  const render = (targets: Target[]) => rows.replaceChildren(...[...targets.filter((t) => t.installed), ...targets.filter((t) => !t.installed)].map(row));
  render(listing.targets);
  const copy = el("button", { class: "link small", onclick: async () => { await navigator.clipboard.writeText(listing.entry).then(() => toast("Copied", "ok", 1500), () => toast("Select the text and copy it", "warn")); } }, "Copy");
  const box = el("div", { class: "modal connect", role: "dialog", "aria-label": "Connect an agent", onclick: (e: Event) => { if (e.target === box) close(); } }, el("div", {},
    el("h2", {}, "Connect an agent"),
    listing.available
      ? el("div", {}, rows, said,
          el("details", { class: "connect-other" }, el("summary", {}, "Another agent"),
            el("p", { class: "small serif muted" }, "Add this to its MCP servers."),
            el("pre", { class: "mono small" }, listing.entry), copy))
      : el("p", { class: "serif" }, listing.reason ?? ""),
    el("div", { style: { textAlign: "right", marginTop: "12px" } }, el("button", { class: "link", onclick: close }, "Close"))));
  box.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } });
  document.body.append(box);
  (box.querySelector("button") as HTMLElement | null)?.focus();
}
