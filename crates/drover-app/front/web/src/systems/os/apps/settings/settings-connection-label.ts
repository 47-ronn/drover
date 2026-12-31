import type { ConnectionStatus } from "@drover/ui";

const CONNECTION_LABEL: Record<ConnectionStatus, string> = {
  connected: "drover running",
  connecting: "drover connecting",
  disconnected: "drover unreachable",
  error: "drover unreachable",
};

export function settingsConnectionLabel(connection: ConnectionStatus): string {
  return CONNECTION_LABEL[connection];
}
