/**
 * The shipped Settings › MCP servers page as the backdrop (the list stays as it is), plus a row
 * panel anchored to one of its real buttons. The panel replaces the dialog that button opens today.
 */
import type { ReactNode } from "react";

import { Popover, PopoverPanelContent } from "@drover/ui";
import { runtimeMCPInventoryFixture } from "@/systems/settings/mocks/runtime-mcp-fixtures";

import { MCPServersByRuntimePage } from "../mcp-servers-by-runtime/mcp-page";
import { DROVER_SERVERS } from "../mcp-servers-by-runtime/mcp-page-fixtures";
import { useDomAnchor } from "./hooks/use-dom-anchor";
import { withWaiting } from "./settings-backdrop-fixtures";

function AnchoredPanel({ selector, children }: { selector: string; children: ReactNode }) {
  const anchor = useDomAnchor(selector);
  if (!anchor) return null;
  return (
    <Popover defaultOpen modal={false}>
      <PopoverPanelContent side="bottom" align="end" sideOffset={6} anchor={anchor}>
        {children}
      </PopoverPanelContent>
    </Popover>
  );
}

export interface SettingsBackdropProps {
  waiting?: boolean;
  /** CSS selector of the real button the panel opens from. */
  anchor?: string;
  panel?: ReactNode;
  /** A dialog or confirm pinned over the page. */
  overlay?: ReactNode;
}

export function SettingsBackdrop({
  waiting = false,
  anchor,
  panel,
  overlay,
}: SettingsBackdropProps) {
  return (
    <>
      <MCPServersByRuntimePage
        drover={waiting ? withWaiting(DROVER_SERVERS) : DROVER_SERVERS}
        runtimes={runtimeMCPInventoryFixture().runtimes}
      />
      {anchor && panel ? <AnchoredPanel selector={anchor}>{panel}</AnchoredPanel> : null}
      {overlay}
    </>
  );
}
