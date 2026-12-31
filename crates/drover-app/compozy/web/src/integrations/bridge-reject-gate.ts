// The reject gate's pure layer (0.18 piece 8): their Home dashboard's
// Reject fires the fleet's destructive verb (wf_cancel — the console's
// x, the workflow ends cancelled) from a single click, while the SAME
// verb through the command palette answers a question first
// (`confirmation: { title: "Cancel the workflow?" }`, bridge-palette).
// The gate gives the dashboard the palette's question. This file holds
// the JSX-free law — the decision table, the question's words, the
// click's facts — so the node harness can pin it without a DOM; the
// dialog and the installer live in bridge-reject-gate-dialog.tsx
// (mounted from the entry like the launch menu, so drover-bridge's
// import graph stays .tsx-free).

/** Their row slot — the gate's one jurisdiction (their
 * systems/dashboard/components/home-attention-zone.tsx, the Home page
 * only; their tasks pages keep their own flows). Their components are
 * not edited; this word is read, never written. */
export const ATTENTION_ROW_SELECTOR = '[data-slot="home-attention-row"]';

export type RejectClickFacts = {
  /** The hit sits inside the attention zone's row. */
  inAttentionRow: boolean;
  /** The nearest button's own visible word. */
  buttonText: string;
  /** One confirmed click is already on its way through — let it pass. */
  armed: boolean;
};

export type RejectGateDecision = "ask" | "pass" | "theirs";

/** The law: ask only for the row's own destructive verb. Approve is the
 * productive verb (the console's y — one keystroke there too), the
 * acknowledge icon and the Open link speak other words, and a Reject
 * outside the attention zone (their tasks pages) keeps its own flow.
 * The armed click is the confirmed answer arriving — it is never asked
 * again, or the gate would trap its own confirmation. */
export function rejectGateDecision(facts: RejectClickFacts): RejectGateDecision {
  if (facts.armed) return "pass";
  if (!facts.inAttentionRow || facts.buttonText !== "Reject") return "theirs";
  return "ask";
}

/** The question's words. The title is the palette's own word for this
 * verb — one verb, one question (BR-13: a confirmation that says
 * something the verb does not do is worse than none; wf_cancel ends the
 * workflow). The body names the row and speaks the outcome in their
 * resolved strip's own words ("Rejected — <title> will not run"). */
export function rejectGateWords(name: string): { title: string; body: string } {
  return { title: "Cancel the workflow?", body: `${name} will not run.` };
}

type ClosestNode = {
  closest?: (selector: string) => (ClosestNode & { textContent?: string | null }) | null;
};

/** The click's facts, duck-typed like the link seam (drover-bridge):
 * the icon inside their button counts as the button, and any click
 * whose nearest button or nearest row says something else is theirs. */
export function rejectFacts(target: EventTarget | null, armed: boolean): RejectClickFacts {
  const el = target as ClosestNode | null;
  const button = el?.closest?.("button") ?? null;
  const row = el?.closest?.(ATTENTION_ROW_SELECTOR) ?? null;
  return {
    inAttentionRow: row !== null,
    buttonText: (button?.textContent ?? "").trim(),
    armed,
  };
}
