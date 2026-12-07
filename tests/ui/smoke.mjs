// Interface smoke test: a hub serving the built interface, the fixture
// project, every view opened in headless Chromium at laptop size in both
// themes, no errors in the console, a screenshot of each view.
//
//   node tests/ui/smoke.mjs [out-dir]
// Needs: target/release/gamma, app/ui/dist, and Chromium (CHROMIUM=/path or
// `npx playwright install chromium`).
import { chromium } from "../../app/ui/node_modules/playwright-core/index.mjs";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, existsSync, mkdirSync, cpSync, writeFileSync, chmodSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(new URL("../..", import.meta.url).pathname);
const out = resolve(process.argv[2] || join(root, "target", "ui-smoke"));
mkdirSync(out, { recursive: true });
const work = mkdtempSync(join(tmpdir(), "gamma-ui-"));
// GAMMA_UI_PROJECT: another (built) project to capture instead of the fixture
const src = process.env.GAMMA_UI_PROJECT || join(root, "tests/fixtures/wire");
const project = join(work, "project");
cpSync(src, project, { recursive: true, filter: (p) => !p.includes("/.gamma/local") && !p.includes("/results/") });
// notes for the Notes view: Markdown with a table, a link to another note and a picture in the project
if (!existsSync(join(project, "README.md"))) {
  mkdirSync(join(project, "notes"), { recursive: true });
  writeFileSync(join(project, "README.md"), "# Wire notes\n\nA straight wire. See [the measurements](notes/measured.md).\n\n| Width | Loss |\n|---|---|\n| 0.5 µm | 2 dB/cm |\n\n![The wire](notes/wire.svg)\n");
  writeFileSync(join(project, "notes/measured.md"), "# Measured\n\nNothing measured yet.\n");
  writeFileSync(join(project, "notes/wire.svg"), '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><rect x="0" y="15" width="200" height="10" fill="#d9a441"/><script>window.top.pwned=1</script></svg>');
}
const env = { ...process.env, GAMMA_RUNTIME_DIR: join(work, "rt"), GAMMA_DATA_DIR: join(work, "data"), GAMMA_CONFIG_DIR: join(work, "cfg") };
// films: without pic4D and Blender here (GAMMA_PIC4D, PIC4D_BLENDER), stand-ins that write frames
// as Blender does (a picture of the layout), so the Films view shows a render and its player
const frame = join(work, "frame.png");
if (!env.GAMMA_PIC4D && process.platform !== "win32") {
  const bin = join(work, "bin");
  mkdirSync(bin);
  const sh = (name, body) => { writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`); chmodSync(join(bin, name), 0o755); return join(bin, name); };
  env.GAMMA_PIC4D = sh("pic4d", `out=; fps=; seconds=
while [ $# -gt 0 ]; do case "$1" in -o) out=$2; shift;; --fps) fps=$2; shift;; --seconds) seconds=$2; shift;; esac; shift; done
mkdir -p "$out/frames"; i=1
while [ $i -le $((fps * seconds)) ]; do f=$(printf '%s/frames/frame_%04d.png' "$out" $i); cp '${frame}' "$f"; echo "Saved: '$f'"; i=$((i+1)); done`);
  env.PIC4D_BLENDER = sh("blender", "echo Blender 4.2.0");
}
// an agent that speaks the Agent Client Protocol (a stand-in in Node): a plan, a message and an
// edit it asks permission for, so the conversation panel shows its question and the answer
const acpAgent = join(work, "acp-agent.mjs");
const acpLog = join(work, "acp-agent.log");
writeFileSync(acpAgent, `import { createInterface } from "node:readline";
import { appendFileSync } from "node:fs";
const out = (o) => process.stdout.write(JSON.stringify(o) + "\\n");
const up = (u) => out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s1", update: u } });
let prompt = null;
for await (const line of createInterface({ input: process.stdin })) {
  appendFileSync(${JSON.stringify(acpLog)}, line.slice(0, 200) + "\\n");
  const m = JSON.parse(line);
  if (m.method === "initialize") out({ jsonrpc: "2.0", id: m.id, result: { protocolVersion: 1, agentCapabilities: {}, agentInfo: { name: "smoke-agent", version: "0.0.1" }, authMethods: [] } });
  else if (m.method === "session/new") out({ jsonrpc: "2.0", id: m.id, result: { sessionId: "s1" } });
  else if (m.method === "session/prompt") {
    prompt = m.id;
    up({ sessionUpdate: "plan", entries: [{ content: "read the layout", priority: "high", status: "completed" }, { content: "write the notes", priority: "medium", status: "in_progress" }] });
    up({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Looking at **port:o1** first." } });
    const call = { toolCallId: "t1", title: "Edit notes.md", kind: "edit", status: "pending", rawInput: { path: "notes.md" } };
    up({ sessionUpdate: "tool_call", ...call });
    out({ jsonrpc: "2.0", id: 900, method: "session/request_permission", params: { sessionId: "s1", toolCall: call, options: [{ optionId: "a", name: "Allow once", kind: "allow_once" }, { optionId: "r", name: "Reject", kind: "reject_once" }] } });
  } else if (m.id === 900) {
    up({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: m.result.outcome.optionId === "a" ? "Done: the notes are written." : "Left the notes alone." } });
    out({ jsonrpc: "2.0", id: prompt, result: { stopReason: "end_turn" } });
  } else if (m.id !== undefined && m.method) out({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "no " + m.method } });
}
`);
mkdirSync(join(work, "cfg"), { recursive: true });
writeFileSync(join(work, "cfg", "config.toml"), `projects = ${JSON.stringify(join(work, "projects"))}\n\n[agent]\n\n[[agent.acp]]\nid = "smoke-acp"\nname = "Smoke agent"\ncommand = ${JSON.stringify(process.execPath)}\nargs = [${JSON.stringify(acpAgent)}]\n`);
const gamma = join(root, "target/release/gamma");
const tHub = Date.now();
const hubLog = join(work, "hub.log");
const hub = spawn(gamma, ["hub", "--port", "0", "--ui", join(root, "app/ui/dist")], { env, stdio: ["ignore", openSync(hubLog, "a"), openSync(hubLog, "a")] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let info;
for (let i = 0; i < 100 && !info; i++) { await sleep(100); if (existsSync(join(work, "rt/hub.json"))) info = JSON.parse(readFileSync(join(work, "rt/hub.json"), "utf8")); }
if (!info) throw new Error("hub did not start");
const hubStart = Date.now() - tHub;
const base = `http://127.0.0.1:${info.port}`;
const api = (p, body) => fetch(base + p, { method: body ? "POST" : "GET", headers: { Authorization: `Bearer ${info.token}`, "Content-Type": "application/json" }, body: body ? JSON.stringify(body) : undefined }).then((r) => r.json());
const opened = await api("/api/open", { path: project });
// one finished run so the results view has data
const sims = await api(`/api/p/${opened.id}/sims`);
if (sims.length) {
  const job = await api(`/api/p/${opened.id}/sims/${sims[0].name}/run`, { device: "cpu", preview: !!process.env.GAMMA_UI_PREVIEW });
  for (let i = 0; i < 600; i++) { const j = await api(`/api/jobs/${job.id}`); if (["done", "failed"].includes(j.status)) { if (j.status !== "done") throw new Error(j.error); break; } await sleep(300); }
}
// the studies whose engine is installed here (atomsim, electronsim), so their results are drawn too
const studies = await api(`/api/p/${opened.id}/studies`);
const studyRuns = [];
let withFields = 0;
for (const s of studies.studies ?? []) {
  if (!studies.engines.find((e) => e.engine === s.engine)?.available) continue;
  const r = await api(`/api/p/${opened.id}/studies/${s.name}/run`, {});
  if (r.error) throw new Error(`study ${s.name}: ${r.error}`);
  studyRuns.push(`${s.name} (${s.engine}) ${r.info.seconds.toFixed(2)} s`);
  // a run that kept fields on its grid (atomsim): one cut through the first of them answers with a range
  if (r.fields?.length) {
    withFields += 1;
    const f = r.fields.find((x) => !["fill", "material"].includes(x.name)) ?? r.fields[0];
    const cut = await api(`/api/p/${opened.id}/studies/${s.name}/field?field=${f.name}`);
    if (cut.error || cut.values?.length !== cut.v?.length) throw new Error(`study ${s.name}: the cut through ${f.name} failed (${cut.error ?? "shape"})`);
  }
}

// a film of the run's field, and a short render of it
let film = null;
if (sims.length && env.GAMMA_PIC4D) {
  writeFileSync(frame, Buffer.from(await (await fetch(`${base}/api/p/${opened.id}/render?view=layout&width=640&height=360`, { headers: { Authorization: `Bearer ${info.token}` } })).arrayBuffer()));
  const f = await api(`/api/p/${opened.id}/films`, { name: "wave", field: sims[0].name });
  if (f.error) throw new Error(`film: ${f.error}`);
  const job = await api(`/api/p/${opened.id}/films/wave/render`, { quality: "preview", seconds: 1, fps: 6 });
  if (job.error) throw new Error(`film render: ${job.error}`);
  for (let i = 0; i < 1200; i++) { const j = await api(`/api/films/jobs/${job.id}`); if (["done", "failed", "cancelled"].includes(j.status)) { if (j.status !== "done") throw new Error(`film render: ${j.error}`); film = j; break; } await sleep(300); }
}

await api(`/api/p/${opened.id}/checkpoints`, { message: "First run of the fixture" });
await api(`/api/p/${opened.id}/comments`, { text: "Transmission looks as expected for a straight wire.", object: "monitor:wire/through" });

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
const errors = [];
const timings = [];
let failed = false;
async function checkExampleCards(page) {
  await page.waitForFunction(() => {
    const pictures = [...document.querySelectorAll(".example-card img")];
    return pictures.length === 5 && pictures.every((img) => img.complete && img.naturalWidth === 640);
  });
  const titles = await page.locator(".example-card strong").allTextContents();
  for (const title of ["MMI splitter", "MEMS gyroscope and its read-out", "Silicon crystal and film", "Three-rail photon walk", "Heater-trimmed optical tap"]) {
    if (!titles.includes(title)) throw new Error(`Missing example card for ${title}`);
  }
}

for (const theme of ["dark", "light"]) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
  page.on("console", (m) => { if (m.type() === "error") errors.push(`${theme}: ${m.text()}`); });
  page.on("pageerror", (e) => errors.push(`${theme}: ${e.message}`));
  // requests still open, for the diagnosis of a slow answer (a browser opens 6 connections to one host)
  const open = new Map();
  page.on("request", (r) => open.set(r, r.url().replace(/^https?:\/\/[^/]+/, "").replace(/[?&]token=[^&]*/, "")));
  page.on("requestfinished", (r) => open.delete(r));
  // the last events the page received over its event stream (for the agent check's report)
  const frames = [];
  page.on("websocket", (ws) => {
    frames.push(`open ${ws.url().replace(/token=[^&]*/, "token=…")}`);
    ws.on("framereceived", (f) => { try { const e = JSON.parse(f.payload); frames.push(`${e.seq} ${e.kind}`); } catch { frames.push("?"); } if (frames.length > 30) frames.shift(); });
    ws.on("close", () => frames.push("closed"));
  });
  page.on("requestfailed", (r) => open.delete(r));
  page.on("response", (r) => { if (r.status() >= 400) errors.push(`${theme}: ${r.status()} ${r.url().replace(/token=[0-9a-f]+/, "token=…")}`); });
  await page.addInitScript((t) => { localStorage.setItem("gamma-theme", t); localStorage.setItem("gamma-tab", "layout"); }, theme);
  const tLoad = Date.now();
  await page.goto(`${base}/?token=${info.token}&project=${encodeURIComponent(project)}`);
  await page.waitForSelector("nav.tree .row", { timeout: 15000 });
  await page.waitForFunction(() => document.querySelector("#layout-meta")?.textContent, null, { timeout: 15000 }).catch(() => {});
  timings.push(`${theme}: project open and layout drawn ${Date.now() - tLoad} ms`);
  // an open window counts as a client of the hub, which keeps a hub that exits when idle running
  const clients = (await (await fetch(`${base}/api/hub`, { headers: { Authorization: `Bearer ${info.token}` } })).json()).clients;
  if (!(clients >= 1)) { failed = true; console.log(`FAIL ${theme}: the hub counts ${clients} open windows`); }
  for (const [key, name] of [["1", "layout"], ["2", "3d"], ["3", "setup"], ["4", "run"], ["5", "results"], ["6", "circuit"], ["7", "studies"], ["8", "films"], ["9", "pdks"], ["0", "history"]]) {
    await page.keyboard.press(key);
    await sleep(name === "setup" || name === "results" || name === "studies" || name === "films" || name === "pdks" ? 2500 : 1200);
    const sel = await page.getAttribute(`nav.tabs a[data-tab="${name}"]`, "aria-selected");
    if (sel !== "true") { failed = true; console.log(`FAIL ${theme} ${name}: tab not selected`); }
    await page.screenshot({ path: join(out, `${name}-${theme}.png`) });
  }
  await page.click("header.top >> text=Settings");
  await sleep(600);
  await page.screenshot({ path: join(out, `settings-${theme}.png`) });
  await page.keyboard.press("Escape");
  await page.click(".modal", { position: { x: 5, y: 5 } }).catch(() => {});
  await sleep(200);
  // every study of the project is listed with what its file contains
  await page.keyboard.press("7");
  await sleep(1500);
  const listed = await page.$$eval(".page h2", (hs) => hs.map((h) => h.textContent));
  for (const s of studies.studies ?? []) if (!listed.includes(s.name)) { failed = true; console.log(`FAIL ${theme}: study ${s.name} is not listed (${listed.join(", ")})`); }
  const figures = await page.$$eval(".page .figure", (f) => f.length);
  if (studyRuns.length && !figures) { failed = true; console.log(`FAIL ${theme}: the studies ran but no result is drawn`); }
  const maps = await page.$$eval('canvas[aria-label^="Fields of"]', (cs) => cs.map((c) => c.parentElement?.querySelector(".cap span")?.textContent ?? ""));
  if (withFields && (maps.length !== withFields || maps.some((t) => !/ to |outside the structure/.test(t)))) { failed = true; console.log(`FAIL ${theme}: ${withFields} runs kept fields but their cuts are not drawn (${JSON.stringify(maps)})`); }
  // the film and its render, played as a flipbook of its frames (the stand-in makes no video)
  if (film) {
    await page.keyboard.press("8");
    await sleep(1500);
    const shown = await page.evaluate(() => {
      const img = document.querySelector('.page img[alt="Film wave"]');
      return { titles: [...document.querySelectorAll(".page h2")].map((h) => h.textContent), loaded: !!img && img.complete && img.naturalWidth > 0, video: !!document.querySelector('.page video[aria-label="Film wave"]') };
    });
    if (!shown.titles.includes("wave")) { failed = true; console.log(`FAIL ${theme}: film wave is not listed (${shown.titles.join(", ")})`); }
    if (!shown.loaded && !shown.video) { failed = true; console.log(`FAIL ${theme}: the render of film wave is not shown`); }
  }
  // the notes: README rendered with its table and picture (whose script does not run), a link to another note
  {
    await page.click('a[data-tab="notes"]');
    const shown = await page.waitForFunction(() => {
      const img = document.querySelector(".markdown img");
      return document.querySelector(".markdown h1")?.textContent === "Wire notes" && document.querySelector(".markdown table") && img?.complete && img.naturalWidth > 0;
    }, null, { timeout: 15000 }).catch(() => null);
    if (!shown) { failed = true; console.log(`FAIL ${theme}: the notes are not shown with their table and picture`); }
    if (await page.evaluate(() => window.pwned)) { failed = true; console.log(`FAIL ${theme}: a picture's script ran`); }
    await page.screenshot({ path: join(out, `notes-${theme}.png`) });
    await page.click(".markdown a");
    const linked = await page.waitForFunction(() => document.querySelector(".markdown h1")?.textContent === "Measured", null, { timeout: 10000 }).catch(() => null);
    if (!linked) { failed = true; console.log(`FAIL ${theme}: the link to another note does not open it`); }
  }
  // an ACP agent in the conversation panel: its question answered with a button
  if (theme === "dark") {
    await page.keyboard.press("1");
    await page.selectOption('select[aria-label="Agent"]', "smoke-acp");
    await page.click(".agent >> text=New session");
    const ok = await page.waitForFunction(() => /smoke-agent 0\.0\.1 session started/.test(document.querySelector(".agent .log")?.textContent ?? ""), null, { timeout: 30000 }).catch(() => null);
    if (!ok) { failed = true; console.log(`FAIL ${theme}: the ACP agent did not start`); }
    else {
      await page.fill('textarea[aria-label="Message to the agent"]', "Write the notes");
      await page.keyboard.press("Enter");
      const ask = await page.waitForSelector(".msg.ask .options button", { timeout: 20000 }).catch(() => null);
      if (!ask) { failed = true; console.log(`FAIL ${theme}: the agent's question is not shown`); }
      else {
        await page.screenshot({ path: join(out, `agent-ask-${theme}.png`) });
        const t0 = Date.now();
        const answer = page.waitForResponse((r) => r.url().includes("/agent/permission"), { timeout: 30000 }).then((r) => `${r.status()} after ${Date.now() - t0} ms`).catch(() => "no response");
        await ask.click();
        const clicked = Date.now() - t0;
        const inflight = [...open.values()].slice(0, 8);
        const done = await page.waitForFunction(() => /Done: the notes are written\./.test(document.querySelector(".agent .log")?.textContent ?? ""), null, { timeout: 20000 }).catch(() => null);
        const panel = await page.evaluate(() => ({ plan: document.querySelectorAll(".agent .msg.plan > div").length, answer: document.querySelector(".agent .msg.ask")?.textContent ?? "", bold: document.querySelector(".agent .msg.assistant b")?.textContent ?? "" }));
        if (!done || panel.plan !== 2 || !panel.answer.includes("→ Allow once") || panel.bold !== "port:o1") {
          failed = true;
          console.log(`FAIL ${theme}: the agent's turn did not finish as asked (${JSON.stringify({ ...panel, clicked, inflight, reply: await answer })})`);
          // what the hub logged, what the agent read, what the hub said
          const ev = await api(`/api/p/${opened.id}/events?limit=12`).catch((e) => [String(e)]);
          console.log("  hub events:", ev.map((e) => `${e.seq} ${e.kind} ${JSON.stringify(e.data).slice(0, 80)}`).join("\n    "));
          console.log("  page received:", frames.slice(-16).join(", "));
          console.log("  agent status:", JSON.stringify(await api(`/api/p/${opened.id}/agent`).catch((e) => String(e))).slice(0, 300));
          console.log("  agent read:\n    " + (existsSync(acpLog) ? readFileSync(acpLog, "utf8").trim().split("\n").slice(-6).join("\n    ") : "nothing"));
          console.log("  hub log:\n    " + readFileSync(hubLog, "utf8").trim().split("\n").slice(-10).join("\n    "));
        }
        await page.screenshot({ path: join(out, `agent-${theme}.png`) });
      }
    }
    await page.click(".agent >> text=Stop").catch(() => {});
  }
  // the project as a .gm file: downloaded from the export dialog, imported again from the start page
  if (theme === "dark") {
    await page.keyboard.press("Control+k");
    await page.fill('.palette input', "Export project");
    await page.keyboard.press("Enter");
    const dlg = await page.waitForSelector('.modal[aria-label="Export project"]', { timeout: 10000 }).catch(() => null);
    if (!dlg) { failed = true; console.log(`FAIL ${theme}: no export dialog`); }
    else {
      await page.screenshot({ path: join(out, `export-${theme}.png`) });
      const [dl] = await Promise.all([page.waitForEvent("download", { timeout: 30000 }).catch(() => null), page.click('.modal >> text=Download')]);
      const gm = join(work, "exported.gm");
      if (!dl) { failed = true; console.log(`FAIL ${theme}: the export did not download`); }
      else {
        await dl.saveAs(gm);
        await page.click("header.top .name .app");
        await page.waitForSelector(".start input", { timeout: 10000 });
        await page.setInputFiles('.start input[type="file"]', gm);
        const chip = await page.waitForSelector("header.top .name .imported", { timeout: 30000 }).catch(() => null);
        if (!chip) { failed = true; console.log(`FAIL ${theme}: the downloaded .gm did not import`); }
        else await page.screenshot({ path: join(out, `imported-${theme}.png`) });
        // back to the fixture project
        await page.click("header.top .name .app");
        const st = await page.waitForSelector(".start input", { timeout: 10000 });
        await st.fill(project);
        await page.click(".start >> text=Open");
        await page.waitForSelector("nav.tree .row", { timeout: 15000 });
      }
    }
  }
  // select a port from the tree and check the inspector follows
  if ((await page.$("nav.tree >> text=o1")) !== null) {
    await page.keyboard.press("1");
    await page.click("nav.tree >> text=o1");
    await sleep(300);
    const ref = await page.textContent(".inspector .ref");
    if (ref?.trim() !== "port:o1") { failed = true; console.log(`FAIL ${theme}: inspector shows ${ref}`); }
  }
  // on a smaller screen (1280 x 800, as a laptop or a virtual machine) every view still fits: no
  // column of the window runs past its right edge
  await page.setViewportSize({ width: 1280, height: 800 });
  for (const [key, name] of [["1", "layout"], ["5", "results"], ["7", "studies"], ["8", "films"], ["9", "pdks"]]) {
    await page.keyboard.press(key);
    await sleep(1200);
    const over = await page.evaluate(() => {
      const w = document.documentElement.clientWidth;
      return [...document.querySelectorAll("main.work > *")].map((e) => Math.round(e.getBoundingClientRect().right - w)).filter((d) => d > 1);
    });
    if (over.length) { failed = true; console.log(`FAIL ${theme} ${name} at 1280 px: a column ends ${over.join(", ")} px past the window`); }
  }
  // the app's name in the header leads back to the start page, from which a project opens again
  await page.click("header.top .name .app");
  const start = await page.waitForSelector(".start input", { timeout: 10000 }).catch(() => null);
  if (!start) { failed = true; console.log(`FAIL ${theme}: the app's name does not lead to the start page`); }
  else {
    await checkExampleCards(page);
    await page.screenshot({ path: join(out, `examples-${theme}.png`) });
    await page.locator(".example-card", { hasText: "Three-rail photon walk" }).click();
    await page.locator("header.top .project-name").filter({ hasText: "Three-rail photon walk" }).waitFor();
    const copy = await page.locator("header.top .name").getAttribute("title");
    if (!copy.startsWith(join(work, "projects", "quantum-walk"))) throw new Error(`Unexpected example folder ${copy}`);
  }
  await page.close();
}
// Each touch viewport opens the project from its start page. Use the on-screen
// controls for navigation so a hidden or unreachable pane fails the test.
async function checkPhoneFit(page, label) {
  const over = await page.evaluate(() => {
    const width = document.documentElement.clientWidth;
    const offenders = [];
    for (const element of document.querySelectorAll("body *")) {
      const rect = element.getBoundingClientRect();
      if (!rect.width || !rect.height) continue;
      // Wide tables have their own scrollport. Check the wrapper and the page.
      if (element.parentElement?.closest(".table-scroll")) continue;
      if (rect.right > width + 1 || rect.left < -1) offenders.push(element.tagName + "." + element.className);
    }
    for (const element of document.querySelectorAll("html, body, .page, .setup-view, .agent, .modal > div, .start")) {
      if (element.clientWidth && element.scrollWidth > element.clientWidth + 1) offenders.push(element.className || element.tagName);
    }
    return offenders;
  });
  if (over.length) throw new Error(`${label} overflows horizontally: ${over.slice(0, 10).join(", ")}`);
}

async function checkComposer(page) {
  const visible = await page.getByRole("textbox", { name: "Message to the agent" }).evaluate((input) => {
    const box = input.getBoundingClientRect();
    const viewport = window.visualViewport;
    return box.height >= 40 && box.top >= viewport.offsetTop && box.bottom <= viewport.offsetTop + viewport.height + 1
      && document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === input;
  });
  if (!visible) throw new Error("the message box is outside the visible viewport or covered");
}

// Chromium's touch input drives real pointer capture and multi-finger transitions.
async function checkViewerTouch(page, tab) {
  const canvas = page.locator("section.view canvas.fill").first();
  const rect = await canvas.boundingBox();
  const x = Math.round(rect.x + rect.width / 2), y = Math.round(rect.y + rect.height / 2);
  const session = await page.context().newCDPSession(page);
  const touch = (type, points) => session.send("Input.dispatchTouchEvent", {
    type, touchPoints: points.map(([x, y], id) => ({ x, y, id })),
  });
  const picks = [];
  const watch = (request) => {
    if (request.method() === "POST" && request.url().endsWith("/selection")) picks.push(request.postDataJSON());
  };
  page.on("request", watch);
  try {
    const before = await canvas.screenshot();
    await touch("touchStart", [[x, y]]);
    await touch("touchMove", [[x + 45, y]]);
    await touch("touchEnd", []);
    const panned = await canvas.screenshot();
    if (before.equals(panned)) throw new Error(`${tab}: a one-finger drag did not move the drawing`);
    await touch("touchStart", [[x - 35, y], [x + 35, y]]);
    await touch("touchMove", [[x - 65, y], [x + 65, y]]);
    await touch("touchEnd", []);
    if (panned.equals(await canvas.screenshot())) throw new Error(`${tab}: a pinch did not zoom the drawing`);
    if (picks.length) throw new Error(`${tab}: dragging or pinching selected an object`);
    await page.getByRole("button", { name: tab === "layout" ? "Fit" : "Reset view", exact: true }).tap();
    const [selection] = await Promise.all([
      page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/selection")),
      page.touchscreen.tap(x, y),
    ]);
    const ref = selection.postDataJSON()?.reference ?? "";
    if (!ref.startsWith(tab === "layout" ? "poly:" : "layer:")) throw new Error(`${tab}: tap selected ${ref}`);
  } finally {
    page.off("request", watch);
    await session.detach();
  }
}

async function phoneViews(theme, width, height) {
  const size = `${width}x${height}`;
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 2, isMobile: true, hasTouch: true });
  const snapshot = async (name) => {
    await page.screenshot({ path: join(out, `${name}-${theme}-${size}.png`) });
    await checkPhoneFit(page, name);
  };
  const pane = (name) => page.getByRole("navigation", { name: "Workspace" }).getByRole("button", { name, exact: true });
  page.on("pageerror", (e) => errors.push(`${theme} ${size}: ${e.message}`));
  page.on("console", (m) => { if (m.type() === "error") errors.push(`${theme} ${size}: ${m.text()}`); });
  try {
    await page.addInitScript((t) => localStorage.setItem("gamma-theme", t), theme);
    await page.goto(`${base}/?token=${info.token}`);
    await page.locator(".start input[type=text]").waitFor();
    await page.evaluate(() => document.fonts.ready);
    await checkExampleCards(page);
    await snapshot("start");
    if (width === 390 && theme === "dark") {
      await page.locator(".example-card", { hasText: "Heater-trimmed optical tap" }).tap();
      await page.locator("header .project-name").filter({ hasText: "Heater-trimmed optical tap" }).waitFor();
      await page.locator("header .app").tap();
    }
    await page.getByRole("button", { name: project, exact: true }).tap();
    const picker = page.getByRole("combobox", { name: "Project view" });
    await page.locator("#layout-meta").filter({ hasText: "polygons" }).waitFor();
    for (const [tab, ready] of [
      ["layout", "#layout-meta"], ["3d", "canvas[aria-label='3-D view']"], ["setup", sims.length ? ".setup-view .panel h4" : ".setup-view .panel p"],
      ["run", ".page h1"], ["results", sims.length ? ".figure canvas" : ".page h1"], ["circuit", ".page h1"],
      ["studies", ".page h1"], ["films", film ? ".page img[alt='Film wave'], .page video" : ".page h1"],
      ["pdks", ".page h1"], ["history", ".page h1"],
    ]) {
      await picker.selectOption(tab);
      if (await page.locator(`nav.tabs [data-tab="${tab}"]`).getAttribute("aria-selected") !== "true") throw new Error(`${tab} was not selected`);
      await page.locator(ready).first().waitFor();
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      await snapshot(tab);
      if (theme === "dark" && width === 390 && !process.env.GAMMA_UI_PROJECT && ["layout", "3d"].includes(tab)) {
        await checkViewerTouch(page, tab);
        await page.keyboard.press("Escape");
      }
    }
    await page.getByRole("button", { name: "Menu", exact: true }).tap();
    await snapshot("menu");
    await page.getByRole("button", { name: "Settings", exact: true }).tap();
    await page.getByRole("dialog", { name: "Settings" }).waitFor();
    await snapshot("settings");
    await page.getByRole("button", { name: "Close", exact: true }).tap();

    await pane("Objects").tap();
    await snapshot("objects");
    const port = page.locator('.tree [title="port:o1"]');
    if (await port.count()) {
      await port.tap();
      await page.locator(".inspector .ref").filter({ hasText: "port:o1" }).waitFor();
      await snapshot("inspector");
      await page.getByRole("button", { name: "Ask the agent about this" }).tap();
      await page.getByRole("button", { name: "Remove port:o1" }).waitFor();
      await page.getByRole("button", { name: "Remove port:o1" }).tap();
    }
    await pane("Chat").tap();
    const input = page.getByRole("textbox", { name: "Message to the agent" });
    await input.tap();
    await checkComposer(page);
    await snapshot("chat");
    await input.fill("Inspect this design");
    // Headless Chromium has no software keyboard. Exercise a visual-only resize
    // while the layout viewport retains its original height.
    await page.evaluate(() => {
      Object.defineProperty(window.visualViewport, "height", { configurable: true, value: Math.round(innerHeight * 0.55) });
      window.visualViewport.dispatchEvent(new Event("resize"));
    });
    await checkComposer(page);
    await page.evaluate(() => {
      delete window.visualViewport.height;
      window.visualViewport.dispatchEvent(new Event("resize"));
    });
    await pane("View").tap();
    await pane("Chat").tap();
    if (await input.inputValue() !== "Inspect this design") throw new Error("changing panes lost the draft");

    if (width === 390 && theme === "dark") {
      await pane("View").tap();
      await page.getByRole("button", { name: "Menu", exact: true }).tap();
      await page.getByRole("button", { name: "Commands", exact: true }).tap();
      await page.getByRole("textbox", { name: "Command" }).fill("Export project");
      await page.getByRole("option", { name: "Export project (.gm)" }).tap();
      await page.getByRole("dialog", { name: "Export project" }).waitFor();
      await snapshot("export");
      await page.getByRole("button", { name: "Cancel", exact: true }).tap();
      await page.locator("header .app").tap();
      await page.locator(".start input[type=file]").setInputFiles(join(work, "exported.gm"));
      await page.locator("header .name .imported").waitFor();
      await checkPhoneFit(page, "imported project");
      await page.locator("header .app").tap();
      const folder = page.getByRole("textbox", { name: "Project folder" });
      await folder.fill(join(work, "new-project"));
      await page.getByRole("button", { name: "Create project here" }).tap();
      await page.locator("header .app").waitFor();
    }
  } catch (e) {
    failed = true;
    console.log(`FAIL ${theme} ${size}: ${e.message}`);
  } finally {
    await page.close();
  }
}
for (const theme of ["dark", "light"]) {
  for (const [width, height] of [[390, 844], [844, 390]]) await phoneViews(theme, width, height);
}
await browser.close();
hub.kill();
const real = errors.filter((e) => !/favicon/.test(e));
if (real.length) { failed = true; console.log("console errors:\n" + real.join("\n")); }
console.log(`hub start ${hubStart} ms; ${timings.join("; ")}`);
console.log(studyRuns.length ? `studies run: ${studyRuns.join(", ")}` : "studies: no engine installed here, files read only");
console.log(film ? `film: ${film.rendered} frames rendered` : "film: none (no simulation or no pic4D)");
console.log(failed ? "UI SMOKE TEST FAILED" : `UI smoke test passed; screenshots in ${out}`);
process.exit(failed ? 1 : 0);
