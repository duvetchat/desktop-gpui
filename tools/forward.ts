// Forwards local TCP ports to others: `bun tools/forward.ts 9876:28150 8765:28151`. The source's web build targets
// localhost:9876 and :8765 (VITE_DOMAIN_TARGET_ENV=local), where the local stack (tools/local-stack.ts) isn't.
for (const pair of process.argv.slice(2)) {
	const [from, to] = pair.split(":").map(Number);
	Bun.listen<{ peer?: import("bun").Socket; queue: Uint8Array[] }>({
		hostname: "127.0.0.1",
		port: from,
		socket: {
			open(client) {
				client.data = { queue: [] };
				Bun.connect({
					hostname: "127.0.0.1",
					port: to,
					socket: {
						open(server) {
							client.data.peer = server;
							for (const chunk of client.data.queue) server.write(chunk);
							client.data.queue = [];
						},
						data(_, chunk) {
							client.write(chunk);
						},
						close() {
							client.end();
						},
						error() {
							client.end();
						},
					},
				}).catch(() => client.end());
			},
			data(client, chunk) {
				if (client.data.peer) client.data.peer.write(chunk);
				else client.data.queue.push(new Uint8Array(chunk));
			},
			close(client) {
				client.data.peer?.end();
			},
		},
	});
	console.log(`127.0.0.1:${from} -> 127.0.0.1:${to}`);
}
