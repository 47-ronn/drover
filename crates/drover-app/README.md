# drover-app — the fleet in a Tauri 2 window

This crate is the room's **full peer with a window**: drover-core (engine,
companion, relay peer) runs inside the app process, and the webview shows
a **vendored web app** (MIT — its license travels with it at
`front/packages/client/LICENSE`), embedded whole under `front/` — the
front is theirs, not ours; the one sanctioned integration point is the
**transport bridge** (`front/web/src/integrations/drover-bridge.ts`): the
front's client resolves
`fetch` at call time by design, so the bridge wraps it and answers every
door their chrome opens with drover-core's snapshot, spoken in their own
envelopes — their zod contracts parse our rows. Their components are not
edited; when their UI and our data disagree, we fix our data or our
bridge, never their files.

The console (`drover`, the TUI) shares this core — two fronts, one peer.
User-facing run instructions live in the top-level [README](../../README.md);
this file is the crate's own build, layout, and honesty map.

## Layout

| Path | What it is |
| --- | --- |
| `src/main.rs` | The desktop door — a shim over `drover_app_lib::run()`, nothing to drift between platforms. |
| `src/lib.rs` | The library both targets load: tauri commands, the bridge state, the room-file ladder (`room.toml`, flag > env > file > default), the mobile entry point, and the Rust-side tests (`cargo test -p drover-app`). |
| `front/` | The vendored bun workspace (web + packages/ui + client). Our files live ONLY in `front/web/src/integrations/`: the bridge entry, one `bridge-*.ts` file per domain, the vitest contracts in `__tests__/`. |
| `front/web/dist/` | Build artifact, **not tracked**. A fresh checkout has no front; `build.rs` seeds an honest stub page that says so. |
| `gen/android/` | The committed gradle project (`applicationId dev.drover.app`); `MainActivity` is our notification permission integration point. |
| `build.rs` | Re-embeds the dist when it changes (a stale front inside the binary is a bug, not a cache) and writes the stub when the dist is missing. |
| `tests/` | The acceptance harnesses: `drover-bridge.test.mjs` — the bridge's pure layer under `node --test` (no bun needed) — and `chrome-session-page.mjs`, the Chrome harness that drives the real dist in a real browser (see Tests). |

## Building

The front is built **by hand**, and there is no `beforeBuildCommand` on
purpose: the tauri CLI validates `frontendDist` before `build.rs` ever
runs, so an unbuilt front cannot be auto-seeded — CI seeds the stub
itself in the android job, and so do you if you skip the front:

```bash
# 1. the front (tracked sources → untracked dist):
cd crates/drover-app/front/web
bun install --frozen-lockfile
bun run build

# 2. the app (the feature is what `tauri build` turns on by itself —
#    without it the webview serves nothing: a white window, found live):
cargo run --release -p drover-app --features drover-app/custom-protocol -- \
  --relay wss://… --room … --token …
```

Zero flags also works — the desktop app reads `~/.config/drover/room.toml`
(`[room]` relay/room/token; the file is tightened to 600/700 on read).
`cargo tauri build` bundles installers from the same dist; a bare
`cargo build` without a built dist boots into the stub page, which is the
honest outcome, not an error.

## Android

```bash
cargo tauri android build --apk --target aarch64 --debug
```

- `gen/android` is committed; the NDK's clang rides the `CC_/AR_<triple>`
  env for the C deps — ci.yml's `android-apk` job is the working recipe,
  keep it and the job's words in sync.
- The phone joins as **a peer and a view, never a pane host**: room config
  at `files/drover.toml`, store at `files/drover/workflows.db`, app log
  receipted to `cache/drover-app.log` (Android has no stdout for app
  processes — read it with
  `adb shell run-as dev.drover.app cat cache/drover-app.log`).
- NEEDS YOU asks for `POST_NOTIFICATIONS` at boot (Android 13+; below
  that it is granted at install).
- `versionName` comes from `gen/android/app/tauri.properties`, which the
  tauri CLI writes ONLY if `version` exists in `tauri.conf.json` — remove
  the key and gradle silently ships "1.0".
- Release signing is **opt-in by env**. Point `DROVER_APP_SIGNING_PROPS`
  at a properties file (`storeFile`/`storePassword`/`keyAlias`/
  `keyPassword`) that lives OUTSIDE the repo (`chmod 600` — the room-token
  rule applies to it too), then build without `--debug`:

  ```bash
  JAVA_HOME=~/Android/jdk ANDROID_HOME=~/Android/Sdk \
  DROVER_APP_SIGNING_PROPS=~/.config/drover-app/release-signing.properties \
  cargo tauri android build --apk --target aarch64
  ```

  Set-but-missing is a hard gradle stop: a silently unsigned release apk
  would lie about what it is. Without the env nothing changes.
- What ships from CI is the **debug-signed** apk, honestly named
  `_debug`, until the owner sets BOTH repo secrets:
  `ANDROID_RELEASE_KEYSTORE_B64` (the keystore, base64) and
  `ANDROID_RELEASE_PROPS_B64` (`storePassword`/`keyAlias`/`keyPassword`
  lines only — the release.yml keystore step rewrites `storeFile` to the
  decoded path itself; one secret without the other is a hard error).
  With both present the tag ships the **release-signed**
  `drover-app_aarch64.apk` — gen/android reads
  `DROVER_APP_SIGNING_PROPS` (the wave-1234 signingConfig).

## Tests

Four layers, none of them optional:

```bash
# Rust side (room ladder, bridge state, boot hygiene):
cargo test -p drover-app

# Front contracts — the same command the bridge-tests CI job runs:
cd crates/drover-app/front/web
node node_modules/vitest/vitest.mjs run src/integrations

# The bridge's pure layer without bun (node ≥22 strips the types;
# their own zod schemas load through the resolver side):
node --import ./crates/drover-app/tests/ts-ext-register.mjs --test \
  crates/drover-app/tests/drover-bridge.test.mjs

# The Chrome harness — the real dist in a real browser (node ≥24,
# google-chrome on PATH; exit 0 = pass). Rebuild the dist first: a
# harness run on a stale front lies (the 1369 find). Run it before
# accepting any GUI theme, PASS ×2:
node tests/chrome-session-page.mjs
```

The Chrome harness boots the built SPA against a `window.__TAURI__` mock
(the seam: `state` answers the fleet snapshot, everything else null —
nothing invented on the bridge side), serves the copy with SPA-fallback,
and drives it over CDP. Ten standing legs re-prove the surfaces on every
run — live dialog, the sessions catalog, the desk, a dead dialog's page,
the tasks board + a task's detail page, settings, the attention toggle,
the sessions row actions (pin/stop/rename), the dashboard's Reject gate,
and the launch menu's search — each quoting its probe line
(`HARNESS <name>Probe=…`) into the wave's record. The cleanup is not
skippable: the kill waits for chrome's exit event (SIGKILL after 2 s)
and the tmpdir goes with it — an orphaned head was the 1369/1371 find.

CI keeps three gates green on every push: the rust workspace
(`drover-app` excluded on musl targets — tauri cannot target musl),
`bridge-tests` (vitest over the bridge's contracts, then the pure-layer
node harness — a test nothing runs dies silently: the harness was dead
from the module split until a README wave ran it), and `android-apk`
(the same debug apk every push); release.yml attaches that apk and the
deb bundle on tags.

## Honesty ledger (deliberate holes, not gaps)

- Settings *writes* land in the app's own store
  (`<config-dir>/settings-overrides.json`; the PATCH door answers their
  SettingsApplyResponse from it). The consciously unmapped residue is
  the migration-notice dismiss — unreachable on an empty roster, and
  the roster is always exactly one fleet.
- The dialog's history *reads* are mapped (`session_transcript` — the
  hosts' SessionGet). What stays unmapped is the SSE live-tail
  (`…/stream?frames=transcript`): a native EventSource that fails
  honestly keeps their fallback poll beat.
- A door nothing serves logs one registry line to the app log — the
  unmapped tail is inventory, measured live, never zero-by-silence.
- Model keys are the hosts' own (`provider@host` rows), masked in the
  hosts' `auth.json`; no secret renders in the webview.
