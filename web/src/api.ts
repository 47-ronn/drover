// The state pipeline: one fetch to prime, one WebSocket to stay true.
// The JSON is `drover-web`'s ApiState — same words the console says
// (state strings verbatim, lanes computed server-side).

export type Lane = "needs_you" | "active" | "armed" | "done" | "ended";

export interface ApiAgent {
  id: string;
  name: string;
  hostname: string;
  os: string;
  send_only: boolean;
  autonomous: boolean;
}

export interface ApiWorkflow {
  id: string;
  name: string;
  state: string;
  lane: Lane;
  dst_agent: string;
  note: string | null;
  iterations: number;
  max_iterations: number;
  require_gate: boolean;
}

export interface ApiState {
  room: string;
  connected: boolean;
  me: string;
  agents: ApiAgent[];
  workflows: ApiWorkflow[];
  updated_at: number;
}

export const EMPTY_STATE: ApiState = {
  room: "",
  connected: false,
  me: "",
  agents: [],
  workflows: [],
  updated_at: 0,
};

export async function fetchState(): Promise<ApiState> {
  const res = await fetch("/api/state");
  if (!res.ok) throw new Error(`api/state: ${res.status}`);
  return (await res.json()) as ApiState;
}

/**
 * Opens /ws and feeds every state frame to `onState`. Returns the closer.
 * Reconnects with a short backoff while the page lives; `onLink(false)`
 * fires when the stream drops — the page says so instead of freezing on
 * a stale snapshot.
 */
export function streamState(onState: (s: ApiState) => void, onLink: (up: boolean) => void): () => void {
  let closed = false;
  let socket: WebSocket | null = null;
  let timer: number | undefined;

  const open = () => {
    if (closed) return;
    const url = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`;
    socket = new WebSocket(url);
    socket.onopen = () => onLink(true);
    socket.onmessage = (ev) => {
      try {
        onState(JSON.parse(ev.data as string) as ApiState);
        onLink(true);
      } catch {
        /* a partial frame is dropped whole; the next one repairs */
      }
    };
    socket.onclose = () => {
      if (closed) return;
      onLink(false);
      timer = window.setTimeout(open, 2000);
    };
    socket.onerror = () => socket?.close();
  };

  open();
  return () => {
    closed = true;
    if (timer !== undefined) window.clearTimeout(timer);
    socket?.close();
  };
}
