import { definePrototype, type PrototypeProps } from "@protohq/cli";

import { StateGlyph, type TopbarSlotValue } from "@drover/ui";

import { SessionPullRequestChip } from "@/systems/session/components/session-pull-request-chip";
import { sessionBadgeSignal } from "@/systems/session/lib/session-badge";
import { getSessionDisplayTitle } from "@/systems/session/lib/session-display-title";
import { sessionPullRequestFacts } from "@/systems/session/lib/session-pull-request";

import {
  DraftStopAction,
  SessionsWindow,
  type RailGroup,
  type SessionRailProps,
} from "../always-on-agents-shared/session-frame";
import {
  ADVOS_ROW,
  boardSession,
  DROVER_ROW,
  CREW,
  CROWDED,
  EACH_STATE,
  GLOBAL_ROW,
  RELOADDEV_ROW,
  TWO_NEED_YOU,
} from "../always-on-agents-shared/sessions-fixtures";
import {
  AgentTurn,
  DraftComposer,
  TranscriptColumn,
  UserTurn,
} from "../always-on-agents-shared/transcript";
import { INSTANCES, RELEASE, SCOUT } from "../always-on-agents-shared/fixtures";
import { KanbanWindow } from "./kanban";
import { NeedsYouToast } from "./needs-you-toast";
import { emptyColumns, liveColumns } from "./kanban-columns";

export const meta = definePrototype({
  title: "Always-on sessions",
  spec: "always-on-agent",
  surface: "S10 S15",
  route: "/sessions",
  states: [
    { id: "sidebar-rows", label: "S10 · Global and project rows" },
    { id: "sidebar-hover", label: "S10 · Hover card, working" },
    { id: "sidebar-hover-needs", label: "S10 · Hover card, failed" },
    { id: "sidebar-crew", label: "S10 · Twelve agents in one project" },
    { id: "sidebar-crew-open", label: "S10 · The whole crew" },
    { id: "sidebar-crew-resume", label: "S4 · Resume all after the limit" },
    { id: "sidebar-hover-wake", label: "S7 · Hover card, next wake" },
    { id: "sidebar-two-need-you", label: "S10 · Two agents need you" },
    { id: "sidebar-toast", label: "S10 · Needs you arrives elsewhere" },
    { id: "sidebar-none", label: "S10 · No instances, no row" },
    { id: "sidebar-overflow", label: "S10 · Overflow +N" },
    { id: "sidebar-collapsed", label: "S10 · Collapsed project signal" },
    { id: "sidebar-states", label: "S10 · Each avatar state" },
    { id: "sidebar-focus", label: "S10 · Keyboard focus" },
    { id: "sidebar-menu", label: "S10 · Context menu" },
    { id: "sidebar-paused-menu", label: "S10 · Context menu, paused with reason" },
    { id: "sidebar-add-menu", label: "S10 · Project + menu" },
    { id: "sidebar-definition-menu", label: "S10 · Resume blocked, definition gone" },
    { id: "add-picker", label: "S16 · Project + picks an agent" },
    { id: "add-picker-none", label: "S16 · Nothing available" },
    { id: "add-picker-cap", label: "S16 · Cap reached" },
    { id: "add-picker-auth", label: "S16 · Provider not authenticated" },
    { id: "sidebar-flat", label: "S10 · Flat mode" },
    { id: "sidebar-spawned", label: "S10 · Spawned sessions, creator badge" },
    { id: "kanban-rows", label: "S15 · Global and project rows" },
    { id: "kanban-crew", label: "S15 · Twelve agents in one project" },
    { id: "kanban-hover", label: "S15 · Hover card" },
    { id: "kanban-none", label: "S15 · No instances" },
    { id: "kanban-overflow", label: "S15 · Overflow +N" },
    { id: "kanban-attention", label: "S15 · Needing attention" },
    { id: "kanban-hide-children", label: "S15 · Hide child sessions on" },
    { id: "kanban-instance-only", label: "S15 · Scope with only an instance" },
  ],
});

const UNATTENDED_CREW: typeof CREW = CREW.map((instance, index) =>
  index < 2 ? { ...instance, state: "paused", pauseReason: "unattended", held: 2 } : instance
);
const WAKE_CREW: typeof CREW = CREW.map((instance, index) =>
  index === 0 ? { ...instance, nextWake: "Check CI on #1166, in 12 minutes" } : instance
);

const DROVER: RailGroup = {
  name: "drover",
  count: 4,
  rows: ["s1"],
  threads: { s1: ["s4", "s2", "s9"] },
  instances: DROVER_ROW,
  currentRow: "s4",
};
const RELOADDEV: RailGroup = {
  name: "reloaddev",
  count: 1,
  rows: ["s10"],
  instances: RELOADDEV_ROW,
};
const ADVOS: RailGroup = { name: "advos", count: 1, rows: ["s14"], instances: ADVOS_ROW };
const PLAIN = [DROVER, RELOADDEV, ADVOS];

const RAILS: Record<string, SessionRailProps> = {
  "sidebar-rows": { groups: PLAIN, top: GLOBAL_ROW },
  "sidebar-hover": {
    groups: [
      { ...DROVER, rowProps: { cardFor: INSTANCES.orchestratorDrover.id } },
      RELOADDEV,
      ADVOS,
    ],
    top: GLOBAL_ROW,
  },
  "sidebar-hover-needs": {
    groups: [{ ...DROVER, instances: CREW, rowProps: { cardFor: "c-release" } }, RELOADDEV],
    top: GLOBAL_ROW,
  },
  "sidebar-crew-resume": {
    groups: [{ ...DROVER, instances: UNATTENDED_CREW, rowProps: { crewOpen: true } }, RELOADDEV],
    top: GLOBAL_ROW,
  },
  "sidebar-hover-wake": {
    groups: [
      { ...DROVER, instances: WAKE_CREW, rowProps: { cardFor: WAKE_CREW[0]!.id } },
      RELOADDEV,
    ],
    top: GLOBAL_ROW,
  },
  "sidebar-crew": { groups: [{ ...DROVER, instances: CREW }, RELOADDEV], top: GLOBAL_ROW },
  "sidebar-crew-open": {
    groups: [{ ...DROVER, instances: CREW, rowProps: { crewOpen: true } }, RELOADDEV],
    top: GLOBAL_ROW,
  },
  "sidebar-two-need-you": {
    groups: [{ ...DROVER, instances: TWO_NEED_YOU }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "sidebar-toast": {
    groups: [{ ...DROVER, currentRow: "s4" }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "sidebar-none": {
    groups: PLAIN.map(group => ({ ...group, instances: [] })),
  },
  "sidebar-overflow": {
    groups: [{ ...DROVER, instances: CROWDED, rowProps: { limit: 5 } }, RELOADDEV],
    top: GLOBAL_ROW,
  },
  "sidebar-collapsed": {
    groups: [{ ...DROVER, collapsed: true }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "sidebar-states": {
    groups: [{ ...DROVER, instances: EACH_STATE }, RELOADDEV],
    top: GLOBAL_ROW,
  },
  "sidebar-focus": {
    groups: [
      { ...DROVER, rowProps: { focusedId: INSTANCES.orchestratorDrover.id } },
      RELOADDEV,
      ADVOS,
    ],
    top: GLOBAL_ROW,
  },
  "sidebar-menu": {
    groups: [
      { ...DROVER, rowProps: { openMenuFor: INSTANCES.orchestratorDrover.id } },
      RELOADDEV,
      ADVOS,
    ],
    top: GLOBAL_ROW,
  },
  "sidebar-paused-menu": {
    groups: [DROVER, { ...ADVOS, rowProps: { openMenuFor: INSTANCES.triageAdvos.id } }],
    top: GLOBAL_ROW,
  },
  "sidebar-add-menu": {
    groups: [{ ...DROVER, menuOpen: true }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "sidebar-definition-menu": {
    groups: [
      DROVER,
      {
        ...ADVOS,
        instances: [INSTANCES.triageAdvosGone],
        rowProps: { openMenuFor: INSTANCES.triageAdvosGone.id },
      },
    ],
    top: GLOBAL_ROW,
  },
  "add-picker": {
    groups: [{ ...DROVER, picker: { agents: [RELEASE, SCOUT] } }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "add-picker-none": {
    groups: [{ ...DROVER, picker: { agents: [] } }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "add-picker-cap": {
    groups: [{ ...DROVER, picker: { agents: [RELEASE, SCOUT], capped: true } }, RELOADDEV, ADVOS],
    top: GLOBAL_ROW,
  },
  "add-picker-auth": {
    groups: [
      { ...DROVER, picker: { agents: [RELEASE, SCOUT], signedOut: ["codex"] } },
      RELOADDEV,
      ADVOS,
    ],
    top: GLOBAL_ROW,
  },
  "sidebar-flat": {
    groups: [],
    top: [...GLOBAL_ROW, ...DROVER_ROW],
    flatRows: ["s4", "s2", "s9", "s1", "s10", "s14"],
    currentRow: "s4",
  },
  "sidebar-spawned": {
    groups: [
      { ...DROVER, badges: true, rows: ["s4", "s2", "s9"], threads: undefined },
      RELOADDEV,
      ADVOS,
    ],
    top: GLOBAL_ROW,
  },
};

const SHOWN = boardSession("s4");

/** What the real head publishes for this session: state, title, its PR and the stop. */
const SESSION_HEAD: TopbarSlotValue = {
  glyph: <StateGlyph size="sm" state={sessionBadgeSignal(SHOWN.badge).state} />,
  glyphPresentation: "state",
  crumb: getSessionDisplayTitle(SHOWN),
  status: <SessionPullRequestChip controllable={false} facts={sessionPullRequestFacts(SHOWN)} />,
  actions: <DraftStopAction />,
};

function SessionBody() {
  return (
    <>
      <TranscriptColumn>
        <UserTurn>Open the PR for the topbar chip when checks pass.</UserTurn>
        <AgentTurn>Checks are green. I opened #931 and asked Reviewer to read the diff.</AgentTurn>
      </TranscriptColumn>
      <DraftComposer placeholder="Message Claude" />
    </>
  );
}

export default function AlwaysOnSessionsDraft({ state }: PrototypeProps) {
  const rail = RAILS[state];
  if (rail) {
    return (
      <SessionsWindow
        overlay={state === "sidebar-toast" ? <NeedsYouToast /> : undefined}
        rail={rail}
        title="Topbar PR chip — web slice"
        topbar={SESSION_HEAD}
      >
        <SessionBody />
      </SessionsWindow>
    );
  }
  const live = liveColumns();
  const quiet = emptyColumns();
  switch (state) {
    case "kanban-none":
      return <KanbanWindow lanes={[{ name: "drover", count: 6, columns: live }]} />;
    case "kanban-overflow":
      return (
        <KanbanWindow
          lanes={[{ name: "drover", count: 6, columns: live, instances: CROWDED, limit: 5 }]}
          top={GLOBAL_ROW}
        />
      );
    case "kanban-crew":
      return (
        <KanbanWindow
          lanes={[{ name: "drover", count: 6, columns: live, instances: CREW }]}
          top={GLOBAL_ROW}
        />
      );
    case "kanban-hover":
      return (
        <KanbanWindow
          lanes={[
            {
              name: "drover",
              count: 6,
              columns: live,
              instances: CREW,
              rowProps: { cardFor: INSTANCES.orchestratorDrover.id },
            },
          ]}
          top={GLOBAL_ROW}
        />
      );
    case "kanban-attention":
      return (
        <KanbanWindow
          lanes={[{ name: "drover", count: 6, columns: live, instances: DROVER_ROW }]}
          top={GLOBAL_ROW}
        />
      );
    case "kanban-hide-children":
      return (
        <KanbanWindow
          initialHide
          lanes={[{ name: "drover", count: 3, columns: live, instances: DROVER_ROW }]}
          top={GLOBAL_ROW}
        />
      );
    case "kanban-instance-only":
      return (
        <KanbanWindow
          lanes={[
            { name: "advos", count: 0, columns: quiet, instances: ADVOS_ROW },
            { name: "drover", count: 6, columns: live, instances: DROVER_ROW },
          ]}
        />
      );
    default:
      return (
        <KanbanWindow
          lanes={[
            { name: "drover", count: 6, columns: live, instances: DROVER_ROW },
            { name: "reloaddev", count: 0, columns: quiet, instances: RELOADDEV_ROW },
          ]}
          top={GLOBAL_ROW}
        />
      );
  }
}
