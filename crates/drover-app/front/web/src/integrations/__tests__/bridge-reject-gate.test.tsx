// The reject gate's pins (0.18 piece 8): the law, the words, the facts,
// the dialog and the live gate — what can lie is pinned here. Their
// components are not mounted (never edited); the fake rows speak their
// slot and their button words, and the real proof in a real browser
// lives in the chrome harness's reject leg.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  ATTENTION_ROW_SELECTOR,
  rejectFacts,
  rejectGateDecision,
  rejectGateWords,
} from "../bridge-reject-gate";
import { RejectGateDialog, installRejectGate } from "../bridge-reject-gate-dialog";

afterEach(() => {
  cleanup();
});

describe("the gate's law", () => {
  it("asks for the row's own destructive verb alone", () => {
    expect(rejectGateDecision({ inAttentionRow: true, buttonText: "Reject", armed: false })).toBe("ask");
    expect(rejectGateDecision({ inAttentionRow: true, buttonText: "Approve", armed: false })).toBe("theirs");
    expect(rejectGateDecision({ inAttentionRow: false, buttonText: "Reject", armed: false })).toBe("theirs");
    // The acknowledge icon speaks no word; an empty word is theirs.
    expect(rejectGateDecision({ inAttentionRow: true, buttonText: "", armed: false })).toBe("theirs");
  });

  it("never asks a second time — the armed click passes through", () => {
    expect(rejectGateDecision({ inAttentionRow: true, buttonText: "Reject", armed: true })).toBe("pass");
    expect(rejectGateDecision({ inAttentionRow: false, buttonText: "", armed: true })).toBe("pass");
  });
});

describe("the question's words", () => {
  it("the title is the palette's own word for this verb, the body speaks their strip's outcome", () => {
    expect(rejectGateWords("nightly")).toEqual({
      title: "Cancel the workflow?",
      body: "nightly will not run.",
    });
  });
});

describe("the click's facts", () => {
  it("the icon inside their button counts as the button, the row bounds the ask", () => {
    document.body.innerHTML = "";
    const row = document.createElement("div");
    row.setAttribute("data-slot", "home-attention-row");
    const button = document.createElement("button");
    button.textContent = "Reject";
    const icon = document.createElement("span");
    icon.setAttribute("aria-hidden", "true"); // their icons are svg: no word of their own
    button.append(icon);
    row.append(button);
    document.body.append(row);

    const inside = rejectFacts(icon, false);
    expect(inside).toEqual({ inAttentionRow: true, buttonText: "Reject", armed: false });
    // The row text itself is no button — theirs.
    expect(rejectFacts(row, false).buttonText).toBe("");
    // A foreign row never asks, whatever its word.
    const foreign = document.createElement("button");
    foreign.textContent = "Reject";
    document.body.append(foreign);
    expect(rejectFacts(foreign, false)).toEqual({
      inAttentionRow: false,
      buttonText: "Reject",
      armed: false,
    });
    document.body.innerHTML = "";
  });
});

describe("the question itself", () => {
  it("speaks title and body, Cancel keeps the focus (the repeat guard), the answers split", async () => {
    const onClose = vi.fn();
    const onConfirm = vi.fn();
    render(
      <RejectGateDialog
        pending={{ name: "nightly", onConfirm }}
        onClose={onClose}
      />,
    );
    expect(screen.getByText("Cancel the workflow?")).toBeTruthy();
    expect(screen.getByText("nightly will not run.")).toBeTruthy();
    const cancel = screen.getByTestId("drover-reject-gate-cancel");
    const confirm = screen.getByTestId("drover-reject-gate-confirm");
    expect(cancel.textContent).toBe("Cancel");
    expect(confirm.textContent).toBe("Reject");
    expect(cancel).toHaveFocus();

    fireEvent.click(confirm);
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(cancel);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("is absent while nothing waits for an answer", () => {
    render(<RejectGateDialog pending={null} onClose={() => {}} />);
    expect(screen.queryByTestId("drover-reject-gate")).toBeNull();
  });
});

describe("the live gate", () => {
  /** Their row, their words — a fixture, not their component. */
  function plantRow(name: string): { reject: HTMLButtonElement; approve: HTMLButtonElement } {
    const row = document.createElement("div");
    row.setAttribute("data-slot", "home-attention-row");
    const spoken = document.createElement("span");
    spoken.className = "text-fg-strong";
    spoken.textContent = name;
    const approve = document.createElement("button");
    approve.textContent = "Approve";
    const reject = document.createElement("button");
    reject.textContent = "Reject";
    row.append(spoken, approve, reject);
    document.body.append(row);
    return { reject, approve };
  }

  function plantForeignReject(): HTMLButtonElement {
    const foreign = document.createElement("button");
    foreign.textContent = "Reject";
    document.body.append(foreign);
    return foreign;
  }

  const click = (el: HTMLElement): Promise<unknown> =>
    act(async () => {
      el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    });

  it("holds the click, asks, and only a confirmed answer reaches their onClick", async () => {
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = {
      core: { invoke: () => Promise.resolve(null) },
      event: { listen: () => Promise.resolve(() => {}) },
    };
    act(() => installRejectGate());
    const theirs = plantForeignReject();
    const theirsSpy = vi.fn();
    theirs.addEventListener("click", theirsSpy);
    const { reject, approve } = plantRow("nightly");
    const rowSpy = vi.fn();
    reject.addEventListener("click", rowSpy);
    const approveSpy = vi.fn();
    approve.addEventListener("click", approveSpy);

    // Their foreign Reject and the row's Approve pass through ungated.
    await click(theirs);
    await click(approve);
    expect(screen.queryByTestId("drover-reject-gate")).toBeNull();
    expect(theirsSpy).toHaveBeenCalledTimes(1);
    expect(approveSpy).toHaveBeenCalledTimes(1);

    // The row's Reject is held: their handler never sees it, the question does.
    await click(reject);
    expect(rowSpy).not.toHaveBeenCalled();
    expect(screen.getByTestId("drover-reject-gate")).toBeTruthy();
    expect(screen.getByText("Cancel the workflow?")).toBeTruthy();
    expect(screen.getByText("nightly will not run.")).toBeTruthy();

    // Dismissal is silence: the row keeps its handler and the question is gone.
    await click(screen.getByTestId("drover-reject-gate-cancel"));
    expect(rowSpy).not.toHaveBeenCalled();
    expect(screen.queryByTestId("drover-reject-gate")).toBeNull();

    // The same verb asks again — a dismissal never leaks into a pass.
    await click(reject);
    expect(screen.getByTestId("drover-reject-gate")).toBeTruthy();

    // Confirmation arms exactly one pass: their handler fires once, the
    // gate does not re-ask on its own click, and the question closes.
    await click(screen.getByTestId("drover-reject-gate-confirm"));
    expect(rowSpy).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("drover-reject-gate")).toBeNull();

    // The gate stands: a fresh Reject asks again (armed was consumed).
    await click(reject);
    expect(rowSpy).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("drover-reject-gate")).toBeTruthy();
    await click(screen.getByTestId("drover-reject-gate-cancel"));
    expect(screen.queryByTestId("drover-reject-gate")).toBeNull();

    delete (globalThis as { __TAURI__?: unknown }).__TAURI__;
  });
});
