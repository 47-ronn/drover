import { Search } from "@drover/ui/icons";
import type { ReactNode } from "react";

import { KindIcon, SheetDescription, SheetHeader, SheetTitle } from "@drover/ui";

export function TaskOperatorSheetHeader({
  description,
  title,
}: {
  description: ReactNode;
  title: string;
}) {
  return (
    <SheetHeader>
      <div className="flex items-start gap-3">
        <KindIcon aria-hidden="true" icon={Search} tone="well" />
        <div className="min-w-0">
          <span className="eyebrow font-mono text-subtle">Operator</span>
          <SheetTitle>{title}</SheetTitle>
          <SheetDescription>{description}</SheetDescription>
        </div>
      </div>
    </SheetHeader>
  );
}
