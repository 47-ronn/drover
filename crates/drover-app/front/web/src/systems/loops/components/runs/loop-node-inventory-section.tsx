import type { ReactNode } from "react";
import { Layers } from "@drover/ui/icons";

import { Section } from "@drover/ui";

/** The inventory's section, shared by the live view and its skeleton so the page's frame matches. */
export function LoopNodeInventorySection({ children }: { children: ReactNode }) {
  return (
    <Section
      data-testid="loop-node-inventory"
      icon={Layers}
      label="Inventory"
      bodyClassName="gap-4"
    >
      {children}
    </Section>
  );
}
