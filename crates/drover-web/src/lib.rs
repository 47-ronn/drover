//! drover-web — the browser front (BACKLOG #0: a compozy-style shell over
//! drover-core; same dark ramp, same vocabulary, driven by OUR engine).
//!
//! Stage 0.1 = the skeleton: serve the built `web/dist` statics + `/health`,
//! nothing else. The engine API, the fleet tree and the terminal arrive in
//! later stages; this wave pins the serve path and the ONE rule the front
//! must never break: **without a `[web]` token it listens on loopback only**
//! — there is no auth yet (stage 0.5), and a LAN-reachable unauthenticated
//! console is an incident, not a feature.

use axum::{
    extract::Path,
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use rust_embed::RustEmbed;

/// The compiled front (`web/dist` — `npm run build` in `web/`). Release
/// builds embed the bytes into the binary; dev builds read the folder live
/// so the vite loop stays fast. `.keep` is the fresh-clone placeholder that
/// makes this folder exist before the first frontend build.
#[derive(RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../web/dist"]
#[exclude = "*.keep"]
struct Dist;

/// GET /health — liveness for scripts and reverse proxies. Reports the
/// stage honestly: 0.1 serves the shell and nothing else (`"api": false`).
async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "service": "drover-web",
        "version": env!("CARGO_PKG_VERSION"),
        "stage": "0.1",
        "api": false,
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
<p>then rebuild the binary. (stage 0.1 skeleton — the engine API arrives with 0.2)</p>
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
async fn asset(Path(path): Path<String>) -> Response {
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

/// The router (public for tests).
pub fn router() -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/", get(index))
        .route("/{*path}", get(asset))
}

/// Resolve the bind address honoring the token guard, bind and serve until
/// the process is stopped.
pub async fn run(listen: &str, token: Option<&str>) -> anyhow::Result<()> {
    let listen = require_bind(listen, token).map_err(|e| anyhow::anyhow!(e))?;
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!(%listen, "drover-web listening (stage 0.1 skeleton)");
    axum::serve(listener, router()).await?;
    Ok(())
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
        let resp = router().oneshot(req("/health")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let text = body(resp).await;
        assert!(text.contains("\"service\":\"drover-web\""), "{text}");
        assert!(text.contains("\"stage\":\"0.1\""), "{text}");
        assert!(text.contains("\"api\":false"), "{text}");
    }

    #[tokio::test]
    async fn index_serves_html_even_when_the_front_is_not_built() {
        let resp = router().oneshot(req("/")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .split(';')
                .next(),
            Some("text/html")
        );
        let text = body(resp).await;
        // Either the built shell or the honest fallback — both say drover.
        assert!(text.contains("drover"), "{text}");
    }

    #[tokio::test]
    async fn missing_assets_are_an_honest_404() {
        let resp = router().oneshot(req("/no-such-asset.js")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let text = body(resp).await;
        assert!(text.contains("not found"), "{text}");
    }
}
