import {
  Activity,
  Blocks,
  Bot,
  FileEdit,
  FileText,
  FolderSearch,
  Globe,
  Hammer,
  LibraryBig,
  Lightbulb,
  ListChecks,
  Map,
  MessageCircleQuestion,
  NotebookPen,
  PackageSearch,
  Plug,
  Repeat,
  ScrollText,
  Search,
  SlidersHorizontal,
  Sparkles,
  Terminal,
  Workflow,
  Wrench,
} from "@drover/ui/icons";
import type { LucideIcon } from "@drover/ui/icons";

import { compactSessionSummary } from "./session-summary";

import { canonicalDroverToolName } from "./session-terminal-tools";

// --- Tool Icons ---

const TOOL_ICONS: Record<string, LucideIcon> = {
  Bash: Terminal,
  drover__terminal_exec: Terminal,
  drover__terminal_open: Terminal,
  Read: FileText,
  Write: FileEdit,
  Edit: FileEdit,
  Grep: Search,
  Glob: FolderSearch,
  WebSearch: Globe,
  WebFetch: Globe,
  Task: Hammer,
  Agent: Hammer,
  Think: Lightbulb,
  TodoWrite: ListChecks,
  NotebookEdit: NotebookPen,
  EnterPlanMode: Lightbulb,
  ExitPlanMode: Map,
  AskUserQuestion: MessageCircleQuestion,
  ToolSearch: PackageSearch,
  Skill: Sparkles,
};

/**
 * Icon per drover native tool family (`drover__<family>_<verb>` → icon). Derived from
 * drover's own `drover__*` tool taxonomy. Unmapped families fall through to the
 * generic tool fallback.
 */
const DROVER_NATIVE_FAMILY_ICONS: Record<string, LucideIcon> = {
  terminal: Terminal,
  edit: FileEdit,
  config: SlidersHorizontal,
  automation: Workflow,
  loop: Repeat,
  loops: Repeat,
  agent: Bot,
  subagent: Bot,
  observe: Activity,
  logs: ScrollText,
  extensions: Blocks,
  catalog: LibraryBig,
};

const DROVER_NATIVE_PREFIX = "drover__";
const MCP_PREFIX = "mcp__";

/**
 * Extract the family segment of a drover native tool id (`drover__config_set` →
 * `config`). Returns null for non-native ids or an empty family segment.
 */
function droverNativeFamily(toolName: string): string | null {
  if (!toolName.startsWith(DROVER_NATIVE_PREFIX)) return null;
  const family = toolName.slice(DROVER_NATIVE_PREFIX.length).split("_", 1)[0] ?? "";
  return family.length > 0 ? family : null;
}

/**
 * Resolve a tool icon by name. Order: exact builtin map → MCP bridge tools →
 * drover native tool family → semantic input fallbacks → generic tool glyph.
 */
export function getToolIcon(toolName: string, toolInput?: Record<string, unknown>): LucideIcon {
  const direct = TOOL_ICONS[toolName];
  if (direct) return direct;

  if (toolName.startsWith(MCP_PREFIX)) return Plug;

  const family = droverNativeFamily(toolName);
  if (family) {
    const familyIcon = DROVER_NATIVE_FAMILY_ICONS[family];
    if (familyIcon) return familyIcon;
  }

  // Semantic fallbacks for uncatalogued dynamic tools.
  if (toolInput) {
    if ("command" in toolInput) return Terminal;
    if ("file_path" in toolInput || "filePath" in toolInput) return FileText;
    if ("pattern" in toolInput) return Search;
    if ("url" in toolInput || "query" in toolInput) return Globe;
  }

  return Wrench;
}

// --- Tool Labels ---

export type ToolLabelTense = "active" | "past" | "failure";

interface ToolLabels {
  active: string;
  past: string;
  failure: string;
  /**
   * A settled call that failed, for families whose copy names the attempt
   * (COPY.md "Subagent Terms": "Tried to check subagent capabilities"). Absent
   * everywhere else: the verb keeps its tense and the × glyph carries the failure.
   */
  tried?: string;
}

const TOOL_LABELS: Record<string, ToolLabels> = {
  Bash: { active: "Running…", past: "Ran command", failure: "run command" },
  Read: { active: "Reading…", past: "Read file", failure: "read file" },
  Write: { active: "Writing…", past: "Wrote file", failure: "write file" },
  Edit: { active: "Editing…", past: "Edited file", failure: "edit file" },
  Grep: { active: "Searching…", past: "Searched content", failure: "search content" },
  Glob: { active: "Finding files…", past: "Found files", failure: "find files" },
  WebSearch: { active: "Searching web…", past: "Searched web", failure: "search web" },
  WebFetch: { active: "Fetching page…", past: "Fetched page", failure: "fetch page" },
  Task: { active: "Running task…", past: "Ran task", failure: "run task" },
  Agent: { active: "Running agent…", past: "Ran agent", failure: "run agent" },
  Think: { active: "Thinking…", past: "Thought", failure: "think" },
  TodoWrite: { active: "Updating tasks…", past: "Updated tasks", failure: "update tasks" },
  NotebookEdit: {
    active: "Editing notebook…",
    past: "Edited notebook",
    failure: "edit notebook",
  },
  EnterPlanMode: {
    active: "Entering plan mode…",
    past: "Entered plan mode",
    failure: "enter plan mode",
  },
  ExitPlanMode: {
    active: "Preparing plan…",
    past: "Presented plan",
    failure: "prepare plan",
  },
  AskUserQuestion: { active: "Asking…", past: "Asked question", failure: "ask question" },
  ToolSearch: { active: "Loading tools…", past: "Loaded tools", failure: "load tools" },
  Skill: { active: "Loading skill…", past: "Loaded skill", failure: "load skill" },
  drover__terminal_exec: {
    active: "Running in terminal…",
    past: "Used terminal",
    failure: "use terminal",
  },
  drover__terminal_open: {
    active: "Opening terminal…",
    past: "Opened terminal",
    failure: "open terminal",
  },
  drover__terminal_write: {
    active: "Typing in terminal…",
    past: "Typed in terminal",
    failure: "type in terminal",
  },
  drover__terminal_read: {
    active: "Reading terminal…",
    past: "Read terminal",
    failure: "read terminal",
  },
  drover__terminal_wait: {
    active: "Waiting on terminal…",
    past: "Waited on terminal",
    failure: "wait on terminal",
  },
  drover__terminal_list: {
    active: "Listing terminals…",
    past: "Listed terminals",
    failure: "list terminals",
  },
  drover__terminal_signal: {
    active: "Signaling terminal…",
    past: "Signaled terminal",
    failure: "signal terminal",
  },
  drover__terminal_close: {
    active: "Closing terminal…",
    past: "Closed terminal",
    failure: "close terminal",
  },
  // The subagent family (S6): verbs instead of tool ids.
  drover__subagent_capabilities: {
    active: "Checking subagent capabilities",
    past: "Checked subagent capabilities",
    failure: "check subagent capabilities",
    tried: "Tried to check subagent capabilities",
  },
  drover__subagent_delegate: {
    active: "Delegating a subagent",
    past: "Delegated a subagent",
    failure: "delegate a subagent",
    tried: "Tried to delegate a subagent",
  },
  drover__subagent_status: {
    active: "Reading subagent status",
    past: "Read subagent status",
    failure: "read subagent status",
    tried: "Tried to read subagent status",
  },
  drover__subagent_cancel: {
    active: "Canceling a subagent",
    past: "Canceled a subagent",
    failure: "cancel a subagent",
    tried: "Tried to cancel a subagent",
  },
  // A message to another session (S3); the call itself renders as the "Sent to" card.
  drover__session_prompt: {
    active: "Sending a message",
    past: "Sent a message",
    failure: "send a message",
  },
  drover__terminal_request_input: {
    active: "Requesting input…",
    past: "Requested input",
    failure: "request input",
  },
};

const REGISTERED_TOOL_NAMES = new Set(Object.keys(TOOL_LABELS));

/** A tool id with a catalogued verb phrase in `TOOL_LABELS`. */
export function isRegisteredToolName(toolName: string): boolean {
  return REGISTERED_TOOL_NAMES.has(toolName);
}

const SUBAGENT_TOOL_PREFIX = "drover__subagent_";

/** A `drover__subagent_*` tool with a catalogued verb (S6). */
export function isSubagentToolName(toolName: string): boolean {
  const resolved = resolveRegisteredToolName(toolName);
  return resolved.startsWith(SUBAGENT_TOOL_PREFIX) && REGISTERED_TOOL_NAMES.has(resolved);
}

/**
 * Resolve a canonical registry tool id from a streamed or persisted tool name.
 * Accepts exact ids and the documented hosted-MCP projection; prose remains a title.
 */
export function resolveRegisteredToolName(toolName: string): string {
  const trimmed = toolName.trim();
  if (trimmed === "") {
    return "tool";
  }
  if (REGISTERED_TOOL_NAMES.has(trimmed)) {
    return trimmed;
  }
  const canonical = canonicalDroverToolName(trimmed);
  if (REGISTERED_TOOL_NAMES.has(canonical)) {
    return canonical;
  }
  return trimmed;
}

/** Free-form provider titles are descriptions, not canonical tool identities. */
export function toolHeadingName(toolName: string): string {
  const resolved = resolveRegisteredToolName(toolName);
  return REGISTERED_TOOL_NAMES.has(resolved) || /^[\p{L}\p{N}_:.-]{1,80}$/u.test(resolved)
    ? resolved
    : "tool";
}

function capitalize(word: string): string {
  return word.length > 0 ? word[0]!.toUpperCase() + word.slice(1) : word;
}

/**
 * Friendly name for a tool id with no catalogued label: drops the `drover__`
 * and `mcp__<server>__` prefixes, turns separators into spaces, and names the
 * MCP server in parentheses. `mcp__github__create_issue` → "create issue
 * (Github)"; `drover__config_set` → "config set". The raw id stays one
 * step deeper (tooltips, copied payloads), never on the row itself.
 */
export function humanizeToolId(toolId: string): string {
  const trimmed = canonicalDroverToolName(toolId.trim());
  let name = trimmed;
  let server: string | null = null;
  if (name.startsWith(MCP_PREFIX)) {
    const [serverSegment = "", ...rest] = name.slice(MCP_PREFIX.length).split("__");
    if (rest.length > 0) {
      server = serverSegment;
      name = rest.join(" ");
    } else {
      name = serverSegment;
    }
  } else if (name.startsWith(DROVER_NATIVE_PREFIX)) {
    name = name.slice(DROVER_NATIVE_PREFIX.length);
  }
  const words = name.replace(/[_-]+/g, " ").replace(/\s+/g, " ").trim();
  const readable = words.length > 0 ? words : trimmed;
  const serverLabel = server?.replace(/[_-]+/g, " ").trim();
  return serverLabel ? `${readable} (${capitalize(serverLabel)})` : readable;
}

/** Resolves tense-specific labels and keeps unknown prose under a generic tool identity. */
export function getToolLabel(toolName: string, tense: ToolLabelTense): string {
  const labels = TOOL_LABELS[toolName];
  if (labels) return labels[tense];

  const heading = toolHeadingName(toolName);
  // Fallback for unknown tools: a readable name, never the raw id.
  const name = heading === "tool" ? heading : humanizeToolId(heading);
  switch (tense) {
    case "active":
      return `Running ${name}…`;
    case "past":
      return `Used ${name}`;
    case "failure":
      return `use ${name}`;
  }
}

/**
 * The settled label of a call: its past tense, or its family's "Tried to …"
 * when the call failed and the family names the attempt.
 */
export function getToolSettledLabel(toolName: string, failed: boolean): string {
  const tried = failed ? TOOL_LABELS[toolName]?.tried : undefined;
  return tried ?? getToolLabel(toolName, "past");
}

const RAW_TOOL_ID = /^[\w.:-]+$/u;

/**
 * The verb phrase for an approval ask ("Allow the agent to {phrase}?"), or null
 * when the runtime already sent a readable title that should lead as is.
 */
export function toolAskPhrase(toolName: string): string | null {
  const resolved = resolveRegisteredToolName(toolName);
  const labels = TOOL_LABELS[resolved];
  if (labels) return labels.failure;
  const trimmed = toolName.trim();
  if (trimmed === "" || !RAW_TOOL_ID.test(trimmed) || !/[_]/.test(trimmed)) return null;
  return `use ${humanizeToolId(trimmed)}`;
}

// --- Compact Summary Extractors ---

/**
 * Extract a short summary string from tool input for the collapsed tool-call row preview.
 * Returns undefined if no meaningful summary can be extracted.
 */
export function getToolCompactSummary(
  toolName: string,
  toolInput?: Record<string, unknown>
): string | undefined {
  const fullSummary = getToolFullSummary(toolName, toolInput);
  if (fullSummary === undefined) return undefined;

  return compactSessionSummary(fullSummary, getToolSummaryMaxLength(toolName));
}

function getToolFullSummary(
  toolName: string,
  toolInput?: Record<string, unknown>
): string | undefined {
  if (!toolInput) return undefined;

  switch (toolName) {
    case "Bash":
      return String(toolInput.command ?? "");
    case "Read":
    case "Write":
    case "Edit":
      return String(toolInput.file_path ?? toolInput.filePath ?? "");
    case "Grep":
    case "Glob":
      return String(toolInput.pattern ?? "");
    case "WebSearch":
      return String(toolInput.query ?? "");
    case "WebFetch":
      return String(toolInput.url ?? "");
    case "drover__terminal_open":
    case "drover__terminal_exec": {
      const title = toolInput.title;
      return typeof title === "string" && title.trim() !== "" ? title.trim() : undefined;
    }
    default:
      return undefined;
  }
}

function getToolSummaryMaxLength(toolName: string): number {
  return toolName === "Bash" ? 80 : 60;
}
