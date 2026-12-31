import type { DataMessagePartProps } from "@assistant-ui/react";

import { ClarificationDataPart } from "../components/clarification-data-part";
import { PermissionDataPart } from "../components/permission-data-part";
import { RuntimeActivityNotice } from "../components/runtime-activity-notice";
import { isClarifyEventData } from "./clarify-event";
import type { AgentEventPayload, DroverPermissionData } from "../types";

export function DroverPermissionDataRenderer({
  data,
}: DataMessagePartProps<DroverPermissionData>) {
  return <PermissionDataPart data={data} />;
}

export function DroverEventDataRenderer({ data }: DataMessagePartProps<AgentEventPayload>) {
  // A clarify event renders its transcript receipt; everything else keeps the
  // runtime marker renderer. Pending decisions live on the composer dock.
  if (isClarifyEventData(data)) {
    return <ClarificationDataPart data={data} />;
  }
  return <RuntimeActivityNotice event={data} />;
}
