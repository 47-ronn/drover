import { MenubarContent, MenubarItem, MenubarMenu } from "@drover/ui";

import { usePaletteRegistry } from "../../hooks/use-palette-registry";
import { MenubarCommandGroups } from "./menubar-command-groups";
import { MenubarCommandItem } from "./menubar-command-item";

export interface DroverMenuProps {
  /** The drover mark, already built as a `MenubarTrigger` by the chrome. */
  trigger: React.ReactNode;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Runs a registry command through the one dispatch seam. */
  onRun: (commandId: string) => void;
  /** The About dialog is shell chrome, not a registry command. */
  onAbout: () => void;
}

/** The system menu on the drover mark: identity plus the settings surfaces. */
export function DroverMenu({ trigger, open, onOpenChange, onRun, onAbout }: DroverMenuProps) {
  const registry = usePaletteRegistry();
  const has = (commandId: string) => registry.byId.has(commandId);
  return (
    <MenubarMenu open={open} onOpenChange={onOpenChange}>
      {trigger}
      <MenubarContent align="start" data-testid="os-menu-drover">
        <MenubarCommandGroups
          groups={[
            {
              id: "about",
              content: (
                <MenubarItem data-testid="os-menu-about" onClick={onAbout}>
                  About drover…
                </MenubarItem>
              ),
            },
            {
              id: "settings",
              content: [
                "settings.general",
                "settings.appearance",
                "settings.layouts",
                "settings.shortcuts",
              ].some(has) ? (
                <>
                  <MenubarCommandItem commandId="settings.general" onRun={onRun} />
                  <MenubarCommandItem commandId="settings.appearance" onRun={onRun} />
                  <MenubarCommandItem commandId="settings.layouts" onRun={onRun} />
                  <MenubarCommandItem commandId="settings.shortcuts" onRun={onRun} />
                </>
              ) : null,
            },
          ]}
        />
      </MenubarContent>
    </MenubarMenu>
  );
}
