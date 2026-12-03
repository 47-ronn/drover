// Pins for the browser alarm policy — the same contract the console's
// notify.rs tests pin, in the page's vocabulary. Run: npm test.

import test from "node:test";
import assert from "node:assert/strict";
import { decideNotifications, type NotifyFlow } from "./notify.ts";

const flow = (id: string, name: string, lane: string): NotifyFlow => ({
  id,
  name,
  lane,
});

test("the first snapshot seeds silently — history is not news", () => {
  const d = decideNotifications(null, [
    flow("a", "alpha", "needs_you"),
    flow("b", "beta", "armed"),
    flow("c", "gamma", "active"),
  ]);
  assert.deepEqual(d.announce, [], "no stack of stale alarms on load");
  assert.equal(d.seen.get("a"), "needs_you", "but the seed is remembered");
});

test("a transition into needs_you announces exactly once", () => {
  const boot = decideNotifications(null, [flow("a", "alpha", "armed")]);
  const parked = decideNotifications(boot.seen, [flow("a", "alpha", "needs_you")]);
  assert.deepEqual(parked.announce.map((f) => f.name), ["alpha"]);
  assert.deepEqual(
    decideNotifications(parked.seen, [flow("a", "alpha", "needs_you")]).announce,
    [],
    "still parked is silence, not a second alarm",
  );
});

test("a workflow that parks while we watch announces even when never seen", () => {
  const boot = decideNotifications(null, [flow("b", "beta", "armed")]);
  const d = decideNotifications(boot.seen, [
    flow("a", "alpha", "needs_you"),
    flow("b", "beta", "armed"),
  ]);
  assert.deepEqual(d.announce.map((f) => f.name), ["alpha"]);
});

test("a reason change while parked is not a new alarm — re-entry is", () => {
  const boot = decideNotifications(null, [flow("a", "alpha", "armed")]);
  const parked = decideNotifications(boot.seen, [flow("a", "alpha", "needs_you")]);
  assert.deepEqual(
    decideNotifications(parked.seen, [flow("a", "alpha", "needs_you")]).announce,
    [],
    "the lane holds across reason changes",
  );
  const approved = decideNotifications(parked.seen, [flow("a", "alpha", "active")]);
  const again = decideNotifications(approved.seen, [flow("a", "alpha", "needs_you")]);
  assert.deepEqual(again.announce.map((f) => f.name), ["alpha"], "re-park = new transition");
});

test("other lanes never announce", () => {
  const boot = decideNotifications(null, []);
  const d = decideNotifications(boot.seen, [
    flow("a", "alpha", "active"),
    flow("b", "beta", "armed"),
    flow("c", "gamma", "done"),
    flow("d", "delta", "ended"),
  ]);
  assert.deepEqual(d.announce, []);
});

test("the seen-map advances even when the caller cannot emit", () => {
  // The page advances the map on every frame even while notifications are
  // off; enabling the chip later must not replay parks that predate it.
  // (A mid-session park is an edge — the App gates the emission, the
  // decision layer reports it.)
  const boot = decideNotifications(null, []);
  const parked = decideNotifications(boot.seen, [flow("a", "alpha", "needs_you")]);
  assert.deepEqual(parked.announce.map((f) => f.name), ["alpha"]);
  const enabled = decideNotifications(parked.seen, [flow("a", "alpha", "needs_you")]);
  assert.deepEqual(enabled.announce, [], "granted later: the same park stays history");
});
