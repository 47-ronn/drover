import { useEffect, useRef, useState } from "react";
import "./app.css";
import {
  EMPTY_STATE,
  AuthRequired,
  fetchState,
  rememberToken,
  streamState,
  type ApiState,
} from "./api";
import { decideNotifications, type NotifyFlow, type SeenLanes } from "./notify";
import { dotChar, dotClass, orderPanes } from "./panes";

/**
 * Stage 0.5 (slice 1) — token auth. When the server demands a token the
 * page asks for it once (session only), then renders the same truth the
 * console drives: workflows from the store (live via /ws), the roster
 * from the relay board, and `connected` says which part is in reach.
 */
export default function App() {
  const [state, setState] = useState<ApiState>(EMPTY_STATE);
  const [link, setLink] = useState(false);
  // Optimistically open: only a 401 from the server flips the page to the
  // token gate — a tokenless server must never see a password box.
  const [authed, setAuthed] = useState(true);
  const [draft, setDraft] = useState("");
  // The NEEDS YOU alarm (the web's OSC 9): the permission is a browser
  // fact, asked once by a click on the rail chip; `unsupported` hides it.
  const [perm, setPerm] = useState<"unsupported" | NotificationPermission>(() =>
    typeof Notification === "undefined" ? "unsupported" : Notification.permission,
  );
  // The last lanes this page has seen — the dedup map of notify.ts. It
  // advances on every frame even while notifications are off, so a chip
  // enabled later never replays parks that predate it.
  const seenRef = useRef<SeenLanes | null>(null);

  const boot = () => {
    fetchState()
      .then((s) => {
        setState(s);
        setAuthed(true);
      })
      .catch((e) => {
        if (e instanceof AuthRequired) setAuthed(false);
      });
  };

  useEffect(() => {
    boot();
    const close = streamState(setState, setLink);
    return close;
  }, []);

  // One alarm per park, once — the console's notify policy (notify.ts).
  // The seen-map advances FIRST; the emission is the granted-only part.
  useEffect(() => {
    const flows: NotifyFlow[] = state.workflows.map((w) => ({
      id: w.id,
      name: w.name,
      lane: w.lane,
    }));
    const { announce, seen } = decideNotifications(seenRef.current, flows);
    seenRef.current = seen;
    if (perm !== "granted") return;
    for (const f of announce) {
      try {
        const n = new Notification(`drover: ${f.name} needs you`, {
          tag: f.id,
          body: "Parked on you — open the console to steer.",
        });
        n.onclick = () => {
          window.focus();
          n.close();
        };
        console.info(`notify: ${f.name} needs you`);
      } catch (err) {
        console.info(`notify: ${f.name} needs you — failed: ${String(err)}`);
      }
    }
  }, [state, perm]);

  const askNotify = () => {
    if (typeof Notification === "undefined") return;
    if (Notification.permission === "default") {
      Notification.requestPermission().then(setPerm);
    }
  };

  const submit = () => {
    rememberToken(draft.trim());
    setDraft("");
    boot();
  };

  const up = state.connected && link;

  if (!authed) {
    return (
      <div className="shell">
        <header className="rail">
          <span className="brand">drover</span>
          <span className="chip push">web · locked</span>
        </header>
        <main className="desk">
          <section className="card auth">
            <h2>This console is token-protected</h2>
            <p className="empty">
              Enter the access token (the operator's <code className="mono">[web] token</code>).
              It stays in this browser tab's session only.
            </p>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                submit();
              }}
            >
              <input
                className="mono"
                type="password"
                autoFocus
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                placeholder="access token"
              />
              <button type="submit">Open console</button>
            </form>
          </section>
        </main>
      </div>
    );
  }

  return (
    <div className="shell">
      <header className="rail">
        <span className="brand">drover</span>
        {up ? (
          <span className="chip push live">room {state.room} · live</span>
        ) : (
          <span className="chip push down">link down · retrying</span>
        )}
        {perm !== "unsupported" && (
          <button
            type="button"
            className={`chip notify${perm === "granted" ? " granted" : ""}`}
            onClick={askNotify}
            title={
              perm === "granted"
                ? "NEEDS YOU alarms are on — one per park"
                : perm === "denied"
                  ? "Notifications are blocked in this browser's site settings"
                  : "Ask for NEEDS YOU alarms (one per park)"
            }
          >
            notify {perm === "granted" ? "on" : perm === "denied" ? "blocked" : "off"}
          </button>
        )}
        <span className="chip">web · 0.5</span>
      </header>
      <main className="desk">
        <section className="card">
          <h2>Fleet</h2>
          {up ? (
            state.agents.length > 0 ? (
              <ul className="hosts">
                {state.agents.map((a) => (
                  <li key={a.id} className="host">
                    <div className="row host-row">
                      <span className="mono name">{a.name}</span>
                      <span className="muted">
                        {a.hostname} · {a.os}
                      </span>
                      {a.send_only && <span className="tag">send-only</span>}
                      {a.autonomous && <span className="tag">autonomous</span>}
                    </div>
                    {a.send_only ? (
                      <p className="empty panes-empty">
                        send-only: it runs nothing
                      </p>
                    ) : a.panes.length > 0 ? (
                      <ul className="panes">
                        {orderPanes(a.panes).map((p) => (
                          <li key={p.target} className="pane">
                            <span className={dotClass(p.state)}>
                              {dotChar(p.state)}
                            </span>
                            <span className="mono">{p.window}</span>
                            <span className="muted">{p.command}</span>
                            <span className="muted state-word">
                              {p.state ?? "unseen"}
                            </span>
                          </li>
                        ))}
                      </ul>
                    ) : (
                      <p className="empty panes-empty">
                        no panes on this host
                      </p>
                    )}
                  </li>
                ))}
              </ul>
            ) : (
              <p className="empty">The room is empty — no hosts have joined.</p>
            )
          ) : (
            <p className="empty">
              The fleet is out of reach — the relay link is down. Workflows
              below still tell the truth: they live in the store.
            </p>
          )}

          <h2>Workflows</h2>
          {state.workflows.length > 0 ? (
            <ul className="rows">
              {state.workflows.map((w) => (
                <li key={w.id} className="row workflow">
                  <span className="mono name">{w.name}</span>
                  <span className="mono state" data-lane={w.lane}>
                    {w.lane === "needs_you" ? "NEEDS YOU" : w.state}
                  </span>
                  <span className="muted">
                    → {w.dst_agent}
                    {w.max_iterations > 1 ? ` · ${w.iterations}/${w.max_iterations}` : ""}
                  </span>
                  {w.note && <span className="note">{w.note}</span>}
                </li>
              ))}
            </ul>
          ) : (
            <p className="empty">
              No workflows yet — arm one:{" "}
              <code className="mono">drover --db … arm --name w --dst local --prompt '…'</code>
            </p>
          )}
        </section>
        <p className="honest">
          State flows from the same engine the console drives. The terminal
          and the board views are the next stages.
        </p>
      </main>
    </div>
  );
}
