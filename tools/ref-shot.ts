// Screenshots of the source app (its web build at the pinned commit, served at REF_URL) signed in as a local stack's
// user, through Chrome's DevTools protocol: `bun tools/ref-shot.ts <out.png> [user] [path] [dark|light] [wait ms]`.
// The page gets the session as the source's logIn leaves it in localStorage, then loads `path` (`/app.html`).
import { spawn } from "node:child_process";

const [out, user = "alice", path = "/app.html", theme = "dark", waitMs = "6000"] = process.argv.slice(2);
if (!out) throw new Error("usage: ref-shot.ts <out.png> [user] [path] [dark|light] [wait ms]");
const REF = process.env.REF_URL ?? "http://localhost:5173";
const API = process.env.API_URL ?? "http://127.0.0.1:28150";

const login = await fetch(`${API}/api/auth/login`, {
	method: "POST",
	headers: { "Content-Type": "application/json", "X-Duvet-Client": "web/1.2.2", "X-Forwarded-For": "10.7.0.2" },
	body: JSON.stringify({ email: `${user}@harness.test`, password: "harness-password-1" }),
}).then((r) => r.json());

const port = 9300 + Math.floor(Math.random() * 500);
const profile = `/tmp/claude-1000/chrome-${port}`;
const chrome = spawn("google-chrome", [
	"--headless=new", "--disable-gpu", "--hide-scrollbars", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`,
	"--window-size=1440,900", ...(theme === "dark" ? ["--force-dark-mode"] : []),
	// REF_CHROME_ARGS: more flags, as a fake microphone for a recording (--use-fake-device-for-media-stream).
	...(process.env.REF_CHROME_ARGS ?? "").split(" ").filter(Boolean),
	"about:blank",
], { stdio: "ignore" });

async function target(): Promise<string> {
	for (let i = 0; i < 50; i++) {
		try {
			const list = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()) as { type: string; webSocketDebuggerUrl: string }[];
			const page = list.find((t) => t.type === "page");
			if (page) return page.webSocketDebuggerUrl;
		} catch {}
		await Bun.sleep(200);
	}
	throw new Error("Chrome didn't start");
}
const ws = new WebSocket(await target());
await new Promise((r) => (ws.onopen = r));
let nextId = 1;
const waiting = new Map<number, (v: any) => void>();
ws.onmessage = (e) => {
	const m = JSON.parse(String(e.data));
	if (m.id && waiting.has(m.id)) waiting.get(m.id)!(m.result ?? m.error);
};
const send = (method: string, params: object = {}) =>
	new Promise<any>((resolve) => {
		const id = nextId++;
		waiting.set(id, resolve);
		ws.send(JSON.stringify({ id, method, params }));
	});

await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
await send("Page.navigate", { url: `${REF}/sign-in.html` });
await Bun.sleep(1500);
const store = {
	duvet_session_token: login.token,
	duvet_refresh_token: login.session_token,
	duvet_session_refreshed_at: String(Date.now()),
	"duvet.theme.v1": theme,
	...(process.env.REF_STORAGE ? JSON.parse(process.env.REF_STORAGE) : {}),
};
await send("Runtime.evaluate", { expression: `(${(s: Record<string, string>) => { for (const [k, v] of Object.entries(s)) localStorage.setItem(k, v); }})(${JSON.stringify(store)})` });
await send("Page.navigate", { url: `${REF}${path}` });
await Bun.sleep(Number(waitMs));
if (process.env.REF_EVAL) {
	await send("Runtime.evaluate", { expression: process.env.REF_EVAL, awaitPromise: true });
	await Bun.sleep(1500);
}
// REF_CLICKS: real mouse input after the script, as vpointer gives the port: "x,y" a left click, "r:x,y" a right one,
// "m:x,y" a move (a hover), "t:text" typing (`_` a space), "k:Enter" a key, "wait:ms" a pause, space-separated. A popover that opens on a pointer press ignores a script's synthetic events.
for (const step of (process.env.REF_CLICKS ?? "").split(/\s+/).filter(Boolean)) {
	if (step.startsWith("wait:")) {
		await Bun.sleep(Number(step.slice(5)));
		continue;
	}
	// "until:selector": waits (30 s at most) for an element to show, as a notice that comes at its own time.
	if (step.startsWith("until:")) {
		const selector = JSON.stringify(step.slice(6).replaceAll("_", " "));
		for (let i = 0; i < 150; i++) {
			const found = await send("Runtime.evaluate", { expression: `!!document.querySelector(${selector})`, returnByValue: true });
			if (found?.result?.value) break;
			await Bun.sleep(200);
		}
		await Bun.sleep(500);
		continue;
	}
	if (step.startsWith("t:")) {
		await send("Input.insertText", { text: step.slice(2).replaceAll("_", " ") });
		await Bun.sleep(400);
		continue;
	}
	if (step.startsWith("k:")) {
		// "k:ctrl+k": the key with Ctrl held.
		const ctrl = step.slice(2).startsWith("ctrl+");
		const key = ctrl ? step.slice(7) : step.slice(2);
		const code = key === "Enter" ? 13 : key === "Escape" ? 27 : key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0;
		const keyCode = key.length === 1 ? `Key${key.toUpperCase()}` : key;
		for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key, code: keyCode, windowsVirtualKeyCode: code, modifiers: ctrl ? 2 : 0, text: type === "keyDown" && key === "Enter" ? "\r" : undefined });
		await Bun.sleep(400);
		continue;
	}
	if (step.startsWith("s:")) {
		const [sx, sy, dy] = step.slice(2).split(",").map(Number);
		await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: sx, y: sy, deltaX: 0, deltaY: dy });
		await Bun.sleep(600);
		continue;
	}
	if (step.startsWith("m:")) {
		const [mx, my] = step.slice(2).split(",").map(Number);
		await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: mx, y: my });
		await Bun.sleep(400);
		continue;
	}
	const right = step.startsWith("r:");
	const [x, y] = step.replace(/^r:/, "").split(",").map(Number);
	const button = right ? "right" : "left";
	await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
	await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button, clickCount: 1 });
	await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button, clickCount: 1 });
	await Bun.sleep(600);
}
const shot = await send("Page.captureScreenshot", { format: "png" });
await Bun.write(out, Buffer.from(shot.data, "base64"));
ws.close();
chrome.kill();
// Each run's profile is ~125 MB: it goes once Chrome has let go of it.
await new Promise((r) => chrome.once("exit", r));
const { rmSync } = await import("node:fs");
rmSync(profile, { recursive: true, force: true });
console.log(out);
