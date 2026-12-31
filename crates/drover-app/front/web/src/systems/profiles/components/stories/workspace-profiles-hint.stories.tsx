import type { Meta, StoryObj } from "@storybook/react-vite";

import { WorkspaceProfilesHint } from "../workspace-profiles-hint";

const HINTS = [
  {
    name: "studio",
    path: ".drover/profiles/studio",
    message: "Profile folder found",
    action: "create",
  },
  {
    name: "finance",
    path: ".drover/profiles/finance",
    message: "Profile folder found",
    action: "create",
  },
];

const meta: Meta<typeof WorkspaceProfilesHint> = {
  title: "systems/profiles/components/WorkspaceProfilesHint",
  component: WorkspaceProfilesHint,
  parameters: { layout: "fullscreen" },
  decorators: [
    Story => {
      return (
        <div className="relative h-screen bg-canvas">
          <Story />
        </div>
      );
    },
  ],
};

export default meta;
type Story = StoryObj<typeof meta>;

/** Every absent repository profile name receives its own canonical create action. */
export const MultipleNames: Story = {
  args: { hints: HINTS, workspaceId: "workspace-drover" },
};

/** Names already present in the profile catalog disappear while the remaining ask stays. */
export const PartiallyAdopted: Story = {
  args: {
    hints: [
      ...HINTS.slice(0, 1),
      {
        name: "marketing",
        path: ".drover/profiles/marketing",
        message: "Profile folder found",
        action: "create",
      },
    ],
    workspaceId: "workspace-drover",
  },
};
