import { useEffect, useState } from "react";
import "./app.css";
import { EMPTY_STATE, fetchState, streamState, type ApiState } from "./api";

/**
 * Stage 0.2 — the state pipeline. The page renders the SAME truth the
 * console drives: workflows from the store (live via /ws), the roster
 * from the relay board, and `connected` says which part is in reach.
 * The marks reuse the console's lanes: red = NEEDS YOU (the one loud
 * thing), brand = on the move, success = done, muted = at rest.
 */
export default function App() {
  const [state, setState] = useState<ApiState>(EMPTY_STATE);
  const [link, setLink] = useState(false);

  useEffect(() => {
    fetchState().then(setState).catch(() => setLink(false));
    const close = streamState(setState, setLink);
    return close;
  }, []);

  const up = state.connected && link;

  return (
    <div className="shell">
      <header className="rail">
        <span className="brand">drover</span>
        {up ? (
          <span className="chip push live">room {state.room} · live</span>
        ) : (
          <span className="chip push down">link down · retrying</span>
        )}
        <span className="chip">web · 0.2</span>
      </header>
      <main className="desk">
        <section className="card">
          <h2>Fleet</h2>
          {up ? (
            state.agents.length > 0 ? (
              <ul className="rows">
                {state.agents.map((a) => (
                  <li key={a.id} className="row">
                    <span className="mono name">{a.name}</span>
                    <span className="muted">
                      {a.hostname} · {a.os}
                    </span>
                    {a.send_only && <span className="tag">send-only</span>}
                    {a.autonomous && <span className="tag">autonomous</span>}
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
