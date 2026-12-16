//! The place file's pure pins (wave 1153): the document round-trips, a
//! corrupt or half-written file restores NOTHING (never lies), the write
//! is atomic (no tmp litter), and the keep flushes only when the live
//! place moved off the saved one. The InputHistory restore rides here
//! too — the ring's cap is the contract on restore as on push.

#![cfg(test)]

use crate::place::{Place, PlaceKeep, PLACE_FILE};
use crate::ui::key_close_tests::bare_ui;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("drover-place-test-{}-{}", std::process::id(), tag));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn sample() -> Place {
    Place {
        view: "workflows".into(),
        agent_id: "id-kkk".into(),
        agent_name: "kkk".into(),
        pane: Some("ra:0.1".into()),
        wf_id: "wf-uuid".into(),
        draft: "fix the ".into(),
        lines: vec!["first".into(), "second".into()],
    }
}

#[test]
fn the_document_round_trips_through_json() {
    let p = sample();
    let parsed = Place::from_json(&p.to_json()).expect("a full document parses");
    assert_eq!(parsed, p, "every field survives the round trip");
}

#[test]
fn a_corrupt_file_restores_nothing() {
    assert!(Place::from_json("{not json").is_none(), "garbage → None");
    assert!(
        Place::from_json("").is_none(),
        "an empty (interrupted write) file → None"
    );
    assert!(
        Place::from_json("{\"view\": 42}")
            .map(|p| p.view.is_empty())
            .unwrap_or(true),
        "a mistyped field defaults, never lies"
    );
}

#[test]
fn a_missing_file_loads_nothing() {
    let dir = temp_dir("missing");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    assert!(Place::load(&dir).is_none(), "first run has no place");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_then_load_is_the_same_place_and_leaves_no_tmp_litter() {
    let dir = temp_dir("roundtrip");
    let p = sample();
    p.save(&dir).expect("the write lands");
    assert_eq!(Place::load(&dir).as_ref(), Some(&p));
    let litter: Vec<_> = std::fs::read_dir(&dir)
        .expect("dir readable")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != PLACE_FILE)
        .collect();
    assert!(
        litter.is_empty(),
        "no tmp file survives the rename: {litter:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_flush_writes_only_when_the_place_moved() {
    let dir = temp_dir("flush");
    let mut ui = bare_ui();
    ui.sel_id = "id-kkk".into();
    ui.sel_name = "kkk".into();
    let mut k = PlaceKeep::new(dir.clone(), None);
    k.flush(&ui);
    let first = std::fs::read_to_string(dir.join(PLACE_FILE)).expect("first flush wrote");
    k.flush(&ui); // nothing moved — no second write
    let same = std::fs::read_to_string(dir.join(PLACE_FILE)).expect("still there");
    assert_eq!(first, same, "an unchanged place is not rewritten");
    let mtime1 = std::fs::metadata(dir.join(PLACE_FILE))
        .and_then(|m| m.modified())
        .expect("mtime readable");
    ui.input.insert("typed"); // the draft moved
    std::thread::sleep(std::time::Duration::from_millis(20));
    k.flush(&ui);
    let mtime2 = std::fs::metadata(dir.join(PLACE_FILE))
        .and_then(|m| m.modified())
        .expect("mtime readable");
    assert_ne!(mtime1, mtime2, "a moved place is rewritten");
    let saved = Place::load(&dir).expect("the moved place parses");
    assert_eq!(saved.draft, "typed", "the draft rides the flush");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_restored_payload_is_what_the_file_said() {
    let dir = temp_dir("restored");
    let p = sample();
    p.save(&dir).expect("the write lands");
    let k = PlaceKeep::new(dir.clone(), Place::load(&dir));
    assert_eq!(
        k.restored(),
        Some(&p),
        "the boot restore is the file's place"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_ring_restore_keeps_the_cap_and_the_order() {
    use crate::input_history::{InputHistory, HISTORY_CAP};
    let mut h = InputHistory::default();
    let saved: Vec<String> = (0..HISTORY_CAP + 10).map(|i| format!("line-{i}")).collect();
    h.extend(saved.iter().cloned());
    assert_eq!(
        h.ring_len_for_test(),
        HISTORY_CAP,
        "only the last CAP lines survive the restore"
    );
    assert_eq!(
        h.ring_front_for_test().as_deref(),
        Some("line-10"),
        "the OLDEST entries are dropped — the newest are the muscle memory"
    );
    let round = h.lines();
    assert_eq!(round.len(), HISTORY_CAP, "the capture is the restored ring");
    assert_eq!(round[0], "line-10", "oldest first, both ways");
}
