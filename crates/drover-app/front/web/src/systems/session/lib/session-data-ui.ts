import { makeAssistantDataUI } from "@assistant-ui/react";

import type { AgentEventPayload, DroverPermissionData } from "../types";
import { DroverEventDataRenderer, DroverPermissionDataRenderer } from "./session-data-renderers";

export const DroverPermissionDataUI = makeAssistantDataUI<DroverPermissionData>({
  name: "drover-permission",
  render: DroverPermissionDataRenderer,
});

export const DroverEventDataUI = makeAssistantDataUI<AgentEventPayload>({
  name: "drover-event",
  render: DroverEventDataRenderer,
});
