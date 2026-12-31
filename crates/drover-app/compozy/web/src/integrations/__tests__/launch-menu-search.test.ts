// The launch menu's history search — the pure layer (fleet-chat's shape).
import { describe, expect, it } from "vitest";
import {
  dialogsOf,
  failedHostsOf,
  highlightParts,
  mergeHostHits,
  titleMatchesOf,
  type DialogResult,
} from "../launch-menu/search";

const dialog = (i: number, agent = "local", title = `chat ${i}`): DialogResult => ({
  agent,
  provider: "opencode",
  id: `s${i}`,
  title,
  updated: 1000 - i,
  live: false,
});

describe("the launch menu's search — pure layer", () => {
  it("lists the fleet's dialogs newest first, each with its host", () => {
    const snap = {
      connected: true,
      room: "r",
      me: "m",
      updated_at: 1,
      agents: [
        { name: "local", dialogs: [{ provider: "opencode", id: "b", title: "second", updated: 2, live: false }] },
        { name: "host-b", dialogs: [{ provider: "claude", id: "a", title: "first", updated: 9, live: true }] },
      ],
    } as unknown as Parameters<typeof dialogsOf>[0];
    const dialogs = dialogsOf(snap);
    expect(dialogs.map((d) => d.id)).toEqual(["a", "b"], "newest first, across hosts");
    expect(dialogs[0]!.agent).toBe("host-b");
    expect(dialogsOf(null)).toEqual([]);
  });

  it("matches titles instantly: every term, by title/provider/host, one host when asked", () => {
    const dialogs = [
      dialog(1, "local", "Gateway design"),
      dialog(2, "host-b", "gateway over relay"),
      dialog(3, "local", "Parsing BTC/SOL trader deals"),
    ];
    expect(titleMatchesOf(dialogs, "gateway", null).map((d) => d.id)).toEqual(["s1", "s2"], "case-insensitive");
    expect(titleMatchesOf(dialogs, "gateway relay", null).map((d) => d.id)).toEqual(["s2"], "every term");
    expect(titleMatchesOf(dialogs, "gateway", "local").map((d) => d.id)).toEqual(["s1"], "the host filter");
    expect(titleMatchesOf(dialogs, "claude", null)).toEqual([]);
    expect(titleMatchesOf(dialogs, "  ", null)).toEqual([]);
    expect(titleMatchesOf(dialogs, "opencode", null).map((d) => d.id)).toEqual(["s1", "s2", "s3"], "the provider is a field");
    expect(titleMatchesOf(dialogs, "trader", "host-b")).toEqual([], "the host filter keeps one host's dialogs");
    expect(titleMatchesOf(Array.from({ length: 20 }, (_, i) => dialog(i)), "chat", null)).toHaveLength(8);
  });

  it("marks the query's terms and leaves the rest plain — regex characters are words, not patterns", () => {
    const parts = highlightParts("the gate and the FLAKE", "flake gate");
    expect(parts).toEqual([
      { text: "the ", mark: false },
      { text: "gate", mark: true },
      { text: " and the ", mark: false },
      { text: "FLAKE", mark: true },
    ]);
    expect(highlightParts("a.b and axb", "a.b")).toEqual([
      { text: "a.b", mark: true },
      { text: " and axb", mark: false },
    ]);
    expect(highlightParts("anything", "x")).toEqual([{ text: "anything", mark: false }], "one character marks nothing");
    expect(highlightParts("", "word")).toEqual([{ text: "", mark: false }]);
    expect(highlightParts("<b>bold</b> words", "words")).toEqual([
      { text: "bold ", mark: false },
      { text: "words", mark: true },
    ], "the host's <b> tags never reach the DOM as markup");
  });

  it("merges the hosts' hits best first, the host on every hit, mirrored duplicates dropped", () => {
    const merged = mergeHostHits([
      { agent: "a", hits: [{ provider: "opencode", session_id: "s1", seq: 3, score: 1.5, title: "one" }] },
      {
        agent: "b",
        hits: [
          { provider: "opencode", session_id: "s1", seq: 3, score: 9, title: "one" },
          { provider: "claude", session_id: "s2", seq: 1, score: 4, title: "<b>two</b>", snippet: "the <b>gate</b>" },
        ],
      },
    ]);
    expect(merged.map((h) => h.session_id)).toEqual(["s2", "s1"], "by score; the mirrored s1 kept once");
    expect(merged[0]!.host).toBe("b");
    expect(merged[0]!.title).toBe("two");
    expect(merged[0]!.snippet).toBe("the gate");
    expect(merged[1]!.host).toBe("a", "the first answer wins a duplicate");
    expect(failedHostsOf([{ agent: "a", hits: [] }, { agent: "b", hits: [], error: "silent" }])).toEqual(["b"]);
  });
});
