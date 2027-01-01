# Drover

**The fleet workflow orchestrator** for [remote-agents](https://github.com/47-ronn/remote-agents-mcp) — a console (TUI) control tower that drives the machines of your fleet through *synchronized workflows*: fork-join over autonomous AI tasks, verify-and-loop contracts, and human gates.

> *A drover moves the herd. The herd is your `remote-agent` hosts; the drover is the one that plans where it goes.*

```
┌──────────────┐   wss:// (E2E-encrypted, same relay rooms)   ┌──────────────┐
│    drover    │◀───────────────────────────────────────────▶│  remote-agent│
│  orchestrator│                  commands                    │    hosts     │
│  TUI console  │◀───────────────────────────────────────────▶│  (unchanged) │ )
│              │           task status + results              │              │
└──────────────┘                                             └──────────────┘
```

`remote-agents-mcp` is the transport (relay rooms, E2E crypto, UDP/QUIC data channels). `drover` is the **workflow layer** that was missing: it joins the room as another peer — speaking the same wire protocol (`remote-agents-shared`) — and orchestrates the *autonomous AI tasks* already running on every host.

## What it adds on top of a fleet

- **Workflows (chains v2)** — "when these tasks finish, dispatch this prompt there":
  - **multi-source join**: arm on N source tasks with `all` or `any` semantics (fork-join),
  - **wake conditions**: a deadline after arming — the workflow fires *even if the join is not met*; pending sources ride along as explicit `timeout` rows (a pure timer when no sources are set). The deadline escapes the *join*, never the *human*: a gated workflow parked at `NEEDS YOU` holds past its deadline until approved — and approving after the world moved re-checks the sources (changed ones re-park, never fire blind). The same honesty the letters have, on **every** carrier: at the fire moment a *proven* send-only destination (the roster shows it accepts no commands) ends the workflow `failed` at once with the roster's words — no retry loop; the verify-loop's re-fire and the corrupt-row recovery hit the same gate (`fire-refused` in the journal), and a *proven* send-only **verifier** ends the verify the same way (`verify-refused`) — an unknown host is not proof, the wire judges it (a down host retries until it joins or stalls),
  - **verify-and-loop**: after the follow-up finishes, run a verify command on a host; a failing verify re-dispatches up to `max_iterations` (bounded by design — no runaway agent loops),
  - **human gate**: park the workflow at `NEEDS YOU` until a human approves (from the console, or `drover approve <id|name>`); cancelling a workflow also cancels its dispatched task on the host (`TaskCancel`),
  - **stalled**: a workflow waiting with no progress for 6 h (dead source/dst host) ends `stalled` — a parked `needs_human` waits forever, a human holds it; the 6 h clock is wall-clock and reads the store, so the sweep runs while the link is down too,
  - **offline**: the relay link is a fact, not an assumption — while it is down the header carries `○ offline` and the engine's wire legs stand still, honestly: the step machine rides the connected loop, so a pending row speaks instead of pretending progress (`waiting for the wire — the room judges when it returns` — the row's WHY slot, where a store note doesn't already say why), and a fire is a dispatch — nothing fires and no join judges its sources without the room (a join over sources does not park offline either). The store-true legs keep walking: a gated arm with no sources parks at `NEEDS YOU` right away — the badge answers without a network, in the online park's own words — and an approval survives the outage: an unreachable source is silence, not a changed world, so only a *proven* change re-parks (never fire blind, wire or no wire). The F3 journal names **why** the link is down — `offline: relay auth failed: …` vs `offline: connect relay: …` (once per cause, not per retry — a changed cause is news) — and says `online: room … · session …` when the arc closes; auth-refused and relay-down stopped looking identical. The store file's own truth is a boot fact too: a path that will not open runs the session **in memory** (`nothing persists this session`) — F4 carries the `STORE:` word and every CLI verb refuses at that border (rc 3) instead of arming rows into a memory that dies with the process.
  - **named endings**: every workflow ends in exactly one of `done`, `blocked`, `failed`, `exhausted`, `stalled`, `cancelled` (`no-op` is reserved — the parser and the store accept it for external rows, but no engine path ends a workflow with it today) — no zombie states.
- **Fleet messages** — `drover send --to <agent> --topic <t> --payload '…'` delivers an envelope *into the working context of a running agent* (it lands in the host AI's input mid-flight, Herdr-style); the agent's answer is collected back and shown in `drover inbox`. Two agents exchanging intermediate results — not just follow-ups after a task finishes. The stop half: `x` in the inbox withdraws a queued envelope (the delivery stops) and a delivered one's running task is cancelled on the host.
- **Recorded runs** — every arm, park, approve, fire, wake, verify, ending, delivery, reply, cancel, and withdraw lands in a run journal: `drover log <id|name|task-id>` prints the evidence — the full uuid, the workflow's name, **or the 8-char handle the board cards and the F3 journal speak** (`task 6ed42fbf …` → `drover log 6ed42fbf`; an ambiguous prefix refuses naming the rows, it never guesses). The header answers where the run stands now (`— state → holder`) on every currency: a fired task's handle opens its owner's story with the owner's state and holder riding the header — the trail and its headline cannot disagree. A resumed dialog's task is its own reference: `drover log <task-id>` prints what the work actually said (the full output the F3 end-line gist clips); while the task is LIVE the trail is empty by design and the header answers instead (`… (resumed "…" on host — live)`) — the old "no events recorded" refusal lied about a run that was alive. `drover tasks` is the machine's face of what the fleet is running: every tracked task, newest first, the store's status word leading and the host's own `queued/running` beside it — the listing the 1022 hang diagnosis had to chase by hand.
- **Workflows as files** — `~/.config/drover/workflows.d/*.toml` declares workflows (auto-armed on start and re-scanned live every ~10 s by the running drover — the console's tick, the headless daemon's engine tick — a dropped file arms without a restart; idempotent per name), and `~/.config/drover/AGENTS.md` self-describes the DSL to any agent — the same files `sync_dir` can distribute fleet-wide.
- **The board** — one screen showing every host, every workflow, and *who holds the next step* (a source, the destination runner, the verify command, or you). `⏎` opens the full contract of a workflow or the card of a host; `t` opens the **transcript of the fired task** (`TaskGet`: status, exit code, full output + error, **plus the verify journal** — every verify pass with its command, exit code and output tail; **the tail follows a reader who sits on it** — a running task's output streams under them, and scrolling up pins the place, the same sticky-read contract as the screen); **`p`/`n` inside the transcript walk the workflow's iterations** — every fired task of a verify loop opens by the same door (the store keeps every iteration's handle), the head names `iteration N of M`, and a search needle rides the walk. **The board repaints on the console's engine tick (`2 s`)** — a row an outside hand wrote (`drover arm` / `drover cancel` from a script) becomes visible within one tick of landing in the store; anything you do inside the console wakes the engine at once, and `r` forces a tick now — scripts that must not guess coordinate with `drover wait <id> --until <state>`.
- **Persistence** — workflows live in SQLite (`~/.local/share/drover/workflows.db`); restart drover and running workflows resume their watch (a task whose executor died with an uncleanly killed console is reaped at boot and its row ends honestly on the first tick, named by the reaper's word — instead of begging a corpse), parked ones stay parked. The console's own log (`drover.log`, shown in F4) is trimmed at boot to a 256 KB tail past 1 MB, with the whole pre-trim file kept one generation deep as `drover.log.1`.

## The console (v0.3): a wrapper around your agents

The main screen is not a dashboard — it **is the agent's terminal**: pick a host (↑/↓), pick its pane (←/→), and what you see is its live screen; type and ⏎ sends a line straight into it. Three views:

| View | What it is | Keys |
|---|---|---|
| `[1] screen` | the agent wrapper: live pane screen with **scrollback**, input line, panes strip (the panes the host's **agent hosts** — your own terminal's panes don't show) | `↑↓` agent · `←→` pane · type + `⏎` send · **the input line is a text editor**: `←/→`/Home/End move the cursor, `ctrl+a/e` line ends, `ctrl+u/k` kill to start/end, `ctrl+w` kill word, `ctrl+b/f` word step, `ctrl+d`/Delete delete — **with text in the line these edit it** (a long line windows, the cursor stays visible, `→ target` keeps its place; paste lands at the cursor); with text in the line `↑/↓` walk the **sent-line history** (readline semantics: `↑` recalls the older sent line, `↓` comes back, `↓` past the newest hands the interrupted draft back — the walk never moves the fleet); **`ctrl+r` reverse-searches that history** (readline's other verb: the needle types into the row and narrows live — the matching line rides the editor window with its `i of N` place, another `ctrl+r` walks older matches, `⏎` recalls the match into the line, `esc` aborts with the draft intact; an empty ring refuses in words); empty line: `↑/↓` pick the agent, `←/→` browse panes and `ctrl+u/d/e/End` scroll/snap as before, `esc` clears · `PgUp/PgDn` scroll · `ctrl+u/ctrl+d` half page · `ctrl+e` live · **the scrolled read pins its place**: new output slides **under** the window while the agent prints — the rows you read stay put and the distance badge grows instead (herdr's "stays pinned when you navigate into history"); when the reading spot leaves the pane's memory, the view lands on the oldest rows the pane still keeps · **`ctrl+t` direct (keys+mouse → agent)** · `ctrl+p` start pane (the form: `on agent` · `name` · **`in dir` — an absolute path on the host starts the pane there** (`tmux -c`, empty = the agent's default) · `cli`) · `ctrl+k` kill · **`ctrl+v` paste the held yank** (every yank — copy-mode `y`, a drag, an inbox `y` — holds inside drover; the paste lands at the caret like a bracketed paste; nothing held says so) · **`ctrl+y`/`F2` copy mode**: `hjkl`/arrows move · **`w/b/e` SMALL words** (a word is a run of one class — letters/digits or punctuation — `foo/bar` hops token by token) · **`W/B/E` BIG words** (a run of non-whitespace — paths, flags and urls ride whole) · **`{`/`}` paragraph tops** · `0/$` line ends (the line's visible end — the cursor never leaves the pane's visible columns, so `h/l` stay alive at the tail of a row wider than the pane; a search landing past the cut stays truthful to the text and the cursor cell parks at the edge) · `PgUp/PgDn` · **`ctrl+b`/`ctrl+f` page · `ctrl+u`/`ctrl+d` half page** · `g/G` · **`/`/`?` search** — a real editor: `←/→` move the caret, `ctrl+u/k/w/d` kill/delete mid-line, matches underline **live as you type** with a live `⌕ n` count, a lowercase query matches any case (**smart-case** — one uppercase char makes it literal), `⏎` jumps (with `?` the jump goes **up**, toward older output — the prompt paints `copy ▏ ?` and `⌕?`), `n`/`N` repeat **in the search's direction** (`N` inverts) with wrap, `⌕ i/n` in the footer · `v`/`Space` select · **`V` whole lines** · `shift+arrows` extend · `y`/`⏎` yank via **OSC52** (inside tmux the sequence is also sent passthrough-wrapped, so the outer terminal's clipboard gets it even with `set-clipboard off` — tmux ≥ 3.3 with `allow-passthrough on`) · **`o` opens the URL under the cursor** with the system opener — a URL the pane wrapped across rows opens **whole** (the pane's capture already joins the wraps: tmux hands the logical line, so the detector reads whole rows and never glues neighbors — a link ends where its row's span ends; a miss says so, copy mode stays) · `esc`/`q` exit |
| `[2] workflows` | the board — master/detail: the list on the left, the selected workflow's full contract and **who holds the next step** on the right | `j/k` move · `PgUp/PgDn` page · `Home`/`End` ends (the **shown** rows — a narrowed board's ends are its own) · **`n` next NEEDS YOU** (the last mile for the header's `!! N needs you` shout — wraps, rides the **shown** rows so a narrowed board walks its own questions, and speaks honestly when there is nothing to walk to — with other consoles' parks on the board it names them and where the y lives; `y` then approves the landed row) · `y` approve · `x` cancel · `a` arm · **`Space` selection** (compozy's selection bar): marks the row under the cursor (`+` in the lead, `· N selected` in the board's title), **`A`** marks every **shown** row — a narrowed board selects its own — pressed again when everything shown is marked it clears the whole set; **`X` cancels the selection in one confirm** (only the ACTIVE rows are asked — a row that ended before the ask is never a doomed question — and one summary toast names the counts: `cancelled 2 · 1 already ended · 1 gone from the store`); `esc` clears the marks (before it leaves the view), `ctrl+click` toggles a row's mark · **`c` sweeps the ended rows** (compozy's archived-cleanup parity): one confirm names the FULL board's count (the sweep clears what a filter hides too) and the active rows are never in the question; the store's own count answers in the toast (`cleared N ended`), the marks drop with their rows, one journal line says the sweep. **The trails stop resolving in `drover log`** — the name and the 8-char handle die with the row (only a remembered full run id still reaches the events window, until it decays); the recent lines stay readable in the F3 feed until they roll off — the sweep clears the board, not the console's memory of it · **`R` re-arm** an ended workflow (pre-fills the arm form — the prompt's rows ride verbatim — verify host included) · `s` message · **`o` screen** — the row's dst IS the agent running the follow-up: `o` jumps to `[1]` aimed at it (the roster answers the name — a ghost or an ambiguous twin speaks and the board stays; the contract answers `o` from the reading place too) · `⏎` full screen (the contract answers the row's own verbs — `y`/`x`/`t`/`J`/`o`/`R` — `esc` closes) · **`t` transcript** of the fired task (full output, `PgUp/PgDn`, `←/→` on long lines, `esc`; a **running** task's transcript refetches itself every ~2 s — the completion lands in the open modal while you read, and **the tail follows a reader who sits on it**: new output slides under a pinned read instead of dragging your place away, and arriving back at the tail resumes the ride — the [1] sticky-read contract, wave 1155 family), and the **verify journal** follows the workflow live, so a pass that runs mid-read shows up too; **`p`/`n` walk the workflow's iterations** — every fired task of a verify loop opens by the same door, the head names `iteration N of M`, the footer sells only the neighbours that exist, and the applied `/` needle rides the walk) · **`J` journal** — the board's reverse door: opens the F3 journal narrowed to **this workflow's life** (its `parked`/`fired`/`ended` lines under the prefilled filter, the newest on top; a fired row keeps `T` one press away; `esc` returns to your row; the **full-screen contract** answers `J` too — `esc` returns to the contract) · **`/` live filter** — a real editor: type to narrow by name/agent/note, `←/→` move the caret once the query has text, `ctrl+u/k/w/d` kill/delete mid-line, `Enter` keeps, `esc` clears; the header's `N of M` keeps its place no matter how long the query grows; `PgUp/PgDn` page the matches). In the arm form, the **dst row's ctrl+p** picks the host the workflow runs on from the fleet's command-capable peers (a send-only peer runs nothing and is not a destination; **`/` filters the hosts by name — a real editor, `esc` returns the form; the list follows the fleet live — a host that joins or leaves under the open picker lands in it, the cursor rides its host**), the **src row's ctrl+p** picks sources from ANY command-capable host — the picker starts on dst (or on the fleet's first command-capable peer when dst is empty) and `Tab` cycles to the next (`/` filters the live tasks — a real editor over the prompt text and the task id, `⏎` toggle, `g` merge, `esc` cancel; picks survive host switches); a **refused submit** (empty name/dst/prompt, bad max-iter/wake-in) lands the caret on the row that refused; the **prompt is multi-line** — `ctrl+j` breaks a line (a pasted chunk keeps its newlines) — and the form arms what it shows, so **`R` re-arm keeps the contract's prompt rows verbatim** (the same letter rule as `s`'s payload) |
| `[3] hosts` | the fleet as a **tree**: host → its CLIs → the panes its agent hosts (running each CLI), plus its **existing dialogs** (auto-indexed at startup by the host's own agent) | `j/k` move · `PgUp/PgDn` page (the page is the tree's current height — a 30-pane fleet stops being 30 `j` presses) · `Home`/`End` ends (the first/last visible row) · **the tree's shape follows the focus**: a host's pane rows render only while the cursor is inside that host, and a step across hosts lands on the neighbor's **host row** (the card, the cursor and the row verbs always name one host) · **the cursor row's caret glows** — a dim `▸`/`▾` is only the fold (a glowing caret is the cursor, on every surface) · ``←`/`h` folds (on a child row they climb to the parent), `→`/`l`/`space` unfold — and on an already-open row they step into the first child · `g`/`G` jump the host card to its top/end — the card's scroll, not the rows' walk (those ends are `Home`/`End`) · click opens a branch · `⏎` on a host = dialogs (pick → resume; **`/` filters the list** by title/provider/cwd — a real editor, an honest `N of M`, esc closes; `g`/`G` the list's ends; the resume form names what runs when this console carries a `--local-runner` override — the peer's resume leg runs the dialog's own CLI regardless), on a CLI = its model (that picker filters on `/` too — the name after the provider slash; idle letters still jump, within the **shown** set — `Home`/`End` are its ends), on a pane = jump to it · `/` search the host's history (BM25 — while the host answers the form says `searching <host> · the hits replace this form`, a repeat `⏎` speaks `already searching` instead of re-asking, `esc` cancels the wait) · **`S` search the whole fleet** (one query, every drivable host's index; the hits name the host, a failed host speaks a note; while the answers travel the form counts them — `searching · N of M hosts answered · hits replace this form` — and a repeat `⏎` speaks `already searching` instead of re-asking every host) — both hit lists walk like every list (`j/k`, `PgUp/PgDn`, `g/G`, `Home`/`End`); on them **`o` opens the hit's host's screen** (`⏎` reads the cited context, `o` goes to watch and steer) · `m` model · `K` api key · `d` re-scan · **`D` diagnostics** — one read-only probe on the row's host (uptime / memory / disk / the fleet's own `ra` tmux panes in one static exec, the wire's round-trip time leading the report; the probe reads only the fleet's dedicated pane container, never the host owner's own sessions; a send-only peer refuses: it runs nothing) — **`m`/`K` act on the row's own CLI**: a pane row edits the CLI that runs it, a host row falls back to the first editable, and shell rows refuse in words (`shell panes have no model` / `no key` — bash edits neither) |

**Command palette (`ctrl+k`)** in the management views (`[2] workflows`, `[3] hosts`): a type-to-filter menu of that view's commands — the query is a real editor (`←/→` move the caret, Home/End jump, `ctrl+u/k/w/d` kill mid-line — before wave 795 an arrow closed the palette mid-typo), `↑↓`/`j/k` to pick, `⏎` to run, `esc` — or `ctrl+k` again — to close (the opener toggles). The agent's own terminal (`[1] screen`) keeps its keys: there `ctrl+k` is still **kill pane**, not a menu.

**Messages (`s`)** on the board: the form refuses an empty payload/to (an empty prompt would waste an agent run) and a **send-only host** — the roster proves it can never receive (`drover is send-only (it runs nothing)`), in the form and again at delivery for a letter queued from the CLI, so nothing sits queued forever while the engine knocks it every cooldown. A host that **accepts commands but runs no autonomous mode** is a different word: the letter stays `◐` and the engine knocks it every cooldown with the host's own refusal as the note (`autonomous mode is not enabled on this host`) — by design, not a leak: the mode can flip on any moment, and a letter killed at the first refusal would die in that race; the withdraw hand (`x`) is the deadline. The **`to` row's ctrl+p** picks the receiver from the fleet — the same command-capable rule (a send-only peer gets no letter), the same live picker the arm form's dst row uses (`/` filters by name, `esc` returns the form; the ✓ marks the receiver the form already names; plain `p` types — the pick chord never collides with a receiver's name). The payload is a **letter**: `ctrl+j` breaks a line inside it, a pasted chunk keeps its newlines (the spine carries multi-line payload; the inbox detail shows the rows — `to`/`topic` stay one line). **Inbox (`M`)** from any list view: the envelopes `s` sent — state marks (◐ queued · → delivered · ✓ replied · ✗ failed), the reply preview per row, and the selected envelope's detail below (payload + the full reply). **Live**: an open inbox follows the board — a message sent elsewhere lands in it and the marks flip while you watch (no reopen). `/` filters live (host/topic/reply text) — a real editor: `←/→` move the caret, `ctrl+a/e/u/k/w/d/y` kill/delete mid-line, `Enter` keeps (the caret leaves an applied filter), `esc` closes; the `N of M` counter keeps its place however long the query grows. **`s` in the inbox** writes from where you read — the selected envelope's host prefills the `to`, and the submit and `esc` both return to **your row** (the filter and the place ride along, the detail's contract). **`R` resends** a spent letter (✗ failed / ✓ replied): the form opens prefilled with the same to/topic/payload — a fresh envelope (the old letter keeps its verdict); a letter still in flight refuses (`x` withdraws it first). The verdict is the hand's gate: the store row decides, not the 2-s board snapshot. `PgUp/PgDn` page, **`y` yanks** the selected envelope's reply (or payload) via **OSC52**. **`o` opens the recipient's screen** — the row names the agent the letter runs on (the board's bench door); a ghost — a peer that left the roster — refuses in words and the mail stays with its cursor. **`⏎`** opens the envelope full-screen and scrollable — the detail **lives** like the list: a reply that lands while you read shows up without reopening, and `y` yanks what exists now (not the open-time snapshot). **`o` in the detail** opens the recipient's screen — the same bench door the row sells, aimed at the letter's working end. `esc` returns to **your row** (the filter and the place ride along). **`x` withdraws**: a queued envelope stops before delivery; a delivered one's running task is cancelled on the host. Transitions arrive as toasts — delivered/replied quietly, **FAILED loudly** — and a FAILED letter also rings out-of-band (the same `[ui] notify` pulse as NEEDS YOU: the answer you waited for died while you were elsewhere; the words signpost the path — **`[2]` then `M` then `R` resend** — because `M` is a list-view verb: on the screen view it types into the agent's pane). The console side of `drover inbox`.

**Event journal (`F3`)** from any view: the tail of what the engine and peer observed — the connection, hosts joining/leaving, task transitions, auto-scans, each workflow's lifecycle (`armed → dst` — a birth this console did not cause: the CLI's `arm`, a declared file, another hand — speaks once, boot history stays silent; `fired → task on the host`, `ended <ending>`, `stalled`), and each resumed dialog's autonomous task (`resumed → task on the host`, then `ended <status>` with the output tail — the end of the work you launched from a dialog lands here, not just the start toast; the full output is `drover log <task-id>`). Type to filter by host or text — the filter is a real editor: the letters type **from the first keystroke** (a query that begins with `j/k/g/G` is typeable — "joined" lands whole; wave 1176, the 795 law family-wide), `←/→` move the caret (they hscroll the long lines only while the query is empty), `ctrl+a/e` line ends, `ctrl+u/k/w/d` kill/delete mid-line; the row navigation lives on the keys that never collide with text and always moves the rows — `↑↓` move, `PgUp/PgDn` page, `Home/End` jump top/end (matching is case-insensitive; `←/→` move the caret — wave 884: "w884-blocked" used to land as "w884-bloced" because `k` moved the cursor), while `X`/`T` keep acting on the row the cursor sits on (the filter found that row; there is no lowercase twin left — every letter types). `X` stops the live resumed task the row speaks about (a confirm asks first; the wire's ack is honest — "stop sent" only on a confirmed cancel — and the journal row flips to `ended <status>` when the host reports the end), `T` reads a task's full output in a transcript — a resumed dialog's task or a fired workflow's task (the host's `TaskGet`; if the host no longer keeps a resumed task, the store's receipt answers), **`⏎` opens what the row speaks of** — a workflow's row (armed/parked/ended/stalled by name — a birth this console did not cause opens its row too; fired/re-fired by task id) lands the board cursor on it (a parked-at-gate line IS the NEEDS YOU row — `y` then approves), a resumed dialog's row opens its host in the tree; a row that names neither speaks and stays (the footer's `⏎ open` shows only where the door exists), `esc` close — `F3` again closes it too (the opener toggles). Over a **reading modal** — help, settings, the journal itself, host diag, the full-screen contract — every surface verb (`F1`/`F3`/`F4`/`ctrl+k`) still opens: the reading overlays hold nothing authored, so the verb replaces them (the same verb toggles its own closed), while a form keeps its typed text — `esc` is its way out. Over an **authored** surface (a form, a picker, the inbox, the transcript) the F-verbs wait instead of vanishing: the toast says so — `help waits — esc leaves the dialogs picker first` — and `ctrl+k` over the editor-less surfaces (idle filters, hits lists, the inbox list) says `the palette waits — esc leaves … first` (a form's `ctrl+k` is still kill-to-end); a refused verb never dies in silence. The view verbs ride the same law: under a surface where no handler owns `Tab` it says `the views wait — esc leaves … first` (over the pane/arm/send forms Tab still moves the field), and a digit in the list views says `view 2 waits — esc leaves … first` — on `[1]` screen and while a board filter types, the digit still types, so the word stays silent exactly where the jump would be a lie. `M` and `ctrl+g` close the family — `the inbox waits — esc leaves … first` and `the navigator waits — esc leaves … first` — while an idle list's vim `g` still walks to the top: an action speaks by acting, not by a waits-word. The last "Everywhere" verb is ctrl+o: over a surface where nothing owns it the chord says `the jump back waits — esc leaves … first`, while the bench `o` doors (the envelope detail, the hits readers, an idle inbox list) still jump to the row's screen — the same modifier-blind law as the vim `g`. `?` — the list views' own help door — speaks F1's word over an eaten press, while every open line types the letter (the journal's type-to-filter from the first keystroke included) and the help popup itself answers it by closing. And the surfaces that answer every key by closing (the settings, the host diag) never say a waits-word — an answered press is not silence. The orchestrator's own log, at your fingertips — no separate `drover log` round trip.

**UI settings (`F4`)** from any view: the effective `[ui]` values — the config file (or that there is none), the **log file** (engine + console diagnostics live there — `drover.log` next to the store), `notify` (osc9|bell|off), `scrollback` and `poll` (agent-screen refresh cadence) — plus the flags that override them. Read-only, `esc` closes — and the file is re-read **live**: an edit to `config.toml` applies without a restart (the flags still win). The file is `<config-dir>/config.toml` (default `~/.config/drover/config.toml`):

```toml
[ui]
notify     = "osc9"    # osc9 | bell | off — terminal notification on NEEDS YOU
scrollback = 400       # lines a scrolled read asks for at least — a longer live frame rides whole
poll_ms    = 1000      # agent-screen refresh cadence (ms, min 250)
```

The flags `--scrollback-lines` and `--poll-ms` win over the file; anything
missing falls back to the default. Values are clamped (scrollback 0–200k,
poll_ms 250–60000); unknown keys are tolerated so an older file keeps working.

**Agent state per pane** (P1.2): read off the pane's own screen at ~1 Hz, nothing on the hosts. `●` working · `◐` waiting (the agent asks you: question / confirmation / permission) · `✓` idle · `✝` dead. Shown on the pane strip, on tree pane rows, and in the screen title. On the hosts tree a trailing accent `◉` is a different word: it marks the pane your **screen is watching** (the same accent the strip aims with) — it is not a state. Works for **the agent-CLI family** — opencode / claude / codex plus gemini, qwen, amp, aider, grok, droid, cursor-agent, kimi, kiro, kilo, cline, copilot, crush, goose and the rest of the herdr manifest family (their menus and composers are their own dialogs — a composer line ending in `>` never reads as "a shell back at its prompt") — and for plain shells (busy-spinner, `esc to interrupt`, unanswered question, output streaming, not-at-prompt). A plain shell back at its prompt has had its answer — an old question still visible in the screen history does not hold `◐`. Unknown = no marker.

**A pane you are not watching announces itself** (waves 787/789, fleet-wide 876): the transition into `◐` waiting speaks quiet — a toast plus the same terminal notification (OSC 9 / BEL, `[ui] notify`) NEEDS YOU uses — so the agent that took your question is heard while you are deep in the board or reading another pane. The state reads walk the **whole fleet** (one pane per idle tick, not a sweep), so a question on **another agent's** pane is heard too — the toast names the pane and its agent. The transition into `✝` dead speaks **loud** (the aimed agent's panes) — whether tmux reports the dead pane or the window is gone from the fleet outright (`kill-window`, `exit`): a workflow waiting on it would otherwise stall silently for hours. The pane the screen view aims at stays silent: what happened to it is already in front of you. Transition-only (never repeated; a pane already waiting — or already gone — when you arrive shows its glyph, it does not re-tell history) — and an answered question re-arms it: the next question speaks again, no `/clear` ritual. The question must be the *program's* word: a shell's own echo of your typing (a prompt-prefixed line) never counts as one — `grep 'approve' …` runs without pretending to ask.

**`ctrl+n` is the announce's last mile**: the toast says *where* a question is held — one press puts the cursor on it (the next `◐` pane of the aimed agent, wrapping; and if none waits there, the first question on **any other agent**: the screen lands on it and the cursor drops on the announced pane when its strip arrives; from any view the screen lands with the same re-aim a click gets; nobody waits → honest words, the selection stays put). In direct mode the chord belongs to the agent, like every other key. The announce's words carry the hand (the 975 grammar — the bell says come back, the words say what to press): a question announces `◐ … waits for you — ctrl+n goes there`, a death announces `✝ … died — [1] then ctrl+p starts a fresh pane` — both the toast and the desktop/terminal notification ride the same sentence.

**Fleet navigator (`ctrl+g`)** from any view: every agent and pane the console sees as one type-to-filter jump list — the keyboard's way between screens. Rows: an agent row (`name · N panes`, or `send-only`, or `no panes seen yet` while its pane list is in flight) with its **live panes** under it carrying their state icons (`●` working · `◐` waiting · `✓` idle). The query is a real editor and the tokens match **independently and order-free** (`kkk opencode` finds the opencode pane on kkk; the pane's command word is in the haystack too), and a **state word is an ordinary token** — typing `waiting` narrows the whole fleet to the panes holding questions (the full list behind `ctrl+n`'s first hit) — and the row's own painted words are needles too: `send-only`, `no panes seen yet` and the pane count find the rows that say them (the word you see is the word you search; wave 1445 caught the painted `send-only` row refusing the word it showed). `↑↓` pick, `⏎` jump: a pane row lands the cursor on that pane (on another host the screen moves first and the cursor drops when the pane's strip arrives — the same landing `ctrl+n` uses), an agent row moves the aim. `esc` — or `ctrl+g` again — closes. In direct mode the chord belongs to the agent, like every other key. No pane lists are fetched for the navigator: it reads the caches the fleet peek (waves 876+) already keeps.

The agents strip on the screen view marks **capability**, not state: `↻` autonomous (the peer starts work on its own), `·` plain — and each agent row carries its panes' **aggregate state** glyph when any pane has been seen (a held question first: `◐` outranks `✝`, then `●`, then `✓`), so a question on another agent is visible from the screen view without flipping away — the one-glyph glance, `ctrl+n` is the walk. The state glyphs stay per-pane — one glyph, one meaning. Starting a pane (`ctrl+p` → `⏎`) selects it the moment it shows up, so the input aims at what you just started.

Everywhere: `Tab` cycles views; `M` opens the inbox (list views); `ctrl+g` the fleet navigator (from any view); `ctrl+o` jump back — the previous place (agent + pane) you came from; pressed again it flips forward, so the ping-pong between two screens is one key; nothing recorded, already there, or the recorded host gone from the roster → honest words (the record holds — hosts rejoin); `1`/`2`/`3` jump in the list views (in the screen view digits type into the pane — it *is* the agent's keyboard); `F1` help · `F3` event journal · `F4` ui settings; `ctrl+q` quits from anywhere, even mid-form. **Control chords answer the Russian ЙЦУКЕН layout by the physical key** (herdr #1079 class): the key that prints `с` is the Latin C key, so `ctrl+с` quits, `ctrl+л` opens the palette, `ctrl+п` navigates — the chords you know work while you type Russian, and the plain letters are never rewritten (typing stays Russian; only bare-CONTROL Cyrillic chords resolve, Shift/Alt chords and keys without a control byte stay as the layout reported them). **The console holds what it copies** (wave 1151): every yank — copy-mode `y`, a mouse drag, an inbox `y` — writes the system clipboard (OSC52) **and** keeps the text inside drover; **`ctrl+v` in the compose line pastes it at the caret** — the way from "read an error in the agent's output" to "send it into the next prompt" is one chord, no outer-clipboard dance. Direct mode never sees the chord: there ctrl+v is the pane's own `C-v` byte. **A restart keeps the place** (herdr's session restore, the light edition): the aimed agent and pane, the view, the board row, the sent-line history (`↑` recalls across restarts) and the unsent draft survive in `<config-dir>/place.json` — the console lands back where the last one stood, and a host that left the roster between runs resets honestly in words. **Text surfaces are findable**: `/` inside the help, any info popup or the task transcript opens a live filter — the body narrows as you type (case-insensitive, honest `N of M` counter, `no rows match the filter` on a miss); the letters type **from the first keystroke** and the row navigation (`↑↓` PgUp/PgDn Home/End) always moves the body — wave 1176 took the old empty-line browse grammar off the letters, so a needle that begins with `j` (jump, joined) is typeable whole; `⏎` keeps the narrowing and closes the line, `/` reopens it fresh, `esc` clears the text, then the line, then closes (herdr #1825; the transcript's narrowing survives its ~2s live refetch — a running task stays narrowed while you read — and rides the **`p`/`n` iteration walk**, so a needle applies to every fired task of the loop). The transcript's header facts never filter away — the task's identity stays above the matches. Forms are real text inputs (the TextEditor ported from Herdr): arrows/home/end move, `ctrl+u` clears to the start, `ctrl+k` clears to the end, `ctrl+y` yanks back, `ctrl+a`/`ctrl+e` home/end — essential when `R` pre-fills a contract you want to edit. A prefilled field is typed **over**: the first keystroke replaces the prefill, and `backspace` commits to editing what is there (so the common path — accept the prefill with `⏎`, or fix one field — never fights a concatenation). An **empty contract row refuses the submit in the form** — words, the form stays, the caret lands on the row that refused (arm, send, `ctrl+p`'s `on agent`, resume, both searches, model, key — nothing rides the wire empty). Keys are masked; the API key editor never renders the full secret.

**Direct mode (`ctrl+t`) hands the keyboard to the agent.** The compose line is right for "send a prompt", but it cannot drive a terminal program: bash completion needs `Tab`, the shell needs `↑`/`↓` for history and `ctrl+c` to interrupt, opencode/claude need `Esc` to cancel. In direct mode drover stops interpreting keys and forwards each one to the pane as a tmux key (`PaneSend{keys}`); the screen refreshes at 4 Hz and the title says `[DIRECT]`. **The pane gets the pane's own bytes** (the wave-1148 fidelity, the byte-decides law): modifier chords on the navigation keys forward as tmux combined names — `C-Left`/`C-Right` word-jumps, `S-Up`/`S-Down` select, `M-arrows`, `C-Home`/`S-End`, `C-PPage`, `S-Insert`/`C-Delete`, `C-F5`, stacked forms (`C-S-Left`) — while modifiers that fold into the same byte stay folded when the chord arrives as an event (`ctrl+Enter` is `Enter`, `ctrl+shift+letter` is the letter's control key), and chords that never arrive as an event send nothing instead of typing junk or a lying letter (super/meta/hyper have no byte at all; through tmux's legacy encoding a modified `Enter` never arrives either — tmux sends the bare newline and the raw reader drops it, so `ctrl+Enter` in direct mode is a silent press there, while a terminal that reports modified keys gets the fold). `ctrl+t` returns to compose, `ctrl+q` quits from anywhere, and `ctrl+c` in direct mode goes to the agent (not to drover). A Russian layout's `ctrl+letter` arrives as the physical Latin key (`с` is the C key → `^C`, `к` is the R key → `^R`) — the pane receives the same byte the Latin chord would have sent, where a bare-CONTROL Cyrillic char used to be a dead key. **The mouse hands over too** (herdr #4685's class): over the pane's own surface a click is the pane's own SGR bytes — press/release, drag, wheel, with ctrl/alt/shift riding the button byte — so an agent with a mouse-driven TUI is clickable behind the wrapper; the bytes ride the same coalescing stream as typed keys (a click is one send), drag motion coalesces to the tick instead of one wire call per pixel, and drover's furniture keeps its verbs: the strip, the borders, the blank under a short pane, a scrolled snapshot, copy mode.

**`?` belongs to the agent.** Help is `F1` only — in the screen view `?` is typed into the pane (`Continue?`, `ls ?`); it still opens help in the list views, where there is no keyboard to hand over.

**Theme: gruvbox.** The console is designed against [gruvbox](https://github.com/morhetz/gruvbox) (dark, medium contrast): accent is its blue `#83a598`, NEEDS YOU its red `#fb4934`, warnings its orange `#fe8019`, frames bg3 `#665c54`, ink on colour blocks bg0 `#282828`. Body text stays the terminal's own foreground, so on a gruvbox terminal it is fg1 `#ebdbb2` and on a light terminal the UI stays readable.

**The header is a status bar** and its loud words are red, visible from every view: `!! N needs you` — and, while the relay link is down, `○ offline`. A **second console in the room** speaks here too (wave 1287): a peer that parks workflows announces `drover:needs-you=N` (+ up to three parked rows) as its roster tags, and your header carries the quieter red word `!! N on <peer> (<id8>…)` — the word travels with zero board sync and zero protocol changes; the workflows live on that console's store, so the `y` lives there too (your own alarm stays the filled/loud one). The **[2] board** carries the same word as a display-only section under your rows (wave 1288) — `── needs you elsewhere ──` with each parked workflow's name, handle and `→ y on <peer>`; the rows are not aims (cursor and mouse cannot reach them — the pointer in their words IS the refusal). Workflow transitions arrive as toasts (`needs you`, `fired → verifying`, `ended: done/failed`) wherever you are — the rule drover alone lives by: a run waiting on a human must never be quiet.

**Terminal notifications** (P1.3): on a transition into `NEEDS YOU` drover also emits an **OSC 9** desktop notification to your terminal (ghostty / iTerm2 / WezTerm / kitty; wrapped in tmux passthrough inside tmux), with **BEL** as the fallback on terminals that can't do OSC 9 — once per transition, never repeated while parked. `[ui] notify = "osc9" | "bell" | "off"` in `<config-dir>/config.toml` (default `osc9`). **The terminal tab title speaks too** (OSC 0, raw + tmux-passthrough twin): `drover · <place>` — the aimed agent (with the pane when several) on `[1]`, the view word on `[2]`/`[3]` — and while anyone is parked the shout **leads**: `!! N needs you · drover · <place>`, so the one loud words follow you to another tab. Writes only when the words move; quit (or death) restores a plain `drover` — a dead console never haunts the tab bar. Titles are sanitized (control bytes stripped, 200 chars) — an agent's output cannot smuggle escapes into your terminal through the title.

**Mouse works**: click a host in the sidebar, a workflow row, or the `needs you` list; the wheel scrolls the terminal and moves list selections — on the fleet tree it walks host to host (the focus follows), inside copy mode it moves the copy cursor instead. **Over a modal the wheel works too**: reading surfaces scroll in place (transcript, help, journal, the envelope and the full contract) and list surfaces walk their cursor one notch (dialogs, search hits, the inbox, the palette, the model/src/host pickers) — routed through each surface's own keys, so its clamps and its truth recompute are the law; a form never moves. **Right-click a workflow row or a tree row** to aim it and open that view's **command palette** — every command the surface has, one gesture (the tree is not reshaped: no unfold, no dive); the agent's screen keeps its keys. On the agent's screen a drag selects and copies at once (OSC 52), a double-click takes the word under it (a drag from there extends by whole words), and a drag held at the pane's top/bottom edge walks the buffer (in copy mode the same hold walks the copy cursor, so a selection can cross the viewport while held). **The scrollbar thumb drags**: press the track to park the reading place there (inside the thumb the finger keeps its spot — a grab is not a teleport), drag to scrub, release to end — the border column is drover's in every mode, direct included. **`ctrl+hover` underlines the link under the pointer and `ctrl+click` opens it whole** — copy mode's `o` without the mode (a URL the pane wrapped across rows still opens whole; a ctrl-click off a link keeps the old path — the pane's own bytes in direct mode, the selection anchor otherwise). The screen view says where your input goes (`input ▏ … → ra:opencode.0`) and how far back you are (`scrolled -40 · end/ctrl+e live`).

**The fleet is a tree, not a flat list** (the session-list lesson). A host row collapses by default and opens into the CLIs found on it (`├─` / `└─` rails), each CLI opens into the panes currently running it, and every level carries its own counts (`1 cli · 21 dialogs`, `3 panes`). A host row also carries its panes' **aggregate state** glyph (a held question first — the same one-word glance the screen sidebar speaks), so a question on a folded host — or on one the cursor never entered — is visible on the fleet's own view without diving. A pane whose foreground program is no known CLI (a streaming `yes`, `top`) lands in an honest `other` bucket — the map drops nothing the host's agent hosts. Clicking a host opens it; clicking a pane row jumps straight into that pane's live screen. Rows are ordered stably (drivable hosts first, this orchestrator last), so reconnects never shuffle the list under your cursor. A CLI with more than 8 live panes caps them in the tree and tucks the rest behind one row (`… N more · ⏎ show all`); `⏎`/click on it drops the whole list in, so a host with 30 panes stays scannable. Two same-named hosts in one room (a second console's companion, wave 907) tell themselves apart in the words: the sidebar rows, the tree rows, the screen title and the board's dst word carry the host's `(id8)` — but only while the name is ambiguous; a unique name stays clean. On the board a dst that keeps its bare name as `local (ambiguous)` is the dispatch refusing that name — nobody holds the step until the row is armed with the full id.

**Nothing is manual on the hosts view.** At startup — and whenever a host joins — drover asks each agent for what it already knows: which agent CLIs the host has (`SessionList`/exec over the same E2E-encrypted wire), and the host's full **dialog history index** (the remote agent maintains a BM25 index over every claude/opencode/codex transcript on its host). The console just shows it: pick a dialog and resume it in place (the host continues it with full context, as an autonomous task — drover tracks the queued task, and the F3 journal speaks both its start and its end; **a resume runs the dialog's own CLI on its host** — the `--local-runner` override covers dispatched tasks only, and this console's resume form says so at the door when the override is set), or search everything that host ever discussed. The open dialogs picker rides the same cache: a dialog created while you browse (a workflow you just approved) shows up in the still-open list at the next scan, and ⏎ resumes the dialog the cursor names — the cursor follows its session when the rows shift, not its row number.

Drover is a **send-only peer** (`accepts_commands: false`): visible in the room, dispatches work, never executes commands from other peers — hosts can't drive the orchestrator.

**The local companion stays alive for the session**: `local` — drover's own peer on this machine — is respawned if it dies (same stable identity, the F3 journal speaks the death and the return, `host joined` marks the comeback). A companion that keeps dying (3 crashes in 10 minutes) is left alone with a loud journal line instead of an endless respawn loop. `--no-local-agent` is the off-switch; a killed child is a fault, not a choice. The desktop app carries the same contract: its window's teardown raises the respawn-watch's stop word before killing the child, so the app never brings the companion back and never orphans it at exit. A task that vanished from its host (the peer answers "no autonomous task") ends its workflow `failed` honestly — `follow-up task <id8> vanished on <host>` — instead of waiting forever.


## No telemetry

drover is send-only: nothing goes to anyone. The console and the desktop app make
exactly one kind of network connection — the **relay room** your fleet
lives in (and the local agent socket on the host) — and nothing else: no
HTTP client, no analytics or crash-reporting SDK, no usage counters, no
update pings to a vendor, no device identifiers. The vendored front's
only outbound links are the ones you click (the repo, the issues page),
and they open in your browser. Everything else — the store, the caches,
the settings, the session history the hosts index — stays on your
machines. The same holds for Android: the APK talks to the relay and to
nothing else.

## Desktop app (`drover-app`)

The GUI is a **Tauri 2** window whose front is a **vendored web app**
(MIT — its license travels with it at `front/packages/client/LICENSE`),
embedded whole under `crates/drover-app/front/` as a bun workspace
(web + packages/ui + client) and served via the custom protocol — the
host's final call: no self-built fronts. drover alone (engine +
companion + relay peer) lives in the app process; the webview is the
front's view over **drover's transport bridge**
(`front/web/src/integrations/drover-bridge.ts` — the one sanctioned
integration point): the front's client resolves `fetch` at call time by
design, so the bridge wraps it and answers every door their chrome
opens with drover-core's snapshot, spoken in their own envelopes —
their zod contracts parse our rows. Computers ← hosts, agent-instances
← hosts + workflows (their `needs_attention` carries our NEEDS YOU),
account gate off (the app is the peer), onboarding/workspaces/shell
answered.

What their chrome does today, all through the bridge (their components
untouched):

- **Terminals are live**: their terminal tab rides our pane cache over
  the v3 frame protocol — index, attach, catalog stream, honest exit,
  `/read` tail. Their launcher's "create a daemon PTY" is refused in
  their error envelope (panes belong to tmux on the hosts).
- **Sessions stream**: catalog, prompt/stop, queue/steer — mapped to
  the fleet's dialogs and their running tasks.
- **The ⌘K palette carries the fleet verbs** (arm / approve / cancel /
  re-scan): a whole workflow lifecycle — arm → NEEDS YOU → approve →
  done — runs without leaving their UI, and their dashboard speaks the
  fleet (needs-you cards, completed runs).
- **The bridge executes their window-manager commands** on one desk
  (open / navigate / close / focus / tab / layout) and answers with the
  snapshot their runtime applies; a stale revision is a 409 their
  recovery re-reads.
- **External links leave the app** through the system browser — the
  webview is not a browser.
- **Models** are the fleet's own scan (`provider@host` rows; keys stay
  masked in the hosts' `auth.json`). Settings *writes* stay honestly
  unmapped — config lives in `config.toml`, not in the webview.

A door nothing serves logs one registry line to the app log — today
that is exactly one, their worktrees catalog stream (their facade
falls back to polling the mapped catalog). Run it from the repo:

```bash
cargo run --release -p drover-app --features drover-app/custom-protocol -- \
  --relay wss://… --room … --token …
```

Zero flags also works — the desktop app reads
`~/.config/drover/room.toml` (flag > env > file > default):

```toml
[room]
relay = "wss://…"
room = "…"
token = "…"        # stays on the machine, never logged
```

The front builds standalone (`bun run build` in
`crates/drover-app/front/web`) — and by hand only: there is no
`beforeBuildCommand`, because the tauri CLI validates `frontendDist`
before `build.rs` could seed a stub. Without a built dist a bare
`cargo build` embeds an honest stub page. The crate's own layout,
Android recipe, and honesty ledger: `crates/drover-app/README.md`.

### Android (0.7)

The same library builds for Android (`crates/drover-app/gen/android`,
committed; `cargo tauri android build --apk --target aarch64 --debug` —
the NDK's clang rides `CC/AR_<triple>` env for the C deps). **Release
signing is opt-in** — a keystore by env locally, two repo secrets on CI;
with them the release tag ships a signed `drover-app_aarch64.apk`, until
then the honestly-named `_debug` (the recipe and the honesty ledger:
`crates/drover-app/README.md`). The phone
joins the room as a **peer and a view, never a pane host**: its config
is a file pushed to the app's private dir — `files/drover.toml`:

```toml
[room]
relay = "wss://…"
room = "…"
token = "…"        # stays on the phone, never logged
# id/name optional (defaults like the console)
```

Resolution order matches the console: flag > env > file > default (the
phone's file lives in the app's private dir; the desktop reads
`~/.config/drover/room.toml`). The store lives in the app files dir
(`files/drover/workflows.db`), the app log is receipted to
`cache/drover-app.log` (Android has no stdout for app processes — read
it with `adb shell run-as dev.drover.app cat cache/drover-app.log`),
and NEEDS YOU asks for `POST_NOTIFICATIONS` at boot (Android 13+)
before the first toast. The phone's chrome is the same front over the
same bridge; the workflow store is per-peer, so a phone hears what is
parked in its own store.

## Install

```bash
# From source
git clone https://github.com/47-ronn/drover && cd drover
cargo build --release          # → target/release/drover

# Or the prebuilt binary for your platform (each release attaches all six):
curl -fsSL -o drover https://github.com/47-ronn/drover/releases/latest/download/drover-x86_64-unknown-linux-musl
chmod +x drover && ./drover --version
# checksums: <url>.sha256 — verify with `sha256sum -c drover-x86_64-unknown-linux-musl.sha256`
```

## Usage

```bash
# Connect to the same room your fleet is in and open the console:
drover --relay wss://relay.example:8080 --room dev --token <secret>

# One console per agent-id: a second console on the same host joins with the
# SAME identity (default `drover-<host>`), and the two local companions
# battle for the one roster slot — silent ~20 s rejoin flaps, visible only as
# repeated "host joined" rows in the journal (F3). Quit the extra console and
# the survivor reclaims the slot on its own. The [3] tree says when it
# happened anyway: a send-only row carrying `identity ×N` means the room
# answers that id with N connections (twin consoles blind each other) —
# the host card carries the same fact and the fix. Your own console is
# one of those rows too — it says `self` (the card: "this row is this
# console").
#
# Two consoles that really coexist need their own identities AND their own
# database DIRECTORIES: `--id <unique> --name <unique> --db ~/drover-b/workflows.db`.
# The companion's identity and private tmux live beside the db
# (`<db dir>/local-agent/`) — two dbs in one directory share them, and the
# old identity battle returns. Each console then spawns its OWN companion
# named `local` (two roster rows, same name) — a duplicated name is not an
# address: `--dst local` refuses with "the name is ambiguous — pass the
# full agent id", it never rides the first match. Address hosts by their
# full id in a two-console room, or run the extra console with
# `--no-local-agent` (no second companion at all).

# Headless (just the engine — daemon-style):
drover --headless --room dev --token <secret>

# The room resolves flag > `DROVER_*` env > default (the same law the
# child agents speak). Scripts prefer the env form — `DROVER_RELAY`,
# `DROVER_ROOM`, `DROVER_TOKEN`, `DROVER_ID`, `DROVER_NAME`,
# `DROVER_TAGS`, `DROVER_ENCRYPTION_KEY` keep the token out of `ps`.
# `--id`/`--name` matter when two consoles share a room (each needs its
# own identity), `--tags` ride the roster's presence,
# `--encryption-key` overrides the E2E key derived from the token (the
# local companion inherits it through its isolate config). The identity
# is operator text: `--id`/`--name` must be one clean line — control
# bytes refuse the boot, because they ride every roster row in the room
# and render as bytes on the other consoles — and `--tags` never speak
# the engine's `drover:` prefix (it carries the room's needs-you board
# words). The machine's host word (`$HOSTNAME` or the machine's
# hostname) rides the same law — it paints the agent card's `host` line
# on every peer console. A peer with a name from before the law renders
# clean on this side: the wire intake cleans foreign names, it doesn't
# refuse them.
#
# The local companion's autonomous runner is yours to replace — any
# command that takes the prompt as its arguments runs plain-script
# workflows over the fleet (`--local-runner 'bash run.sh'`); the
# default auto-detects opencode/claude/codex, and `--no-local-agent`
# runs drover alone (send-only, nothing dispatched at home).

# Arm a workflow: when tasks t1 (on web-1) AND t2 (on web-2) finish,
# dispatch a prompt to web-1, then verify with `cargo test`, up to 3 rounds,
# but only after I approve:
# (the arm form has the same rows: `verify on`, `wake in`, `max iter`, `gate`)
drover arm \
  --name release-checks \
  --src web-1:t1 --src web-2:t2 --join all \
  --dst web-1 \
  --prompt "bump the version and commit" \
  --verify-on web-1 --verify "cargo test --workspace" \
  --wake-in 3600 \
  --max-iter 3 \
  --gate

drover list          # workflows + states
drover tasks         # resumed tasks the engine tracks — live and ended, newest first
                     # (the store's status word leads: live/done/failed/vanished/stalled,
                     # the host's own `queued/running` beside it while live)
drover log <id|name> # the recorded run: every fire, verify, ending — the evidence
                     # (the 8-char id8 handle the journal/cards speak resolves too;
                     # a LIVE resumed task's trail is empty by design — the header
                     # answers `resumed "…" on host — live` instead of a false refusal)
drover approve <id|name>  # release a parked (gated) workflow — its id8 works as well
drover cancel <id|name>   # end a workflow
drover wait <id|name> --until needs_human [--timeout 600]
                     # BLOCK until the workflow reaches a state — the
                     # coordination verb for scripts (`drover arm --gate … &&
                     # drover wait w --until needs_human && drover approve w`
                     # instead of a grep-poll loop). States: armed |
                     # needs_human | approved | fired | verifying | done |
                     # failed | cancelled | ended (any ending); an
                     # already-there state returns at once;
                     # the timeout prints the state it stuck at AND exits 3
                     # (0 = no deadline); the store is the truth — with no
                     # engine ticking, a wait times out honestly
drover dump          # everything as JSON (for scripts) — each row carries
                     # `holder`, who holds the next step (the board's own
                     # question, the same derivation every surface speaks)

# The verbs' exit codes tell scripts the truth: a refusal — no such workflow,
# an ambiguous name, nothing parked to approve, a reference with no recorded
# events, no such envelope — prints its words AND exits 3 (distinct from 1 =
# a hard error, 2 = bad usage); the happy paths and honest empties exit 0,
# and `drover cancel` on an already-ended row stays 0 (idempotent: the asked
# state already holds, so a cleanup script must not die on the race).
# A NAME that holds several runs serves one of them — the verbs say what the
# name still holds: approve names the sibling that keeps a gate parked
# (with its id8 and the release command), cancel names the sibling still
# open (with its id8 and the end command); an ambiguous short handle lists
# each candidate with its state, so the parked one is visible at a glance.
# A verb piped into a reader that quits early (`drover list | head`) dies the
# classic quiet SIGPIPE (rc 141) — no panic text on stderr, like cat/grep;
# a full write into a live pipe exits as documented above.

# Or arm from the console: `a` on the [2] workflows board → the arm form.
# The `src` row's ctrl+p opens live tasks (`task_list`) — it starts on the dst
# host and `Tab` cycles ALL command-capable hosts; pick one or more with ⏎,
# `g` merges them into the workflow (the same `--src host:task` list you'd
# type on the CLI, minus the guessing). You can
# also just TYPE `agent:task` pairs in the src row — a short id (the one the
# console speaks everywhere) resolves against the host's list; the full id
# is always exact. Tokens without a `:` are
# dropped on submit but reported in a warning toast — never silently.

# Message a WORKING agent mid-flight (its reply is collected back):
drover send --to web-2 --topic review --payload 'take another look at the diff'
drover inbox                     # envelopes + replies, newest first
git diff | drover send --to web-2 --topic patch --payload -  # `-` (or a missing --payload) reads stdin; an empty payload is an error

# Or declare workflows as files (auto-armed on start; the running drover
# re-scans the directory every ~10 s — the console's tick, the headless
# daemon's engine tick — a dropped file arms live):
mkdir -p ~/.config/drover/workflows.d
cat > ~/.config/drover/workflows.d/briefing.toml <<'EOF'
name = "daily-briefing"
dst = "web-1"
prompt = "summarize today's commits"
wake_in = 3600
EOF
# The DSL is self-documented in ~/.config/drover/AGENTS.md (written on start).
```

Inside the console: `Tab` cycles the views, `j/k` moves within a view, `PgUp/PgDn` pages a long list, `⏎` opens the full detail of the selection (workflow contract / host card), `y` approves the selected `NEEDS YOU` workflow, `n` on the board jumps to the next one (wraps), `x` cancels, `r` forces a tick, `Esc` backs out of a detail — and from the management views (`[2]`/`[3]`) returns to the agent's screen, saying so (`→ screen (<agent>)` — an esc meant for an already-closed surface never re-aims the console in silence) — `ctrl+q` quits.

## How a workflow runs

```
armed ──(sources joined)──▶ [needs_human ──(approve)──▶ approved]
                                  │                        │
                                  └──────▶ fired ◀─────────┘
        fired = follow-up dispatched on dst host; polls its task
   fired ──(dst done)──▶ verifying ──(verify cmd exit 0)──▶ ended: done
   fired ──(dst failed, no verify)──────────────────────▶ ended: failed
   verifying ──(exit ≠ 0, iters < max)──▶ fired (next iteration)
   verifying ──(exit ≠ 0, iters = max)──▶ ended: exhausted
   armed ──(wake deadline passes, join unmet)──▶ fired (sources ride as `timeout`)
   any waiting state ──(no progress for 6 h)───────────▶ ended: stalled
   (needs_human is exempt: it waits on a person, not the fleet;
    the 6 h clock is wall-clock — it reads the store, so it
    runs while the relay link is down too)

messages: queued ──(engine tick: TaskDispatch)──▶ delivered ──(task terminal)──▶ replied | failed
```

## Workspace layout

| Crate | Purpose |
| --- | --- |
| `crates/drover-core` | The engine: relay peer (wire protocol), workflow state machine, SQLite store, board model |
| `crates/drover-tui` | The `drover` binary: ratatui console + CLI subcommands |
| `crates/drover-app` | Tauri 2 desktop/Android app: drover-core in process, the vendored front over the transport bridge |

## Relation to remote-agents

`drover` *links* the [`remote-agents-shared`](https://github.com/47-ronn/remote-agents-mcp/tree/main/crates/shared) crate — the wire protocol and E2E crypto — and depends on the `remote-agent` hosts only through the room: it dispatches `TaskDispatch`, polls `TaskGet`, and runs verification `Exec` commands. No fork of the agent, no MCP in the path.

## License

MIT