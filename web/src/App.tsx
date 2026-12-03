import "./app.css";

/**
 * Stage 0.1 — the static shell. The marks reuse the console's own state
 * vocabulary (✓ settled · ○ pending) so the two fronts read alike.
 * The engine arrives with 0.2: until then nothing here talks to it, and
 * the page says so.
 */
const stages = [
  { mark: "✓", lane: "done", label: "shell & tokens", stage: "0.1", now: true },
  { mark: "○", lane: "queued", label: "fleet state from the engine", stage: "0.2" },
  { mark: "○", lane: "queued", label: "agent terminal", stage: "0.3" },
  { mark: "○", lane: "queued", label: "workflow board & NEEDS YOU", stage: "0.4" },
  { mark: "○", lane: "queued", label: "access token for the outside world", stage: "0.5" },
];

export default function App() {
  return (
    <div className="shell">
      <header className="rail">
        <span className="brand">drover</span>
        <span className="chip">web · stage 0.1</span>
      </header>
      <main className="desk">
        <section className="card">
          <h1>Fleet console</h1>
          <p className="lede">
            drover drives your remote-agents fleet from one place: hosts,
            agent terminals, workflow runs. This browser front is its newest
            shell — a frame for now; the engine plugs in next.
          </p>
          <ul className="stages">
            {stages.map((s) => (
              <li key={s.stage} className={s.now ? "stage now" : "stage"}>
                <span className={s.now ? "mark done" : "mark queued"} aria-hidden="true">
                  {s.mark}
                </span>
                <span className="label">{s.label}</span>
                <span className="stage-no">{s.stage}</span>
              </li>
            ))}
          </ul>
          <p className="honest">Nothing here talks to the engine yet.</p>
        </section>
      </main>
    </div>
  );
}
