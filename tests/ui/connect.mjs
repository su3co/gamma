// Connect an agent from the gamma window: the dialog lists the harnesses and
// apps of this computer, one button gives each gamma's tools, and the entry
// for any other MCP client is there to copy. The hub runs with a home folder
// of its own, so no real settings are read or written: an app that keeps its
// servers in a file (the Claude desktop app) and a harness with a command
// for it (a stand-in `codex` that records what it was asked).
//
//   node tests/ui/connect.mjs [out-dir]
// Needs: target/release/gamma (or GAMMA_BIN), app/ui/dist, and Chromium
// (CHROMIUM=/path or `npx playwright install chromium`).
import { chromium } from "../../app/ui/node_modules/playwright-core/index.mjs";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, existsSync, mkdirSync, writeFileSync, openSync, chmodSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(new URL("../..", import.meta.url).pathname);
const out = resolve(process.argv[2] || join(root, "target", "connect"));
mkdirSync(out, { recursive: true });
const work = mkdtempSync(join(tmpdir(), "gamma-connect-"));
const home = join(work, "home");
const gamma = process.env.GAMMA_BIN || join(root, "target/release/gamma");

// the Claude desktop app has run here before and has a server of its own
const desktop = join(home, ".config", "Claude", "claude_desktop_config.json");
mkdirSync(join(home, ".config", "Claude"), { recursive: true });
writeFileSync(desktop, JSON.stringify({ preferences: { sidebar: "wide" }, mcpServers: { files: { command: "files-server", args: ["--root", "/data"] } } }, null, 2));
// a `codex` on PATH that writes down its arguments and, like the real one, keeps its servers in config.toml
mkdirSync(join(work, "bin"), { recursive: true });
writeFileSync(join(work, "bin", "codex"), `#!/bin/sh
echo "$@" >> "${join(work, "codex.calls")}"
mkdir -p "$HOME/.codex"
case "$2" in
  add) printf '[mcp_servers.gamma]\\ncommand = "%s"\\nargs = ["mcp"]\\n' "$5" > "$HOME/.codex/config.toml" ;;
  remove) : > "$HOME/.codex/config.toml" ;;
esac
`);
chmodSync(join(work, "bin", "codex"), 0o755);

mkdirSync(join(work, "cfg"), { recursive: true });
writeFileSync(join(work, "cfg", "config.toml"), `projects = ${JSON.stringify(join(work, "projects"))}\n`);
const { XDG_CONFIG_HOME, XDG_DATA_HOME, CODEX_HOME, ...inherited } = process.env;
const env = { ...inherited, HOME: home, PATH: `${join(work, "bin")}:/usr/bin:/bin`, GAMMA_RUNTIME_DIR: join(work, "rt"), GAMMA_DATA_DIR: join(work, "data"), GAMMA_CONFIG_DIR: join(work, "cfg"), GAMMA_NO_WINDOW: "1" };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const startHub = async (runtime, extra = []) => {
  const log = join(work, `${runtime}.log`);
  const hub = spawn(gamma, ["hub", "--port", "0", "--ui", join(root, "app/ui/dist"), ...extra], { env: { ...env, GAMMA_RUNTIME_DIR: join(work, runtime) }, stdio: ["ignore", openSync(log, "a"), openSync(log, "a")] });
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    if (existsSync(join(work, runtime, "hub.json"))) return { hub, log, info: JSON.parse(readFileSync(join(work, runtime, "hub.json"), "utf8")) };
  }
  throw new Error("hub did not start");
};
const { hub, log: hubLog, info } = await startHub("rt");
const base = `http://127.0.0.1:${info.port}`;
const api = (path, method = "GET", port = info.port, token = info.token) => fetch(`http://127.0.0.1:${port}${path}`, { method, headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body: method === "POST" ? "{}" : undefined });

const failures = [];
const passed = [];
const check = (what, ok, detail = "") => { (ok ? passed : failures).push(what + (ok || !detail ? "" : `: ${detail}`)); console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok || !detail ? "" : `: ${detail}`}`); };

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
const page = await browser.newPage({ viewport: { width: 1280, height: 860 } });
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
await page.goto(`${base}/?token=${info.token}`);
await page.locator(".start input[type=text]").waitFor();

await page.getByRole("button", { name: "Connect an agent" }).click();
const dialog = page.getByRole("dialog", { name: "Connect an agent" });
await dialog.waitFor();
const row = (id) => dialog.locator(`.connect-row[data-harness="${id}"]`);
await row("claude-desktop").waitFor();
const order = await dialog.locator(".connect-row").evaluateAll((rows) => rows.map((r) => r.dataset.harness));
check("the dialog lists what is installed here first", order.slice(0, 2).join() === "claude-desktop,codex" && order.includes("cursor") && order.includes("claude"), order.join());
check("a harness that is not installed says so and cannot be connected by its command", (await row("claude").innerText()).includes("Not installed") && await row("claude").getByRole("button", { name: "Connect" }).isDisabled());
await page.screenshot({ path: join(out, "connect-1-list.png") });

await row("claude-desktop").getByRole("button", { name: "Connect" }).click();
await row("claude-desktop").getByText("Connected").waitFor();
const said = await dialog.locator(".connect-said").innerText();
check("connecting an app says to start it again", said.includes("Claude (desktop app)") && said.includes("next time it starts"), said);
let file = JSON.parse(readFileSync(desktop, "utf8"));
check("the app's file has gamma and still has what it had", file.mcpServers.gamma.command === gamma && file.mcpServers.gamma.args.join() === "mcp" && file.mcpServers.files.command === "files-server" && file.preferences.sidebar === "wide" && Object.keys(file).join() === "preferences,mcpServers", JSON.stringify(file));

await row("codex").getByRole("button", { name: "Connect" }).click();
await row("codex").getByText("Connected").waitFor();
const calls = readFileSync(join(work, "codex.calls"), "utf8").trim().split("\n");
check("a harness with a command for it is asked with that command", calls.at(-1) === `mcp add gamma -- ${gamma} mcp`, calls.join(" | "));
await page.screenshot({ path: join(out, "connect-2-connected.png") });

await row("claude-desktop").getByRole("button", { name: "Remove" }).click();
await row("claude-desktop").getByRole("button", { name: "Connect" }).waitFor();
file = JSON.parse(readFileSync(desktop, "utf8"));
check("removing takes out gamma and nothing else", !("gamma" in file.mcpServers) && file.mcpServers.files.command === "files-server", JSON.stringify(file));

await dialog.locator(".connect-other summary").click();
const entry = JSON.parse(await dialog.locator(".connect-other pre").innerText());
check("any other client gets the entry to add", entry.mcpServers.gamma.command === gamma && entry.mcpServers.gamma.args.join() === "mcp");
await page.keyboard.press("Escape");
check("Escape closes the dialog", await dialog.count() === 0);

// an app that was never started here is made its file: the folder appears with it
const cursor = await (await api("/api/connect/cursor", "POST")).json();
check("an app without a settings folder yet gets its file", JSON.parse(readFileSync(join(home, ".cursor", "mcp.json"), "utf8")).mcpServers.gamma.command === gamma && cursor.targets.find((t) => t.id === "cursor").connected === true);
const unknown = await api("/api/connect/goose", "POST");
check("a name gamma does not know is refused with what to do", !unknown.ok && (await unknown.text()).includes("goose"));
check("the page raised no errors", errors.length === 0, errors.join("; "));

// a gamma served to other devices changes nobody's settings
const served = await startHub("rt-served", ["--public-host", "gamma.example.test", "--token-file", join(work, "served-token")]);
const servedToken = readFileSync(join(work, "served-token"), "utf8").trim();
const listing = await (await api("/api/connect", "GET", served.info.port, servedToken)).json();
const refused = await api("/api/connect/cursor", "POST", served.info.port, servedToken);
check("a gamma served to other devices connects no agents", listing.available === false && listing.targets.length === 0 && refused.status === 403, `${JSON.stringify(listing).slice(0, 200)} ${refused.status}`);
served.hub.kill();

await browser.close();
hub.kill();
console.log(`\n${passed.length} passed, ${failures.length} failed; pictures in ${out}`);
if (failures.length) { console.log(readFileSync(hubLog, "utf8").split("\n").slice(-20).join("\n")); process.exit(1); }
