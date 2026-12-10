
//! Wave 867: the board's inline contract peek joined the reading
//! family — the LOGICAL rows crop (no re-wrap), and a truncation
//! names the ⏎ door instead of ballooning the note past the fold of
//! a pane that has no scroll of its own.

use super::*;

fn wf(name: &str, prompt: &str) -> drover_core::workflow::Workflow {
    let now = drover_core::now_ms();
    drover_core::workflow::Workflow {
        id: format!("w-{name}"),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: prompt.into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "armed".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: now,
        state_changed_at: now,
        wake_at: None,
        fired_task_status: None,
    }
}

fn draw(b: &Board, ui: &mut Ui, w: u16, h: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| {
        crate::workflows::render_workflows(f, b, ui, ratatui::layout::Rect::new(0, 0, w, h))
    })
    .unwrap();
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// THE pin: a contract taller than the pane truncates HONESTLY — the
/// last row names the ⏎ door (the 865 inbox-preview words) — and the
/// wide prompt crops instead of wrapping: the head rows stay in
/// frame beside the tail row.
#[test]
fn a_long_contract_crops_and_the_tail_names_the_door() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = Board::default();
    let mut lines = vec![format!("line-{}", "x".repeat(96))];
    for i in 1..30 {
        lines.push(format!("cont-{i} is a plain continuation row"));
    }
    b.workflows.push(wf("peek", &lines.join("\n")));
    b.updated_at = drover_core::now_ms();
    ui.view = View::Workflows;
    // 100 wide → the detail pane is 42 cols (inner 40), 20 tall
    // (inner 18): 35 logical rows overflow by more than a page.
    let s = draw(&b, &mut ui, 100, 20);
    assert!(
        s.contains("… ⏎ reads the whole contract"),
        "the truncation names the door: {s}"
    );
    assert!(
        s.contains("state   armed"),
        "the head is still in frame: {s}"
    );
    assert!(
        s.contains("line-xxx"),
        "the wide prompt crops, its head shows: {s}"
    );
}

/// A fitting contract keeps the quiet peek: a door-name on a contract
/// that fits would be noise (the 773 rule).
#[test]
fn a_fitting_contract_keeps_the_peek_quiet() {
    let mut ui = super::key_close_tests::bare_ui();
    let mut b = Board::default();
    b.workflows.push(wf("tiny", "p"));
    b.updated_at = drover_core::now_ms();
    ui.view = View::Workflows;
    let s = draw(&b, &mut ui, 100, 20);
    assert!(
        !s.contains("… ⏎ reads the whole contract"),
        "no door-name on a fitting contract: {s}"
    );
    assert!(
        s.contains("state   armed"),
        "the whole contract is in frame: {s}"
    );
}
