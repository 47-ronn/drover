/** Post covers of the brand-atmosphere set. */
import agentFrameworkArchitecture from "./assets/agent-framework-architecture.jpg";
import aiAgentRetriesIdempotency from "./assets/ai-agent-retries-idempotency.jpg";
import autonomousCodingAgentSetup from "./assets/autonomous-coding-agent-setup.jpg";
import cursorVsClaudeCode from "./assets/cursor-vs-claude-code.jpg";
import definingAgentSessionsDroveros from "./assets/defining-agent-sessions-droveros.jpg";
import gitRepositoryBriefingPython from "./assets/git-repository-briefing-python.jpg";
import graphLoopEditorLocalGateway from "./assets/graph-loop-editor-local-gateway.jpg";
import introducingDroveros from "./assets/introducing-droveros.jpg";

const COVERS: Record<string, string> = {
  "agent-framework-architecture": agentFrameworkArchitecture,
  "ai-agent-retries-idempotency": aiAgentRetriesIdempotency,
  "autonomous-coding-agent-setup": autonomousCodingAgentSetup,
  "cursor-vs-claude-code": cursorVsClaudeCode,
  "defining-agent-sessions-droveros": definingAgentSessionsDroveros,
  "git-repository-briefing-python": gitRepositoryBriefingPython,
  "graph-loop-editor-local-gateway": graphLoopEditorLocalGateway,
  "introducing-droveros": introducingDroveros,
};

export function coverOf(slug: string) {
  return COVERS[slug] ?? introducingDroveros;
}
