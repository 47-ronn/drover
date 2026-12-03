//! The agent-state detector lives in `drover-core` (wave 658): one
//! detector, one truth, two fronts — the console's pane strip and the web
//! fleet tree both read the same heuristics. This shim keeps the console's
//! `crate::agent_state::…` paths working.

pub use drover_core::agent_state::*;
