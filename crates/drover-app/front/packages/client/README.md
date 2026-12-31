# @drover/client

A zero-dependency TypeScript client for applications built on drover. Supports Node 18+, Bun,
Deno, browsers, and edge runtimes. The daemon remains a separate service.

> Experimental in this release: names and shapes may change in the next release without a deprecation window. Pin the exact version.

```ts
import { drover } from "@drover/client";

const drover = await drover.connect();
const { workspace } = await drover.workspaces.resolveWorkspace({ body: { path: process.cwd() } });
const { session } = await drover.sessions.createSession({
  body: { workspace: workspace.id, agent_name: "claude" },
});
const reply = await drover.prompt({
  workspaceId: workspace.id,
  sessionId: session.id,
  message: "Summarize this repository.",
});
if (reply.kind === "stream") {
  for await (const chunk of reply.chunks) {
    if (chunk.type === "text-delta") process.stdout.write(chunk.delta);
  }
}
```

Node discovery checks `baseUrl`, `DROVER_URL`, the `daemon.json` in `home`/`DROVER_HOME`/`~/.drover`,
then `http://127.0.0.1:2123`. Browsers default to `http://localhost:2123`. Pass `token` for an app token;
Node also reads `DROVER_APP_TOKEN`. All operations accept an abort signal.

Use `promptResponse()` in a server route to forward the AI SDK UI message stream unchanged. Read
other SSE operations through `events(operationId, options)`, which reconnects with `Last-Event-ID`
after network or server failures. Client errors stop immediately; 20 consecutive failures stop the
stream. Aborting a prompt stops reading without canceling the daemon's turn.

Prompt helpers generate a command identity when `idempotencyKey` is omitted. Supply the same key
when retrying the same input to preserve its message identity and replay the daemon's receipt.

The Node-only `@drover/client/node` entry adds `drover.start({ home })` and
`close({ stopDaemon: true })`. It only stops the daemon this instance started while the same home
still names the owned process. Shutdown signals the retained child handle and waits for its exit,
so a daemon that replaces it cannot become the stop target. The main browser entry contains no Node modules.

Generated resource methods cover JSON operations. Exported `paths`, `operations`, `components`, and
`Operation*` helpers also work with other HTTP clients. There is no dependency on React or `ai`.

See [Build an app](https://github.com/47-ronn/drover), [chat UI](https://github.com/47-ronn/drover), and
[browser access](https://github.com/47-ronn/drover) for tutorials and API reference samples.
