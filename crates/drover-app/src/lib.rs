//! drover-app — the fleet's shell (BACKLOG #0, the Tauri turn): the
//! desktop window, and since 0.7 slice 1 the SAME library on Android
//! (the bin is a desktop shim; mobile enters through the mobile entry
//! point below and spawns no local companion — a phone is a peer and a
//! view, never a pane host).
//!
//! One window over the SAME core the console drives: the engine, the
//! local companion and the pane poller all live in this process; the
//! webview is a view, never a second brain. The front asks `state()`
//! once and then listens for the `state` event — pushed only when the
//! snapshot changes (the `/ws` contract, now an app event). No axum, no
//! sockets of our own: wire calls go through the engine's `UiRequest`
//! channel, the console contract, exactly as before.
//!
//! Exit contract (wave 656): closing the window (or SIGTERM) tears the
//! companion down — nothing outlives drover.

use clap::Parser;
use drover_core::{
    board::{self, SharedBoard},
    config::Config,
    localagent::LocalAgent,
    panes::{self, PaneCache},
    signals::{self, StopFlag},
    state,
    store::Store,
    terminal, UiRequest,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

/// The front's first `state()` call — the proof the webview loaded the
/// embedded front and its JS runs. Waves 659/660 burned on a white
/// window that said nothing; wave 663 root-caused the pixel block
/// system-level (WebKit compositing, a bare-repro fact) — which makes
/// the JS↔core handshake the only live signal left on such machines,
/// and its absence a diagnosis instead of a mystery.
static FRONT_ALIVE: AtomicBool = AtomicBool::new(false);

/// The log line for the front's FIRST `state()` call (None = warm).
fn first_state_call_log(prev: bool) -> Option<&'static str> {
    (!prev)
        .then_some("front is alive: the webview called state() — embedded assets loaded, JS runs")
}

/// The operator line for a webview that never asked for state: the front
/// did not load — a dead web process, or nothing was served for the
/// page. Pinned by test: the self-check hint must survive refactors.
/// Wave 663 correction: assets embed in EVERY cargo build (the old
/// `custom-protocol` white-window story was the compositing bug
/// misread) — so a silent webview is a real failure, not a build flag.
fn missing_front_message() -> &'static str {
    "webview never called state() in 15s — the front did not load \
     (dead web process, or nothing served for the page): run with \
     RUST_LOG=info; a healthy boot logs `front is alive`"
}

/// The fleet the commands and the pusher read: the read-models, the
/// engine's `UiRequest` channel, and the engine's wake (a store decision
/// — approve/cancel — must not wait out the tick). Nobody here writes
/// the board — the engine owns it (the console contract, mirrored).
#[derive(Clone)]
struct Fleet {
    board: SharedBoard,
    store: Arc<Store>,
    panes: PaneCache,
    #[allow(dead_code)] // actions (0.4) send here; today it feeds the poller
    req: tokio::sync::mpsc::Sender<UiRequest>,
    /// The console's wake channel: y/x write the store directly (the
    /// console's own contract) and nudge the engine's tick.
    wake: tokio::sync::mpsc::Sender<()>,
    /// The provider catalog's memory (0.6 slice 20): the last per-host scan,
    /// answered from here — a poll never burns the wire (the 676 rule).
    catalog: Arc<CatalogCache>,
}

// ---- the provider catalog (0.6 slice 20): their settings/providers page
// ---- speaks the fleet's model truth ------------------------------------
//
// The console reads a host's catalog ON DEMAND (detect → auth slots →
// `opencode models`, the picker's own wire path). The desktop app holds
// that truth in memory instead: a bounded per-host scan every few minutes
// (colder than the engine's own minute rescan), and the bridge answers
// their 45 s-poll door from this memory — never from the wire.

/// How long a catalog scan is trusted before the next one is due. Their
/// page re-polls every 45 s; the wire beat stays at minutes, not polls.
const CATALOG_TTL_MS: u64 = 5 * 60 * 1000;
/// Every wire read of a scan is bounded: a silent host costs its own
/// row-set, never the whole cycle (per-host lanes make parallel safe).
const CATALOG_CALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(15);
/// The staleness check cadence (the ticker; a scan itself takes what the
/// hosts take, the in-flight flag dedups overlaps).
const CATALOG_TICK_SECS: u64 = 60;

/// One provider row of the fleet's catalog: (provider × host). A host's
/// opencode is the catalog's source — auth slots are the sign-in word,
/// `opencode models` the model list, the host's config the default.
#[derive(Debug, Clone, serde::Serialize)]
struct CatalogProvider {
    /// The row's id: `provider@host-id` — round-trips through their
    /// detail door's URL, unique across hosts (names can collide, ids
    /// don't).
    name: String,
    provider: String,
    /// The roster's display name — the human word in their card.
    host: String,
    host_id: String,
    /// opencode detected on that host (rows exist only when it is).
    command_available: bool,
    /// The auth slot holds a key — the fleet's sign-in word. An empty
    /// slot is a row that Needs setup, never an `authenticated` claim.
    authenticated: bool,
    /// The host's configured model, when it rides this provider.
    default_model: Option<String>,
    /// `provider/…` lines, as `opencode models` printed them.
    models: Vec<String>,
}

/// The whole catalog: rows + the scan stamp (their `last_probe_at` word
/// — a stamp that moves only when a real probe happened, the 678 rule).
#[derive(Debug, Clone, Default, serde::Serialize)]
struct Catalog {
    updated_at: u64,
    providers: Vec<CatalogProvider>,
    /// The roster signature this scan covered (command-capable host ids):
    /// a host that joined after the scan is due — its rows must not wait
    /// out a TTL, and a left host's rows are already stale words.
    host_ids: Vec<String>,
}

/// The catalog's memory: the last scan plus the in-flight flag (a 60 s
/// tick and a front ask must not double-scan).
struct CatalogCache {
    cell: Mutex<Option<Catalog>>,
    refreshing: std::sync::atomic::AtomicBool,
}

impl CatalogCache {
    fn new() -> Self {
        Self {
            cell: Mutex::new(None),
            refreshing: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// Staleness: never scanned, past the TTL, or the command-capable roster
/// changed since the scan (a joined host's catalog is due NOW). Pure —
/// pinned so a cold boot (scan beat the roster) can never park an EMPTY
/// catalog behind a fresh stamp for a whole TTL.
fn catalog_stale(catalog: Option<&Catalog>, now_ms: u64, roster_sig: &[String]) -> bool {
    match catalog {
        None => true,
        Some(c) => now_ms.saturating_sub(c.updated_at) > CATALOG_TTL_MS || c.host_ids != roster_sig,
    }
}

/// The roster's command-capable host ids, sorted — the catalog's cheap
/// "who is due" word (no wire, one roster read).
fn roster_signature(agents: &[drover_core::remote_agents_shared::AgentInfo]) -> Vec<String> {
    let mut ids: Vec<String> = agents
        .iter()
        .filter(|a| a.accepts_commands)
        .map(|a| a.id.clone())
        .collect();
    ids.sort();
    ids
}

/// The hosts a scan rides to: command-capable roster peers, sorted by
/// name (the engine's roster order is already managed-first; the scan
/// must not depend on join order anyway). Send-only hosts are skipped
/// BEFORE the wire — the guard class of the console's picker.
fn catalog_hosts(agents: &[drover_core::remote_agents_shared::AgentInfo]) -> Vec<(String, String)> {
    let mut hosts: Vec<(String, String)> = agents
        .iter()
        .filter(|a| a.accepts_commands)
        .map(|a| (a.id.clone(), a.name.clone()))
        .collect();
    hosts.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    hosts
}

/// One host's catalog rows (pure over `Cmd` — the app tests drive it with
/// a Fake, the scan drives it with [`drover_core::models::BoundedCmd`]). A
/// host without
/// opencode has no catalog — an honest absence, not an error. A failed
/// read (auth OR models) fails the WHOLE host's rows: a half-read row
/// would guess about keys it never saw (`authenticated:false` on a read
/// error is a lie, and the catalog does not guess).
fn scan_host<C: drover_core::models::Cmd>(
    cmd: &C,
    host_id: &str,
    host_name: &str,
) -> anyhow::Result<Vec<CatalogProvider>> {
    use drover_core::models::{self, AgentKind};
    let Some(det) = models::detect(cmd, host_id)?
        .into_iter()
        .find(|d| d.kind == AgentKind::Opencode)
    else {
        return Ok(Vec::new());
    };
    let auth = models::providers_status(cmd, host_id, &det)?;
    let list = models::list_models(cmd, host_id, &det)?;
    // The default-model word is an extra, not a gate: a config read
    // failure leaves the rows without it (their `default` just stays
    // false — nobody is lied to about a key or a model).
    let default_model = models::inspect(cmd, host_id, &det)
        .ok()
        .and_then(|s| s.model)
        .filter(|m| !m.trim().is_empty());
    // Providers = auth slots ∪ model prefixes — a provider seen only in
    // models speaks "Needs setup", one seen only in auth speaks with its
    // (possibly empty) model list. Sorted, deduped: their page's order
    // must not depend on auth.json key order.
    let mut providers: Vec<String> = auth.iter().map(|a| a.provider.clone()).collect();
    for m in &list {
        if let Some((p, _)) = m.split_once('/') {
            if !p.is_empty() && !providers.contains(&p.to_string()) {
                providers.push(p.to_string());
            }
        }
    }
    providers.sort();
    providers.dedup();
    Ok(providers
        .into_iter()
        .map(|p| {
            let prefix = format!("{p}/");
            CatalogProvider {
                name: format!("{p}@{host_id}"),
                host: host_name.to_string(),
                host_id: host_id.to_string(),
                command_available: true,
                authenticated: auth.iter().any(|a| a.provider == p && a.has_key),
                default_model: default_model
                    .as_ref()
                    .filter(|m| m.starts_with(&prefix))
                    .cloned(),
                models: list
                    .iter()
                    .filter(|m| m.starts_with(&prefix))
                    .cloned()
                    .collect(),
                provider: p,
            }
        })
        .collect())
}

/// The scan: per-host blocking tasks (parallel — different hosts ride
/// different engine lanes), rows sorted (host, then provider) so the
/// page's order is stable across scans. The log carries COUNTS, never
/// catalog contents.
async fn refresh_catalog(fleet: &Fleet, cache: &CatalogCache) {
    use std::sync::atomic::Ordering;
    if cache.refreshing.swap(true, Ordering::SeqCst) {
        return; // a scan is already riding
    }
    let (hosts, sig) = {
        let b = fleet.board.read().await;
        (catalog_hosts(&b.agents), roster_signature(&b.agents))
    };
    let mut jobs = Vec::new();
    for (id, name) in hosts.iter() {
        let req = fleet.req.clone();
        let id = id.clone();
        let name = name.clone();
        jobs.push(tokio::task::spawn_blocking(move || {
            let cmd = drover_core::models::BoundedCmd(&req, CATALOG_CALL_BUDGET);
            scan_host(&cmd, &id, &name)
        }));
    }
    let mut rows: Vec<CatalogProvider> = Vec::new();
    let mut failed = 0usize;
    let total = jobs.len();
    for job in jobs {
        match job.await {
            Ok(Ok(mut rs)) => rows.append(&mut rs),
            _ => failed += 1,
        }
    }
    rows.sort_by(|a, b| a.host.cmp(&b.host).then(a.provider.cmp(&b.provider)));
    let catalog = Catalog {
        updated_at: drover_core::now_ms(),
        providers: rows,
        host_ids: sig,
    };
    tracing::info!(
        hosts = total,
        rows = catalog.providers.len(),
        failed,
        "provider catalog scanned (the fleet's model truth, from memory on read)"
    );
    if let Ok(mut cell) = cache.cell.lock() {
        *cell = Some(catalog);
    }
    cache.refreshing.store(false, Ordering::SeqCst);
}

/// The wire beat: a 60 s staleness tick — cold at boot, one scan per TTL
/// per reader-less app, and an IMMEDIATE scan when the roster changes (a
/// joined host's catalog is due; the boot race — a scan that beat the
/// roster — re-runs the moment peers land). Colder than the engine's own
/// minute rescan.
async fn catalog_loop(fleet: Fleet, stop: drover_core::signals::StopFlag) {
    while !stop.requested() {
        let stale = {
            let sig = roster_signature(&fleet.board.read().await.agents);
            let cell = fleet.catalog.cell.lock();
            catalog_stale(
                cell.as_ref().ok().and_then(|c| c.as_ref()),
                drover_core::now_ms(),
                &sig,
            )
        };
        if stale {
            refresh_catalog(&fleet, &fleet.catalog).await;
        }
        tokio::time::sleep(std::time::Duration::from_secs(CATALOG_TICK_SECS)).await;
    }
}

/// `state` — the snapshot as JSON (the same shape the axum front served).
#[tauri::command]
async fn state(fleet: tauri::State<'_, Fleet>) -> Result<state::ApiState, String> {
    if let Some(line) = first_state_call_log(FRONT_ALIVE.swap(true, Ordering::Relaxed)) {
        tracing::info!("{line}");
    }
    Ok(state::snapshot(&fleet.board, &fleet.store, &fleet.panes).await)
}

/// `provider_catalog` — the providers page's memory door (0.6 slice 20):
/// the fleet's model catalog as of the last scan, answered from MEMORY —
/// their page re-polls every 45 s and a poll must not burn the wire (the
/// 676 rule, the queue-strip's own discipline). A cold or stale cache
/// kicks a background scan and answers what it has: an empty catalog
/// before the first scan lands is the honest "not scanned yet", and the
/// 60 s tick warms it within seconds of the roster arriving.
#[tauri::command]
async fn provider_catalog(fleet: tauri::State<'_, Fleet>) -> Result<Catalog, String> {
    let cache = fleet.catalog.clone();
    let (snap, stale) = {
        let sig = roster_signature(&fleet.board.read().await.agents);
        let cell = cache.cell.lock().map_err(|e| e.to_string())?;
        let snap = cell.clone().unwrap_or_default();
        let stale = catalog_stale(cell.as_ref(), drover_core::now_ms(), &sig);
        (snap, stale)
    };
    if stale {
        // Fire-and-forget: the NEXT ask (their 45 s beat) sees the rows.
        let fl = fleet.inner().clone();
        let c2 = cache.clone();
        tauri::async_runtime::spawn(async move { refresh_catalog(&fl, &c2).await });
    }
    tracing::info!(
        rows = snap.providers.len(),
        "provider_catalog read (memory)"
    );
    Ok(snap)
}

/// `provider_catalog_refresh` — the catalog's refresh verb (0.9): their
/// chrome asks "scan now" (the picker's refresh affordance, the settings
/// provider card's button, the boot readiness completion), not "what do
/// you remember" — a poll never burns the wire (the 676 rule), a
/// refresh verb's meaning IS the burn. Awaits the per-host scan
/// (parallel lanes, bounded reads) and answers the FRESH catalog: the
/// source rows their refresh buttons render must be the scan's own
/// words, not the memory's old ones.
async fn provider_catalog_refresh_impl(fleet: &Fleet) -> Result<Catalog, String> {
    refresh_catalog(fleet, &fleet.catalog).await;
    let cell = fleet.catalog.cell.lock().map_err(|e| e.to_string())?;
    Ok(cell.clone().unwrap_or_default())
}

#[tauri::command]
async fn provider_catalog_refresh(fleet: tauri::State<'_, Fleet>) -> Result<Catalog, String> {
    provider_catalog_refresh_impl(&fleet).await
}

/// `front_report` — the front's log door (0.6): the drover app doesn't
/// call `state()` (their transport is fetch, not the shell's snapshot
/// invoke), so the health-check rebinds here: the bridge reports its
/// install and every API call it sees — the app log carries the
/// registry of what their views really ask. Diagnostic only.
#[tauri::command]
async fn front_report(view: String, detail: String) -> Result<(), String> {
    tracing::info!(view = %view, detail = %detail, "front report");
    Ok(())
}

// ---- the browser door (#28): their chrome leaves the app with plain ----
// ---- `<a target="_blank">` anchors (Help menu, sign-in, session source
// ---- rows — the ↗ glyph is their design: "this leaves the app"). A
// ---- webview is not a browser: the click landed and died in honest
// ---- silence (wave 761: 0 eye, no window, no crash) — a dead click
// ---- against 0.9's own criterion "every menu item gives a visible
// ---- result". The bridge intercepts the anchor's click and asks here.

/// The boundary truth for "this link leaves the app": an absolute http(s)
/// URL with no whitespace or control bytes. The bridge's URL parse is the
/// first gate; this one is the second — only this shape may ever reach
/// the desktop opener, and it travels as ONE argv (no shell anywhere).
fn external_url(raw: &str) -> Option<String> {
    let candidate = raw.trim();
    let absolute_http = candidate.starts_with("https://") || candidate.starts_with("http://");
    if !absolute_http {
        return None;
    }
    if candidate.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return None;
    }
    Some(candidate.to_string())
}

/// The platform's opener. The release matrix is linux (desktop) and
/// android (mobile): linux speaks xdg-open, macOS speaks open; elsewhere
/// the honest word is a refusal, never a fake browser.
fn external_opener() -> Option<&'static str> {
    if cfg!(target_os = "linux") {
        Some("xdg-open")
    } else if cfg!(target_os = "macos") {
        Some("open")
    } else {
        None
    }
}

/// `open_external` — hand an external link to the system browser (#28).
/// Their anchor's default is dead inside a webview; the bridge hands the
/// click here instead. Fails honestly when the opener is missing or
/// nonzero — the front logs the word, nothing silently pretends. The
/// child's stdio is dropped: the opened browser's own chatter is its
/// business, not drover's log (found live: firefox's glean pings rode
/// the inherited fds straight into the app log).
#[tauri::command]
async fn open_external(url: String) -> Result<(), String> {
    open_external_impl(&url).await
}

async fn open_external_impl(url: &str) -> Result<(), String> {
    let url = external_url(url)
        .ok_or_else(|| format!("refused {url:?} — only absolute http(s) links leave the app"))?;
    let opener = external_opener().ok_or_else(|| {
        "no system opener on this platform — the link stays in the app".to_string()
    })?;
    let status = std::process::Command::new(opener)
        .arg(&url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("{opener} failed: {e}"))?;
    if status.success() {
        tracing::info!(url = %url, opener, "external link → system browser");
        Ok(())
    } else {
        Err(format!("{opener} exited with {status}"))
    }
}

#[cfg(test)]
mod external_link_tests {
    use super::*;

    #[test]
    fn the_help_menus_four_links_are_absolute_https() {
        // Their real destinations (os/components/menubar/help-menu.tsx).
        for url in [
            "https://github.com/47-ronn/drover/blob/main/README.md",
            "https://github.com/47-ronn/drover",
            "https://github.com/47-ronn/drover/releases",
            "https://github.com/47-ronn/drover/issues",
        ] {
            assert_eq!(
                external_url(url).as_deref(),
                Some(url),
                "{url} leaves the app"
            );
        }
    }

    #[test]
    fn the_boundary_refuses_everything_but_absolute_http_s() {
        assert!(external_url("javascript:alert(1)").is_none(), "no script");
        assert!(external_url("file:///etc/passwd").is_none(), "no files");
        assert!(external_url("data:text/html,x").is_none(), "no data urls");
        assert!(
            external_url("/api/workspaces").is_none(),
            "routes are theirs"
        );
        assert!(external_url("").is_none(), "empty is empty");
        assert!(
            external_url("  https://ok.example  ").is_some(),
            "trim around the href is fair"
        );
    }

    #[test]
    fn no_whitespace_ever_reaches_the_opener_argv() {
        // The URL rides ONE argv — but a space inside it is junk, not a
        // link, and junk never spawns anything.
        assert!(
            external_url("https://x.example/a b").is_none(),
            "a space inside is not one URL"
        );
        assert!(
            external_url("https://x.example/a\nb").is_none(),
            "no control bytes"
        );
    }

    #[test]
    fn the_desktop_has_an_opener_word() {
        // This machine is the linux desktop: the door must name its
        // opener, else every link would refuse — the live proof's
        // precondition.
        assert!(
            external_opener().is_some(),
            "the linux desktop speaks xdg-open"
        );
    }
}

// ---- the key probe (708): does the DOM see keys at all? -----------------
//
// The ⌘K drive-proof (707 BLOCKED) needs one answered question: when a
// real (XTEST-proven-deliverable) chord hits the window, does the webview's
// DOM receive a keydown? Everything below the DOM is already proven
// (XTEST delivers into plain X clients, into bare GTK3, into a bare
// WebKit2WebView's DOM on this very runtime); the app's DOM is the only
// silent layer. The probe is a capture-phase `document` keydown reporter
// that speaks through the front's OWN log door (`front_report`), armed
// only by DROVER_KEY_PROBE=1 — a run either proves delivery or proves its
// absence, never fakes either. Diagnostic only; no product behavior.

/// The gate: the probe arms only on the exact env value "1".
fn key_probe_gate(env: Option<&str>) -> bool {
    env == Some("1")
}

/// The probe script: installs once per page, reports keydowns (capture
/// phase — ahead of any front handler) plus the window's focus story, all
/// through the front's own log door. Every keydown also reports whether the
/// palette's own DOM appeared right after (`[role="dialog"]
/// [data-slot="command"]` — their `isInsidePalette` marker): one chord run
/// then answers "did the DOM get the key" AND "did the palette open". The
/// `probe-live` line is the control: its absence means the probe never ran,
/// not that keys are lost.
///
/// The fetch eye (708) wraps `window.fetch` — but the probe's OWN door
/// (`front_report`) rides the Tauri IPC transport, which on this runtime
/// IS a fetch (`ipc://localhost/…`, found live in 709: the unfiltered eye
/// reported its own reports, 273k lines in 40 seconds — an IPC storm that
/// also starved their chrome's boot). The eye therefore logs only page
/// transport URLs — http(s) and relative — never the `ipc://` carrier of
/// the probe's own words.
fn key_probe_script() -> &'static str {
    "(function(){if(window.__droverKeyProbe)return;window.__droverKeyProbe=true;\
     var t=window.__TAURI__,send=function(d){try{t.core.invoke('front_report',\
     {view:'keyprobe',detail:d});}catch(_){}};\
     var pal=function(){return !!document.querySelector('[role=\"dialog\"] [data-slot=\"command\"]');};\
     var ae=function(){var a=document.activeElement;return a?(a.tagName+':'+(a.getAttribute('data-slot')||'')\
     +':'+(a.getAttribute('placeholder')||'')):'none';};\
     var rows=function(){return document.querySelectorAll('[role=\"dialog\"] [data-slot=\"command-item\"]').length;};\
     var q=function(){var i=document.querySelector('[data-slot=\"command-input\"]');return i?JSON.stringify(i.value):'?';};\
     var sel=function(){var s=document.querySelector('[role=\"dialog\"] [data-selected=\"true\"]');\
     return s?JSON.stringify(s.textContent.slice(0,40)):'none';};\
     var aria=function(){var s=document.querySelector('[cmdk-item][aria-selected=\"true\"]');\
     return s?JSON.stringify(s.textContent.slice(0,40)):'none';};\
     var dis=function(){var s=document.querySelector('[cmdk-item][aria-selected=\"true\"]');\
     return s?((s.getAttribute('aria-disabled')==='true'||s.hasAttribute('data-disabled'))?'dis':'en'):'?';};\
     var toasts=function(){var t=document.querySelectorAll('[data-sonner-toast]');\
     var out=[];t.forEach(function(x){out.push(x.textContent.slice(0,80));});\
     return out.length?JSON.stringify(out):'none';};\
     var argv=function(){var f=document.querySelectorAll('input[data-testid^=\"os-palette-arg-\"]');\
     var out=[];f.forEach(function(x){out.push(x.value);});\
     return out.length?JSON.stringify(out):'-';};\
     var opt=function(){var o=document.querySelector('[role=\"option\"][aria-selected=\"true\"]');\
     return o?JSON.stringify(o.textContent.slice(0,40)):'-';};\
     send('probe-live hasFocus='+document.hasFocus());\
     if(!window.__droverFetchEye){window.__droverFetchEye=1;var of=window.fetch;\
     window.fetch=function(u,o){var url=(typeof u==='string'?u:(u&&u.url)||'');\
     if(!/^ipc:/.test(url)){try{var m=(o&&o.method)||(typeof u==='string'&&'GET')||'GET';\
     send('fetch-eye '+m+' '+url);}catch(_){}}\
     return of.apply(this,arguments);};}\
     document.addEventListener('keydown',function(e){var d='keydown '+e.code\
     +(e.ctrlKey?'+ctrl':'')+(e.shiftKey?'+shift':'')+(e.altKey?'+alt':'');\
     send(d+' ae='+ae()+' q='+q());setTimeout(function(){send(d+' pal+50ms='+pal()\
     +' items='+rows()+' sel='+sel()+' aria='+aria()+' dis='+dis()\
     +' args='+argv()+' opt='+opt());},50);\
     setTimeout(function(){send(d+' pal+400ms='+pal()+' items='+rows()+' aria='+aria()\
     +' dis='+dis()+' toast='+toasts());},400);},true);\
     window.addEventListener('focus',function(){send('winfocus hasFocus='+document.hasFocus());});\
     window.addEventListener('blur',function(){send('winblur');});})();"
}

/// `journal_tail` — the activity feed's history door (0.6 slice 11): the
/// board's journal tail (newest first) — the same words the console's F3
/// shows. The log carries the byte counts, never the lines themselves
/// (fleet events are public, but the log stays about counts).
#[tauri::command]
async fn journal_tail(
    fleet: tauri::State<'_, Fleet>,
    limit: Option<usize>,
) -> Result<Vec<drover_core::board::JournalLine>, String> {
    let board = fleet.board.read().await;
    let tail = board
        .journal
        .iter()
        .take(limit.unwrap_or(200).clamp(1, board::JOURNAL_BOARD_CAP))
        .cloned()
        .collect::<Vec<_>>();
    tracing::info!(lines = tail.len(), "journal_tail");
    Ok(tail)
}

/// `pane_send` — the terminal's typing door (0.3 slice 2): the front's
/// keys ride the engine's UiRequest channel to the pane. The core
/// resolves the owning agent and guards send-only; the log carries the
/// target and the byte counts, never the typed text (a screen's
/// privacy is a screen's privacy).
#[tauri::command]
async fn pane_send(
    fleet: tauri::State<'_, Fleet>,
    target: String,
    text: String,
    keys: Option<String>,
) -> Result<(), String> {
    tracing::info!(
        target = %target,
        chars = text.len(),
        keys = keys.as_deref().unwrap_or(""),
        "pane_send"
    );
    terminal::pane_send(
        &fleet.board,
        &fleet.panes,
        &fleet.req,
        &target,
        &text,
        keys.as_deref(),
    )
    .await
}

/// `pane_scrollback` — the terminal's history door (0.3 slice 3): the
/// scrolled screen reads `PaneRead { history }` — the console's own
/// scrolled read through the UiRequest channel. The log carries the
/// target and the byte count, never the text (a screen's privacy is a
/// screen's privacy, history included).
#[tauri::command]
async fn pane_scrollback(
    fleet: tauri::State<'_, Fleet>,
    target: String,
    history: u32,
) -> Result<String, String> {
    let text =
        terminal::pane_scrollback(&fleet.board, &fleet.panes, &fleet.req, &target, history).await?;
    tracing::info!(target = %target, bytes = text.len(), "pane_scrollback");
    Ok(text)
}

/// `dialog_resume` — the fleet card's resume door (0.7): continue one of
/// the host's own dialogs as an autonomous task (`SessionResume`), the
/// console's resume form over the same UiRequest channel. The core
/// refuses an empty prompt and a send-only host before the wire. The
/// log carries the host, provider, dialog id and the byte count — never
/// the prompt itself (what you tell an agent is the task's business).
#[tauri::command]
async fn dialog_resume(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    provider: String,
    id: String,
    prompt: String,
) -> Result<String, String> {
    let task = drover_core::tasks::dialog_resume(
        &fleet.store,
        &fleet.board,
        &fleet.req,
        &agent,
        &provider,
        &id,
        &prompt,
    )
    .await?;
    tracing::info!(
        agent = %agent,
        provider = %provider,
        dialog = %id,
        task = %task,
        chars = prompt.len(),
        "dialog_resume"
    );
    Ok(task)
}

/// `dialog_cancel` — the session page's stop door (0.6 slice 18): cancel
/// the autonomous task the app's composer send queued for a dialog
/// (`TaskCancel` over the same UiRequest channel — the engine's own
/// cancel verb). The core refuses a send-only host before the wire; a
/// task already gone is the same honest stop. The log carries the host
/// and the task id — never dialog text.
#[tauri::command]
async fn dialog_cancel(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    task: String,
) -> Result<(), String> {
    drover_core::tasks::dialog_cancel(&fleet.board, &fleet.req, &agent, &task).await?;
    tracing::info!(agent = %agent, task = %task, "dialog_cancel — the host's task is stopped");
    Ok(())
}

/// `dialog_steer` — the queue strip's steer verb (0.6 slice 19): inject
/// the operator's line into the RUNNING task the composer's send queued
/// (`TaskInput` — a line to its stdin, the fleet's own steering word).
/// The core refuses an empty line and a send-only host before the wire.
/// The log carries the host, the task id and the byte count — never the
/// line itself (what you tell an agent is the task's business).
#[tauri::command]
async fn dialog_steer(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    task: String,
    text: String,
) -> Result<(), String> {
    drover_core::tasks::dialog_steer(&fleet.board, &fleet.req, &agent, &task, &text).await?;
    tracing::info!(
        agent = %agent,
        task = %task,
        chars = text.len(),
        "dialog_steer — the line rides into the running task's stdin"
    );
    Ok(())
}

/// `session_transcript` — the session page's history door (the live find,
/// 2026-12-31: a dialog with a whole history behind it read "Send … a
/// message to get started" — the bridge's transcript was honestly empty
/// because no door ever asked the host). The console's own transcript
/// read (`SessionGet` over the UiRequest channel): the host flattens the
/// conversation to messages. The core refuses a send-only host before the
/// wire. The log carries the host, provider, dialog id and the message
/// count — never the words (a conversation's privacy is its own).
#[tauri::command]
async fn session_transcript(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    provider: String,
    id: String,
) -> Result<Vec<drover_core::remote_agents_shared::SessionMessage>, String> {
    let messages =
        drover_core::tasks::session_transcript(&fleet.board, &fleet.req, &agent, &provider, &id)
            .await?;
    tracing::info!(
        agent = %agent,
        provider = %provider,
        dialog = %id,
        messages = messages.len(),
        "session_transcript — the host's conversation, whole"
    );
    Ok(messages)
}

/// `session_search` — the fleet's history search (the owner's ask,
/// 2026-12-31: the hosts' BM25 engine existed and only the console used
/// it). Every drivable host's index at once — or one named host — the
/// pieces grouped by host in roster order; a host that fails or stays
/// silent past the search's own bound speaks its word on its row. The log
/// carries the query's length and the counts — never the words.
#[tauri::command]
async fn session_search(
    fleet: tauri::State<'_, Fleet>,
    query: String,
    providers: Option<Vec<String>>,
    limit: Option<u32>,
    agent: Option<String>,
) -> Result<Vec<drover_core::tasks::HostSearch>, String> {
    let providers = providers.unwrap_or_default();
    let limit = limit.unwrap_or(20);
    let hosts = drover_core::tasks::fleet_session_search(
        &fleet.board,
        &fleet.req,
        &query,
        &providers,
        limit,
        agent.as_deref(),
    )
    .await;
    tracing::info!(
        chars = query.trim().len(),
        hosts = hosts.len(),
        hits = hosts.iter().map(|h| h.hits.len()).sum::<usize>(),
        failed = hosts.iter().filter(|h| h.error.is_some()).count(),
        "session_search — the fleet's history, by host"
    );
    Ok(hosts)
}

/// `session_terminate` — the session page's row Stop door (0.18 piece 4,
/// the owner's functional pass 2026-12-31): end the live provider session
/// on its host (`SessionTerminate` over the UiRequest channel — the row's
/// stop ends the SESSION itself, where the composer's stop cancels the
/// task this app queued). The core refuses a send-only host before the
/// wire. The log carries the host and the dialog id — never words.
#[tauri::command]
async fn session_terminate(
    fleet: tauri::State<'_, Fleet>,
    agent: String,
    id: String,
) -> Result<(), String> {
    drover_core::tasks::session_terminate(&fleet.board, &fleet.req, &agent, &id).await?;
    tracing::info!(
        agent = %agent,
        dialog = %id,
        "session_terminate — the host killed the session's process"
    );
    Ok(())
}

/// The session catalog's pins — APP-LOCAL state (0.18 piece 4, the
/// owner's word: "Pin = local application state, persisted in the config
/// dir"). The fleet itself keeps no pins (the host owns the dialogs);
/// the list lives in `<config-dir>/session-pins.json`, one JSON array of
/// dialog ids in pin order. Every failure degrades to the empty list /
/// a rewrite — a pin is a comfort, never a crash.
fn pins_file() -> std::path::PathBuf {
    drover_core::config::config_dir().join("session-pins.json")
}

fn pins_read() -> Vec<String> {
    std::fs::read_to_string(pins_file())
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default()
}

fn pins_write(pins: &[String]) -> Vec<String> {
    let pins = pins.to_vec();
    if let Ok(body) = serde_json::to_string(&pins) {
        let _ = std::fs::write(pins_file(), body); // best-effort: a pin never fails the door
    }
    pins
}

/// `session_pins` — the pinned list, in pin order (the bridge reads it
/// for the `pinned=only` catalog and the doors' merge).
#[tauri::command]
fn session_pins() -> Vec<String> {
    pins_read()
}

/// `session_pin_set` — pin or unpin one dialog, returning the whole
/// ordered list (add appends at the tail — pin order is pin time).
#[tauri::command]
fn session_pin_set(id: String, pinned: bool) -> Vec<String> {
    let mut pins = pins_read();
    if pinned {
        if !pins.contains(&id) {
            pins.push(id);
        }
    } else {
        pins.retain(|p| p != &id);
    }
    pins_write(&pins)
}

/// The Settings pages' writes — APP-LOCAL state (0.18 piece 6, the
/// owner's design: "store it in the app — JSON in the config dir, GET
/// merges"). The fleet's own config lives in config.toml and the engine
/// never reads this store; it holds what their toggles saved, one JSON
/// object of section → the saved body, in
/// `<config-dir>/settings-overrides.json`. Every failure degrades to an
/// empty read / a rewrite — a toggle is a comfort, never a crash.
fn settings_file() -> std::path::PathBuf {
    drover_core::config::config_dir().join("settings-overrides.json")
}

fn settings_read() -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(settings_file())
        .ok()
        .and_then(|raw| {
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&raw).ok()
        })
        .unwrap_or_default()
}

fn settings_write(store: &serde_json::Map<String, serde_json::Value>) {
    if let Ok(body) = serde_json::to_string(store) {
        let _ = std::fs::write(settings_file(), body); // best-effort: a toggle never fails the door
    }
}

/// `settings_overrides` — the whole saved map (section → body), plus the
/// `#rev` generation word. The bridge merges it into the GET sections.
#[tauri::command]
fn settings_overrides() -> serde_json::Map<String, serde_json::Value> {
    settings_read()
}

/// `settings_override_set` — save one section's body (replace, not merge:
/// the body their PATCH sent IS the section's new word; the GET merges),
/// bump the generation, and return the whole map. The generation MOVES on
/// every write — their save bar renders "active generation N", and a
/// number that stands still while the store changed would be a lie.
#[tauri::command]
fn settings_override_set(
    section: String,
    body: serde_json::Value,
) -> serde_json::Map<String, serde_json::Value> {
    let mut store = settings_read();
    store.insert(section, body);
    let rev = store.get("#rev").and_then(|v| v.as_u64()).unwrap_or(0) + 1;
    store.insert("#rev".to_string(), serde_json::Value::from(rev));
    settings_write(&store);
    store
}

/// `dialog_task_state` — the queue strip's truth door: the store's own
/// status word for the tracked resume task (BACKLOG #29), `None` when the
/// id is untracked. The store IS the poll's truth — the engine keeps the
/// row current (live | done | failed | stalled | vanished) — so the
/// strip's memory asks here instead of spinning past the end. The log
/// carries the task id and the word — never dialog text.
#[tauri::command]
async fn dialog_task_state(
    fleet: tauri::State<'_, Fleet>,
    task: String,
) -> Result<Option<String>, String> {
    dialog_task_state_impl(&fleet.store, &task)
}

fn dialog_task_state_impl(store: &Store, task: &str) -> Result<Option<String>, String> {
    let row = store
        .resume_task_by_task_id(task)
        .map_err(|e| e.to_string())?;
    let status = row.map(|r| r.status);
    tracing::info!(task = %task, status = ?status, "dialog_task_state");
    Ok(status)
}

/// `wf_approve` — the board's `y` (0.4): release a gate a human has read.
/// The store IS the workflow truth and the write is LOCAL — exactly the
/// console's `y` (no wire, no UiRequest; the engine ticks the row and
/// dispatches). The wake saves the tick's wait; a row not parked at a
/// gate answers an honest `false`.
#[tauri::command]
async fn wf_approve(fleet: tauri::State<'_, Fleet>, id: String) -> Result<bool, String> {
    wf_approve_impl(&fleet, &id)
}

fn wf_approve_impl(fleet: &Fleet, id: &str) -> Result<bool, String> {
    let ok = fleet.store.approve(id).map_err(|e| e.to_string())?;
    if ok {
        tracing::info!(id = %id, "wf approve — gate released, engine nudged");
        let _ = fleet.wake.try_send(());
    }
    Ok(ok)
}

/// `wf_cancel` — the board's `x` (0.4): end a live workflow as
/// `cancelled`. Same local-store contract as the console's `x` (the
/// front confirms before this door opens); already-ended rows answer an
/// honest `false` — idempotent per ending, the store's own rule.
#[tauri::command]
async fn wf_cancel(fleet: tauri::State<'_, Fleet>, id: String) -> Result<bool, String> {
    wf_cancel_impl(&fleet, &id)
}

fn wf_cancel_impl(fleet: &Fleet, id: &str) -> Result<bool, String> {
    let ok = fleet.store.cancel(id).map_err(|e| e.to_string())?;
    if ok {
        tracing::info!(id = %id, "wf cancel — ended:cancelled, engine nudged");
        let _ = fleet.wake.try_send(());
    }
    Ok(ok)
}

/// `wf_arm` — the palette's arm verb (0.8 «палитра», drover era): the
/// CLI's arm path through the same boundary. The store's insert IS the
/// contract guard (validate_spine — an empty name/dst/prompt refuses at
/// the boundary; the front's arg bar refuses even earlier and the invoke
/// door validates before this shell is ever called). The wake saves the
/// tick's wait. The log carries the name, the destination and the
/// prompt's LENGTH — never the prompt itself (what you tell an agent is
/// the task's business).
#[tauri::command]
async fn wf_arm(
    fleet: tauri::State<'_, Fleet>,
    name: String,
    dst: String,
    prompt: String,
    gate: Option<bool>,
) -> Result<String, String> {
    wf_arm_impl(&fleet, &name, &dst, &prompt, gate.unwrap_or(false))
}

fn wf_arm_impl(
    fleet: &Fleet,
    name: &str,
    dst: &str,
    prompt: &str,
    gate: bool,
) -> Result<String, String> {
    let now = drover_core::now_ms();
    let wf = drover_core::workflow::Workflow {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.trim().to_string(),
        sources: Vec::new(),
        join: drover_core::Join::All,
        dst_agent: dst.trim().to_string(),
        prompt: prompt.trim().to_string(),
        verify: None,
        max_iterations: 1,
        require_gate: gate,
        state: "armed".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    };
    let id = wf.id.clone();
    fleet.store.insert(&wf).map_err(|e| e.to_string())?;
    tracing::info!(
        id = %id,
        name = %name,
        dst = %dst,
        gate,
        prompt_chars = prompt.trim().len(),
        "wf arm — the palette armed the contract, engine nudged"
    );
    let _ = fleet.wake.try_send(());
    Ok(id)
}

/// `fleet_rescan` — the palette's `d`, fleet-wide: one engine Rescan per
/// command-capable host (send-only peers run nothing — the roster says
/// so, not an assumption; the engine's rescan_gate refuses the rest).
/// Sends are bounded (`send_bounded`, the wave-24 rule: a stalled engine
/// drops the scan at the door, never parks the caller) and each reply
/// waits a bounded beat — the board updates when the scans land. The log
/// carries counts only.
#[tauri::command]
async fn fleet_rescan(fleet: tauri::State<'_, Fleet>) -> Result<String, String> {
    fleet_rescan_impl(&fleet).await
}

async fn fleet_rescan_impl(fleet: &Fleet) -> Result<String, String> {
    // The wire rides the host's ID (the wave-913 keyspace): the roster's
    // id is the address the engine's scan lands under — a name-keyed
    // request wrote a corner nobody read, and two same-named hosts
    // overwrote each other in it. Names stay in the words (the refused
    // report).
    let targets: Vec<(String, String)> = {
        let b = fleet.board.read().await;
        b.agents
            .iter()
            .filter(|a| drover_core::panes::pollable(a.accepts_commands))
            .map(|a| (a.id.clone(), a.name.clone()))
            .collect()
    };
    if targets.is_empty() {
        return Err("no command-capable host in the roster".to_string());
    }
    let mut rxs = Vec::new();
    let mut dropped = 0usize;
    for (id, name) in &targets {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let msg = drover_core::engine::UiRequest::Rescan {
            agent: id.clone(),
            reply: tx,
        };
        match drover_core::models::send_bounded(&fleet.req, msg) {
            Ok(()) => rxs.push((name.clone(), rx)),
            Err(_) => dropped += 1,
        }
    }
    let wait = std::time::Duration::from_secs(10);
    let mut ok = 0usize;
    let mut refused = Vec::new();
    let mut late = 0usize;
    for (name, rx) in rxs {
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(Ok(_))) => ok += 1, // the verdict words ride along, unused here
            Ok(Ok(Err(e))) => refused.push(format!("{name}: {e}")),
            Ok(Err(_)) => late += 1, // the engine is gone
            Err(_) => late += 1,     // still scanning — the board gets it when it lands
        }
    }
    let mut summary = format!(
        "re-scanned {ok} of {} command-capable host(s)",
        targets.len()
    );
    if late > 0 {
        summary.push_str(&format!(", {late} still landing"));
    }
    if dropped > 0 {
        summary.push_str(&format!(", {dropped} dropped (engine busy)"));
    }
    if !refused.is_empty() {
        summary.push_str(&format!(" — {}", refused.join("; ")));
    }
    tracing::info!(
        ok,
        late,
        dropped,
        hosts = targets.len(),
        "fleet rescan — the palette asked for a fresh look"
    );
    Ok(summary)
}

/// `wf_transcript` — the `t` door (0.4): a fired workflow's full task
/// truth (output / error / exit) read with `TaskGet` from its
/// destination — the console's transcript, the same 30 s user-verb
/// bound. The verify journal rides beside the task (store read, no
/// wire): the WHY behind the verdict, the same words the console paints
/// below the output. The log carries the workflow id and byte counts,
/// never the task's output.
#[derive(serde::Serialize)]
pub struct TranscriptReply {
    pub task: drover_core::remote_agents_shared::AutonomousTask,
    pub verify: Vec<String>,
}

async fn wf_transcript_impl(fleet: &Fleet, id: &str) -> Result<TranscriptReply, String> {
    let task =
        drover_core::tasks::wf_transcript(&fleet.store, &fleet.board, &fleet.req, id).await?;
    let verify = drover_core::tasks::verify_journal(&fleet.store, id);
    tracing::info!(
        wf = %id,
        task = %task.id,
        bytes = task.result.as_deref().map_or(0, |s| s.len())
            + task.error.as_deref().map_or(0, |s| s.len()),
        "wf_transcript"
    );
    Ok(TranscriptReply { task, verify })
}

#[tauri::command]
async fn wf_transcript(
    fleet: tauri::State<'_, Fleet>,
    id: String,
) -> Result<TranscriptReply, String> {
    wf_transcript_impl(&fleet, &id).await
}

/// The push loop: snapshot ~1 Hz, emit only on change — a quiet fleet
/// must not tickle the webview every second. Exits with the stop flag.
/// The NEEDS YOU walk rides the same cadence (0.5 slice 1): the core
/// once-per-transition decision, the desktop as the channel — a
/// workflow parked on a human is heard even when the window is on
/// another desktop. The first snapshot seeds silently (history is not
/// news); a re-park is news again.
async fn push_loop(handle: tauri::AppHandle, fleet: Fleet, stop: StopFlag) {
    use tauri_plugin_notification::NotificationExt;
    let mut prev: Option<String> = None;
    let mut notif_prev: Option<drover_core::needs_you::SeenStates> = None;
    // The journal push (0.6 slice 11): the previous tail, seeded on the
    // first beat — history is not news (the same rule the snapshot's
    // first frame follows); every beat after emits only what moved.
    let mut journal_prev: Option<Vec<drover_core::board::JournalLine>> = None;
    while !stop.requested() {
        let snap = state::snapshot(&fleet.board, &fleet.store, &fleet.panes).await;
        let journal_now = fleet.board.read().await.journal.clone();
        if let Some(prev_journal) = &journal_prev {
            let fresh = board::journal_new_lines(prev_journal, &journal_now);
            if !fresh.is_empty() {
                tracing::info!(lines = fresh.len(), "journal push: new fleet events");
                let _ = handle.emit("journal", &fresh);
            }
        }
        journal_prev = Some(journal_now);
        let cur: Vec<drover_core::needs_you::WfSnapshot> = snap
            .workflows
            .iter()
            .map(|w| drover_core::needs_you::WfSnapshot {
                id: &w.id,
                name: &w.name,
                state: &w.state,
            })
            .collect();
        for n in drover_core::needs_you::needs_you_transitions(notif_prev.as_ref(), &cur) {
            let note = snap
                .workflows
                .iter()
                .find(|w| w.id == n.id)
                .and_then(|w| w.note.as_deref());
            let body = notification_body(&n.name, note);
            tracing::info!(wf = %n.id, name = %n.name, body = %body, "needs you — desktop notification");
            if let Err(e) = handle
                .notification()
                .builder()
                .title("drover — NEEDS YOU")
                .body(&body)
                .show()
            {
                tracing::warn!(wf = %n.id, error = %e, "desktop notification failed");
            }
        }
        // The break-ending pulse (wave 1347): the loop broke while the
        // operator was elsewhere — the same family the console rings
        // (the 974 law), the desktop as this front's channel. One
        // detector, two fronts: the edges come from the core's
        // `break_transitions` over the SAME prev/cur maps the needs-you
        // walk rides, so the two fronts cannot drift apart on what is
        // news (the seed, the unseen arm and the once-per-transition
        // law live in the detector, not here).
        for b in drover_core::pulse::break_transitions(notif_prev.as_ref(), &cur) {
            let note = snap
                .workflows
                .iter()
                .find(|w| w.id == b.id)
                .and_then(|w| w.note.as_deref());
            let body = break_body(&b.name, &b.ending, b.unseen, note);
            tracing::info!(wf = %b.id, name = %b.name, ending = %b.ending, unseen = %b.unseen, body = %body, "workflow break — desktop notification");
            if let Err(e) = handle
                .notification()
                .builder()
                .title(format!("drover — {}", b.ending))
                .body(&body)
                .show()
            {
                tracing::warn!(wf = %b.id, error = %e, "desktop notification failed");
            }
        }
        notif_prev = Some(
            snap.workflows
                .iter()
                .map(|w| (w.id.clone(), w.state.clone()))
                .collect(),
        );
        let json = serde_json::to_string(&snap).unwrap_or_default();
        if prev.as_ref() != Some(&json) {
            let _ = handle.emit("state", &snap);
            prev = Some(json);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// The toast's body (0.5): the console's words (`drover: {name} needs
/// you`), and the note's first line rides — the WHY a human reads
/// before deciding to switch desktops. One line, engine-stripped notes
/// are trusted; the cut marks a long one.
fn notification_body(name: &str, note: Option<&str>) -> String {
    let mut body = format!("drover: {name} needs you");
    if let Some(line) = note
        .and_then(|n| n.lines().next())
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        body.push('\n');
        body.push_str(&line.chars().take(120).collect::<String>());
    }
    body
}

/// The break pulse's body — the same grammar as the needs-you body
/// (the verdict, then the WHY's first line), with the unseen arm
/// speaking its own kind (the 1188 words).
fn break_body(name: &str, ending: &str, unseen: bool, note: Option<&str>) -> String {
    let mut body = if unseen {
        format!("drover: {name} ended: {ending} (armed and died before the board saw it)")
    } else {
        format!("drover: {name} ended: {ending}")
    };
    if let Some(line) = note
        .and_then(|n| n.lines().next())
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        body.push('\n');
        body.push_str(&line.chars().take(120).collect::<String>());
    }
    body
}

/// The terminal stream (0.3, slice 1 — read-only): the cache the pane
/// poller fills is scanned ~1 Hz; changed screens leave as drover v3
/// `output` frames, vanished panes as `exit` — the app is the ONLY
/// emitter (the front never polls, never opens a socket of its own).
/// Logs carry the target and byte count, never the screen text.
async fn terminal_loop(handle: tauri::AppHandle, panes: PaneCache, stop: StopFlag) {
    let mut prev: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    while !stop.requested() {
        for frame in terminal::output_frames(&mut prev, &panes.screens()) {
            match &frame {
                terminal::TerminalFrame::Output { target, data } => {
                    tracing::info!(target = %target, bytes = data.len(), "terminal frame: output");
                }
                terminal::TerminalFrame::Exit { target } => {
                    tracing::info!(target = %target, "terminal frame: exit");
                }
            }
            let _ = handle.emit("terminal", &frame);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// The companion handle, managed by the app. Tauri's exit path ends with
/// `std::process::exit` AFTER the run loop — main's own `drop` never runs
/// there, so the teardown must happen in the `RunEvent::Exit` handler
/// (the wave-656 contract: nothing outlives drover, the companion least
/// of all — an orphan re-enters the room with nobody owning it).
///
/// The agent rides an `Arc` because the respawn-watch (wave 824's
/// contract, app-side since wave 825) holds a clone: that is exactly why
/// `tear_down` KILLS instead of dropping — a drop through one clone would
/// leave the child alive under the watch's clone, and the orphan would
/// re-enter the room with nobody owning it. The `stop` word is raised
/// before the kill: the watch stands down, and a respawn that already
/// spawned hands its fresh child to the killer instead of arming it into
/// a dying app.
struct CompanionSlot {
    agent: Mutex<Option<std::sync::Arc<LocalAgent>>>,
    stop: tokio::sync::watch::Sender<bool>,
}

impl CompanionSlot {
    fn tear_down(&self) {
        // The watch's hand is raised FIRST: after the child dies there
        // must be no respawn in flight (and one already spawned is killed
        // by the watch itself — the core checks the word before arming).
        let _ = self.stop.send(true);
        if let Ok(mut slot) = self.agent.lock() {
            if let Some(agent) = slot.take() {
                // Kill (not drop): the watch holds another Arc clone, so
                // only an explicit kill empties the child for every holder.
                agent.kill();
            }
        }
    }
}

/// The desktop shell's own CLI surface — the relay args the console
/// takes, so the app joins the SAME room as the TUI.
#[derive(Parser)]
#[command(
    name = "drover-app",
    version,
    about = "drover — the fleet, in one window (desktop shell over drover-core)"
)]
struct Cli {
    /// Relay URL (`wss://…` or `ws://…`).
    #[arg(long, env)]
    relay: Option<String>,
    /// Room name.
    #[arg(long, env)]
    room: Option<String>,
    /// Room token (the room's gate; also derives the E2E key).
    #[arg(long, env)]
    token: Option<String>,
    /// This peer's agent id (default `drover-<hostname>`).
    #[arg(long, env)]
    id: Option<String>,
    /// Display name (default `drover`).
    #[arg(long, env)]
    name: Option<String>,
    /// SQLite store path (default `~/.local/share/drover/workflows.db`).
    #[arg(long, env)]
    db: Option<std::path::PathBuf>,
    /// Do not spawn the local companion.
    #[arg(long, env = "DROVER_NO_LOCAL_AGENT")]
    no_local_agent: bool,
    /// Runner override for the local companion.
    #[arg(long, env)]
    local_runner: Option<String>,
}

/// Android receipts (0.7 slice 1): the app process's stdout and stderr
/// go to the system's void — the desktop proof channel (`>log 2>&1`)
/// does not exist there, and the app's own words (the bridge's install
/// marker, the engine's boot lines) would be unwitnessed. The receipt
/// file in the app's cache dir (the runtime sets TMPDIR for every app
/// process) is the Android words' channel: a debug build reads it with
/// `adb shell run-as dev.drover.app cat cache/drover-app.log`. Opening
/// it is best-effort — no writable dir, no receipt, stdout still runs.
#[cfg(mobile)]
struct ReceiptFile(std::sync::Mutex<Option<std::fs::File>>);

#[cfg(mobile)]
impl ReceiptFile {
    fn open() -> Self {
        // Fresh at every boot (truncate, not append): the receipt's only
        // reader is a wave's `run-as cat` right after THIS boot, and
        // their front's 5-second polls fill the file fast (found live:
        // thousands of registry lines in twenty minutes) — an append
        // would drown each boot's words in the previous boot's.
        let file = std::fs::File::create(receipt_path(std::env::temp_dir().as_path())).ok();
        Self(std::sync::Mutex::new(file))
    }
}

/// The receipt's path (pure — the contract a wave reads over adb): the
/// app cache dir (TMPDIR) + a fixed name.
#[allow(dead_code)] // the mobile wire's pure half; tested on every desktop
fn receipt_path(tmpdir: &std::path::Path) -> std::path::PathBuf {
    tmpdir.join("drover-app.log")
}

#[cfg(mobile)]
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for ReceiptFile {
    type Writer = ReceiptWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        ReceiptWriter(self)
    }
}

/// Every formatted line rides to the file; the result is always Ok —
/// a full disk must not take the app's logging down with it.
#[cfg(mobile)]
struct ReceiptWriter<'a>(&'a ReceiptFile);

#[cfg(mobile)]
impl std::io::Write for ReceiptWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut slot) = self.0 .0.lock() {
            if let Some(f) = slot.as_mut() {
                let _ = f.write_all(buf); // best-effort: the receipt never fails the log
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Ok(mut slot) = self.0 .0.lock() {
            if let Some(f) = slot.as_mut() {
                let _ = f.flush();
            }
        }
        Ok(())
    }
}

/// The room file's fields — the config surface of both ends a launcher
/// cannot speak for: a phone has no argv and no per-app env (`am start`
/// carries neither — 0.7 slice 2), and a desktop icon launch carries
/// neither either (P0 0.9: without a room the app fell to the default
/// relay with no token, and every menu answered an empty fleet). On the
/// phone the file is `files/drover.toml`; on the desktop it is
/// `~/.config/drover/room.toml`, beside the console's `config.toml` —
/// one ladder for both: flag > env > file > default. The token lives in
/// the file — same rule as the room token in the E2E command line:
/// never in logs, never in a commit.
#[derive(Debug, Default, Clone, PartialEq)]
struct RoomFile {
    relay: Option<String>,
    room: Option<String>,
    token: Option<String>,
    id: Option<String>,
    name: Option<String>,
}

/// The `[room]` block out of a room-file body. Absent block or broken
/// toml is `None` — the caller treats the file as if it were absent,
/// never guesses. Blank values are dropped: `token = ""` is no token.
fn parse_room_toml(text: &str) -> Option<RoomFile> {
    let value: toml::Value = toml::from_str(text).ok()?;
    let table = value.get("room")?.as_table()?;
    let field = |k: &str| {
        table
            .get(k)
            .and_then(toml::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(RoomFile {
        relay: field("relay"),
        room: field("room"),
        token: field("token"),
        id: field("id"),
        name: field("name"),
    })
}

/// The app's own dirs on Android, derived WITHOUT JNI: the runtime sets
/// TMPDIR to the app's cache dir (`/data/user/0/<pkg>/cache`), so the
/// files dir — the app's private, persistent home — is its sibling.
/// Returns (room-file path, files dir). Anything that does not look like
/// an app cache dir answers `None` and the wire falls back honestly.
#[allow(dead_code)] // the mobile wire's pure half; tested on every desktop
fn app_dirs(tmpdir: &std::path::Path) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    if tmpdir.file_name()? != "cache" {
        return None;
    }
    let pkg = tmpdir.parent()?;
    let files = pkg.join("files");
    Some((files.join("drover.toml"), files))
}

/// The store's mobile default: the app files dir is the honest place for
/// a db that must survive restarts (cache can be cleared by the system
/// any time — the wave-697 receipt watched the store fall back to
/// in-memory when `./drover/workflows.db` would not open).
#[allow(dead_code)] // same pure half
fn mobile_db_default(files_dir: &std::path::Path) -> std::path::PathBuf {
    files_dir.join("drover").join("workflows.db")
}

/// The room file carries the token: once read, it is tightened to
/// owner-only (file 600, dir 700) — the same courtesy an ssh server
/// does an accepted key. The push that leaves it world-readable is the
/// Unix-only (mode bits).
#[cfg(unix)]
fn tighten_room_file_privacy(file: &std::path::Path, dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// The desktop room file's path, given the user's config dir — the same
/// home the console already keeps (`config.toml`, `AGENTS.md`): the room
/// file sits beside them. The console never reads it (it takes a
/// `[ui]`-only `config.toml`), and the app never reads `config.toml` —
/// each surface keeps its own file.
fn room_file_in(config_dir: &std::path::Path) -> std::path::PathBuf {
    config_dir.join("room.toml")
}

/// The desktop room file: the user's real config dir.
fn desktop_room_file() -> std::path::PathBuf {
    room_file_in(&drover_core::config::config_dir())
}

/// The room file fills the fields the launch did not carry — the
/// console's own ladder (flag, then env, then file, then default) with
/// the file slotting in before the default. A word already present (a
/// flag or an env var) wins; the file never overrides it.
fn apply_room_file(cli: &mut Cli, rf: RoomFile) {
    if cli.relay.is_none() {
        cli.relay = rf.relay;
    }
    if cli.room.is_none() {
        cli.room = rf.room;
    }
    if cli.token.is_none() {
        cli.token = rf.token;
    }
    if cli.id.is_none() {
        cli.id = rf.id;
    }
    if cli.name.is_none() {
        cli.name = rf.name;
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // rustls: exactly ONE CryptoProvider before the first TLS handshake
    // (the console's own boot rule — ring, matching remote-agents-mcp).
    let _ = rustls::crypto::ring::default_provider().install_default();

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    // Mobile: the same lines, receipted to the app's cache dir (stdout
    // is a void there — see ReceiptFile). Desktop: stdout, as always.
    #[cfg(mobile)]
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(ReceiptFile::open())
        .init();
    #[cfg(not(mobile))]
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let cli = Cli::parse();
    // Mobile wire (0.7 slice 2): the room file at the app files dir fills
    // the fields the phone cannot carry (flag > env > file > default —
    // the console's own order, the file slotting in before the default).
    // The log carries WHICH keys were present, never a value: the token
    // Mobile wire (0.7 slice 2): the room file at the app files dir fills
    // the fields the phone cannot carry (flag > env > file > default —
    // the console's own order, the file slotting in before the default).
    // The log carries WHICH keys were present, never a value: the token
    // lives in this file and must not leak into any receipt.
    #[cfg(mobile)]
    let mut cli = cli;
    #[cfg(mobile)]
    let db_from_file: Option<std::path::PathBuf> = {
        let mut db_from_file = None;
        match app_dirs(std::env::temp_dir().as_path()) {
            Some((room_path, files_dir)) => {
                match std::fs::read_to_string(&room_path) {
                    Ok(text) => match parse_room_toml(&text) {
                        Some(rf) => {
                            // The token rode the file across the push;
                            // close the perms behind ourselves (600/700)
                            // before a word about keys reaches anything.
                            if let Err(e) = tighten_room_file_privacy(&room_path, &files_dir) {
                                tracing::warn!(
                                    path = %room_path.display(),
                                    error = %e,
                                    "room file: privacy NOT tightened — the token file stays as pushed"
                                );
                            } else {
                                tracing::info!(
                                    path = %room_path.display(),
                                    "room file: privacy tightened (file 600, dir 700)"
                                );
                            }
                            tracing::info!(
                                path = %room_path.display(),
                                relay = rf.relay.is_some(),
                                room = rf.room.is_some(),
                                token = rf.token.is_some(),
                                id = rf.id.is_some(),
                                name = rf.name.is_some(),
                                "room file: read (keys present, values never logged)"
                            );
                            apply_room_file(&mut cli, rf);
                            db_from_file = Some(mobile_db_default(&files_dir));
                        }
                        None => {
                            tracing::warn!(
                                path = %room_path.display(),
                                "room file: unparsable — ignored (no [room] block or broken toml)"
                            );
                        }
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        tracing::warn!(
                            path = %room_path.display(),
                            "room file: absent — the phone joins no room (push one with adb: \
                             run-as dev.drover.app sh -c 'cat > files/drover.toml')"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(path = %room_path.display(), error = %e, "room file: unreadable");
                    }
                };
            }
            None => {
                tracing::warn!(
                    tmpdir = %std::env::temp_dir().display(),
                    "app dirs: TMPDIR does not look like an app cache dir — no room file, no db dir"
                );
            }
        }
        db_from_file
    };
    #[cfg(not(mobile))]
    let mut cli = cli;
    // Desktop wire (P0 0.9): a launch from a desktop icon carries
    // neither flags nor env — without a room the app fell to the default
    // relay with no token, and every menu answered an empty fleet (the
    // owner's «оно ничего не выдает»). The room file at the user's
    // config dir fills the fields the launch cannot carry — the mobile
    // room file's exact ladder and privacy, the same silence about
    // values. Absence is warned loudly: it IS the «empty menus» report.
    #[cfg(not(mobile))]
    {
        let path = desktop_room_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => match parse_room_toml(&text) {
                Some(rf) => {
                    if let Some(dir) = path.parent() {
                        if let Err(e) = tighten_room_file_privacy(&path, dir) {
                            tracing::warn!(
                                path = %path.display(),
                                error = %e,
                                "room file: privacy NOT tightened — the token file stays as written"
                            );
                        } else {
                            tracing::info!(
                                path = %path.display(),
                                "room file: privacy tightened (file 600, dir 700)"
                            );
                        }
                    }
                    tracing::info!(
                        path = %path.display(),
                        relay = rf.relay.is_some(),
                        room = rf.room.is_some(),
                        token = rf.token.is_some(),
                        id = rf.id.is_some(),
                        name = rf.name.is_some(),
                        "room file: read (keys present, values never logged)"
                    );
                    apply_room_file(&mut cli, rf);
                }
                None => {
                    tracing::warn!(
                        path = %path.display(),
                        "room file: unparsable — ignored (no [room] block or broken toml)"
                    );
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::warn!(
                    path = %path.display(),
                    "room file: absent — a desktop launch carries no room, the app \
                     falls to its default (write the file or pass --relay/--room/--token)"
                );
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "room file: unreadable");
            }
        }
    }
    #[cfg(not(mobile))]
    let db_from_file: Option<std::path::PathBuf> = None;
    let cfg = Config::resolve(
        cli.relay,
        cli.room,
        cli.token,
        cli.id,
        cli.name,
        None,
        None,
        cli.db.or(db_from_file),
    );
    tracing::info!(
        db = %cfg.db_path.display(),
        relay = %cfg.relay_url,
        room = %cfg.room,
        has_token = !cfg.token.is_empty(),
        "config resolved (the token's presence rides, never its value)"
    );
    let store = Arc::new(Store::load(cfg.db_path.clone()));
    let board = board::shared();
    let panes = PaneCache::default();

    // The companion boots like the console's: same runner, same env. Its
    // handle lives in the managed slot — the Exit handler tears it down.
    // Mobile hosts no companion: bash/remote-agent are words the phone's
    // OS does not speak — the phone is a peer and a view (0.7 slice 1),
    // the panes stay with the fleet's hosts.
    let companion = drover_core::localagent::spawn(
        &cfg,
        cli.local_runner.as_deref(),
        cli.no_local_agent || cfg!(mobile),
        Some(&store),
    )
    .unwrap_or_else(|e| {
        eprintln!("local companion failed to start: {e:#}");
        std::process::exit(1);
    })
    .map(std::sync::Arc::new);
    // The join-watch: the spawn line names the binary, this watch names
    // the truth of the join (a zombie passes the probe, joins nobody).
    // The future rides tauri's runtime from the setup below — run() is
    // outside any tokio context here.
    let watch = companion.as_ref().map(|a| {
        (
            board.clone(),
            a.agent_id.clone(),
            a.bin_label.clone(),
            a.pid,
        )
    });
    // The respawn-watch's wiring (wave 825 — the console's 824 contract):
    // the Arc'd agent so the watch and the slot share ONE child slot, the
    // stop receiver so the app's Exit teardown can stand the watch down.
    // The identity contract is core's (the id-file): a respawned companion
    // comes back as the SAME peer.
    let (companion_stop, companion_stopped) = tokio::sync::watch::channel(false);
    let respawner = companion.as_ref().map(|a| {
        (
            cfg.clone(),
            cli.local_runner.clone(),
            a.clone(),
            board.clone(),
            companion_stopped,
            store.clone(),
        )
    });
    let companion_slot = Arc::new(CompanionSlot {
        agent: Mutex::new(companion),
        stop: companion_stop,
    });

    // The console's channels: wake (console actions) and req (UiRequest
    // wire calls). The front never opens a private socket.
    let (wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<UiRequest>(64);
    let fleet = Fleet {
        board: board.clone(),
        store: store.clone(),
        panes: panes.clone(),
        req: req_tx.clone(),
        wake: wake_tx,
        catalog: Arc::new(CatalogCache::new()),
    };

    tauri::Builder::default()
        .manage(fleet.clone())
        .manage(companion_slot.clone())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            state,
            front_report,
            journal_tail,
            pane_send,
            pane_scrollback,
            wf_approve,
            wf_cancel,
            wf_arm,
            fleet_rescan,
            wf_transcript,
            dialog_resume,
            dialog_cancel,
            session_transcript,
            session_search,
            session_terminate,
            session_pins,
            session_pin_set,
            settings_overrides,
            settings_override_set,
            dialog_steer,
            dialog_task_state,
            provider_catalog,
            provider_catalog_refresh,
            open_external
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            // The companion's join-watch rides the app's runtime from here
            // (run() is outside any tokio context — the console's tokio::spawn
            // road doesn't exist yet).
            if let Some((board, agent_id, label, pid)) = watch {
                tauri::async_runtime::spawn(drover_core::localagent::join_watch(
                    board, agent_id, label, pid,
                ));
            }
            // The respawn-watch (wave 825): the companion that DIES
            // mid-session comes back — the console's 824 contract, now
            // app-side. Its journal words ride the board, so the GUI's
            // journal sees the death and the return like the TUI's F3.
            // The core re-arms the join-watch itself on respawn (its
            // tokio::spawn rides this runtime from inside the task).
            if let Some((cfg, runner, agent, board, stopped, ledger)) = respawner {
                tauri::async_runtime::spawn(drover_core::localagent::respawn_watch(
                    cfg, runner, agent, board, stopped, Some(ledger),
                ));
            }
            // The key probe (708): armed by env, installed when the page is
            // really there (on_page_load below), and announced here — a
            // silent probe would be a lie of the same shape as a lost key.
            if key_probe_gate(std::env::var("DROVER_KEY_PROBE").ok().as_deref()) {
                tracing::info!("key probe armed (DROVER_KEY_PROBE=1) — DOM keydowns land as front report view=keyprobe");
            }
            // The engine: the same loop the console and every front drive.
            let engine_board = board.clone();
            let engine_store = store.clone();
            let engine_cfg = cfg.clone();
            tauri::async_runtime::spawn(drover_core::engine::run(
                engine_cfg,
                engine_store,
                engine_board,
                wake_rx,
                req_rx,
                None, // no workflows.d story here yet — the console's tick owns the rescan (wave 199)
            ));
            // Bootstrap inside the app's tokio context: the signal driver
            // (install_stop_flag) needs a reactor, and tauri's runtime is
            // only reachable from spawned tasks.
            let boot_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let stop = signals::install_stop_flag();
                // The pane poller: the console's bounds and cadence (core).
                tauri::async_runtime::spawn(panes::poll(
                    board.clone(),
                    req_tx,
                    panes.clone(),
                    stop.clone(),
                ));
                // The push: a frame whenever the snapshot changes.
                tauri::async_runtime::spawn(push_loop(
                    boot_handle.clone(),
                    fleet.clone(),
                    stop.clone(),
                ));
                // The terminal: v3 frames on screen change (0.3, read-only).
                tauri::async_runtime::spawn(terminal_loop(
                    boot_handle.clone(),
                    panes,
                    stop.clone(),
                ));
                // The provider catalog's wire beat (0.6 slice 20): the
                // 60 s staleness tick — the scan rides per-host bounded
                // lanes, their page reads memory.
                tauri::async_runtime::spawn(catalog_loop(fleet.clone(), stop.clone()));
                // The white window must TALK (663): a webview that never
                // asks for state means the front did not load — a dead
                // web process or nothing served for the page (assets
                // embed in every build; the old custom-protocol story
                // was the compositing bug misread). Normal boots call
                // state() within the first second.
                tauri::async_runtime::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    if !FRONT_ALIVE.load(Ordering::Relaxed) {
                        tracing::error!("{}", missing_front_message());
                    }
                });
                // SIGTERM quits like closing the window (the wave-656 rule).
                signals::wait().await;
                boot_handle.exit(0);
            });
            Ok(())
        })
        .on_page_load({
            let probe_armed = key_probe_gate(std::env::var("DROVER_KEY_PROBE").ok().as_deref());
            move |webview, event| {
                // Install exactly when the page is really there (Finished):
                // an eval before load would be lost, and a probe that never
                // ran looks exactly like keys that never arrived — the
                // script's own `probe-live` line is the control against it.
                if probe_armed && event.event() == tauri::webview::PageLoadEvent::Finished {
                    if let Err(e) = webview.eval(key_probe_script()) {
                        tracing::warn!(error = %e, "key probe: eval failed");
                    }
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("drover-app: failed to build the tauri context")
        .run(|handle, event| {
            // The exit teardown lives HERE: tauri ends with
            // std::process::exit after this event — main never returns,
            // so a drop after .run() is dead code (found live: the first
            // E2E left the companion orphaned in the room).
            if let tauri::RunEvent::Exit = event {
                // The managed type is Arc<CompanionSlot> — looking up the
                // inner type finds nothing (found live: two TERM kills
                // both left the companion running until this matched).
                if let Some(slot) = handle.try_state::<Arc<CompanionSlot>>() {
                    slot.tear_down();
                }
            }
        });

    // A normal return (no exit event yet — window never opened): same
    // teardown, idempotent.
    companion_slot.tear_down();
}

// --- the key probe (708): pure half — gate and script are pinned ----------
#[cfg(test)]
mod key_probe_tests {
    use super::*;

    #[test]
    fn the_probe_arms_only_on_the_exact_env_word() {
        assert!(key_probe_gate(Some("1")), "the documented arm value");
        assert!(!key_probe_gate(None), "absent env stays unarmed");
        assert!(!key_probe_gate(Some("")), "empty env stays unarmed");
        assert!(
            !key_probe_gate(Some("true")),
            "any other word is not an arm"
        );
        assert!(!key_probe_gate(Some("0")), "0 is not 1");
    }

    #[test]
    fn the_script_reports_through_the_honest_door_and_guards_reinstall() {
        let s = key_probe_script();
        // The report rides the front's own log door — never a new channel.
        assert!(s.contains("front_report"), "reports via front_report");
        assert!(s.contains("view:'keyprobe'"), "the view word is pinned");
        assert!(
            s.contains("addEventListener('keydown'"),
            "keydowns are the subject"
        );
        // The control line proves the probe RAN — its absence in a log
        // means the probe never installed, never "keys are lost".
        assert!(s.contains("probe-live"), "the probe announces itself");
        assert!(
            s.contains("__droverKeyProbe"),
            "reinstall guard (page reloads)"
        );
        // Capture phase: the probe hears keys before any front handler.
        assert!(s.contains(",true);"), "capture-phase listener");
        // The focus story rides the same probe — one run answers both.
        assert!(
            s.contains("winfocus") && s.contains("winblur"),
            "focus events reported"
        );
        assert!(
            s.contains("hasFocus="),
            "focus truth carries the DOM's own answer"
        );
        // The palette's own DOM marker (their isInsidePalette signature):
        // a chord run answers whether the palette actually opened.
        assert!(
            s.contains("[data-slot=\"command\"]"),
            "palette presence reported"
        );
        assert!(
            s.contains("command-item") && s.contains("data-selected"),
            "result rows and the selected row are reported"
        );
        assert!(
            s.contains("command-input"),
            "the search input's value is reported"
        );
        // The post-Enter ground truth (709): the row's disabled state and the
        // toast region — a silent refusal inside their chrome leaves exactly
        // these two traces, and no wire line to grep.
        assert!(s.contains("data-sonner-toast"), "toast text is reported");
        assert!(
            s.contains("'dis':'en'") || s.contains("?'):'?';") || s.contains("aria-disabled"),
            "the row's disabled state is reported"
        );
        // The args bar's ground truth (710): the typed field values and the
        // active option — an args-step drive is steerable only when the
        // probe reads what the combobox holds before each Enter.
        assert!(
            s.contains("os-palette-arg-"),
            "the args fields' values are reported"
        );
        assert!(
            s.contains("[role=\"option\"]") && s.contains("argv()"),
            "the active option and the args values are reported"
        );
        // The transport eye: every page fetch reports through the log door,
        // so a verb run is visible even where the bridge is silent.
        assert!(
            s.contains("fetch-eye") && s.contains("__droverFetchEye"),
            "page fetches are reported"
        );
        assert!(
            s.contains("pal+50ms"),
            "presence checked after the handlers ran"
        );
    }

    #[test]
    fn the_fetch_eye_never_reports_the_ipc_transport() {
        // The probe's own door (`front_report`) rides the Tauri IPC
        // transport — on this runtime that IS a fetch (`ipc://localhost/…`).
        // An unfiltered eye reports its own reports and the log drowns in a
        // recursive IPC storm (709, live: 273k lines in 40 s, their chrome's
        // boot starved with it). The eye must skip the carrier of the
        // probe's own words BEFORE it ever calls send.
        let s = key_probe_script();
        assert!(
            s.contains("if(!/^ipc:/.test(url))"),
            "the eye filters the ipc:// transport"
        );
        // The filter sits AHEAD of the report — send is unreachable for an
        // ipc URL (the pin is positional, not incidental).
        let filter = s
            .find("if(!/^ipc:/.test(url))")
            .expect("the filter present");
        let send = s.find("send('fetch-eye").expect("the report present");
        assert!(filter < send, "the filter guards the report");
        // The url itself is computed once and reused for the report — the
        // page transport (http/relative) stays visible verbatim.
        assert!(s.contains("var url="), "the url is read once");
    }
}

// --- the companion slot (wave 825): the pure half — teardown words and
// --- slot shape (the kill itself needs a real child, pinned in core's
// --- localagent tests) ---------------------------------------------------

#[cfg(test)]
mod companion_slot_tests {
    use super::*;

    /// The Exit teardown must do BOTH things, in this order: raise the
    /// stop word (the respawn-watch stands down — a dying app never
    /// respawns the companion) and empty the slot (the kill rides the
    /// taken Arc — drop alone would orphan the child under the watch's
    /// clone). A tear_down that skips either half fails this pin.
    #[test]
    fn teardown_fires_the_stop_word_and_empties_the_slot() {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let slot = CompanionSlot {
            agent: Mutex::new(None), // no child here — kill is a no-op
            stop,
        };
        slot.tear_down();
        assert!(
            *stopped.borrow(),
            "the watch is told before anything dies — no respawn may follow"
        );
        assert!(
            slot.agent.lock().unwrap().is_none(),
            "the slot is empty: no Arc left for a drop to half-kill"
        );
    }
}

// --- the mobile room file (0.7 slice 2): the pure half, tested on the
// --- desktop (the wire is cfg(mobile); the parse and the dirs math
// --- must not drift) ----------------------------------------------------

#[cfg(test)]
mod room_file_tests {
    use super::*;

    #[test]
    fn parse_reads_the_room_block_and_drops_blank_values() {
        let rf = parse_room_toml(
            "[room]\nrelay = \"ws://10.0.0.9:4312\"\nroom = \"drover\"\n\
             token = \"tok\"\nid = \"drover-phone\"\n\n[ui]\nnotify = \"off\"\n",
        )
        .expect("a healthy [room] block parses");
        assert_eq!(rf.relay.as_deref(), Some("ws://10.0.0.9:4312"));
        assert_eq!(rf.room.as_deref(), Some("drover"));
        assert_eq!(rf.token.as_deref(), Some("tok"));
        assert_eq!(rf.id.as_deref(), Some("drover-phone"));
        assert_eq!(rf.name, None, "absent key stays absent");
        // Blank values are no values: `token = ""` must not read as one.
        let blank = parse_room_toml("[room]\ntoken = \"\"\nname = \"   \"\n")
            .expect("blank fields still parse — as absences");
        assert_eq!(blank.token, None);
        assert_eq!(blank.name, None);
    }

    #[test]
    fn parse_honestly_refuses_a_broken_or_roomless_file() {
        assert_eq!(parse_room_toml("{ not toml"), None, "broken toml");
        assert_eq!(
            parse_room_toml("[ui]\nnotify = \"off\"\n"),
            None,
            "no [room] block — nothing to speak"
        );
        assert_eq!(parse_room_toml(""), None, "an empty file is no file");
    }

    #[test]
    fn the_desktop_room_file_sits_beside_the_consoles_config() {
        // `config_dir()` already ends in `drover` — the console's home.
        let drover_dir = std::path::Path::new("/home/op/.config/drover");
        assert_eq!(
            room_file_in(drover_dir),
            std::path::Path::new("/home/op/.config/drover/room.toml"),
            "one home, one file per surface: the room file beside config.toml"
        );
    }

    #[test]
    fn the_room_file_fills_unset_fields_and_never_overrides_a_launch_word() {
        let mut cli = Cli {
            relay: Some("ws://from-flag:4312".into()),
            room: None,
            token: None,
            id: None,
            name: None,
            db: None,
            no_local_agent: false,
            local_runner: None,
        };
        apply_room_file(
            &mut cli,
            RoomFile {
                relay: Some("ws://from-file:4312".into()),
                room: Some("drover".into()),
                token: Some("tok".into()),
                id: None,
                name: None,
            },
        );
        assert_eq!(
            cli.relay.as_deref(),
            Some("ws://from-flag:4312"),
            "flag > file: an explicit launch word is never overridden"
        );
        assert_eq!(cli.room.as_deref(), Some("drover"));
        assert_eq!(cli.token.as_deref(), Some("tok"));
        assert_eq!(
            cli.id, None,
            "absent in both — stays absent for the default"
        );
    }

    #[test]
    fn a_roomless_launch_stays_wholly_unset_for_the_default_relay() {
        let mut cli = Cli {
            relay: None,
            room: None,
            token: None,
            id: None,
            name: None,
            db: None,
            no_local_agent: false,
            local_runner: None,
        };
        apply_room_file(&mut cli, RoomFile::default());
        assert_eq!(cli.relay, None);
        assert_eq!(cli.room, None);
        assert_eq!(cli.token, None);
    }

    #[test]
    fn app_dirs_derive_the_files_dir_from_an_app_cache_tmpdir() {
        let tmp = std::path::Path::new("/data/user/0/dev.drover.app/cache");
        let (room, files) = app_dirs(tmp).expect("a real app cache dir derives its dirs");
        assert_eq!(
            room,
            std::path::Path::new("/data/user/0/dev.drover.app/files/drover.toml")
        );
        assert_eq!(
            files,
            std::path::Path::new("/data/user/0/dev.drover.app/files")
        );
        // A bare /tmp (desktop, or a phone whose runtime did not set
        // TMPDIR) is NOT an app dir — the wire falls back honestly.
        assert_eq!(app_dirs(std::path::Path::new("/tmp")), None);
        assert_eq!(app_dirs(std::path::Path::new("/")), None);
    }

    #[test]
    fn the_mobile_db_default_lives_in_the_app_files_tree() {
        let db = mobile_db_default(std::path::Path::new("/data/user/0/dev.drover.app/files"));
        assert_eq!(
            db,
            std::path::Path::new("/data/user/0/dev.drover.app/files/drover/workflows.db"),
            "files dir, drover subdir — cache would let the system wipe workflow state"
        );
    }

    #[test]
    fn the_receipt_path_is_a_fixed_name_in_the_given_cache_dir() {
        assert_eq!(
            receipt_path(std::path::Path::new("/data/user/0/dev.drover.app/cache")),
            std::path::Path::new("/data/user/0/dev.drover.app/cache/drover-app.log"),
            "the contract a wave reads over `run-as cat`"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_room_file_is_tightened_to_owner_only_after_a_read() {
        let dir = std::env::temp_dir().join("drover-privacy-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("drover.toml");
        std::fs::write(&file, "[room]\nroom = \"x\"\n").unwrap();
        // The push's worst case: world-everything.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();

        tighten_room_file_privacy(&file, &dir).expect("the tightening is plain chmod");
        let file_mode = std::fs::metadata(&file).unwrap().permissions().mode();
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(file_mode & 0o777, 0o600, "the token file: owner only");
        assert_eq!(dir_mode & 0o777, 0o700, "the files dir: owner only");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod boot_tests {
    use super::*;

    // --- the board's y/x (0.4): the store decisions, through the real
    // --- command doors ------------------------------------------------------

    /// A UNIQUE scratch dir per call: boot tests run in parallel threads
    /// and must never share — much less REMOVE each other's — store
    /// directories. The fixed `drover-app-test-{tag}` names turned the
    /// `remove_dir_all` at every test start into a race (the wave-828-era
    /// gate flake: `Err: insert workflow` on three wf_* tests at once,
    /// load-dependent, never isolated). A process-id + call-counter suffix
    /// makes the path unique for the life of the test process; the dirs
    /// are left behind for the OS temp cleaner.
    fn unique_test_dir(prefix: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fleet_with_store(tag: &str) -> (Fleet, Arc<Store>) {
        let dir = unique_test_dir(&format!("drover-app-test-{tag}"));
        let store = Arc::new(Store::load(dir.join("wf.db")));
        let (wake, _wake_rx) = tokio::sync::mpsc::channel(4);
        let (req, _req_rx) = tokio::sync::mpsc::channel(4);
        let fleet = Fleet {
            board: board::shared(),
            store: store.clone(),
            panes: PaneCache::default(),
            req,
            wake,
            catalog: Arc::new(CatalogCache::new()),
        };
        (fleet, store)
    }

    /// The isolation contract the wave-828 flake paid for: two calls —
    /// two DIFFERENT existing dirs, never a shared (removable) path.
    #[test]
    fn unique_test_dir_is_unique_and_exists() {
        let a = unique_test_dir("drover-app-test-pin");
        let b = unique_test_dir("drover-app-test-pin");
        assert_ne!(a, b, "two calls must never share a scratch dir");
        assert!(a.is_dir() && b.is_dir(), "the helper creates the dirs");
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    fn gated_row(id: &str, name: &str) -> drover_core::workflow::Workflow {
        use drover_core::workflow::{Join, Workflow};
        Workflow {
            id: id.into(),
            name: name.into(),
            sources: vec![],
            join: Join::All,
            dst_agent: "local".into(),
            prompt: "say the marker".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: drover_core::now_ms(),
            state_changed_at: drover_core::now_ms(),
            wake_at: None,
            fired_task_status: None,
        }
    }

    #[tokio::test]
    async fn wf_approve_releases_a_gate_and_refuses_an_ungated_row() {
        let (fleet, store) = fleet_with_store("approve");
        store.insert(&gated_row("w-a", "approve-me")).unwrap();
        store.set_needs_human("w-a", "gate").unwrap();

        let yes = wf_approve_impl(&fleet, "w-a").expect("the store write must not fail");
        assert!(yes, "a gated row approves");
        let state = store.get("w-a").unwrap().unwrap().state_of().unwrap();
        assert!(
            matches!(state, drover_core::workflow::WfState::Approved),
            "the gate is released in the store: {state:?}"
        );

        let no = wf_approve_impl(&fleet, "w-a").expect("the store write must not fail");
        assert!(!no, "approving twice is an honest false, not an error");
    }

    #[tokio::test]
    async fn wf_cancel_ends_a_live_row_and_is_honest_about_ended_ones() {
        let (fleet, store) = fleet_with_store("cancel");
        store.insert(&gated_row("w-x", "cancel-me")).unwrap();

        let yes = wf_cancel_impl(&fleet, "w-x").expect("the store write must not fail");
        assert!(yes, "a live row cancels");
        let state = store.get("w-x").unwrap().unwrap().state_of().unwrap();
        assert!(
            matches!(
                state,
                drover_core::workflow::WfState::Ended {
                    ending: drover_core::workflow::Ending::Cancelled
                }
            ),
            "the row is ended:cancelled: {state:?}"
        );

        let no = wf_cancel_impl(&fleet, "w-x").expect("the store write must not fail");
        assert!(!no, "cancelling a dead row is an honest false");
    }

    /// The fleet rescan's ADDRESS (wave 913, the 909 tail): the request
    /// rides the host's ID — the keyspace the engine's scan lands under
    /// and every reader reads. The pre-913 name-carried request wrote a
    /// corner nobody read, and two same-named hosts (twins) overwrote each
    /// other in it. Send-only peers are skipped BEFORE the wire (the
    /// console's guard class). Neutralize the send back to `a.name` and
    /// this pin reads `["local", "local"]` — the shared name, the defect.
    #[tokio::test]
    async fn fleet_rescan_rides_the_hosts_ids_not_the_shared_name() {
        use drover_core::engine::UiRequest;

        let dir = unique_test_dir("drover-app-test-rescan");
        let store = Arc::new(Store::load(dir.join("wf.db")));
        let (wake, _wake_rx) = tokio::sync::mpsc::channel(4);
        let (req, mut req_rx) = tokio::sync::mpsc::channel(8);
        let fleet = Fleet {
            board: board::shared(),
            store: store.clone(),
            panes: PaneCache::default(),
            req,
            wake,
            catalog: Arc::new(CatalogCache::new()),
        };
        // Twins: two command-capable hosts sharing the NAME, distinct ids
        // — plus a send-only peer the filter must skip.
        let mut orchestrator = agent_cmd("d1", "drover");
        orchestrator.accepts_commands = false;
        {
            let mut b = fleet.board.write().await;
            b.agents = vec![
                agent_cmd("t-a", "local"),
                agent_cmd("t-b", "local"),
                orchestrator,
            ];
        }
        // The fake engine answers every request and records its address.
        let scanned: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let seen = scanned.clone();
        let answer = tokio::spawn(async move {
            while let Some(msg) = req_rx.recv().await {
                if let UiRequest::Rescan { agent, reply } = msg {
                    let _ = reply.send(Ok("scanned · 3 clis · 5 dialogs · 1 live".into()));
                    seen.lock().unwrap().push(agent);
                }
            }
        });
        let summary = fleet_rescan_impl(&fleet)
            .await
            .expect("the rescan rides the ids");
        assert_eq!(
            *scanned.lock().unwrap(),
            vec!["t-a".to_string(), "t-b".to_string()],
            "the wire rides the hosts' ids — never the shared name"
        );
        assert!(
            summary.contains("re-scanned 2 of 2 command-capable host(s)"),
            "the summary counts the twins as two hosts: {summary}"
        );
        drop(fleet);
        answer.abort();
    }

    /// The refresh verb (0.9) really scans: the stamp moves off the old
    /// word and the door answers the scan it rode — not the memory's
    /// stale catalog. Neutralize the refresh_catalog await (or answer
    /// from the pre-scan cell) and the old stamp survives — the defect.
    #[tokio::test]
    async fn provider_catalog_refresh_scans_now_and_answers_the_fresh_word() {
        let (fleet, _store) = fleet_with_store("cat-refresh");
        {
            let mut cell = fleet.catalog.cell.lock().unwrap();
            *cell = Some(Catalog {
                updated_at: 1,
                providers: vec![],
                host_ids: vec![],
            });
        }
        let fresh = provider_catalog_refresh_impl(&fleet)
            .await
            .expect("the verb scans");
        assert!(
            fresh.updated_at > 1,
            "the scan ran NOW — the stamp moved off the old word"
        );
        let cell = fleet.catalog.cell.lock().unwrap();
        let stored = cell.as_ref().expect("the scan landed in memory");
        assert_eq!(
            stored.updated_at, fresh.updated_at,
            "the door answers the scan it rode, not the pre-scan memory"
        );
        assert!(
            stored.providers.is_empty(),
            "an empty roster scans to zero rows — an honest empty"
        );
    }

    // --- the t door's reply (0.4): task truth + the verify journal ---------

    fn agent_cmd(id: &str, name: &str) -> drover_core::remote_agents_shared::AgentInfo {
        use drover_core::remote_agents_shared::{AgentInfo, AgentMode};
        AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "kkk".into(),
            tags: vec![],
            platform: Default::default(),
            autonomous: false,
            accepts_commands: true,
            connected_at: 1,
            version: String::new(),
            session_id: None,
            update_available: None,
            connections: None,
        }
    }

    #[tokio::test]
    async fn wf_transcript_reply_carries_the_task_and_the_verify_journal() {
        use drover_core::remote_agents_shared::{Command, CommandResult};
        use drover_core::UiRequest;

        let dir = unique_test_dir("drover-app-test-transcript");
        let store = Arc::new(Store::load(dir.join("wf.db")));
        let (wake, _wake_rx) = tokio::sync::mpsc::channel(4);
        let (req, mut req_rx) = tokio::sync::mpsc::channel(4);
        let fleet = Fleet {
            board: board::shared(),
            store: store.clone(),
            panes: PaneCache::default(),
            req,
            wake,
            catalog: Arc::new(CatalogCache::new()),
        };

        let mut wf = gated_row("w-tr", "transcript-me");
        wf.require_gate = false;
        wf.state = "fired".into();
        wf.iterations = 1;
        wf.fired_task = Some("task-669".into());
        store.insert(&wf).unwrap();
        store
            .record(
                "verify",
                "w-tr",
                "$ echo MARKER-669-VERIFY\nexit 0\nMARKER-669-VERIFY",
            )
            .unwrap();
        store
            .record("message", "w-tr", "unrelated noise stays out")
            .unwrap();
        {
            let mut b = fleet.board.write().await;
            b.agents.push(agent_cmd("local-id", "local"));
        }

        let responder = tokio::spawn(async move {
            if let Some(UiRequest::Cmd { agent, cmd, reply }) = req_rx.recv().await {
                assert_eq!(agent, "local", "the read rides to the destination");
                assert!(
                    matches!(cmd, Command::TaskGet { .. }),
                    "the console's wired read"
                );
                let _ = reply.send(Ok(CommandResult::Task {
                    task: serde_json::from_value(serde_json::json!({
                        "id": "task-669",
                        "prompt": "say the marker",
                        "status": "done",
                        "result": "MARKER-669-DONE\n",
                        "exit_code": 0,
                        "created_at": 1
                    }))
                    .unwrap(),
                }));
            }
        });

        let reply = wf_transcript_impl(&fleet, "w-tr")
            .await
            .expect("the live door");
        responder.await.expect("the responder must not panic");
        assert_eq!(reply.task.id, "task-669");
        assert!(
            reply.verify.len() >= 3,
            "the journal rides beside the task, not after a second ask: {:?}",
            reply.verify
        );
        assert_eq!(
            reply.verify[1], "── verify journal ──",
            "the console's header word"
        );
        assert!(
            reply.verify.iter().any(|l| l.contains("MARKER-669-VERIFY")),
            "the WHY rides verbatim"
        );
        assert!(
            !reply.verify.iter().any(|l| l.contains("unrelated")),
            "only verify events ride"
        );
    }

    #[test]
    fn the_first_state_call_logs_once_and_the_second_is_quiet() {
        assert!(
            first_state_call_log(false).is_some(),
            "the first call must speak"
        );
        assert!(
            first_state_call_log(true).is_none(),
            "warm calls stay quiet"
        );
    }

    // --- the queue strip's truth door: the store's tracked row is the
    // --- poll's truth the strip's memory asks (live → its dispatching
    // --- row, an end word → the journey closed) ------------------------------

    #[test]
    fn dialog_task_state_speaks_the_tracked_row_both_ways() {
        let (_fleet, store) = fleet_with_store("dialog-task-state");
        store
            .track_resume_task("local", "Echo w1054", "task-1054")
            .expect("track");
        let live = dialog_task_state_impl(&store, "task-1054").expect("the store read");
        assert_eq!(
            live.as_deref(),
            Some("live"),
            "a tracked row's journey is open"
        );
        let id = store.live_resume_tasks().unwrap()[0].id;
        store.end_resume_task(id, "done").unwrap();
        let ended = dialog_task_state_impl(&store, "task-1054").expect("the store read");
        assert_eq!(
            ended.as_deref(),
            Some("done"),
            "the end word is the store's own"
        );
        assert_eq!(
            dialog_task_state_impl(&store, "task-nope").expect("the store read"),
            None,
            "an untracked id is no verdict"
        );
    }

    #[test]
    fn the_silent_webview_hint_names_both_the_symptom_and_the_self_check() {
        let m = missing_front_message();
        assert!(m.contains("state()"), "the missed call must be named: {m}");
        assert!(
            m.contains("front is alive"),
            "the self-check answer must be named: {m}"
        );
        assert!(
            m.contains("RUST_LOG"),
            "the way to see it must be named: {m}"
        );
    }

    #[test]
    fn the_boot_flag_starts_cold() {
        // Pins the contract the watchdog relies on: a fresh process has
        // not heard from the front (a flipped initializer would silence
        // the 659-trap diagnosis forever).
        assert!(!FRONT_ALIVE.load(Ordering::Relaxed));
    }

    // --- the desktop NEEDS YOU toast (0.5 slice 1) -------------------------

    #[test]
    fn the_notification_body_speaks_the_console_s_words_and_rides_the_why() {
        assert_eq!(
            notification_body("w671", None),
            "drover: w671 needs you",
            "no note — the console's words alone"
        );
        assert_eq!(
            notification_body("w671", Some("no sources — vacuously met")),
            "drover: w671 needs you\nno sources — vacuously met",
            "the WHY rides: the human reads it before switching"
        );
        assert_eq!(
            notification_body("w671", Some("first line\nsecond line")),
            "drover: w671 needs you\nfirst line",
            "one line only — a toast is not a transcript"
        );
        assert_eq!(
            notification_body("w671", Some("   ")),
            "drover: w671 needs you",
            "a blank note is no note"
        );
        let long = "x".repeat(200);
        let body = notification_body("w671", Some(&long));
        assert_eq!(
            body.chars().count(),
            22 + 120 + 1,
            "the cut marks the long tail"
        );
        assert!(body.ends_with('x'));
    }
}

// --- the provider catalog (0.6 slice 20): the fleet's model truth in
// --- memory, their providers page reads it without the wire -------------

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use drover_core::remote_agents_shared::{Command, CommandResult};
    use std::collections::HashMap;

    /// A wire Fake that routes by the command's own words: the detect
    /// probe, `opencode models`, and file reads — the console's Fake
    /// style (models.rs), so scan_host is driven exactly as the wire
    /// drives it.
    struct CatalogFake {
        detect_out: String,
        models_out: String,
        files: HashMap<String, String>,
    }

    impl Default for CatalogFake {
        fn default() -> Self {
            Self {
                detect_out: "home=/home/op\nhas=opencode\n".into(),
                models_out: String::new(),
                files: HashMap::new(),
            }
        }
    }

    impl drover_core::models::Cmd for CatalogFake {
        fn run(&self, _agent: &str, cmd: Command) -> anyhow::Result<CommandResult> {
            match cmd {
                Command::Exec { command, .. } => {
                    let out = if command.contains("opencode models") {
                        self.models_out.clone()
                    } else {
                        self.detect_out.clone()
                    };
                    Ok(CommandResult::Exec {
                        stdout: out,
                        stderr: String::new(),
                        exit_code: 0,
                        duration_ms: None,
                        timed_out: None,
                    })
                }
                Command::ReadFile { path } => self.files.get(&path).map_or_else(
                    || anyhow::bail!("read {path}: not found"),
                    |c| {
                        Ok(CommandResult::File {
                            content: c.clone(),
                            size: c.len() as u64,
                        })
                    },
                ),
                _ => anyhow::bail!("unexpected command"),
            }
        }
    }

    fn auth_json() -> String {
        r#"{"openrouter":{"key":"sk-or-v1-aaaaaabbbbbb"},"google":{}}"#.into()
    }

    const AUTH_PATH: &str = "/home/op/.local/share/opencode/auth.json";
    const CFG_PATH: &str = "/home/op/.config/opencode/opencode.json";

    #[test]
    fn scan_host_builds_rows_from_auth_slots_models_and_the_default() {
        let f = CatalogFake {
            models_out: "openrouter/anthropic/claude-4.5\nopenrouter/google/gemini-3\ngithub-copilot/gpt-5.2\n"
                .into(),
            files: HashMap::from([
                (AUTH_PATH.to_string(), auth_json()),
                (CFG_PATH.to_string(), r#"{"model":"openrouter/google/gemini-3"}"#.into()),
            ]),
            ..Default::default()
        };
        let rows = scan_host(&f, "host-1", "kkk").expect("a healthy host scans");
        // sorted by provider: the page's order must not depend on auth.json
        let providers: Vec<&str> = rows.iter().map(|r| r.provider.as_str()).collect();
        assert_eq!(providers, vec!["github-copilot", "google", "openrouter"]);
        let or = rows.iter().find(|r| r.provider == "openrouter").unwrap();
        assert_eq!(or.name, "openrouter@host-1", "the row id round-trips");
        assert_eq!(or.host, "kkk", "the roster's display name rides");
        assert!(or.command_available, "opencode detected — the row exists");
        assert!(or.authenticated, "the slot holds a key");
        assert_eq!(
            or.models,
            vec![
                "openrouter/anthropic/claude-4.5",
                "openrouter/google/gemini-3"
            ]
        );
        assert_eq!(
            or.default_model.as_deref(),
            Some("openrouter/google/gemini-3"),
            "the host's configured model rides its own provider"
        );
        // google: an auth slot WITHOUT a key — a row that Needs setup,
        // never an authenticated claim
        let g = rows.iter().find(|r| r.provider == "google").unwrap();
        assert!(!g.authenticated);
        assert!(g.models.is_empty());
        assert_eq!(g.default_model, None);
        // github-copilot: seen only in `opencode models` — the catalog
        // still speaks it (their Needs-setup word), without a key claim
        let gh = rows
            .iter()
            .find(|r| r.provider == "github-copilot")
            .unwrap();
        assert!(!gh.authenticated);
        assert_eq!(gh.models, vec!["github-copilot/gpt-5.2"]);
    }

    #[test]
    fn scan_host_on_a_host_without_opencode_is_an_honest_absence() {
        let f = CatalogFake {
            detect_out: "home=/home/op\nhas=claude\n".into(),
            ..Default::default()
        };
        assert!(
            scan_host(&f, "host-2", "web").unwrap().is_empty(),
            "no opencode — no catalog rows, not an error"
        );
    }

    #[test]
    fn scan_host_fails_the_whole_host_rather_than_guess_about_keys() {
        // auth.json unreadable → no rows AT ALL: a half-read row would
        // say authenticated:false about keys it never saw.
        let f = CatalogFake {
            models_out: "openrouter/x/y\n".into(),
            files: HashMap::from([(AUTH_PATH.to_string(), "{ not json".into())]),
            ..Default::default()
        };
        assert!(
            scan_host(&f, "host-3", "kkk").is_err(),
            "the host fails whole"
        );
    }

    #[test]
    fn catalog_hosts_takes_command_capable_peers_sorted_by_name() {
        use drover_core::remote_agents_shared::{AgentInfo, AgentMode};
        let mk = |id: &str, name: &str, accepts: bool| AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: vec![],
            platform: Default::default(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 1,
            version: String::new(),
            session_id: None,
            update_available: None,
            connections: None,
        };
        let roster = vec![
            mk("id-z", "zulu", true),
            mk("id-s", "send-only", false),
            mk("id-a", "alpha", true),
        ];
        let hosts = catalog_hosts(&roster);
        assert_eq!(
            hosts,
            vec![
                ("id-a".into(), "alpha".into()),
                ("id-z".into(), "zulu".into())
            ],
            "send-only never rides the wire; order is by name, not join order"
        );
    }

    #[test]
    fn catalog_staleness_is_honest_about_cold_fresh_and_a_changed_roster() {
        let now = 1_000_000;
        assert!(catalog_stale(None, now, &[]), "never scanned = stale");
        let fresh = Catalog {
            updated_at: now - 1000,
            providers: vec![],
            host_ids: vec!["a".into()],
        };
        assert!(
            !catalog_stale(Some(&fresh), now, &["a".into()]),
            "a fresh scan of THIS roster is trusted"
        );
        assert!(
            catalog_stale(Some(&fresh), now, &[]),
            "the roster emptied — the scan's words went stale"
        );
        assert!(
            catalog_stale(Some(&fresh), now, &["a".into(), "b".into()]),
            "a joined host's catalog is due NOW, not after the TTL"
        );
        let old = Catalog {
            updated_at: now - CATALOG_TTL_MS - 1,
            providers: vec![],
            host_ids: vec!["a".into()],
        };
        assert!(
            catalog_stale(Some(&old), now, &["a".into()]),
            "past the TTL a scan re-runs"
        );
    }

    #[test]
    fn roster_signature_is_sorted_command_capable_ids() {
        use drover_core::remote_agents_shared::{AgentInfo, AgentMode};
        let mk = |id: &str, accepts: bool| AgentInfo {
            id: id.into(),
            name: id.into(),
            mode: AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: vec![],
            platform: Default::default(),
            autonomous: false,
            accepts_commands: accepts,
            connected_at: 1,
            version: String::new(),
            session_id: None,
            update_available: None,
            connections: None,
        };
        let roster = vec![mk("z", true), mk("s", false), mk("a", true)];
        assert_eq!(
            roster_signature(&roster),
            vec!["a".to_string(), "z".to_string()],
            "send-only never counts; the order is stable, not join order"
        );
    }
}
