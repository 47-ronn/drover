# drover-web (frontend)

The browser front of drover (BACKLOG #0): a compozy-style shell over the
same engine the TUI console drives. Sources are committed; the **built**
`dist/` is embedded into the `drover` binary by `crates/drover-web`
(`rust-embed` — release builds bake the bytes in, dev builds read this
folder live).

## Build

Requires node ≥ 20 (any local install works, e.g. `~/.local/node`).

```sh
cd web
npm ci            # first time / after dependency changes
npm run build     # vite build -> dist/ (re-creates the dist/.keep placeholder)
```

Then `cargo build --release` bakes `dist/` into the binary. Without a
frontend build the binary still compiles and serves an honest fallback
page that says exactly that.

## Develop

```sh
npm run dev       # vite dev server (talks to a manually started `drover web` later, stage 0.2+)
npm run typecheck
```

## Status

Stage 0.1 — static shell (tokens vendored from compozy, MIT). The engine
API arrives with 0.2, the terminal with 0.3, the board with 0.4, the
outside-world token with 0.5. Until then the served page says plainly
that nothing talks to the engine yet.
