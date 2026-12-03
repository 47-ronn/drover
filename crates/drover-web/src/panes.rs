//! The pane poller — re-exported from [`drover_core::panes`] since the
//! Tauri turn. One detector, one cadence, every front; this shim keeps
//! the crate's internal `crate::panes::` paths working while the actual
//! logic (and its tests) live in core next to the snapshot.

pub use drover_core::panes::*;
