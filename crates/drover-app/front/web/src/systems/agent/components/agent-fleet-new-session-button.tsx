import { MessageSquare } from "@drover/ui/icons";

import { Button, Tooltip, TooltipContent, TooltipTrigger } from "@drover/ui";

export interface AgentFleetNewSessionButtonProps {
  agentName: string;
  disabled?: boolean;
  onNewSession: (agentName: string) => void;
}

function AgentFleetNewSessionButton({
  agentName,
  disabled = false,
  onNewSession,
}: AgentFleetNewSessionButtonProps) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            aria-label={`New session with ${agentName}`}
            data-testid={`agent-fleet-new-session-${agentName}`}
            disabled={disabled}
            onClick={event => {
              event.preventDefault();
              event.stopPropagation();
              onNewSession(agentName);
            }}
            size="icon-sm"
            type="button"
            variant="quiet"
          >
            <MessageSquare aria-hidden="true" />
          </Button>
        }
      />
      <TooltipContent>Start a session</TooltipContent>
    </Tooltip>
  );
}

export { AgentFleetNewSessionButton };
