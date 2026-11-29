// A local Duvet for the port's checks and screenshots: the API's own e2e harness (a checkout of duvet-api's `dev`,
// API_DIR) on its worker 7, so it never takes the stacks of the harness's own runs (worker 0 and up). It brings the
// containers up, migrates a fresh database and seeds it (alice, bob, carol and dave, password "harness-password-1"),
// starts the fakes (S3, mail, web), the API and the gateway, prints their addresses, and keeps them up until stopped.
//
//   API_DIR=/path/to/api-dev API_EXE=… GW_EXE=… bun tools/local-stack.ts
import { readFileSync } from "node:fs";
import { join } from "node:path";

process.env.E2E_WORKER ??= "7";
const API_DIR = process.env.API_DIR;
if (!API_DIR || !process.env.API_EXE || !process.env.GW_EXE) throw new Error("set API_DIR, API_EXE and GW_EXE");
const HARNESS = join(API_DIR, "tests", "e2e");
const lib = await import(join(HARNESS, "lib.ts"));
const s = lib.stackOf(Number(process.env.E2E_WORKER));

async function run(cmd: string[], env: Record<string, string | undefined> = process.env) {
	const p = Bun.spawn(cmd, { env, stdout: "pipe", stderr: "pipe", cwd: "/tmp" });
	const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
	if (code !== 0) throw new Error(`${cmd.join(" ")}: ${err.trim() || out.trim()}`);
	return out + err;
}
const cli = lib.CLI as string;
const composeEnv = { ...process.env, E2E_SUFFIX: s.suffix, E2E_PG_PORT: String(s.pgPort), E2E_DF_PORT: String(s.dfPort) };
const compose = (...args: string[]) => run([cli, "compose", "-p", s.project, "-f", join(HARNESS, "compose.yml"), ...args], composeEnv);
const psql = (sql: string) => run([cli, "exec", s.pgContainer, "psql", "-U", "duvet", "-d", "duvet", "-v", "ON_ERROR_STOP=1", "-tA", "-c", sql]);

await compose("down", "-v").catch(() => {});
await compose("up", "-d");
for (let i = 0; ; i++) {
	try {
		await run([cli, "exec", s.pgContainer, "pg_isready", "-h", "127.0.0.1", "-U", "duvet", "-d", "duvet"]);
		if ((await psql("SELECT 1")).trim() === "1") break;
	} catch (e) {
		if (i > 60) throw e;
	}
	await Bun.sleep(1000);
}
const gooseEnv: Record<string, string | undefined> = { ...process.env, GOOSE_DRIVER: undefined, GOOSE_DBSTRING: undefined, GOOSE_MIGRATION_DIR: undefined };
const dsn = `host=127.0.0.1 port=${s.pgPort} user=duvet password=duvet dbname=duvet sslmode=disable`;
await run([process.env.GOOSE ?? "goose", "-dir", join(API_DIR, "database", "migrations"), "postgres", dsn, "up"], gooseEnv);
await psql(readFileSync(join(HARNESS, "seed.sql"), "utf8"));

lib.startFakes();
lib.startApi("local-api");
if (!(await lib.apiUp())) throw new Error(`the API didn't start: ${lib.logPath("local-api")}`);
lib.startGateway("local-gateway");
if (!(await lib.gatewayUp())) throw new Error(`the gateway didn't start: ${lib.logPath("local-gateway")}`);
console.log(JSON.stringify({ api: lib.API, ws: lib.WS_BASE, s3: lib.S3_URL, logs: lib.LOGS, users: ["alice", "bob", "carol", "dave"], password: "harness-password-1" }));
await new Promise(() => {});
