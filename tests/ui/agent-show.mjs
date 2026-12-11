// An agent connects to gamma and shows things to the person: the hub's MCP
// endpoint over HTTP and `gamma mcp` over standard input and output, with a
// gamma window (headless Chromium) that follows what the agent opens and shows.
//
//   node tests/ui/agent-show.mjs [out-dir]
// Needs: target/release/gamma (or GAMMA_BIN), app/ui/dist, and Chromium
// (CHROMIUM=/path or `npx playwright install chromium`).
import { chromium } from "../../app/ui/node_modules/playwright-core/index.mjs";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtempSync, readFileSync, existsSync, mkdirSync, cpSync, writeFileSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(new URL("../..", import.meta.url).pathname);
const out = resolve(process.argv[2] || join(root, "target", "agent-show"));
mkdirSync(out, { recursive: true });
const work = mkdtempSync(join(tmpdir(), "gamma-agent-"));
const project = join(work, "wire");
cpSync(join(root, "tests/fixtures/wire"), project, { recursive: true, filter: (p) => !p.includes("/.gamma/local") && !p.includes("/results/") });
mkdirSync(join(work, "cfg"), { recursive: true });
writeFileSync(join(work, "cfg", "config.toml"), `projects = ${JSON.stringify(join(work, "projects"))}\n`);
// no window is opened by the hub here: the test's own browser is the window
const env = { ...process.env, GAMMA_RUNTIME_DIR: join(work, "rt"), GAMMA_DATA_DIR: join(work, "data"), GAMMA_CONFIG_DIR: join(work, "cfg"), GAMMA_NO_WINDOW: "1" };
const gamma = process.env.GAMMA_BIN || join(root, "target/release/gamma");
const hubLog = join(work, "hub.log");
const hub = spawn(gamma, ["hub", "--port", "0", "--ui", join(root, "app/ui/dist")], { env, stdio: ["ignore", openSync(hubLog, "a"), openSync(hubLog, "a")] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let info;
for (let i = 0; i < 100 && !info; i++) { await sleep(100); if (existsSync(join(work, "rt/hub.json"))) info = JSON.parse(readFileSync(join(work, "rt/hub.json"), "utf8")); }
if (!info) throw new Error("hub did not start");
const base = `http://127.0.0.1:${info.port}`;

const failures = [];
const passed = [];
const check = (what, ok, detail = "") => { (ok ? passed : failures).push(what + (ok || !detail ? "" : `: ${detail}`)); console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok || !detail ? "" : `: ${detail}`}`); };

// --- the MCP endpoint over HTTP ------------------------------------------------
let session = null;
let nextId = 0;
const post = (body, headers = {}) => fetch(`${base}/mcp`, { method: "POST", headers: { Authorization: `Bearer ${info.token}`, "Content-Type": "application/json", Accept: "application/json, text/event-stream", ...(session ? { "Mcp-Session-Id": session } : {}), ...headers }, body: JSON.stringify(body) });
const rpc = async (method, params) => (await post({ jsonrpc: "2.0", id: ++nextId, method, params })).json();
const tool = async (name, args = {}) => {
  const r = (await rpc("tools/call", { name, arguments: args })).result;
  return { error: !!r.isError, text: r.content.filter((c) => c.type === "text").map((c) => c.text).join("\n"), images: r.content.filter((c) => c.type === "image") };
};

check("the endpoint refuses a request without the token", (await fetch(`${base}/mcp`, { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" })).status === 401);
const init = await post({ jsonrpc: "2.0", id: ++nextId, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "Test Chat App", version: "1" } } });
session = init.headers.get("mcp-session-id");
const hello = await init.json();
check("initialize names the server and gives a session", hello.result?.serverInfo?.name === "gamma" && !!session && hello.result.instructions.includes("view_show"));
check("a notification is accepted without a reply", (await post({ jsonrpc: "2.0", method: "notifications/initialized" })).status === 202);
const tools = (await rpc("tools/list")).result.tools;
const names = tools.map((t) => t.name);
check("the tools are listed", ["projects_list", "project_open", "view_show", "file_write", "sim_run", "guide"].every((n) => names.includes(n)), `${tools.length} tools`);
check("tools that only read say so", tools.find((t) => t.name === "view_render").annotations.readOnlyHint === true && tools.find((t) => t.name === "file_write").annotations.readOnlyHint === false);
check("there is no stream to listen to", (await fetch(`${base}/mcp`, { headers: { Authorization: `Bearer ${info.token}` } })).status === 405);
check("an unknown session is told to start again", (await post({ jsonrpc: "2.0", id: 99, method: "tools/list" }, { "Mcp-Session-Id": "0000" })).status === 404);
const none = await tool("layout_summary");
check("a tool without a project says how to open one", none.error && none.text.includes("projects_list"));

// --- a window on the start page follows the project the agent opens ---------------
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
await page.goto(`${base}/?token=${info.token}`);
await page.locator(".start input[type=text]").waitFor();
await sleep(2500); // the start page has asked the hub once what to show
const name = (text) => page.locator("header.top .project-name").filter({ hasText: text }).waitFor({ timeout: 15000 }).then(() => true, () => false);
const tab = (t) => page.locator(`nav.tabs a[data-tab="${t}"][aria-selected="true"]`).waitFor({ timeout: 15000 }).then(() => true, () => false);

const opened = await tool("project_open", { project });
check("project_open opens a folder and tells the agent the window shows it", !opened.error && opened.text.startsWith("The person's gamma window shows it now."), opened.text.slice(0, 200));
check("the window on the start page goes to the project", await name("Wire"));

const shown = await tool("view_show", { view: "3d" });
check("view_show returns the picture", !shown.error && shown.images.length === 1 && shown.images[0].mimeType === "image/png", shown.text);
check("the window changes to the view", await tab("3d"));
writeFileSync(join(out, "view-show-3d.png"), Buffer.from(shown.images[0]?.data ?? "", "base64"));
await page.screenshot({ path: join(out, "window-after-view-show.png") });

const study = await tool("view_show", { view: "study", name: "heater-driver" });
check("a page without a picture is shown too", !study.error && study.images.length === 0 && await tab("studies"), study.text);
const bad = await tool("view_show", { view: "nowhere" });
check("an unknown view is an error that names the views", bad.error && bad.text.includes("layout"));

// --- files: an agent without file access reads and changes the project -------------
const listed = await tool("file_list");
check("file_list gives the project's files", listed.text.includes("gamma.toml") && listed.text.includes("stack.toml"), listed.text.slice(0, 200));
const read = await tool("file_read", { path: "gamma.toml" });
check("file_read reads one", read.text.includes('name = "Wire"'));
const wrote = await tool("file_write", { path: "gamma.toml", find: 'name = "Wire"', content: 'name = "Wire, renamed by the agent"' });
check("file_write replaces a text found once", !wrote.error && readFileSync(join(project, "gamma.toml"), "utf8").includes("renamed by the agent"), wrote.text);
check("the window follows the change", await name("renamed by the agent"));
const twice = await tool("file_write", { path: "gamma.toml", find: "name = ", content: "x" });
check("a text found several times is not replaced", twice.error && twice.text.includes("times"), twice.text);
const invalid = await tool("file_write", { path: "gamma.toml", find: "[project]", content: "[projekt]" });
check("a project file that would not be a project is refused and not written", invalid.error && invalid.text.includes("not written") && readFileSync(join(project, "gamma.toml"), "utf8").includes("[project]"), invalid.text);
const edited = await tool("file_write", { path: "gamma.toml", find: "A silicon wire in oxide", content: "Described again by the agent: a silicon wire in oxide" });
const atOnce = await tool("project_info");
check("a written project file is the project at once, for the next tool", !edited.error && atOnce.text.includes("Described again by the agent"), atOnce.text.slice(0, 300));
const outside = await tool("file_write", { path: "../outside.txt", content: "x" });
check("a path outside the project is refused", outside.error && !existsSync(join(work, "outside.txt")), outside.text);

// --- another project: the window changes to it, and back by name -------------------
const made = await tool("project_new", { name: "Second chip" });
check("project_new creates a project in the projects folder", !made.error && existsSync(join(work, "projects", "second-chip", "gamma.toml")), made.text);
check("the window changes to the new project", await name("Second chip"));
const list = await tool("projects_list");
check("projects_list names both and the one the session works in", list.text.includes("Second chip") && list.text.includes("renamed by the agent") && JSON.parse(list.text).working_in.endsWith("second-chip"));
const back = await tool("view_show", { view: "layout", project: "wire" });
check("a tool acts on another project by its name", !back.error && back.images.length === 1, back.text);
check("the window goes back to that project", await name("renamed by the agent") && await tab("layout"));
const info2 = await tool("project_info");
check("the session still works in the project it opened last", info2.text.includes("Second chip"));

// --- the terminal under the views: the person's shell in the project folder --------
const api = (p, o = {}) => fetch(base + p, { ...o, headers: { Authorization: `Bearer ${info.token}`, "Content-Type": "application/json" } }).then((r) => r.json());
const wire = (await api("/api/hub")).projects.find((p) => p.root === project);
const listing = await api(`/api/p/${wire.id}/terminals`);
check("this hub runs terminals and lists the harnesses installed", listing.available === true && Array.isArray(listing.harnesses));
await page.locator("header.top button", { hasText: "Terminal" }).click();
await page.locator(".dock .xterm").waitFor({ timeout: 15000 });
const prints = (text) => page.waitForFunction((t) => document.querySelector(".dock .xterm-rows")?.textContent?.includes(t), text, { timeout: 15000 }).then(() => true, () => false);
await page.locator(".dock .xterm-helper-textarea").focus();
await page.keyboard.type('echo "in:$(basename "$PWD"):$((6*7))"\n');
check("the terminal runs a command in the project folder", await prints("in:wire:42"));
await page.screenshot({ path: join(out, "window-with-terminal.png") });
await page.locator(".dock button", { hasText: "Hide" }).click();
const kept = (await api(`/api/p/${wire.id}/terminals`)).terminals.filter((t) => !t.exited);
check("a hidden terminal keeps running", kept.length === 1 && await page.locator(".dock").isHidden());
await page.keyboard.press("Control+`");
check("it comes back with what it printed", await page.locator(".dock").isVisible() && await prints("in:wire:42"));
check("ending a terminal", (await api(`/api/p/${wire.id}/terminals/${kept[0].id}`, { method: "DELETE" })).closed === kept[0].id);
check("the window had no errors", errors.length === 0, errors.join("; "));

// --- `gamma mcp` over standard input and output, started in the project folder -----
const child = spawn(gamma, ["mcp"], { env, cwd: project, stdio: ["pipe", "pipe", "inherit"] });
const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
const ask = async (method, params) => { child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: ++nextId, method, params }) + "\n"); return JSON.parse((await lines.next()).value); };
const hi = await ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "Test Harness", version: "1" } });
check("gamma mcp answers initialize", hi.result?.serverInfo?.name === "gamma");
const pi = await ask("tools/call", { name: "project_info", arguments: {} });
check("gamma mcp works in the project of its folder", pi.result.content[0].text.includes("renamed by the agent"));
const g = await ask("tools/call", { name: "guide", arguments: { topic: "gamma" } });
check("guide gives the working instructions", !g.result.isError && g.result.content[0].text.length > 1000);
child.stdin.end();

check("ending the session", (await fetch(`${base}/mcp`, { method: "DELETE", headers: { Authorization: `Bearer ${info.token}`, "Mcp-Session-Id": session } })).status === 204);
await browser.close();
hub.kill();
console.log(`\n${passed.length} passed, ${failures.length} failed; pictures in ${out}`);
if (failures.length) { console.log(readFileSync(hubLog, "utf8").split("\n").slice(-20).join("\n")); process.exit(1); }
