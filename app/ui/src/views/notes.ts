// The project's notes: its Markdown files (README first) with their pictures,
// links between them, and editing in place.

import DOMPurify from "dompurify";
import { marked } from "marked";
import { enc } from "../lib/api";
import { store } from "../lib/store";
import { el, toast } from "../lib/util";

const TEXT = /\.(md|markdown|txt|py|toml|json|csv|log|tex|rs|sh|yaml|yml)$/i;
const SHOWN = /\.(png|jpe?g|gif|webp|svg)$/i;

export class NotesView {
  root = el("div", { class: "page notes" });
  private files: string[] = [];
  private path: string | null = null;
  private text = "";
  private editing = false;

  constructor() {
    store.on("event", (e) => {
      if (e.kind !== "files.changed" || store.tab !== "notes") return;
      const changed: string[] = e.data.files ?? [];
      if (changed.some((f) => /\.md$/i.test(f))) this.list().then(() => this.render());
      if (!this.editing && this.path && changed.includes(this.path)) this.open(this.path);
    });
  }

  /** The Markdown files of the project, README.md first. */
  private async list() {
    const tree: any[] = await store.hub.get(store.p("/files")).catch(() => []);
    const md = tree.filter((f) => !f.dir && /\.(md|markdown)$/i.test(f.path) && !/^(build|results|\.gamma)\//.test(f.path)).map((f) => f.path as string);
    const rank = (p: string) => (/^readme\.md$/i.test(p) ? 0 : p.includes("/") ? 2 : 1);
    this.files = md.sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
  }

  async load() {
    await this.list();
    if (!this.path || !this.files.includes(this.path)) this.path = this.files[0] ?? null;
    if (this.path) await this.open(this.path);
    else this.render();
  }

  async open(path: string) {
    this.path = path;
    this.editing = false;
    this.text = await store.hub.text(store.p(`/file?path=${enc(path)}`)).catch((e) => `Could not read ${path}: ${e.message}`);
    this.render();
  }

  private raw(path: string) { return store.hub.imageUrl(store.p(`/raw?path=${enc(path)}`)); }

  /** A link or picture address in `from`, as a project path (null if it leaves the project or the site). */
  private resolve(from: string, href: string): string | null {
    if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("//") || href.startsWith("#")) return null;
    const parts = from.split("/").slice(0, -1);
    for (const s of href.split("#")[0].split("?")[0].split("/")) {
      if (s === "" || s === ".") continue;
      if (s === "..") { if (!parts.length) return null; parts.pop(); } else parts.push(decodeURIComponent(s));
    }
    return parts.join("/");
  }

  private rendered(): HTMLElement {
    const box = el("article", { class: "markdown" });
    const html = this.path && /\.(md|markdown)$/i.test(this.path) ? marked.parse(this.text, { async: false, gfm: true }) as string
      : `<pre><code>${this.text.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]!)}</code></pre>`;
    box.innerHTML = DOMPurify.sanitize(html, { FORBID_TAGS: ["style", "form", "input"], FORBID_ATTR: ["style"] });
    const from = this.path ?? "";
    for (const img of box.querySelectorAll("img")) {
      const p = this.resolve(from, img.getAttribute("src") ?? "");
      if (p !== null) img.src = this.raw(p);
      img.loading = "lazy";
    }
    for (const a of box.querySelectorAll("a")) {
      const href = a.getAttribute("href") ?? "";
      const p = this.resolve(from, href);
      if (p === null) {
        if (!href.startsWith("#")) { a.target = "_blank"; a.rel = "noopener noreferrer"; }
        continue;
      }
      if (TEXT.test(p)) a.addEventListener("click", (e) => { e.preventDefault(); this.open(p); });
      else if (SHOWN.test(p) || /\.pdf$/i.test(p)) { a.href = this.raw(p); a.target = "_blank"; a.rel = "noopener noreferrer"; }
      else a.addEventListener("click", (e) => { e.preventDefault(); toast(`${p}: open it from the project folder`, "warn", 4000); });
    }
    return box;
  }

  render() {
    if (!this.path) {
      this.root.replaceChildren(el("h1", {}, "Notes"),
        el("p", { class: "muted" }, "This project has no notes yet. A README.md (or any Markdown file) in the project folder shows here."),
        el("button", { class: "link accent", onclick: () => { this.path = "README.md"; this.text = `# ${store.info?.name ?? "Notes"}\n\n`; this.editing = true; this.render(); } }, "Write a README"));
      return;
    }
    const nav = this.files.length > 1
      ? el("nav", { class: "notes-files", "aria-label": "Notes" }, ...this.files.map((f) => el("a", { href: "#", class: f === this.path ? "on" : "", onclick: (e: Event) => { e.preventDefault(); this.open(f); } }, f)))
      : null;
    const head = el("div", { class: "notes-head" }, el("span", { class: "mono muted" }, this.path), el("span", { class: "grow" }),
      this.editing ? null : el("button", { class: "link small", onclick: () => { this.editing = true; this.render(); } }, "Edit"));
    let body: HTMLElement;
    if (this.editing) {
      const ta = el("textarea", { class: "notes-edit", "aria-label": `Edit ${this.path}`, spellcheck: "true" }) as HTMLTextAreaElement;
      ta.value = this.text;
      const save = async () => {
        try {
          await store.hub.putText(store.p(`/file?path=${enc(this.path!)}`), ta.value);
          this.text = ta.value; this.editing = false;
          if (!this.files.includes(this.path!)) await this.list();
          this.render();
          toast(`Saved ${this.path}`, "ok", 2500);
        } catch (e: any) { toast(e.message, "err", 8000); }
      };
      ta.addEventListener("keydown", (e) => { if ((e.metaKey || e.ctrlKey) && e.key === "s") { e.preventDefault(); save(); } });
      body = el("div", { class: "notes-editor" }, ta, el("div", {},
        el("button", { class: "link accent", onclick: save }, "Save"), " ",
        el("button", { class: "link", onclick: () => { this.editing = false; this.render(); } }, "Cancel"),
        el("span", { class: "muted small" }, "  Ctrl/⌘-S saves; the next checkpoint keeps it")));
      setTimeout(() => ta.focus(), 0);
    } else body = this.rendered();
    this.root.replaceChildren(el("div", { class: `notes-wrap${nav ? " with-files" : ""}` }, nav, el("div", { class: "notes-main" }, head, body)));
  }
}
