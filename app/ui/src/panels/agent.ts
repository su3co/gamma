// The conversation with the agent working in the project: Claude Code, Codex,
// or any agent that speaks the Agent Client Protocol (omp, OpenCode, Gemini CLI,
// Goose, ...). The questions an ACP agent asks before a tool call are answered here.

import { store } from "../lib/store";
import { el, toast } from "../lib/util";

export class AgentPanel {
  root = el("div", { class: "agent" });
  log = el("div", { class: "log", "aria-live": "polite", "aria-label": "Conversation" });
  input = el("textarea", { placeholder: "Ask the agent to design, simulate or explain…", title: "Enter sends, Shift-Enter starts a new line", "aria-label": "Message to the agent" }) as HTMLTextAreaElement;
  chips = el("div", { class: "chips" });
  status = el("span", { class: "muted small" });
  provider = el("select", { "aria-label": "Agent", style: { background: "var(--ground-2)", border: "1px solid var(--rule)", borderRadius: "3px", font: "12px var(--mono)" } }) as HTMLSelectElement;
  refs: { reference: string; description: string }[] = [];
  private live: HTMLElement | null = null;
  private plan: HTMLElement | null = null;
  private asks = new Map<string, HTMLElement>();
  private asking = new Set<string>();
  private stderr: string[] = [];
  private seen = new Set<number>();

  constructor(private openChat: () => void) {
    const form = el("form", {}, this.chips, this.input, el("div", { style: { display: "flex", justifyContent: "space-between", alignItems: "center" } }, this.status, el("button", { class: "link accent", type: "submit" }, "Send")));
    form.addEventListener("submit", (e) => { e.preventDefault(); this.send(); });
    this.input.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); this.send(); } });
    this.root.append(el("div", { class: "head" }, el("h2", {}, "Agent"), this.provider, el("span", { class: "grow" }),
      el("button", { class: "link small", onclick: () => this.start(), title: "Start a new session" }, "New session"),
      el("button", { class: "link small", onclick: () => store.hub.post(store.p("/agent/stop")).catch(() => {}) }, "Stop")), this.log, form);
    store.on("event", (e) => this.onEvent(e));
    store.on("ask", (s) => { this.addRef(s); this.focus(); });
    this.provider.addEventListener("change", () => localStorage.setItem("gamma-agent", this.provider.value));
  }

  focus() {
    this.openChat();
    this.input.focus();
  }

  async init() {
    const v = await store.hub.get(store.p("/agent")).catch(() => null);
    const prov: any[] = v?.providers ?? [];
    const opt = (p: any) => el("option", { value: p.id, disabled: !p.installed, title: p.command ? `${p.command} (Agent Client Protocol)` : "" }, `${p.name}${p.installed ? "" : " (not installed)"}`);
    const own = prov.filter((p) => p.protocol !== "acp");
    const acp = prov.filter((p) => p.protocol === "acp").sort((a, b) => Number(b.installed) - Number(a.installed));
    this.provider.replaceChildren(...own.map(opt), ...(acp.length ? [el("optgroup", { label: "Agent Client Protocol" }, ...acp.map(opt))] : []));
    const saved = prov.find((p) => p.id === localStorage.getItem("gamma-agent") && p.installed);
    const inst = prov.find((p) => p.id === v?.session?.provider) ?? saved ?? prov.find((p) => p.installed);
    if (inst) this.provider.value = inst.id;
    this.asking = new Set(v?.session?.asking ?? []);
    this.status.textContent = v?.session ? `${v.session.provider} session ${v.session.busy ? "working" : "ready"}` : inst ? "no session yet" : "no agent found on PATH";
    const past = await store.hub.get(store.p("/events?kinds=agent.message,agent.tool,agent.started,agent.result,agent.plan,agent.permission,agent.permission_answered,agent.turn_end&limit=300")).catch(() => []);
    this.log.replaceChildren(); this.asks.clear(); this.plan = null;
    for (const e of past) this.onEvent(e);
    // questions of a session that has gone
    for (const [r, m] of this.asks) if (!this.asking.has(r) && m.querySelector("button")) this.answered(r, null, "not answered");
    if (this.asking.size) this.status.textContent = "the agent is waiting for an answer";
    if (!past.length) this.log.append(el("div", { class: "msg system" }, "The agent works in this project's folder with gamma's tools. Its edits show up in the viewers as it makes them; every turn ends in a checkpoint."));
  }

  addRef(s: { reference: string; description: string }) {
    if (!this.refs.find((r) => r.reference === s.reference)) this.refs.push({ reference: s.reference, description: s.description });
    this.renderChips();
  }
  renderChips() {
    this.chips.replaceChildren(...this.refs.map((r) => el("span", { class: "mono", style: { color: "var(--select)" } }, r.reference, " ", el("button", { class: "link small", "aria-label": `Remove ${r.reference}`, onclick: (e: Event) => { e.preventDefault(); this.refs = this.refs.filter((x) => x !== r); this.renderChips(); } }, "×"))));
  }

  private starting: Promise<unknown> | null = null;

  async start() {
    // an ACP agent can take a while to start; a message sent meanwhile waits for it
    this.status.textContent = `starting ${this.provider.selectedOptions[0]?.textContent ?? this.provider.value}…`;
    const p = store.hub.post(store.p("/agent/start"), { provider: this.provider.value });
    this.starting = p;
    try { await p; }
    catch (e: any) { this.status.textContent = "no session"; toast(e.message, "err", 12000); }
    finally { if (this.starting === p) this.starting = null; }
  }

  async send() {
    let text = this.input.value.trim();
    if (!text) return;
    if (this.refs.length) text += "\n\nSelected in gamma:\n" + this.refs.map((r) => `- ${r.reference}: ${r.description}`).join("\n");
    this.input.value = ""; this.refs = []; this.renderChips();
    try {
      if (this.starting) await this.starting.catch(() => {});
      const st = await store.hub.get(store.p("/agent"));
      if (!st.session) { await this.start(); if (!(await store.hub.get(store.p("/agent"))).session) return; }
      await store.hub.post(store.p("/agent/send"), { text });
      this.status.textContent = "working…";
    } catch (e: any) { toast(e.message, "err", 8000); }
  }

  private msg(cls: string, text: string) {
    const m = el("div", { class: `msg ${cls}` });
    // object references become chips that select the object; bold and code as such
    m.append(...inline(text));
    if (cls === "thinking") {
      // long thoughts fold to a few lines; a click shows them whole
      m.title = "Click to show or fold the agent's thoughts";
      m.addEventListener("click", () => m.classList.toggle("open"));
    }
    this.log.append(m);
    this.log.scrollTop = this.log.scrollHeight;
    return m;
  }

  onEvent(e: any) {
    if (e.seq && this.seen.has(e.seq)) return;
    if (e.seq) this.seen.add(e.seq);
    const d = e.data;
    switch (e.kind) {
      case "agent.delta":
        if (!this.live) this.live = this.msg("assistant", "");
        this.live.textContent += d.text; this.log.scrollTop = this.log.scrollHeight; break;
      case "agent.message":
        if (d.role === "assistant" && this.live) { this.live.remove(); this.live = null; }
        this.msg(d.role === "user" ? "user" : d.role, d.text); break;
      case "agent.tool": {
        const name = String(d.name).replace(/^mcp__gamma__/, "");
        // gamma's tools called from code (agents with a code mode) are named
        const called = [...new Set([...JSON.stringify(d.input ?? "").matchAll(/(?:tools\.gamma\.|mcp__gamma__)(\w+)/g)].map((x) => x[1]))];
        const arg = called.length ? `gamma ${called.join(", ")}`
          : d.input && typeof d.input === "object" ? Object.entries(d.input).filter(([, v]) => typeof v !== "object").map(([k, v]) => `${k}=${String(v).split("\n")[0].slice(0, 40)}`).join(" ") : "";
        const m = el("div", { class: "msg tool" }, el("b", {}, name), " ", arg);
        this.log.append(m); this.log.scrollTop = this.log.scrollHeight; break;
      }
      case "agent.started": {
        const who = d.agent?.name ? `${d.agent.title ?? d.agent.name}${d.agent.version ? ` ${d.agent.version}` : ""}` : d.provider;
        this.msg("system", `${who} session started${d.model ? ` · ${d.model}` : ""}${d.protocol === "acp" ? " (ACP)" : ""}`);
        this.status.textContent = `${d.provider} session ready`; this.stderr = []; break;
      }
      case "agent.result": {
        const why: Record<string, string> = { cancelled: "the turn was cancelled", max_tokens: "the agent ran out of tokens", max_turn_requests: "the agent reached its limit of requests", refusal: "the agent refused" };
        this.status.textContent = d.is_error ? "the turn ended with an error" : "ready";
        if (d.error) this.msg("system", d.error);
        else if (why[d.stop_reason]) this.msg("system", why[d.stop_reason]);
        if (this.live) { this.live = null; }
        break;
      }
      case "agent.plan": this.showPlan(d.entries ?? []); break;
      case "agent.permission": this.showAsk(d); break;
      case "agent.permission_answered": this.answered(d.request, d.option); break;
      case "agent.turn_end":
        this.status.textContent = "ready"; this.plan = null;
        for (const [r, m] of this.asks) if (m.querySelector("button")) this.answered(r, null, "not answered");
        break;
      case "checkpoint": if (e.actor.startsWith("agent:")) this.msg("system", `checkpoint ${d.n}: ${d.message}`); break;
      case "agent.stderr": this.stderr.push(d.line); if (this.stderr.length > 6) this.stderr.shift(); break;
      case "agent.ended":
        this.status.textContent = "the agent exited";
        if (this.stderr.length) this.msg("system", `the agent exited:\n${this.stderr.slice(-3).join("\n")}`);
        break;
    }
  }

  private showPlan(entries: any[]) {
    const mark: Record<string, string> = { pending: "○", in_progress: "◐", completed: "●" };
    const m = el("div", { class: "msg plan", "aria-label": "The agent's plan" }, el("b", {}, "Plan"),
      ...entries.map((x) => el("div", { class: x.status }, `${mark[x.status] ?? "○"} ${x.content}`)));
    if (this.plan?.isConnected) this.plan.replaceWith(m); else this.log.append(m);
    this.plan = m; this.log.scrollTop = this.log.scrollHeight;
  }

  private showAsk(d: any) {
    const arg = d.input && typeof d.input === "object" ? Object.entries(d.input).filter(([, v]) => typeof v !== "object").map(([k, v]) => `${k}=${String(v).slice(0, 60)}`).join(" ") : typeof d.input === "string" ? d.input.slice(0, 120) : "";
    const where = Array.isArray(d.locations) ? d.locations.map((l: any) => l.path).filter(Boolean).join(", ") : "";
    const buttons = el("div", { class: "options" }, ...(d.options ?? []).map((o: any) => el("button", {
      class: `link small ${String(o.kind).startsWith("allow") ? "accent" : ""}`, title: o.kind,
      onclick: async () => {
        try { await store.hub.post(store.p("/agent/permission"), { request: d.request, option: o.id }); }
        catch (e: any) { toast(e.message, "err", 8000); }
      },
    }, o.name)));
    const m = el("div", { class: "msg ask", role: "group", "aria-label": `The agent asks: ${d.title}` },
      el("div", {}, "The agent asks to use ", el("b", {}, String(d.title).replace(/^mcp__gamma__/, ""))),
      arg || where ? el("div", { class: "small" }, [arg, where].filter(Boolean).join(" · ")) : "", buttons);
    m.dataset.options = JSON.stringify(d.options ?? []);
    this.asks.set(d.request, m);
    this.log.append(m); this.log.scrollTop = this.log.scrollHeight;
    this.status.textContent = "the agent is waiting for an answer";
  }

  private answered(request: string, option: string | null, text?: string) {
    const m = this.asks.get(request);
    if (!m) return;
    this.asking.delete(request);
    const opts: any[] = JSON.parse(m.dataset.options ?? "[]");
    const o = opts.find((x) => x.id === option);
    m.querySelector(".options")?.replaceWith(el("div", { class: "small muted" }, text ?? (o ? `→ ${o.name}` : "→ refused")));
  }
}

/** Object references in a text become chips that select the object. */
function refs(text: string): (string | HTMLElement)[] {
  return text.split(/((?:port|poly|layer|cell|monitor|source|sim|point|run|film|pdk):[\w./#,:-]+)/g).filter((p) => p !== "").map((p) =>
    /^(port|poly|layer|cell|monitor|source|sim|point|run|film|pdk):/.test(p)
      ? el("span", { class: "refchip", role: "button", tabindex: "0", onclick: () => store.select({ reference: p, description: p }) }, p)
      : p);
}

/** Bold and code spans of an agent's markdown, as elements, with the references in them. */
function inline(text: string): (string | HTMLElement)[] {
  return text.split(/(\*\*[^*\n]+\*\*|`[^`\n]+`)/g).filter((p) => p !== "").flatMap((p) =>
    p.startsWith("**") && p.endsWith("**") && p.length > 4 ? [el("b", {}, ...refs(p.slice(2, -2)))]
      : p.startsWith("`") && p.endsWith("`") && p.length > 2 ? [el("code", {}, ...refs(p.slice(1, -1)))]
      : refs(p));
}
