// Signs a seeded user of the local stack in for tools/shot.sh: writes the app's storage.json, as a sign-in leaves it,
// into the data folder given (XDG_DATA_HOME/duvet/stable).
//   bun tools/sign-in-shot.ts <xdg data home> [user] [extra key=value ...]
const API = process.env.API_URL ?? "http://127.0.0.1:28150";
const [home, user = "alice", ...extra] = process.argv.slice(2);
if (!home) throw new Error("usage: bun tools/sign-in-shot.ts <xdg data home> [user]");
const r = await fetch(`${API}/api/auth/login`, {
	method: "POST",
	headers: { "Content-Type": "application/json", "X-Duvet-Client": "desktop-linux/1.2.2", "X-Forwarded-For": "10.7.0.9" },
	body: JSON.stringify({ email: `${user}@harness.test`, password: "harness-password-1" }),
});
if (!r.ok) throw new Error(`login: ${r.status} ${await r.text()}`);
const d = await r.json();
const storage: Record<string, string> = {
	duvet_session_token: d.token,
	duvet_refresh_token: d.session_token,
	duvet_session_refreshed_at: String(Date.now()),
};
for (const pair of extra) {
	const [k, ...v] = pair.split("=");
	storage[k] = v.join("=");
}
const dir = `${home}/duvet/stable`;
await Bun.$`mkdir -p ${dir}`;
await Bun.write(`${dir}/storage.json`, JSON.stringify(storage));
console.log(dir);
