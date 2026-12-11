// The terminal dock: the person's shell in the project folder, under the
// views, run by the hub on a pseudo-terminal. Any agent harness runs there
// next to the design; the buttons start the ones installed, with gamma's
// tools attached where the harness has an option for it.

import "@xterm/xterm/css/xterm.css";
import { store, css } from "../lib/store";
import { el, toast } from "../lib/util";

interface Harness { id: string; name: string; command: string; attached: boolean }
interface Listing { available: boolean; reason: string | null; terminals: { id: string; title: string; exited: boolean }[]; harnesses: Harness[] }

export class TerminalDock {
  root = el("section", { class: "dock", "aria-label": "Terminal", hidden: "" });
  private screen = el("div", { class: "dock-screen" });
  private buttons = el("span", { class: "dock-run" });
  private state = el("span", { class: "muted small" });
  private term: any = null;
  private fit: any = null;
  private ws: WebSocket | null = null;
  private id = "";
  private listing: Listing | null = null;
  private waiting: (Uint8Array | string)[] = [];

  constructor() {
    this.root.append(
      el("div", { class: "dock-head" },
        el("strong", {}, "Terminal"), this.state, this.buttons, el("span", { class: "grow" }),
        el("button", { class: "link", title: "End this terminal and start a new one", onclick: () => this.restart() }, "New"),
        el("button", { class: "link", title: "Hide the terminal (it keeps running)", onclick: () => this.toggle(false) }, "Hide")),
      this.screen);
    store.on("theme", () => { if (this.term) this.term.options.theme = theme(); });
  }

  get open() { return !this.root.hasAttribute("hidden"); }

  /** Whether this hub runs terminals (one served to other devices does not). */
  async available(): Promise<boolean> {
    this.listing = await store.hub.get<Listing>(store.p("/terminals")).catch(() => null);
    return !!this.listing?.available;
  }

  async toggle(show = !this.open) {
    this.root.toggleAttribute("hidden", !show);
    if (!show) return;
    try { await this.start(); } catch (e: any) { toast(e.message, "err", 8000); }
    this.fit?.fit();
    this.term?.focus();
  }

  /** Type a command into the terminal (opening it first). */
  async run(command: string) {
    await this.toggle(true);
    this.send(new TextEncoder().encode(`${command}\r`));
    this.term?.focus();
  }

  private async restart() {
    if (this.id) await store.hub.del(store.p(`/terminals/${this.id}`)).catch(() => {});
    this.ws?.close();
    this.ws = null; this.id = ""; this.waiting = [];
    this.term?.reset();
    await this.toggle(true);
  }

  /** To the shell; what is typed before the connection is up waits for it. */
  private send(data: Uint8Array | string) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(data);
    else if (this.waiting.length < 4096) this.waiting.push(data);
  }

  private async start() {
    if (!this.term) {
      const [{ Terminal }, { FitAddon }] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit")]);
      this.term = new Terminal({ fontFamily: css("--mono") || "monospace", fontSize: 13, lineHeight: 1.15, cursorBlink: true, scrollback: 8000, theme: theme() });
      this.fit = new FitAddon();
      this.term.loadAddon(this.fit);
      this.term.open(this.screen);
      this.fit.fit();
      this.term.onData((d: string) => this.send(new TextEncoder().encode(d)));
      this.term.onBinary((d: string) => this.send(Uint8Array.from(d, (c) => c.charCodeAt(0))));
      this.term.onResize(({ cols, rows }: { cols: number; rows: number }) => this.send(JSON.stringify({ resize: [cols, rows] })));
      new ResizeObserver(() => { if (this.open) this.fit.fit(); }).observe(this.screen);
    }
    if (this.ws && this.ws.readyState <= WebSocket.OPEN) return;
    if (!this.listing) await this.available();
    this.buttons.replaceChildren(...(this.listing?.harnesses ?? []).map((h) => el("button", {
      class: "link", onclick: () => this.run(h.command),
      title: h.attached ? `Start ${h.name} here with gamma's tools: ${h.command}` : `Start ${h.name} here (it has gamma's tools after \`gamma connect ${h.id}\`)`,
    }, h.name)));
    // the project's terminal that still runs, else a new one
    const live = (await store.hub.get<Listing>(store.p("/terminals"))).terminals.find((t) => !t.exited);
    this.id = live?.id ?? (await store.hub.post(store.p("/terminals"), { cols: this.term.cols, rows: this.term.rows })).id;
    this.term.reset();
    const a = store.hub.addr;
    const ws = new WebSocket(`${a.url.replace(/^http/, "ws")}${store.p(`/terminals/${this.id}/ws`)}${a.token ? `?token=${a.token}` : ""}`);
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      this.state.textContent = "in the project folder";
      ws.send(JSON.stringify({ resize: [this.term.cols, this.term.rows] }));
      for (const data of this.waiting.splice(0)) ws.send(data);
    };
    ws.onmessage = (m) => {
      if (typeof m.data !== "string") this.term.write(new Uint8Array(m.data));
      else if (JSON.parse(m.data).exited) { this.state.textContent = "ended"; this.term.write("\r\n[the shell has ended: New starts another]\r\n"); }
    };
    ws.onclose = () => { if (this.ws === ws) { this.ws = null; if (this.state.textContent !== "ended") this.state.textContent = "disconnected"; } };
    this.ws = ws;
  }
}

function theme() {
  return { background: css("--ground"), foreground: css("--ink"), cursor: css("--accent"), cursorAccent: css("--ground"), selectionBackground: css("--rule") };
}
