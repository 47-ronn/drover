//! drover-web — the browser front (BACKLOG #0: a compozy-style shell over
//! drover-core; same dark ramp, same vocabulary, driven by OUR engine).
//!
//! Stage 0.2 (first slice) = the state pipeline: `drover web` runs the
//! SAME engine + companion as the console (one drover-core, two fronts),
//! `GET /api/state` serves the snapshot (store = workflow truth, board =
//! live fleet truth, `connected` says which to trust), `GET /ws` pushes it
//! on change. The tree, the panes and the terminal are later slices.
//!
//! The ONE rule the front must never break stays from 0.1: **without a
//! `[web]` token it listens on loopback only** — there is no auth yet
//! (stage 0.5), and a LAN-reachable unauthenticated console is an
//! incident, not a feature.

pub mod api;
pub mod panes;

use axum::{
    extract::{State, WebSocketUpgrade},
    http::{header, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use drover_core::{board::SharedBoard, config::Config, store::Store};
use rust_embed::RustEmbed;
use std::sync::Arc;

/// The compiled front (`web/dist` — `npm run build` in `web/`). Release
/// builds embed the bytes into the binary; dev builds read the folder live
/// so the vite loop stays fast. `.keep` is the fresh-clone placeholder that
/// makes this folder exist before the first frontend build.
#[derive(RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../web/dist"]
#[exclude = "*.keep"]
struct Dist;

/// What the routes share: the read-models and the access token. Nobody
/// here writes the board — the engine owns it (the console contract,
/// mirrored).
#[derive(Clone)]
pub struct AppState {
    pub board: SharedBoard,
    pub store: Arc<Store>,
    /// The engine's UiRequest channel — the ONLY wire path (the console
    /// contract). The pane poller and the board actions (0.4) send here;
    /// no private sockets, ever.
    pub req: tokio::sync::mpsc::Sender<drover_core::UiRequest>,
    /// The `[web]` token; `None` = no auth YET (the bind guard keeps the
    /// server on loopback). Some(non-empty) → /api/* and /ws must present
    /// it; statics and /health stay open (no secrets ride in the bundle).
    pub token: Option<String>,
    /// The pane dots the poller maintains (stage 0.2, slice 2) — read by
    /// every snapshot, written only by the poller.
    pub panes: panes::PaneCache,
    /// The shared stop flag: the WS handler exits when it flips — an open
    /// browser tab must not hold a graceful shutdown hostage (wave 656).
    pub stop: drover_core::signals::StopFlag,
}

/// The token check — pure, tested, constant-time (`subtle`): a wrong
/// token must not leak its correct prefix through timing. No required
/// token → open (the bind guard owns that case: loopback only). A
/// required-but-absent or wrong token → false, and the route answers 401
/// honestly instead of pretending the room is empty.
#[must_use]
pub fn token_ok(required: Option<&str>, provided: Option<&str>) -> bool {
    let Some(required) = required.filter(|t| !t.trim().is_empty()) else {
        return true;
    };
    let Some(provided) = provided else {
        return false;
    };
    use subtle::ConstantTimeEq;
    let a = required.trim().as_bytes();
    let b = provided.trim().as_bytes();
    a.len() == b.len() && a.ct_eq(b).into()
}

/// Where a client may carry the token: `Authorization: Bearer <t>` or
/// `?token=<t>` (the WebSocket handshake cannot set headers from the
/// browser).
fn presented(req: &axum::extract::Request) -> Option<String> {
    req.headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string())
        .or_else(|| {
            req.uri().query().and_then(|q| {
                q.split('&').find_map(|kv| {
                    let (k, v) = kv.split_once('=')?;
                    (k == "token").then(|| v.trim().to_string())
                })
            })
        })
}

/// The auth gate: `/api/*` and `/ws` when a token is required. Everything
/// else (the static shell, /health) is open — the bundle carries no
/// secrets, and health is for liveness probes.
async fn auth_gate(
    State(st): State<AppState>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let guarded = path == "/ws" || path.starts_with("/api/");
    if !guarded {
        return next.run(req).await;
    }
    if token_ok(st.token.as_deref(), presented(&req).as_deref()) {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            "this console is token-protected — pass --token / [web] token as \
             `Authorization: Bearer <t>` or `?token=<t>`",
        )
            .into_response()
    }
}

/// GET /health — liveness for scripts and reverse proxies. Reports the
/// stage honestly: 0.2 serves state; the terminal is still ahead.
async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "service": "drover-web",
        "version": env!("CARGO_PKG_VERSION"),
        "stage": "0.2",
        "api": true,
    }))
}

/// The content type for one served dist path. `mime_guess` does not know
/// `.webmanifest` (it would go out as `application/octet-stream` and the
/// browser refuses the manifest outright), so the PWA types are pinned
/// here; everything else keeps the guess. Pure, tested.
pub fn content_type_for(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "webmanifest" => "application/manifest+json",
        _ => mime_guess::from_path(path)
            .first_raw()
            .unwrap_or("application/octet-stream"),
    }
}

/// Serve one embedded dist file; honest 404 past the built assets (never a
/// silent empty page — the operator must be able to TELL missing assets).
fn dist_file(path: &str) -> Response {
    match Dist::get(path) {
        Some(file) => {
            let mime = content_type_for(path);
            (StatusCode::OK, [(header::CONTENT_TYPE, mime)], file.data).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            "not found (dist not built, or no such asset)",
        )
            .into_response(),
    }
}

/// Shown when `web/dist` has no index.html — the frontend was not built.
/// Honest by construction: the shell never pretends to be the product; it
/// says what to run instead.
fn fallback_index() -> Html<&'static str> {
    Html(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>drover — web front not built</title>
</head>
<body style="background:#131313;color:#ececec;font-family:ui-monospace,Menlo,Consolas,monospace;padding:2rem;max-width:60ch">
<h1>drover — web front</h1>
<p>The frontend assets are not built. From the repo root:</p>
<pre>cd web &amp;&amp; npm ci &amp;&amp; npm run build</pre>
<p>(build the frontend, then rebuild the binary)</p>
</body>
</html>"#,
    )
}

async fn index() -> Response {
    match Dist::get("index.html") {
        Some(file) => Html(String::from_utf8_lossy(&file.data).into_owned()).into_response(),
        None => fallback_index().into_response(),
    }
}

/// Assets under the vite-produced paths (`/assets/*`, favicon…).
async fn asset(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    dist_file(&path)
}

/// The listen guard — pure, tested. Without a token the front must stay on
/// loopback (`localhost`, `127.0.0.0/8`, `[::1]`); anything wider needs an
/// explicit token, because there is no auth yet (stage 0.5). An empty token
/// counts as NO token (see `WebConfig::from_toml`).
pub fn require_bind(listen: &str, token: Option<&str>) -> Result<String, String> {
    let tokened = token.is_some_and(|t| !t.trim().is_empty());
    if tokened {
        return Ok(listen.to_string());
    }
    let host = listen
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or(listen)
        .trim();
    let loopback =
        host == "localhost" || host.starts_with("127.") || host == "[::1]" || host == "::1";
    if loopback {
        Ok(listen.to_string())
    } else {
        Err(format!(
            "refusing to listen on {listen}: no [web] token set and there is no auth yet — \
             the console would be reachable unauthenticated. Set --token / [web] token, \
             or use a loopback address (127.0.0.1:7788)."
        ))
    }
}

/// Did the snapshot change? The WS pushes ONLY on change — a quiet fleet
/// must not tickle every client every second (and a 1 Hz re-serialize of
/// an unchanged board is noise, not feedback).
pub fn changed(prev: Option<&str>, next: &str) -> bool {
    prev != Some(next)
}

/// GET /ws — the live state stream: one frame immediately, then a frame
/// whenever the serialized snapshot changes (checked ~1 Hz, the console's
/// own poll cadence). Text frames, one JSON `ApiState` each.
async fn ws(ws: WebSocketUpgrade, State(st): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| async move {
        let mut tx = socket;
        let mut prev: Option<String> = None;
        // A quiet fleet is honest: no change, no frame. The client's own
        // fetch already primed it; this loop keeps it true. When drover is
        // asked to stop, the stream ENDS — an open tab must not hold the
        // graceful shutdown hostage (wave 656).
        loop {
            if st.stop.requested() {
                let _ = tx.send(axum::extract::ws::Message::Close(None)).await;
                break;
            }
            let snap = api::snapshot(&st.board, &st.store, &st.panes).await;
            let json = serde_json::to_string(&snap).unwrap_or_default();
            if changed(prev.as_deref(), &json) {
                if tx
                    .send(axum::extract::ws::Message::Text(json.clone().into()))
                    .await
                    .is_err()
                {
                    break;
                }
                prev = Some(json);
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    })
}

/// The router (public for tests). The auth gate rides on every route;
/// inside the gate only `/api/*` and `/ws` ask for the token.
pub fn router(st: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/", get(index))
        .route("/{*path}", get(asset))
        .route("/api/state", get(api::state))
        .route("/ws", get(ws))
        .layer(from_fn_with_state(st.clone(), auth_gate))
        .with_state(st)
}

/// Boot the front the way the console boots: companion + engine on the
/// SAME store and board, then serve. Ctrl-C tears the companion down.
/// The relay may be down — the engine keeps retrying in the background,
/// and the served state says `connected:false` until it lands.
pub async fn run(
    cfg: Config,
    store: Arc<Store>,
    listen: &str,
    token: Option<&str>,
    no_local_agent: bool,
    local_runner: Option<&str>,
) -> anyhow::Result<()> {
    // The guard speaks BEFORE anything boots: no half-open console.
    let listen = require_bind(listen, token).map_err(|e| anyhow::anyhow!(e))?;
    let companion = drover_core::localagent::spawn(&cfg, local_runner, no_local_agent)?;
    let board = drover_core::board::shared();
    // The console's channels: wake (console actions) and req (UiRequest
    // wire calls). The web front sends over req too (the pane poller
    // today; the board actions in 0.4) — always through the engine's
    // channel, never its own sockets.
    let (_wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<drover_core::UiRequest>(64);
    let st = AppState {
        board: board.clone(),
        store: store.clone(),
        req: req_tx.clone(),
        token: token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty()),
        panes: panes::PaneCache::default(),
        stop: drover_core::signals::install_stop_flag(),
    };
    let engine = tokio::spawn(drover_core::engine::run(
        cfg.clone(),
        store.clone(),
        board.clone(),
        wake_rx,
        req_rx,
    ));
    // The fleet tree's dots: one poller, the console's bounds and cadence,
    // dead when the server dies (the stop flag is the only exit). The
    // poller lives in core — the same loop the Tauri app runs.
    let poller = tokio::spawn(panes::poll(
        st.board.clone(),
        st.req.clone(),
        st.panes.clone(),
        st.stop.clone(),
    ));
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!(%listen, "drover-web listening (stage 0.2 — state pipeline)");
    // Ctrl-C OR SIGTERM — the same clean stop (wave 656: a bare SIGTERM
    // used to murder the process and orphan its companion).
    let shutdown = drover_core::signals::wait();
    let served = axum::serve(listener, router(st))
        .with_graceful_shutdown(shutdown)
        .await;
    engine.abort();
    poller.abort();
    drop(req_tx);
    drop(companion);
    served.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn req(uri: &str) -> Request<Body> {
        Request::builder().uri(uri).body(Body::empty()).unwrap()
    }

    fn app() -> Router {
        app_with(None)
    }

    fn app_with(token: Option<&str>) -> Router {
        let dir = std::env::temp_dir().join(format!("drover-webtest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::load(dir.join("state.db")));
        router(AppState {
            board: drover_core::board::shared(),
            store,
            req: tokio::sync::mpsc::channel(64).0,
            token: token.map(|t| t.to_string()),
            panes: panes::PaneCache::default(),
            stop: drover_core::signals::install_stop_flag(),
        })
    }

    // --- the bind guard -------------------------------------------------

    #[test]
    fn loopback_binds_pass_without_a_token() {
        for listen in ["127.0.0.1:7788", "localhost:7788", "[::1]:7788", "::1:7788"] {
            assert_eq!(
                require_bind(listen, None).as_deref(),
                Ok(listen),
                "{listen}"
            );
        }
    }

    #[test]
    fn wide_binds_refuse_without_a_token_honestly() {
        let err = require_bind("0.0.0.0:7788", None).unwrap_err();
        assert!(err.contains("refusing to listen on 0.0.0.0:7788"), "{err}");
        assert!(err.contains("token"), "{err}");
        assert!(require_bind("192.168.1.10:7788", None).is_err());
        // An empty token IS no token — it must not unlock anything.
        assert!(require_bind("0.0.0.0:7788", Some("")).is_err());
        assert!(require_bind("0.0.0.0:7788", Some("  ")).is_err());
    }

    #[test]
    fn a_token_unlocks_wide_binds() {
        assert_eq!(
            require_bind("0.0.0.0:7788", Some("s3cret")).as_deref(),
            Ok("0.0.0.0:7788")
        );
    }

    // --- the token check --------------------------------------------------

    #[test]
    fn no_required_token_is_open_and_empty_means_none() {
        assert!(token_ok(None, None));
        assert!(token_ok(None, Some("anything")));
        assert!(token_ok(Some(""), Some("")), "an empty token IS no token");
        assert!(token_ok(Some("  "), None), "whitespace is no token");
    }

    #[test]
    fn a_required_token_refuses_missing_and_wrong() {
        assert!(!token_ok(Some("s3cret"), None));
        assert!(!token_ok(Some("s3cret"), Some("")));
        assert!(!token_ok(Some("s3cret"), Some("wrong")));
        assert!(!token_ok(Some("s3cret"), Some("s3cre")), "no prefix leak");
        assert!(
            token_ok(Some(" s3cret "), Some("s3cret")),
            "trim both sides"
        );
    }

    // --- the auth gate on the routes ---------------------------------------

    async fn status_with_bearer(uri: &str, bearer: Option<&str>) -> StatusCode {
        let mut req = req(uri);
        if let Some(b) = bearer {
            req.headers_mut().insert(
                header::AUTHORIZATION,
                format!("Bearer {b}").parse().unwrap(),
            );
        }
        app_with(Some("s3cret"))
            .oneshot(req)
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn the_shell_and_health_stay_open_under_a_token() {
        assert_eq!(status_with_bearer("/health", None).await, StatusCode::OK);
        assert_eq!(status_with_bearer("/", None).await, StatusCode::OK);
        assert_eq!(
            status_with_bearer("/favicon.svg", None).await,
            StatusCode::NOT_FOUND,
            "assets are open too (404, not 401)"
        );
    }

    #[tokio::test]
    async fn the_api_refuses_without_a_token_and_answers_with_one() {
        assert_eq!(
            status_with_bearer("/api/state", None).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status_with_bearer("/api/state", Some("nope")).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status_with_bearer("/api/state", Some("s3cret")).await,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn the_ws_handshake_takes_the_token_from_the_query() {
        // Browsers cannot set headers on a WS handshake — ?token= is the door.
        let resp = app_with(Some("s3cret")).oneshot(req("/ws")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let resp = app_with(Some("s3cret"))
            .oneshot(req("/ws?token=s3cret"))
            .await
            .unwrap();
        // Past the gate the handshake proceeds: oneshot carries no upgrade
        // headers, so the WS extractor rejects with 400 — anything but 401
        // proves the token opened the door (the real upgrade is proven
        // live with a real client).
        assert_ne!(resp.status(), StatusCode::UNAUTHORIZED);
        let resp = app_with(Some("s3cret"))
            .oneshot(req("/ws?token=nope"))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // --- the push-on-change contract --------------------------------------

    #[test]
    fn ws_pushes_only_on_change() {
        assert!(changed(None, "{}"), "the first frame always rides");
        assert!(
            !changed(Some("{}"), "{}"),
            "an unchanged snapshot stays quiet"
        );
        assert!(changed(Some("{}"), "{\"a\":1}"), "a change pushes");
    }

    // --- the serve path --------------------------------------------------

    #[test]
    fn webmanifest_is_not_octet_stream() {
        // The PWA contract: a manifest served as octet-stream is refused by
        // the browser, so the type is pinned, not guessed.
        assert_eq!(
            content_type_for("manifest.webmanifest"),
            "application/manifest+json"
        );
        assert_eq!(content_type_for("sw.js"), "text/javascript");
        assert_eq!(content_type_for("icon.svg"), "image/svg+xml");
        assert_eq!(content_type_for("icons/icon-192.png"), "image/png");
        assert_eq!(content_type_for("index.html"), "text/html");
        assert_eq!(
            content_type_for("mystery.bin"),
            "application/octet-stream",
            "the guess still answers for what it does know"
        );
    }

    async fn body(resp: axum::response::Response) -> String {
        String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .expect("body collects")
                .to_bytes()
                .to_vec(),
        )
        .expect("body is utf8")
    }

    #[tokio::test]
    async fn health_reports_the_stage_honestly() {
        let resp = app().oneshot(req("/health")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let text = body(resp).await;
        assert!(text.contains("\"service\":\"drover-web\""), "{text}");
        assert!(text.contains("\"stage\":\"0.2\""), "{text}");
        assert!(text.contains("\"api\":true"), "{text}");
    }

    #[tokio::test]
    async fn api_state_serves_the_store_even_offline() {
        let resp = app().oneshot(req("/api/state")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let text = body(resp).await;
        // Offline board → connected:false, honest; the shape is there.
        assert!(text.contains("\"connected\":false"), "{text}");
        assert!(text.contains("\"workflows\":["), "{text}");
        assert!(text.contains("\"agents\":["), "{text}");
    }

    #[tokio::test]
    async fn index_serves_html_even_when_the_front_is_not_built() {
        let resp = app().oneshot(req("/")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let text = body(resp).await;
        // Either the built shell or the honest fallback — both say drover.
        assert!(text.contains("drover"), "{text}");
    }

    #[tokio::test]
    async fn missing_assets_are_an_honest_404() {
        let resp = app().oneshot(req("/no-such-asset.js")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let text = body(resp).await;
        assert!(text.contains("not found"), "{text}");
    }
}
