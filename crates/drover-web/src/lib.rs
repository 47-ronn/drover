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

use axum::{
    extract::{State, WebSocketUpgrade},
    http::{header, StatusCode},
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

/// What the routes share: the read-models. Nobody here writes the board —
/// the engine owns it (the console contract, mirrored).
#[derive(Clone)]
pub struct AppState {
    pub board: SharedBoard,
    pub store: Arc<Store>,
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

/// Serve one embedded dist file; honest 404 past the built assets (never a
/// silent empty page — the operator must be able to TELL missing assets).
fn dist_file(path: &str) -> Response {
    match Dist::get(path) {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, mime.as_ref())],
                file.data,
            )
                .into_response()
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
        // fetch already primed it; this loop keeps it true.
        loop {
            let snap = api::snapshot(&st.board, &st.store).await;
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

/// The router (public for tests).
pub fn router(st: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/", get(index))
        .route("/{*path}", get(asset))
        .route("/api/state", get(api::state))
        .route("/ws", get(ws))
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
    // wire calls). The web front adds none of its own yet (0.4 brings the
    // board actions); the channels keep the engine's contract whole.
    let (_wake_tx, wake_rx) = tokio::sync::mpsc::channel::<()>(4);
    let (req_tx, req_rx) = tokio::sync::mpsc::channel::<drover_core::UiRequest>(64);
    let engine = tokio::spawn(drover_core::engine::run(
        cfg.clone(),
        store.clone(),
        board.clone(),
        wake_rx,
        req_rx,
    ));
    let st = AppState {
        board,
        store: store.clone(),
    };
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!(%listen, "drover-web listening (stage 0.2 — state pipeline)");
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let served = axum::serve(listener, router(st))
        .with_graceful_shutdown(shutdown)
        .await;
    engine.abort();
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
        let dir = std::env::temp_dir().join(format!("drover-webtest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::load(dir.join("state.db")));
        router(AppState {
            board: drover_core::board::shared(),
            store,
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
