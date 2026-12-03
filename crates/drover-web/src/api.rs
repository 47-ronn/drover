//! `/api/state` — the axum adapter for the fleet truth. The snapshot
//! itself (`ApiState`, the lanes, `lane_of`) moved to
//! [`drover_core::state`] in the Tauri turn — one truth, every front;
//! this file only plugs it into the HTTP router.

pub use drover_core::state::{lane_of, snapshot, ApiAgent, ApiPane, ApiState, ApiWorkflow, Lane};

use axum::Json;

/// GET /api/state — the snapshot as JSON.
pub async fn state(
    axum::extract::State(st): axum::extract::State<super::AppState>,
) -> Json<ApiState> {
    Json(snapshot(&st.board, &st.store, &st.panes).await)
}
