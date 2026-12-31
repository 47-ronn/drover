// The reject gate's face (0.18 piece 8): the question their dashboard
// was missing. The dialog speaks their design system (@compozy/ui's
// Dialog kit, the terminal-close grammar) and their words; the
// installer holds the click in capture phase before their React sees
// it (the external-links grammar), so their components stay untouched —
// this file and the pure layer are the whole footprint.
//
// Dismissal is silence: Esc, the Cancel button, an outside click — the
// row, their mutations and the wire never moved. A confirmation lets
// the click through to their onClick (armed, one-shot), and the door
// the bridge already maps does the rest. The Cancel control takes
// focus first — their repeat guard: the keystroke that opened this
// dialog cannot also answer it.
import { createRoot } from "react-dom/client";

import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@compozy/ui";

import { tauri } from "./bridge-core";
import {
  ATTENTION_ROW_SELECTOR,
  rejectFacts,
  rejectGateDecision,
  rejectGateWords,
} from "./bridge-reject-gate";

export type GatePending = { name: string; onConfirm: () => void };

/** The question, over their page: palette's title, their strip's outcome
 * words for the body, Cancel first (focused), the operator's own verb as
 * the destructive answer. */
export function RejectGateDialog(props: { pending: GatePending | null; onClose: () => void }) {
  const words = props.pending ? rejectGateWords(props.pending.name) : null;
  return (
    <Dialog
      open={props.pending !== null}
      onOpenChange={open => {
        if (!open) props.onClose();
      }}
    >
      <DialogContent showCloseButton={false} data-testid="drover-reject-gate">
        <DialogHeader>
          <DialogTitle>{words?.title ?? ""}</DialogTitle>
          <DialogDescription>{words?.body ?? ""}</DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button
            autoFocus
            variant="secondary"
            data-testid="drover-reject-gate-cancel"
            onClick={props.onClose}
          >
            Cancel
          </Button>
          <Button
            variant="destructive"
            data-testid="drover-reject-gate-confirm"
            onClick={() => props.pending?.onConfirm()}
          >
            Reject
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** The row's name, read off their own render (the strip's `text-fg-strong`
 * span carries item.title). The fallback only keeps the sentence whole. */
function rowName(row: Element | null): string {
  const spoken = row?.querySelector(".text-fg-strong")?.textContent?.trim() ?? "";
  return spoken === "" ? "this workflow" : spoken;
}

function tell(detail: string): void {
  const t = tauri();
  if (!t) return;
  void t.core.invoke("front_report", { view: "reject-gate", detail }).catch(() => {});
}

let installed = false;
let armed = false; // one-shot: the confirmed click belongs to their onClick
let pending: GatePending | null = null;
let root: ReturnType<typeof createRoot> | null = null;

function renderGate(): void {
  const settled = pending;
  root?.render(
    <RejectGateDialog
      pending={pending}
      onClose={() => {
        const name = settled?.name ?? "";
        pending = null;
        renderGate();
        tell(`dismissed ${name}`);
      }}
    />,
  );
}

function onCaptureClick(ev: MouseEvent): void {
  if (armed) {
    armed = false; // the pass is consumed by the very click it let through
    return;
  }
  const facts = rejectFacts(ev.target, false);
  if (rejectGateDecision(facts) !== "ask") return;
  ev.preventDefault();
  ev.stopPropagation(); // their delegated onClick must not see this click
  const walked = (ev.target as {
    closest?: (s: string) => (Element & { textContent?: string | null }) | null;
  } | null)?.closest?.(ATTENTION_ROW_SELECTOR);
  const row = walked ?? null;
  const name = rowName(row);
  pending = {
    name,
    onConfirm: () => {
      pending = null;
      renderGate();
      tell(`confirmed ${name}`);
      // The world may have re-rendered the row while the question stood
      // open (their shell polls) — resolve the button AGAIN from the
      // live row; a stored node could be stale. A vanished row is a
      // honest no-op: the decision's door would have refused it anyway.
      const again = Array.from(row?.querySelectorAll("button") ?? []).find(
        b => (b.textContent ?? "").trim() === "Reject",
      );
      if (again) {
        armed = true;
        again.click();
      }
    },
  };
  renderGate();
  tell(`asked ${name}`);
}

/**
 * Mounted once per boot by the entry's integration line (next to the
 * launch menu — drover-bridge's graph stays .tsx-free). Without the
 * shell there is no gate to keep: plain-browser dev is not the
 * dashboard's home.
 */
export function installRejectGate(): void {
  if (installed || typeof document === "undefined" || !tauri()) return;
  installed = true;
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  renderGate();
  document.addEventListener("click", onCaptureClick, true);
}
