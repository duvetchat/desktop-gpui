// Seeds the local stack (tools/local-stack.ts) with what the screenshots show: a Space with text and voice rooms in a
// category, its members, friends and a friend request, and some messages. API_URL is the stack's API.
const API = process.env.API_URL ?? "http://127.0.0.1:28150";
const CLIENT = "desktop-linux/1.2.2";
type Session = { token: string; session: string; id: string };

async function call(s: Session | null, method: string, path: string, body?: unknown) {
	const headers: Record<string, string> = { "X-Duvet-Client": CLIENT, "Content-Type": "application/json", "X-Forwarded-For": "10.7.0.1" };
	if (s) {
		headers.Authorization = `Bearer ${s.token}`;
		headers["X-Session-Token"] = s.session;
	}
	const r = await fetch(API + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
	const text = await r.text();
	if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${text}`);
	return text ? JSON.parse(text) : null;
}
async function login(name: string): Promise<Session> {
	const d = await call(null, "POST", "/api/auth/login", { email: `${name}@harness.test`, password: "harness-password-1" });
	const me = await call({ token: d.token, session: d.session_token, id: "" }, "GET", "/api/users/@me");
	return { token: d.token, session: d.session_token, id: me.id };
}
const [alice, bob, carol, dave] = await Promise.all(["alice", "bob", "carol", "dave"].map(login));
await call(alice, "PATCH", "/api/users/@me", { alias: "Alice" }).catch((e) => console.warn(String(e)));
await call(bob, "PATCH", "/api/users/@me", { alias: "Bob" }).catch((e) => console.warn(String(e)));

// Spaces reach clients over the gateway alone: their IDs are read from the stack's database.
const PG = process.env.PG_CONTAINER ?? "duvet-e2e-pg-w7";
function sql(q: string): string {
	const p = Bun.spawnSync(["docker", "exec", PG, "psql", "-U", "duvet", "-d", "duvet", "-tA", "-c", q]);
	if (p.exitCode !== 0) throw new Error(p.stderr.toString());
	return p.stdout.toString().trim();
}
const spaceId = (name: string) => sql(`SELECT id FROM "Spaces" WHERE name = '${name.replace(/'/g, "''")}' AND deleted_at IS NULL LIMIT 1`);
if (spaceId("Duvet Club")) {
	console.log("already seeded");
	process.exit(0);
}
await call(alice, "POST", "/api/spaces", { name: "Duvet Club", description: "Where the port gets checked" });
await call(alice, "POST", "/api/spaces", { name: "Night Owls" });
await call(bob, "POST", "/api/spaces", { name: "Bob's Garage" });
const club = { id: spaceId("Duvet Club") };
const general = { id: sql(`SELECT id FROM "Rooms" WHERE space_id = '${club.id}' AND type = 1 AND deleted_at IS NULL ORDER BY position LIMIT 1`) };
const cat = await call(alice, "POST", `/api/spaces/${club.id}/rooms`, { name: "Projects", type: 3 });
await call(alice, "POST", `/api/spaces/${club.id}/rooms`, { name: "design", type: 1, parent_id: cat.id });
await call(alice, "POST", `/api/spaces/${club.id}/rooms`, { name: "releases", type: 1, parent_id: cat.id });
await call(alice, "POST", `/api/spaces/${club.id}/rooms`, { name: "Lounge", type: 2 });
const invite = await call(alice, "POST", `/api/spaces/${club.id}/rooms/${general.id}/invites`, { max_age: 604800 });
for (const s of [bob, carol, dave]) await call(s, "POST", `/api/invites/${invite.code}/join`);

await call(alice, "POST", "/api/users/@me/friends/requests", { user_id: bob.id });
const pending = (await call(bob, "GET", "/api/users/@me/friends/requests")) as { id: string }[];
await call(bob, "POST", `/api/users/@me/friends/requests/${pending[0]!.id}/accept`);
await call(carol, "POST", "/api/users/@me/friends/requests", { user_id: alice.id });

const lines: [Session, string][] = [
	[alice, "Welcome to **Duvet Club**! This is where the GPUI port gets checked."],
	[bob, "Hey! Looks great so far 👀"],
	[carol, "Is the sign-in page done? The mascot looks right."],
	[alice, "It is. Next: the gateway, READY and the spaces column."],
	[dave, "I'll keep an eye on the `releases` room."],
];
for (const [s, content] of lines) await call(s, "POST", `/api/rooms/${general.id}/messages`, { content, type: 0 });
console.log(JSON.stringify({ space: club.id, general: general.id, invite: invite.code }));
